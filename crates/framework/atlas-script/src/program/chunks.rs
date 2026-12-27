//! The road of an entry that writes only its own entity (SRT-2): it runs chunk by chunk, on every
//! worker when there are several, each chunk with a machine of its own over the columns the
//! script declares.
//!
//! A chunk keeps what its calls leave (failures, log lines, animation requests), and the run
//! gives it all in entity order afterwards, so neither the workers nor the place of an entity in
//! the storage shows. A call that fails leaves its entity as it was and the others run, as on
//! the road of one thread ([`EcsHost`](super::host::EcsHost)).

use std::any::TypeId;
use std::collections::BTreeSet;
use std::sync::Arc;

use atlas_core::{AtlasError, Result};
use atlas_ecs::{Access, ChangeMark, Entity, JobSystem, PartChunk, PartColumn, World};
use atlas_lang::{Text, Value};
use atlas_reflect::ComponentRows;
use atlas_vm::{Entry, Globals, Host, Limits, Machine, Program};

use super::fields::{Behaviour, Needs};
use super::host::{field_bits, internal, line, load, store, LinkedField, Select};
use super::link::Nan;
use super::{tick_answer, ticks, Behaviours, Exports, Link, View};
use crate::{line_text, script_category, AnimCall, Does, EntitySinks, Frame, LINES_PER_TICK};

/// What every chunk of a run shares.
pub(super) struct ChunkRun<'a> {
    pub(super) program: &'a Program,
    pub(super) entry: Entry,
    pub(super) limits: Limits,
    /// The module variables, which the entry only reads: each machine has a copy.
    pub(super) globals: &'a Globals,
    pub(super) views: &'a [View],
    pub(super) select: &'a Select<'a>,
    pub(super) fields: &'a [LinkedField<'a>],
    pub(super) links: &'a [Link],
    /// The behaviour the script is and what the entry needs of it: only its carriers run, each with
    /// its own fields.
    pub(super) behaviour: Option<(&'a Behaviour, &'a Needs)>,
}

/// What the workers read of the frame and the sinks, which are not shared between threads.
struct Tick {
    /// The answers of the tick by link.
    answers: Vec<Option<Value>>,
    logs: bool,
    anims: bool,
}

/// What the calls of a chunk leave for the end of the run.
#[derive(Default)]
struct Left {
    failures: Vec<(Entity, AtlasError)>,
    lines: Lines,
    anims: Vec<(Entity, Vec<AnimCall>)>,
}

/// The log lines of a chunk by their link: in order the first [`LINES_PER_TICK`] of each link,
/// which is all a run's log keeps, and how many came after them, which it counts. So a script
/// that logs in a loop cannot fill the memory.
#[derive(Default)]
struct Lines {
    kept: Vec<(Entity, usize, Text)>,
    of: Vec<LinkLines>,
}

struct LinkLines {
    link: usize,
    lines: usize,
    /// The entity and the text of the newest line.
    last: (Entity, Text),
}

impl Lines {
    fn push(&mut self, entity: Entity, link: usize, text: &Text) {
        // Only what the log keeps: a long text is not held until the end of the run.
        let kept = line_text(text);
        let text = if kept.len() < text.len() {
            Text::from(kept)
        } else {
            text.clone()
        };
        let place = self.of.iter().position(|of| of.link == link);
        let place = place.unwrap_or_else(|| {
            let (lines, last) = (0, (entity, Text::EMPTY));
            self.of.push(LinkLines { link, lines, last });
            self.of.len() - 1
        });
        let of = &mut self.of[place];
        of.lines += 1;
        if of.lines <= LINES_PER_TICK {
            self.kept.push((entity, link, text.clone()));
        }
        of.last = (entity, text);
    }
}

impl ChunkRun<'_> {
    /// Runs the entry for every entity of `world` with the declared components; returns the
    /// calls that failed, in entity order.
    pub(super) fn run(
        &self,
        jobs: Option<&JobSystem>,
        world: &mut World,
        frame: &Frame<'_>,
        sinks: &EntitySinks<'_>,
    ) -> Result<Vec<(Entity, AtlasError)>> {
        let tick = Tick {
            answers: ticks(self.links, frame),
            logs: sinks.log.is_some(),
            anims: sinks.anims.is_some(),
        };
        let declared = self.views.iter().zip(&self.select.views);
        let access = declared.fold(Access::new(), |access, (view, of)| {
            if view.write {
                access.write_id(of.type_id, of.info.name)
            } else {
                access.read_id(of.type_id, of.info.name)
            }
        });
        let with = self.select.with.iter();
        let access = with.fold(access, |access, of| {
            access.read_id(of.type_id, of.info.name)
        });
        let access = match self.behaviour {
            Some(_) => access.write_id(TypeId::of::<Behaviours>(), "Behaviours"),
            None => access,
        };
        // A chunk has the components of all its entities, so its first one speaks for it.
        let mut left_out = BTreeSet::new();
        if !self.select.without.is_empty() {
            world.for_each_chunk_view(|chunk| {
                if self.select.leaves_out(chunk.type_ids()) {
                    left_out.extend(chunk.entities().first().copied());
                }
            });
        }
        let runs = |chunk: PartChunk<'_>| match chunk.entities().first() {
            Some(first) if !left_out.contains(first) => self.chunk(&tick, chunk),
            _ => Ok(Left::default()),
        };
        let mut left = Left::default();
        for part in &mut world.split([&access])? {
            for chunk in part.map_chunks(jobs, runs) {
                let chunk = chunk?;
                left.failures.extend(chunk.failures);
                left.lines.kept.extend(chunk.lines.kept);
                left.lines.of.extend(chunk.lines.of);
                left.anims.extend(chunk.anims);
            }
        }
        // Stable: what one entity left keeps its order.
        left.failures.sort_by_key(|(entity, _)| *entity);
        left.lines.kept.sort_by_key(|(entity, ..)| *entity);
        left.anims.sort_by_key(|(entity, _)| *entity);
        self.write_lines(&left.lines, sinks);
        if let Some(anims) = sinks.anims {
            for (entity, calls) in left.anims {
                anims.send(Some(entity), calls);
            }
        }
        Ok(left.failures)
    }

    /// Gives the log the lines of every chunk: first those it may keep, in order.
    fn write_lines(&self, lines: &Lines, sinks: &EntitySinks<'_>) {
        let write = |entity: Entity, link: usize, text: &Text| {
            let Some(Link::Line(level, category)) = self.links.get(link) else {
                return;
            };
            if let Some(log) = sinks.log {
                log.write(*level, category, Some(entity), text);
            }
        };
        for (entity, link, text) in &lines.kept {
            write(*entity, *link, text);
        }
        for of in &lines.of {
            for _ in LINES_PER_TICK..of.lines {
                write(of.last.0, of.link, &of.last.1);
            }
        }
    }

    /// Runs the entry for the entities of one chunk, in entity order.
    fn chunk(&self, tick: &Tick, mut chunk: PartChunk<'_>) -> Result<Left> {
        let columns = self
            .select
            .views
            .iter()
            .map(|of| match chunk.take(of.type_id) {
                Some(PartColumn::Read(column)) => of.rows(column).map(Rows::Read),
                Some(PartColumn::Write(column, mark)) => {
                    of.rows_mut(column).map(|rows| Rows::Write(rows, mark))
                }
                None => Err(internal(format!("a chunk lacks {}", of.info.name))),
            });
        let columns = columns.collect::<Result<Vec<_>>>()?;
        let mut own = match self.behaviour {
            Some(behaviour) => Some(OwnFields::of(behaviour, &mut chunk)?),
            None => None,
        };
        let entities = chunk.entities();
        let mut machine = Machine::with_globals(self.program, self.globals.clone())?;
        let mut left = Left::default();
        let mut host = ChunkHost {
            run: self,
            tick,
            columns,
            row: 0,
            entity: None,
            pending: Vec::new(),
            anims: Vec::new(),
            lines: &mut left.lines,
        };
        let mut call = |row: usize, entity: Entity| {
            if own
                .as_mut()
                .is_some_and(|own| !own.enter(row, &mut machine))
            {
                return;
            }
            host.begin(row, entity);
            let ended = machine
                .run_entry_with(self.entry, self.limits, &mut host)
                .and_then(|_| own.as_ref().map_or(Ok(()), |own| own.fits(&machine)))
                .and_then(|()| host.commit());
            if let (Ok(()), Some(own)) = (&ended, &mut own) {
                own.leave(row, &machine);
            }
            if let Err(error) = ended {
                left.failures.push((entity, error));
            } else if !host.anims.is_empty() {
                left.anims.push((entity, std::mem::take(&mut host.anims)));
            }
        };
        if entities.is_sorted() {
            for (row, entity) in entities.iter().enumerate() {
                call(row, *entity);
            }
        } else {
            let mut rows: Vec<(Entity, usize)> = entities.iter().copied().zip(0..).collect();
            rows.sort_unstable();
            for (entity, row) in rows {
                call(row, entity);
            }
        }
        Ok(left)
    }
}

/// The fields of the behaviour that runs, of the entities of a chunk.
struct OwnFields<'c, 'a> {
    exports: &'a Arc<Exports>,
    needs: &'a Needs,
    rows: &'c mut Vec<Behaviours>,
    mark: ChangeMark<'c>,
}

impl<'c, 'a> OwnFields<'c, 'a> {
    fn of(
        (behaviour, needs): (&'a Behaviour, &'a Needs),
        chunk: &mut PartChunk<'c>,
    ) -> Result<Self> {
        let column = match chunk.take(TypeId::of::<Behaviours>()) {
            Some(PartColumn::Write(column, mark)) => column.downcast_mut().map(|rows| (rows, mark)),
            _ => None,
        };
        let (rows, mark) = column.ok_or_else(|| internal("a chunk lacks Behaviours".to_owned()))?;
        Ok(Self {
            exports: &behaviour.exports,
            needs,
            rows,
            mark,
        })
    }

    /// Puts the values of the entity in `row` in the script; `false` when it has no call: it does
    /// not carry the component, or had its one call.
    #[inline]
    fn enter(&mut self, row: usize, machine: &mut Machine<'_>) -> bool {
        let carried = self.rows.get_mut(row);
        let Some(mut own) = carried.and_then(|c| c.own(self.exports)) else {
            return false;
        };
        if own.bound() {
            self.mark.mark();
        }
        self.needs.put(machine, &mut own)
    }

    #[inline]
    fn fits(&self, machine: &Machine<'_>) -> Result<()> {
        self.needs.fits(machine, self.exports)
    }

    /// Gives the entity in `row` the values its call left.
    #[inline]
    fn leave(&mut self, row: usize, machine: &Machine<'_>) {
        if !self.needs.writes() {
            return;
        }
        let carried = self.rows.get_mut(row);
        if let Some(mut own) = carried.and_then(|c| c.own(self.exports)) {
            if self.needs.take(machine, &mut own) {
                self.mark.mark();
            }
        }
    }
}

/// A column of the chunk, by the place of its component in the entry.
enum Rows<'c> {
    Read(&'c dyn ComponentRows),
    Write(&'c mut dyn ComponentRows, ChangeMark<'c>),
}

/// The host of the calls of one chunk: the rows of its columns and the input of the tick.
struct ChunkHost<'a, 'c, 'l> {
    run: &'a ChunkRun<'a>,
    tick: &'a Tick,
    columns: Vec<Rows<'c>>,
    row: usize,
    entity: Option<Entity>,
    /// The bits of the writes of this call by field index, applied when it ends well.
    pending: Vec<(usize, u64)>,
    /// Animation requests of this call, kept when it ends well.
    anims: Vec<AnimCall>,
    lines: &'l mut Lines,
}

impl<'a> ChunkHost<'a, '_, '_> {
    fn begin(&mut self, row: usize, entity: Entity) {
        self.row = row;
        self.entity = Some(entity);
        self.pending.clear();
        self.anims.clear();
    }

    fn field(&self, index: usize) -> Result<&'a LinkedField<'a>> {
        self.run
            .fields
            .get(index)
            .ok_or_else(|| internal(format!("field {index} is not linked")))
    }

    fn read(&self, index: usize, ty: atlas_lang::Type) -> Result<Value> {
        if let Some((_, bits)) = self.pending.iter().find(|(i, _)| *i == index) {
            return Ok(Value::from_bits(ty, *bits));
        }
        let linked = self.field(index)?;
        let rows: &dyn ComponentRows = match self.columns.get(linked.field.view) {
            Some(Rows::Read(rows)) => *rows,
            Some(Rows::Write(rows, _)) => &**rows,
            None => return Err(linked.missing()),
        };
        if let Some(path) = linked.path {
            let bits = rows.bits(self.row, path);
            return bits
                .map(|bits| Value::from_bits(ty, bits))
                .ok_or_else(|| linked.missing());
        }
        rows.row(self.row)
            .and_then(|row| linked.at(row))
            .and_then(|at| load(at, ty))
            .ok_or_else(|| linked.missing())
    }

    /// Applies the writes of a call that ended well, in field order.
    fn commit(&mut self) -> Result<()> {
        self.pending.sort_unstable_by_key(|(i, _)| *i);
        for k in 0..self.pending.len() {
            let Some(&(index, bits)) = self.pending.get(k) else {
                break;
            };
            let linked = self.field(index)?;
            let Some(Rows::Write(rows, mark)) = self.columns.get_mut(linked.field.view) else {
                return Err(linked.missing());
            };
            let changed = if let Some(path) = linked.path {
                rows.write_bits(self.row, path, bits)
                    .ok_or_else(|| linked.missing())?
            } else {
                let row = rows.row_mut(self.row);
                let at = row.and_then(|row| linked.at_mut(row));
                let stored = store(at.ok_or_else(|| linked.missing())?, &linked.value(bits));
                if stored.is_err() {
                    // A refused value may have changed part of the field.
                    mark.mark();
                }
                stored?
            };
            if changed {
                mark.mark();
            }
        }
        Ok(())
    }

    /// Every other call of an entry that stays inside its entity.
    #[inline(never)]
    fn ask(&mut self, index: usize, link: &Link, args: &[Value]) -> Result<Option<Value>> {
        let (call, names) = match link {
            Link::Line(..) => {
                if let (true, Some(entity)) = (self.tick.logs, self.entity) {
                    self.lines.push(entity, index, line(args)?);
                }
                return Ok(None);
            }
            Link::Call(call, names) => (call, names),
            Link::Fault(fault, what) => return Err(fault.refusal(what, args)),
            _ => return Err(internal("not a call".to_owned())),
        };
        match call.does {
            Does::Maths(answer) => answer(args).map(Some),
            Does::Animate(request) => {
                let request = request(names, args)?;
                if self.tick.anims {
                    self.anims.push(request);
                }
                Ok(None)
            }
            // A line has its own link unless its category is refused.
            Does::Line(_) => {
                script_category(call.flat, names.first().map(String::as_str)).map(|_| None)
            }
            Does::Tick(_) | Does::Single(_) | Does::Machine(_) => {
                Err(internal("a call that needs one thread was shared".into()))
            }
        }
    }
}

impl Host for ChunkHost<'_, '_, '_> {
    fn call(&mut self, index: usize, args: &[Value]) -> Result<Option<Value>> {
        let link = self
            .run
            .links
            .get(index)
            .ok_or_else(|| internal(format!("import {index} is not linked")))?;
        match link {
            Link::Get(field, ty) => self.read(*field, *ty).map(Some),
            Link::Set(field, nan) => {
                let [value] = args else {
                    return Err(internal(format!("set {field} takes one value")));
                };
                if *nan == Nan::Refused {
                    self.field(*field)?.a_number(value)?;
                }
                let bits = field_bits(value)?;
                match self.pending.iter_mut().find(|(i, _)| i == field) {
                    Some((_, slot)) => *slot = bits,
                    None => self.pending.push((*field, bits)),
                }
                Ok(None)
            }
            Link::Tick(..) => Ok(tick_answer(&self.tick.answers, index)),
            _ => self.ask(index, link, args),
        }
    }
}
