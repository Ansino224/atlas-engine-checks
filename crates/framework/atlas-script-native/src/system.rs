//! A script of a native module as a system of a run: the [`ScriptHost`] of C, C++, Rust and
//! every other language that compiles to a library.

use std::any::{Any, TypeId};
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use atlas_core::{err, AtlasError, Diagnostic, Result};
use atlas_ecs::{Access, Entity, JobSystem, PartChunk, Timeline, World};
use atlas_reflect::{TypeRegistration, TypeRegistry};
use atlas_script::{
    Bindings, Budgets, Carry, EntitySinks, Exports, Frame, GamePause, Language, Permissions,
    ScriptFailure, ScriptHost, ScriptState, StateError, ENTRY, LINES_PER_TICK, PAUSED_ENTRY,
};

use crate::batch::{drive, with_place, Entry, Failures, Job, Linked, Module, Pack, MAX_ROWS};
use crate::errors::MODULE_CHANGED;
use crate::sheet::{LeafType, ScriptSheet, Sheet};
use crate::side::{ChunkSide, Found, Left, Shared, WorldSide};

/// A language whose scripts are in native modules: what it is, and how the library of a sheet is
/// opened.
pub trait NativeLanguage: fmt::Debug + Send + Sync + 'static {
    /// What the language is.
    fn language() -> &'static Language;

    /// Opens the module in `library`, or gives it again when it is open.
    ///
    /// # Errors
    /// What keeps the library from loading, and a module that describes itself wrongly.
    fn open(library: &str) -> Result<Arc<dyn Module>>;
}

/// A loaded script of the native language `L`, ready to run as a system.
#[derive(Debug)]
pub struct NativeSystem<L> {
    script: ScriptSheet,
    types: Vec<LeafType>,
    module: Arc<dyn Module>,
    /// The place of the script in the module.
    place: usize,
    allowed: Permissions,
    /// The most rows of a batch.
    rows: usize,
    pack: Pack,
    linked: Option<(Vec<TypeId>, Vec<Linked>)>,
    targets: Targets,
    language: PhantomData<fn() -> L>,
}

/// The entities of a script on one thread, kept from run to run while no entity of the world
/// appears, leaves or changes its components.
#[derive(Debug, Default)]
struct Targets {
    list: Found,
    from: Option<(Timeline, u64, Vec<TypeId>)>,
}

impl Targets {
    fn of(&mut self, world: &World, asked: &[TypeId]) -> &Found {
        let kept = self.from.as_ref().is_some_and(|(timeline, structure, of)| {
            *structure == world.structure() && *timeline == world.timeline() && of == asked
        });
        if !kept {
            self.list = Found::of(world, asked);
            self.from = Some((world.timeline(), world.structure(), asked.to_vec()));
        }
        &self.list
    }
}

impl<L: NativeLanguage> NativeSystem<L> {
    /// The script `file` of `module`, which has to be the one `sheet` describes.
    fn new(
        sheet: ScriptSheet,
        module: Arc<dyn Module>,
        bindings: &Bindings,
        rows: usize,
    ) -> Result<Self> {
        let types = sheet.check(bindings)?;
        let changed = |what: &str| err!(MODULE_CHANGED, script = sheet.file, what = what);
        let mut scripts = module.scripts().iter();
        let place = scripts.position(|script| script.file == sheet.file);
        let place = place.ok_or_else(|| changed("it has no such script"))?;
        if module.scripts().get(place) != Some(&sheet) {
            return Err(changed("its entries or its components are others"));
        }
        Ok(Self {
            script: sheet,
            types,
            module,
            place,
            allowed: bindings.permissions(),
            rows,
            pack: Pack::default(),
            linked: None,
            targets: Targets::default(),
            language: PhantomData,
        })
    }

    /// The same script with at most `rows` entities (1 to [`MAX_ROWS`]) in a call of the module.
    /// What a run leaves is the same for any number.
    #[must_use]
    pub fn rows(mut self, rows: usize) -> Self {
        self.rows = rows.clamp(1, MAX_ROWS);
        self.pack = Pack::default();
        self
    }

    /// The columns of the script in the types of a registry, found again when a component is
    /// another type.
    fn link(&mut self, components: &[&TypeRegistration]) -> Result<()> {
        let ids: Vec<TypeId> = components.iter().map(|of| of.type_id).collect();
        if self.linked.as_ref().is_some_and(|(of, _)| *of == ids) {
            return Ok(());
        }
        let link = |((component, leaf), of): ((usize, _), &LeafType)| {
            let leaf: &crate::LeafSheet = leaf;
            let steps: Vec<&str> = leaf.path.split('.').collect();
            let name = self.script.components.get(component);
            let name = name.map_or("", |component| component.name.as_str());
            let name = format!("{name}.{}", leaf.path);
            let found = components.get(component).and_then(|of| of.leaf(&steps));
            Ok(Linked {
                component,
                leaf: found.ok_or_else(|| {
                    AtlasError::Internal(format!("`{name}` is not a number of its component"))
                })?,
                of: *of,
                write: leaf.write,
                name,
            })
        };
        let columns = self.script.columns().zip(&self.types).map(link);
        let columns = columns.collect::<Result<Vec<_>>>()?;
        self.linked = Some((ids, columns));
        Ok(())
    }

    fn run(
        &mut self,
        jobs: &JobSystem,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
        sinks: EntitySinks<'_>,
    ) -> Result<Failures> {
        let paused = sinks.game.is_some_and(GamePause::paused);
        let (entry, has) = if paused {
            (Entry::Paused, self.script.tick_paused)
        } else {
            (Entry::Tick, self.script.tick)
        };
        if !has {
            return Ok(Failures::new());
        }
        let find = |of: &crate::ComponentSheet| types.get(&of.name).filter(|r| r.is_component());
        let components = self.script.components.iter().map(find);
        // No entity has a component the registry lacks.
        let Some(components) = components.collect::<Option<Vec<_>>>() else {
            return Ok(Failures::new());
        };
        self.link(&components)?;
        let Some((ids, columns)) = &self.linked else {
            return Ok(Failures::new());
        };
        let job = Job {
            module: &*self.module,
            script: self.place,
            entry,
            file: &self.script.file,
            allowed: self.allowed,
            dt: frame.dt,
            columns,
            rows: self.rows,
        };
        if self.script.parallel && !components.is_empty() {
            return shared_out(&job, &components, jobs, world, frame, &sinks);
        }
        if self.pack.bytes() == 0 {
            self.pack = Pack::new(columns, self.rows);
        }
        let targets = self.targets.of(world, ids);
        let mut side = WorldSide::new(world, &components, columns, targets, frame, sinks);
        Ok(drive(&job, &mut side, &mut self.pack))
    }
}

/// Runs `job` with the chunks shared out to the workers; what the rows leave is given in entity
/// order afterwards, so neither the workers nor the storage show.
fn shared_out(
    job: &Job<'_>,
    components: &[&TypeRegistration],
    jobs: &JobSystem,
    world: &mut World,
    frame: &Frame<'_>,
    sinks: &EntitySinks<'_>,
) -> Result<Failures> {
    let shared = Shared {
        dt: frame.dt,
        actions: frame.actions,
        logs: sinks.log.is_some(),
        anims: sinks.anims.is_some(),
    };
    let mut access = Access::new();
    for (place, of) in components.iter().enumerate() {
        let written = |column: &Linked| column.component == place && column.write;
        access = if job.columns.iter().any(written) {
            access.write_id(of.type_id, of.info.name)
        } else {
            access.read_id(of.type_id, of.info.name)
        };
    }
    let run = |chunk: PartChunk<'_>| -> Result<(Failures, Left)> {
        let mut side = ChunkSide::new(chunk, components, job.columns, shared)?;
        let mut pack = Pack::new(job.columns, job.rows);
        let failures = drive(job, &mut side, &mut pack);
        Ok((failures, side.left))
    };
    let (mut failures, mut lines, mut counts, mut anims) =
        (Failures::new(), Vec::new(), Vec::new(), Vec::new());
    for part in &mut world.split([&access])? {
        for chunk in part.map_chunks(Some(jobs), run) {
            let (failed, left) = chunk?;
            failures.extend(failed);
            lines.extend(left.lines);
            counts.extend(left.counts);
            anims.extend(left.anims);
        }
    }
    // Stable: what one entity left keeps its order.
    failures.sort_by_key(|(entity, _)| *entity);
    lines.sort_by_key(|line| line.entity);
    anims.sort_by_key(|(entity, _): &(Entity, _)| *entity);
    if let Some(log) = sinks.log {
        for line in &lines {
            log.write(line.level, &line.category, Some(line.entity), &line.text);
        }
        // The log counts what it does not keep.
        for (count, line) in &counts {
            for _ in LINES_PER_TICK..*count {
                log.write(line.level, &line.category, Some(line.entity), &line.text);
            }
        }
    }
    if let Some(sink) = sinks.anims {
        for (entity, requests) in anims {
            sink.send(Some(entity), requests);
        }
    }
    Ok(failures)
}

impl<L: NativeLanguage> ScriptHost for NativeSystem<L> {
    /// Loads the script `file` of the module that the sheet `text` describes.
    ///
    /// # Errors
    /// What the format refuses, `ATL-CAPI-0001` to `0005`, and what
    /// [`NativeLanguage::open`] refuses.
    fn load(file: &str, text: &str, bindings: &Bindings, _: &Budgets) -> Result<Self> {
        let sheet = Sheet::read(file, text)?;
        let found = sheet.scripts.into_iter().find(|script| script.file == file);
        let script = found.ok_or_else(|| {
            let what = "its description does not have it";
            err!(MODULE_CHANGED, script = file, what = what)
        })?;
        // What is wrong in the description is said before a line of the project runs.
        script.check(bindings)?;
        let module = L::open(&sheet.library)?;
        Self::new(script, module, bindings, MAX_ROWS)
    }

    fn language(&self) -> &'static Language {
        L::language()
    }

    fn file(&self) -> &str {
        &self.script.file
    }

    fn entries(&self) -> Vec<&'static str> {
        let entries = [
            (ENTRY, self.script.tick),
            (PAUSED_ENTRY, self.script.tick_paused),
        ];
        entries
            .iter()
            .filter(|(_, has)| *has)
            .map(|(name, _)| *name)
            .collect()
    }

    fn reads(&self) -> Vec<&str> {
        let components = self.script.components.iter();
        components
            .filter(|c| !c.write)
            .map(|c| c.name.as_str())
            .collect()
    }

    fn writes(&self) -> Vec<&str> {
        let components = self.script.components.iter();
        components
            .filter(|c| c.write)
            .map(|c| c.name.as_str())
            .collect()
    }

    /// As the script says of itself: a call that reaches more is refused to a parallel one.
    fn writes_only_its_entity(&self) -> bool {
        self.script.parallel && !self.script.components.is_empty()
    }

    /// None: a component made by a module is package CAPI-2.
    fn behaviours(&self) -> Vec<&Arc<Exports>> {
        Vec::new()
    }

    fn run_tick(
        &mut self,
        jobs: &JobSystem,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
        sinks: EntitySinks<'_>,
    ) -> Vec<ScriptFailure> {
        let failures = self.run(jobs, world, types, frame, sinks);
        let failures = failures.unwrap_or_else(|error| vec![(None, error)]);
        let failures = failures.into_iter().map(|(entity, error)| {
            let placed = match &error {
                AtlasError::Coded(d) => d.context.iter().any(|(key, _)| key == "script"),
                _ => true,
            };
            let error = if placed {
                error
            } else {
                with_place(error, &self.script.file, "", 0)
            };
            ScriptFailure { entity, error }
        });
        failures.collect()
    }

    /// Nothing: what a module keeps for itself, the engine cannot see (L-script-native-02).
    fn saved_state(&self) -> std::result::Result<ScriptState, StateError> {
        Ok(ScriptState::Variables(Vec::new()))
    }

    fn unsaved_places(&self) -> Vec<Diagnostic> {
        Vec::new()
    }

    fn with_state(
        &self,
        saved: Option<&ScriptState>,
    ) -> Result<Option<(Box<dyn ScriptHost>, Carry)>> {
        let dropped = match saved {
            None => Vec::new(),
            Some(ScriptState::Variables(list)) => list.iter().map(|(n, _)| n.clone()).collect(),
            Some(ScriptState::Globals(_)) => return Ok(None),
        };
        let script = Self {
            script: self.script.clone(),
            types: self.types.clone(),
            module: Arc::clone(&self.module),
            place: self.place,
            allowed: self.allowed,
            rows: self.rows,
            pack: Pack::default(),
            linked: None,
            targets: Targets::default(),
            language: PhantomData,
        };
        let carry = Carry {
            dropped,
            afresh: true,
            ..Carry::default()
        };
        Ok(Some((Box::new(script), carry)))
    }

    fn take_over(&mut self, old: &dyn ScriptHost) -> Result<Carry> {
        let any: &dyn Any = old;
        if !any.is::<Self>() {
            let (file, language) = (old.file(), old.language().name);
            let what = format!("`{file}` is a script of the host {language}");
            return Err(AtlasError::Internal(what));
        }
        Ok(Carry {
            afresh: true,
            ..Carry::default()
        })
    }

    /// None: a library has no limit the engine can hold it to (L-script-native-01).
    fn budgets(&self) -> Budgets {
        Budgets::default()
    }

    /// The columns and the list of entities; what the module takes by itself is not known.
    fn memory_used(&self) -> u64 {
        (self.pack.bytes() + self.targets.list.bytes()) as u64
    }
}
