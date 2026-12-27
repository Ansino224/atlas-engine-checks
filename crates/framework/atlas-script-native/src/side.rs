//! Where the batches of a run come from and go to: the whole world, in entity order on one
//! thread ([`WorldSide`]), or one chunk of it on a worker ([`ChunkSide`]).

use std::any::TypeId;
use std::ops::Range;

use atlas_core::{AtlasError, Result, Severity};
use atlas_ecs::{Access, ChangeMark, Entity, PartChunk, PartColumn, PartRoom, World};
use atlas_lang::{Text, Value};
use atlas_reflect::{
    ColumnMut, ColumnRef, ComponentRows, LeafError, Reflect, RowSet, TypeRegistration,
};
use atlas_script::{
    entity_id, line_text, script_category, ActionState, AnimCall, Ask, Call, Does, EntitySinks,
    Frame, Running, LINES_PER_TICK,
};

use crate::batch::{Linked, Side, NO_ENTITY};
use crate::pack::part;

/// The part `rows` of a slice to fill; an empty one past its end.
fn part_mut<'c>(column: &'c mut ColumnMut<'_>, rows: Range<usize>) -> ColumnMut<'c> {
    match column {
        ColumnMut::F64(numbers) => ColumnMut::F64(numbers.get_mut(rows).unwrap_or_default()),
        ColumnMut::F32(numbers) => ColumnMut::F32(numbers.get_mut(rows).unwrap_or_default()),
        ColumnMut::I32(numbers) => ColumnMut::I32(numbers.get_mut(rows).unwrap_or_default()),
        ColumnMut::U32(numbers) => ColumnMut::U32(numbers.get_mut(rows).unwrap_or_default()),
        ColumnMut::I64(numbers) => ColumnMut::I64(numbers.get_mut(rows).unwrap_or_default()),
        ColumnMut::U64(numbers) => ColumnMut::U64(numbers.get_mut(rows).unwrap_or_default()),
        ColumnMut::U8(numbers) => ColumnMut::U8(numbers.get_mut(rows).unwrap_or_default()),
    }
}

/// `error` with its place counted from `first` rows earlier.
fn after(error: LeafError, first: usize) -> LeafError {
    match error {
        LeafError::DoesNotFit { place } => LeafError::DoesNotFit {
            place: first + place,
        },
        LeafError::NoRow { place } => LeafError::NoRow {
            place: first + place,
        },
        other => other,
    }
}

/// The places of `left_out` that are in `rows`, counted from its first one.
fn inside(left_out: &[usize], rows: &Range<usize>) -> Vec<usize> {
    let from = left_out.partition_point(|place| *place < rows.start);
    let to = left_out.partition_point(|place| *place < rows.end);
    let some = left_out.get(from..to).unwrap_or_default();
    some.iter().map(|place| place - rows.start).collect()
}

/// The entities a script runs for on one thread, in entity order, and where each one is: found
/// once and kept while the storage does not move.
#[derive(Debug, Default)]
pub(crate) struct Found {
    entities: Vec<Entity>,
    /// The number of each as the engine calls name it.
    ids: Vec<i64>,
    /// The row of each in its chunk.
    rows: Vec<usize>,
    segments: Vec<Segment>,
}

/// Entities that follow each other in [`Found`] and are in one chunk.
#[derive(Debug)]
struct Segment {
    /// The number of the chunk in the order of [`World::chunk_views`].
    chunk: usize,
    /// The first entity of the chunk, which names it to a walk that does not count chunks.
    first: Entity,
    places: Range<usize>,
    /// The row of the first one when the rows follow each other too.
    range: Option<usize>,
}

/// Rows that follow each other and are worth a segment of their own.
const RUN: usize = 32; // fixed: a loop over a range saves about 0.4 ns a row, and a segment costs some 10 ns

impl Found {
    /// The entities of `world` that have all the components `asked`; none when it asks for none.
    pub(crate) fn of(world: &World, asked: &[TypeId]) -> Self {
        let mut found = Self::default();
        if asked.is_empty() {
            return found;
        }
        let mut targets = Vec::new();
        let mut firsts = Vec::new();
        for (chunk, view) in world.chunk_views().enumerate() {
            let stored = view.type_ids();
            let entities = view.entities();
            firsts.extend(entities.first().copied());
            if asked.iter().all(|id| stored.binary_search(id).is_ok()) {
                let entities = entities.iter().zip(0..);
                targets.extend(entities.map(|(entity, row)| (*entity, chunk, row)));
            }
        }
        targets.sort_unstable();
        for (place, (entity, chunk, row)) in targets.into_iter().enumerate() {
            found.entities.push(entity);
            found.ids.push(entity_id(entity));
            found.rows.push(row);
            if let Some(last) = found.segments.last_mut().filter(|s| s.chunk == chunk) {
                let follows = last.range.map(|first| first + last.places.len() == row);
                if follows != Some(false) || last.places.len() < RUN {
                    last.range = last.range.filter(|_| follows == Some(true));
                    last.places.end = place + 1;
                    continue;
                }
            }
            found.segments.push(Segment {
                chunk,
                first: firsts.get(chunk).copied().unwrap_or(entity),
                places: place..place + 1,
                range: Some(row),
            });
        }
        found
    }

    /// The bytes it holds.
    pub(crate) fn bytes(&self) -> usize {
        self.entities.capacity() * size_of::<Entity>()
            + self.ids.capacity() * size_of::<i64>()
            + self.rows.capacity() * size_of::<usize>()
            + self.segments.capacity() * size_of::<Segment>()
    }

    /// The segments that have some of `places`, each with those it has.
    fn within(&self, places: Range<usize>) -> impl Iterator<Item = (&Segment, Range<usize>)> {
        let from = self
            .segments
            .partition_point(|s| s.places.end <= places.start);
        let segments = self.segments.get(from..).unwrap_or_default().iter();
        segments
            .take_while(move |s| s.places.start < places.end)
            .map(move |s| {
                let here = s.places.start.max(places.start)..s.places.end.min(places.end);
                (s, here)
            })
    }

    /// The rows in the chunk of `places`, some of those of `segment`.
    fn rows(&self, segment: &Segment, places: Range<usize>) -> RowSet<'_> {
        match segment.range {
            Some(first) => {
                let first = first + (places.start - segment.places.start);
                RowSet::Range(first..first + places.len())
            }
            None => RowSet::List(self.rows.get(places).unwrap_or_default()),
        }
    }
}

/// The rows of a component of some entities, wherever they are: for a world whose storage a call
/// of this run changed.
struct ByEntity<'a> {
    world: &'a mut World,
    of: &'a TypeRegistration,
    entities: &'a [Option<Entity>],
}

impl ByEntity<'_> {
    fn entity(&self, row: usize) -> Option<Entity> {
        self.entities.get(row).copied().flatten()
    }
}

impl ComponentRows for ByEntity<'_> {
    fn count(&self) -> usize {
        self.entities.len()
    }

    fn bits(&self, row: usize, path: &[usize]) -> Option<u64> {
        self.of.component_bits(self.world, self.entity(row)?, path)
    }

    fn write_bits(&mut self, row: usize, path: &[usize], bits: u64) -> Option<bool> {
        let entity = self.entity(row)?;
        self.of.write_component_bits(self.world, entity, path, bits)
    }

    fn row(&self, row: usize) -> Option<&dyn Reflect> {
        self.of.component(self.world, self.entity(row)?)
    }

    fn row_mut(&mut self, row: usize) -> Option<&mut dyn Reflect> {
        let entity = self.entity(row)?;
        self.of.component_mut(self.world, entity)
    }
}

/// The whole world, on one thread, in entity order.
pub(crate) struct WorldSide<'a> {
    world: &'a mut World,
    /// The components of the script, in its order.
    components: &'a [&'a TypeRegistration],
    columns: &'a [Linked],
    /// Those the script may write numbers of.
    access: Access,
    found: &'a Found,
    /// The place in `found` of the first entity that had no turn.
    next: usize,
    /// The script has no components and has not run yet.
    once: bool,
    /// The structure of the world when the entities were found.
    structure: u64,
    /// The rows of the batch are the entities from `next` on, where they were found.
    placed: bool,
    taken: usize,
    /// The entities of a batch that is not placed.
    entities: Vec<Option<Entity>>,
    room: PartRoom,
    frame: &'a Frame<'a>,
    sinks: EntitySinks<'a>,
    /// What the newest row that asked for something asks, and what those before it did.
    running: Option<(usize, Running<'a>)>,
    waiting: Vec<(usize, Running<'a>)>,
}

impl<'a> WorldSide<'a> {
    pub(crate) fn new(
        world: &'a mut World,
        components: &'a [&'a TypeRegistration],
        columns: &'a [Linked],
        found: &'a Found,
        frame: &'a Frame<'a>,
        sinks: EntitySinks<'a>,
    ) -> Self {
        let mut access = Access::new();
        for (place, of) in components.iter().enumerate() {
            if columns.iter().any(|c| c.component == place && c.write) {
                access = access.write_id(of.type_id, of.info.name);
            }
        }
        let structure = world.structure();
        Self {
            world,
            components,
            columns,
            access,
            found,
            next: 0,
            once: components.is_empty(),
            structure,
            placed: false,
            taken: 0,
            entities: Vec::new(),
            room: PartRoom::default(),
            frame,
            sinks,
            running: None,
            waiting: Vec::new(),
        }
    }
}

impl Side for WorldSide<'_> {
    const SINGLE: bool = true; // fixed: one thread, in entity order

    fn enter(&mut self, most: usize) -> usize {
        self.entities.clear();
        self.placed = false;
        if std::mem::take(&mut self.once) {
            self.entities.push(None);
            self.taken = 1;
            return 1;
        }
        let rest = self.found.entities.get(self.next..).unwrap_or_default();
        if self.world.structure() == self.structure {
            self.placed = true;
            self.taken = rest.len().min(most);
            return self.taken;
        }
        // An entity a call before despawned has no call.
        let gone = rest
            .iter()
            .take_while(|e| !self.world.is_alive(**e))
            .count();
        self.next += gone;
        let here = rest.iter().skip(gone).take(most);
        let here = here.take_while(|entity| self.world.is_alive(**entity));
        self.entities.extend(here.copied().map(Some));
        self.taken = self.entities.len();
        self.taken
    }

    fn leave(&mut self, end: usize) {
        self.next += end.min(self.taken);
    }

    fn entity(&self, row: usize) -> Option<Entity> {
        if self.placed {
            self.found.entities.get(self.next + row).copied()
        } else {
            self.entities.get(row).copied().flatten()
        }
    }

    fn ids(&self, count: usize, out: &mut Vec<i64>) {
        if self.placed {
            let ids = self.found.ids.get(self.next..self.next + count);
            out.extend_from_slice(ids.unwrap_or_default());
        } else {
            let id = |entity: &Option<Entity>| entity.map_or(NO_ENTITY, entity_id);
            out.extend(self.entities.iter().take(count).map(id));
        }
    }

    fn fill(&mut self, at: usize, mut out: ColumnMut<'_>) -> std::result::Result<(), LeafError> {
        let no_row = LeafError::NoRow { place: 0 };
        let column = self.columns.get(at).ok_or(no_row)?;
        let of = *self.components.get(column.component).ok_or(no_row)?;
        let count = out.len();
        if !self.placed {
            let rows = ByEntity {
                world: self.world,
                of,
                entities: &self.entities,
            };
            let rows: &dyn ComponentRows = &rows;
            return rows.fill_leaf(&column.leaf, &RowSet::Range(0..count), out);
        }
        for (segment, places) in self.found.within(self.next..self.next + count) {
            let here = places.start - self.next..places.end - self.next;
            let start = here.start;
            let view = self.world.chunk_views().nth(segment.chunk);
            let stored = view.and_then(|view| view.column(of.type_id));
            let rows = stored.and_then(|stored| of.rows(stored).ok());
            let rows = rows.ok_or(LeafError::NoRow { place: start })?;
            let set = self.found.rows(segment, places);
            rows.fill_leaf(&column.leaf, &set, part_mut(&mut out, here))
                .map_err(|error| after(error, start))?;
        }
        Ok(())
    }

    fn store(
        &mut self,
        rows: Range<usize>,
        values: &[(usize, ColumnRef<'_>)],
        left_out: &[usize],
    ) -> Result<()> {
        if !self.placed {
            for (at, values) in values {
                let Some(column) = self.columns.get(*at) else {
                    continue;
                };
                let Some(of) = self.components.get(column.component) else {
                    continue;
                };
                let mut to = ByEntity {
                    world: self.world,
                    of,
                    entities: &self.entities,
                };
                let to: &mut dyn ComponentRows = &mut to;
                // It marks each entity it changes by itself.
                to.store_leaf(
                    &column.leaf,
                    &RowSet::Range(rows.clone()),
                    *values,
                    left_out,
                )?;
            }
            return Ok(());
        }
        let (columns, components) = (self.columns, self.components);
        let found = self.found;
        let first_place = self.next + rows.start;
        let all = first_place..self.next + rows.end;
        let store = |mut chunk: PartChunk<'_>| -> Result<()> {
            let first = chunk.entities().first();
            let mut here = Vec::new();
            for (segment, places) in found.within(all.clone()) {
                if Some(&segment.first) == first {
                    let set = found.rows(segment, places.clone());
                    let places = places.start - first_place..places.end - first_place;
                    here.push((set, inside(left_out, &places), places));
                }
            }
            if here.is_empty() {
                return Ok(());
            }
            for (place, of) in components.iter().enumerate() {
                let Some(PartColumn::Write(stored, mut mark)) = chunk.take(of.type_id) else {
                    continue;
                };
                let to = of.rows_mut(stored)?;
                for (at, values) in values {
                    let Some(column) = columns.get(*at).filter(|c| c.component == place) else {
                        continue;
                    };
                    for (set, left_out, places) in &here {
                        let values = part(*values, places.clone());
                        if to.store_leaf(&column.leaf, set, values, left_out)? {
                            mark.mark();
                        }
                    }
                }
            }
            Ok(())
        };
        let mut parts = Vec::with_capacity(1);
        let access = (&self.access, std::mem::take(&mut self.room));
        self.world.split_in([access], &mut parts)?;
        for mut part in parts {
            let stored = part.map_chunks(None, store).into_iter().collect();
            self.room = part.into_room();
            let stored: Result<()> = stored;
            stored?;
        }
        Ok(())
    }

    fn ask(
        &mut self,
        row: usize,
        call: &'static Call,
        names: &[String],
        values: &[Value],
    ) -> Result<Option<Value>> {
        match call.does {
            Does::Tick(answer) => return Ok(Some(answer(self.frame, names))),
            Does::Maths(answer) => return answer(values).map(Some),
            // A line is written at once and waits for nothing.
            Does::Line(level) => {
                if let Some(log) = self.sinks.log {
                    let (category, text) = line(call, names, values)?;
                    log.write(level, &category, self.entity(row), line_text(text));
                }
                return Ok(None);
            }
            _ => {}
        }
        if self.running.as_ref().is_none_or(|(of, _)| *of != row) {
            let mut running = Running::new(self.frame, self.sinks);
            running.begin(self.entity(row));
            self.waiting.extend(self.running.replace((row, running)));
        }
        let Some((_, running)) = &mut self.running else {
            return Ok(None);
        };
        running.answer(&Ask {
            call,
            names,
            values,
            world: Some(self.world),
        })
    }

    fn send(&mut self, end: usize, failed: &[usize]) -> Vec<(usize, AtlasError)> {
        if let Some(done) = self.running.take_if(|(row, _)| *row < end) {
            self.waiting.push(done);
        }
        let mut refusals = Vec::new();
        for (row, mut running) in self.waiting.drain(..) {
            if failed.binary_search(&row).is_err() {
                if let Err(error) = running.end(self.world) {
                    refusals.push((row, error));
                }
            }
        }
        refusals
    }
}

/// The category and the text of a line of the log.
fn line<'v>(call: &Call, names: &[String], values: &'v [Value]) -> Result<(String, &'v Text)> {
    let [Value::Str(text)] = values else {
        return Err(AtlasError::Internal("a log line without a text".to_owned()));
    };
    let category = script_category(call.flat, names.first().map(String::as_str))?;
    Ok((category, text))
}

/// A line of the log that waits for the end of the run.
#[derive(Clone)]
pub(crate) struct Line {
    pub(crate) entity: Entity,
    pub(crate) level: Severity,
    pub(crate) category: String,
    pub(crate) text: Text,
}

/// What the rows of a chunk leave for the end of the run.
#[derive(Default)]
pub(crate) struct Left {
    /// The first lines of each level and category, as many as the log of a run keeps for a
    /// script: one that logs in a loop cannot fill the memory.
    pub(crate) lines: Vec<Line>,
    /// How many lines each level and category had, and the newest of them, for the count of what
    /// the log leaves out.
    pub(crate) counts: Vec<(usize, Line)>,
    pub(crate) anims: Vec<(Entity, Vec<AnimCall>)>,
}

impl Left {
    fn line(&mut self, line: Line) {
        let same = |of: &Line| of.level == line.level && of.category == line.category;
        let place = self.counts.iter().position(|(_, of)| same(of));
        let count = place.and_then(|place| self.counts.get_mut(place));
        let count = if let Some((count, newest)) = count {
            *count += 1;
            *newest = line.clone();
            *count
        } else {
            self.counts.push((1, line.clone()));
            1
        };
        if count <= LINES_PER_TICK {
            self.lines.push(line);
        }
    }
}

/// What a worker may use of the frame and the sinks.
#[derive(Clone, Copy)]
pub(crate) struct Shared<'a> {
    pub(crate) dt: f64,
    pub(crate) actions: &'a (dyn Fn(&str) -> ActionState + Sync),
    pub(crate) logs: bool,
    pub(crate) anims: bool,
}

/// A component of a chunk.
enum Rows<'c> {
    Read(&'c dyn ComponentRows),
    Write(&'c mut dyn ComponentRows, ChangeMark<'c>),
}

/// One chunk, on the thread that took it.
pub(crate) struct ChunkSide<'a, 'c> {
    entities: &'c [Entity],
    /// The rows in entity order, when the storage has another one.
    order: Option<Vec<usize>>,
    components: Vec<Rows<'c>>,
    columns: &'a [Linked],
    shared: Shared<'a>,
    /// The first row of the batch, and of the next one.
    start: usize,
    taken: usize,
    /// The animation requests of the rows that are not sent.
    anims: Vec<(usize, Vec<AnimCall>)>,
    pub(crate) left: Left,
}

impl<'a, 'c> ChunkSide<'a, 'c> {
    pub(crate) fn new(
        mut chunk: PartChunk<'c>,
        components: &[&TypeRegistration],
        columns: &'a [Linked],
        shared: Shared<'a>,
    ) -> Result<Self> {
        let take = |of: &&TypeRegistration| match chunk.take(of.type_id) {
            Some(PartColumn::Read(column)) => of.rows(column).map(Rows::Read),
            Some(PartColumn::Write(column, mark)) => {
                of.rows_mut(column).map(|rows| Rows::Write(rows, mark))
            }
            None => Err(AtlasError::Internal(format!(
                "a chunk lacks {}",
                of.info.name
            ))),
        };
        let components = components.iter().map(take).collect::<Result<_>>()?;
        let entities = chunk.entities();
        let order = (!entities.is_sorted()).then(|| {
            let mut order: Vec<usize> = (0..entities.len()).collect();
            order.sort_unstable_by_key(|row| entities.get(*row));
            order
        });
        Ok(Self {
            entities,
            order,
            components,
            columns,
            shared,
            start: 0,
            taken: 0,
            anims: Vec::new(),
            left: Left::default(),
        })
    }
}

/// The rows of the chunk at the places `places` of its order.
fn ordered(order: Option<&Vec<usize>>, places: Range<usize>) -> RowSet<'_> {
    match order {
        Some(order) => RowSet::List(order.get(places).unwrap_or_default()),
        None => RowSet::Range(places),
    }
}

impl Side for ChunkSide<'_, '_> {
    const SINGLE: bool = false; // fixed: other chunks run at the same time

    fn enter(&mut self, most: usize) -> usize {
        self.taken = most.min(self.entities.len() - self.start);
        self.taken
    }

    fn leave(&mut self, end: usize) {
        self.start += end.min(self.taken);
    }

    fn ids(&self, count: usize, out: &mut Vec<i64>) {
        let id = |row| self.entity(row).map_or(NO_ENTITY, entity_id);
        out.extend((0..count).map(id));
    }

    fn entity(&self, row: usize) -> Option<Entity> {
        let place = self.start + row;
        let row = match &self.order {
            Some(order) => *order.get(place)?,
            None => place,
        };
        self.entities.get(row).copied()
    }

    fn fill(&mut self, at: usize, out: ColumnMut<'_>) -> std::result::Result<(), LeafError> {
        let no_row = LeafError::NoRow { place: 0 };
        let column = self.columns.get(at).ok_or(no_row)?;
        let rows: &dyn ComponentRows = match self.components.get(column.component) {
            Some(Rows::Read(rows)) => *rows,
            Some(Rows::Write(rows, _)) => &**rows,
            None => return Err(no_row),
        };
        let places = self.start..self.start + out.len();
        let set = ordered(self.order.as_ref(), places);
        rows.fill_leaf(&column.leaf, &set, out)
    }

    fn store(
        &mut self,
        rows: Range<usize>,
        values: &[(usize, ColumnRef<'_>)],
        left_out: &[usize],
    ) -> Result<()> {
        let places = self.start + rows.start..self.start + rows.end;
        let set = ordered(self.order.as_ref(), places);
        for (at, values) in values {
            let Some(column) = self.columns.get(*at) else {
                continue;
            };
            if let Some(Rows::Write(to, mark)) = self.components.get_mut(column.component) {
                if to.store_leaf(&column.leaf, &set, *values, left_out)? {
                    mark.mark();
                }
            }
        }
        Ok(())
    }

    fn ask(
        &mut self,
        row: usize,
        call: &'static Call,
        names: &[String],
        values: &[Value],
    ) -> Result<Option<Value>> {
        match call.does {
            Does::Tick(answer) => {
                let frame = Frame {
                    dt: self.shared.dt,
                    actions: self.shared.actions,
                    screens: None,
                    sounds: None,
                    saves: None,
                };
                Ok(Some(answer(&frame, names)))
            }
            Does::Maths(answer) => answer(values).map(Some),
            Does::Line(level) => {
                let (category, text) = line(call, names, values)?;
                if let (true, Some(entity)) = (self.shared.logs, self.entity(row)) {
                    // Only what the log keeps: a long text is not held until the end of the run.
                    let text = Text::from(line_text(text));
                    self.left.line(Line {
                        entity,
                        level,
                        category,
                        text,
                    });
                }
                Ok(None)
            }
            Does::Animate(request) => {
                let request = request(names, values)?;
                if self.shared.anims {
                    match self.anims.last_mut() {
                        Some((of, requests)) if *of == row => requests.push(request),
                        _ => self.anims.push((row, vec![request])),
                    }
                }
                Ok(None)
            }
            Does::Single(_) | Does::Machine(_) => Err(AtlasError::Internal(format!(
                "{} was asked for on a worker",
                call.name
            ))),
        }
    }

    fn send(&mut self, end: usize, failed: &[usize]) -> Vec<(usize, AtlasError)> {
        let ready = self.anims.partition_point(|(row, _)| *row < end);
        let ready: Vec<_> = self.anims.drain(..ready).collect();
        for (row, requests) in ready {
            if failed.binary_search(&row).is_err() {
                if let Some(entity) = self.entity(row) {
                    self.left.anims.push((entity, requests));
                }
            }
        }
        Vec::new()
    }
}
