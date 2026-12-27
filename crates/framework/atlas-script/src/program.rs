//! A script is a system (ADR 0047 decision 2; script-vm-and-runtime sections 8, 12.3 and 12.4).
//!
//! A script is one or more [`Unit`]s: the `void tick(...)` of an `.as` file, each `system` of an
//! `.ats` one. The components a unit names, read or written, are its declared access, as a native
//! system's `reads` and `writes` are. It runs once for each entity that has them all, in entity
//! order; one that names none runs once. Each call has the step and memory budgets of
//! [`Limits`]. Writes go to the world only when the call ends well: a call that fails (over
//! budget, an arithmetic error) leaves the entity as it was and is returned as a
//! [`ScriptFailure`] naming the entity, and the next entity runs.
//!
//! A script that is a behaviour ([`Behaviours`]) runs only for the entities that carry it, and its
//! fields have the values of the entity in each call ([`fields`]). A script may be several
//! ([`OwnComponent`]) beside its systems, and a unit says whose component it is.
//!
//! A unit that writes only the components of its own entity ([`Touches::stays_inside`]) runs by
//! chunks, on every worker of [`ProgramSystem::run_on`]; any other one runs entity after entity
//! on one thread. What a run leaves does not say which road it took nor how many workers there
//! were.

mod behaviour;
mod chunks;
mod contract;
mod fields;
mod host;
mod link;
mod own;
mod state;

use std::collections::BTreeSet;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_ecs::{Entity, JobSystem, World};
use atlas_lang::ir::Module;
use atlas_lang::Value;
use atlas_reflect::{FieldSchema, TypeRegistry};
use atlas_vm::errors::{NOT_LINKED, NO_ENTRY};
use atlas_vm::{refusal_line, Entry, GlobalCarry, Globals, Limits, Machine, Program};

use crate::{
    AnimParams, Bindings, EntitySinks, Frame, GamePause, Language, Running, ScriptFailure,
};
pub use behaviour::{Behaviours, Exports, OwnValues};
use chunks::ChunkRun;
use fields::{Behaviour, Needs};
pub use fields::{OwnComponent, OwnField};
use host::{internal, EcsHost, Paths, Select, Targets};
pub use link::fault;
use link::{link, number_fields, tick_answer, ticks, Field, Link};
use own::Touches;

/// A component an entry declares: a parameter `const Tag& t` (read) or `Mover& m` (write) of
/// `tick`, `t: Tag` or `var m: Mover` of a `system`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    /// The parameter name.
    pub name: String,
    /// The component's reflected name.
    pub component: String,
    /// Declared for writing (not `const`, not `&in`).
    pub write: bool,
}

/// A function of a program that runs once for each entity it selects: `tick` of an `.as` file, a
/// `system` of an `.ats` one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unit {
    /// The name of the function: no parameters, no result.
    pub entry: String,
    /// It runs while the game is paused, and only then.
    pub paused: bool,
    /// The components it reaches, in order; without any here or in `with` it runs once, for no
    /// entity.
    pub views: Vec<View>,
    /// The components an entity must have besides, by name.
    pub with: Vec<String>,
    /// The components an entity must not have, by name.
    pub without: Vec<String>,
    /// The component it is of, by its place in [`CheckedScript::components`]: it runs for the
    /// entities that carry it.
    pub component: Option<usize>,
    /// Flags among the fields of the component, by variable: it runs for an entity while one is
    /// not set, and sets them. None for a unit that runs in every step.
    pub once: Vec<String>,
}

impl Unit {
    /// It names no component an entity must have, so it runs once, for no entity.
    fn runs_once(&self) -> bool {
        self.views.is_empty() && self.with.is_empty()
    }
}

/// A checked file of a language that compiles to the shared IR.
#[derive(Clone, Debug)]
pub struct CheckedScript {
    /// Its functions and module variables.
    pub module: Module,
    /// What runs in a tick, in order: the units of one state of the pause see what those before
    /// them wrote.
    pub units: Vec<Unit>,
    /// The module variables that are not state, by name.
    pub constants: BTreeSet<String>,
    /// The components it is.
    pub components: Vec<OwnComponent>,
}

/// A language whose files run as programs of the shared machine.
pub trait ProgramLanguage: fmt::Debug + Send + 'static {
    /// What the language is.
    fn language() -> &'static Language;

    /// Checks the script `text` of `file` against `bindings`.
    ///
    /// # Errors
    /// The first message of the file.
    fn check(file: &str, text: &str, bindings: &Bindings) -> Result<CheckedScript>;
}

/// The program of a script with its module variables, kept from call to call.
#[derive(Clone, Debug)]
struct Code {
    /// Shared by the copies of a script ([`ProgramSystem::copy`]).
    program: Arc<Program>,
    globals: Option<Globals>,
    /// The variables declared `const`: not state.
    constants: BTreeSet<String>,
    /// The components the script is.
    behaviours: Vec<Behaviour>,
    limits: Limits,
}

/// A unit of the program, linked: what it runs, for which entities, and what each import is for
/// it.
#[derive(Debug)]
struct Part {
    unit: Unit,
    entry: Entry,
    /// It writes only the entity it runs for ([`Touches::stays_inside`]).
    own: bool,
    /// The fields of its component it reads and writes.
    needs: Needs,
    fields: Vec<Field>,
    links: Vec<Link>,
    targets: Targets,
    paths: Paths,
}

impl Part {
    /// The unit `unit` of `program`, made from `module`; `declared` are the components of every
    /// unit.
    fn link(
        unit: Unit,
        module: &Module,
        program: &Program,
        declared: &BTreeSet<String>,
        bindings: &Bindings,
        behaviours: &[Behaviour],
    ) -> Result<Self> {
        let behaviour = unit.component.map(|at| {
            let found = behaviours.get(at);
            found.ok_or_else(|| internal(format!("{} is of no component", unit.entry)))
        });
        let behaviour = behaviour.transpose()?;
        let once = unit.runs_once() && behaviour.is_none();
        let touches = Touches::of(module, &unit.entry, bindings).unwrap_or_default();
        let entry = program.entry(&unit.entry, &[]);
        let entry = entry.filter(|_| matches!(program.signature(&unit.entry), Some((_, None))));
        let entry = entry.ok_or_else(|| {
            let params = "component references only".to_owned();
            let name = format!("void {}", unit.entry);
            refuse(&NO_ENTRY, &[("name", name), ("params", params)])
        })?;
        let linked = program.imports().iter().map(|i| {
            link(i, &unit.views, declared, bindings)
                .ok_or_else(|| refuse(&NOT_LINKED, &[("name", i.name.clone())]))
        });
        let (fields, links) = number_fields(linked.collect::<Result<_>>()?)?;
        Ok(Self {
            own: !once && touches.stays_inside(behaviour),
            needs: behaviour
                .map(|b| b.needs(&unit, &touches))
                .unwrap_or_default(),
            unit,
            entry,
            fields,
            links,
            targets: Targets::default(),
            paths: Paths::default(),
        })
    }

    /// The same unit, with nothing kept of its runs.
    fn copy(&self) -> Self {
        Self {
            unit: self.unit.clone(),
            entry: self.entry,
            own: self.own,
            needs: self.needs.clone(),
            fields: self.fields.clone(),
            links: self.links.clone(),
            targets: Targets::default(),
            paths: Paths::default(),
        }
    }
}

/// A loaded script of the language `L`, ready to run as a system.
#[derive(Debug)]
pub struct ProgramSystem<L> {
    file: String,
    code: Code,
    parts: Vec<Part>,
    language: PhantomData<fn() -> L>,
}

fn refuse(info: &atlas_core::ErrorInfo, args: &[(&str, String)]) -> AtlasError {
    AtlasError::coded(Diagnostic::new(info, args))
}

impl<L: ProgramLanguage> ProgramSystem<L> {
    /// Compiles the script `text` of `file` against `bindings`, links its host calls and runs
    /// its module initialiser.
    ///
    /// # Errors
    /// The first diagnostic of the file (`ATL-LANG-*`; `ATL-SCR-0011` for a write to a component
    /// the tick declares read-only, `ATL-SCR-0012` for a component it does not declare);
    /// `ATL-SCR-0021` when an entry of the file is no function without parameters and result, or an
    /// `.as` file has none; the refusals of the initialiser.
    pub fn load(file: &str, text: &str, bindings: &Bindings) -> Result<Self> {
        let CheckedScript {
            module,
            units,
            mut constants,
            components,
        } = L::check(file, text, bindings)?;
        let program = Program::from_module(&module)?;
        let declared: BTreeSet<String> = units
            .iter()
            .flat_map(|unit| unit.views.iter().map(|view| view.component.clone()))
            .collect();
        let limits = Limits::default();
        let machine = Machine::new(&program, limits).map_err(|error| with_script(error, file))?;
        let mut behaviours = Vec::with_capacity(components.len());
        for component in components {
            // Its fields are the state of the entities, not of the script.
            constants.extend(component.fields.iter().map(|field| field.variable.clone()));
            behaviours.push(Behaviour::link(component, &program, &machine)?);
        }
        let parts = units
            .into_iter()
            .map(|unit| Part::link(unit, &module, &program, &declared, bindings, &behaviours))
            .collect::<Result<Vec<_>>>()?;
        let globals = machine.into_globals();
        Ok(Self {
            file: file.to_owned(),
            code: Code {
                program: Arc::new(program),
                globals: Some(globals),
                constants,
                behaviours,
                limits,
            },
            parts,
            language: PhantomData,
        })
    }

    /// The exported fields of the script, component by component (none for a system script).
    #[must_use]
    pub fn exported(&self) -> Vec<FieldSchema> {
        let all = self.code.behaviours.iter();
        all.flat_map(|b| b.exports.fields().cloned()).collect()
    }

    /// Whether the script is a component.
    #[must_use]
    pub fn is_behaviour(&self) -> bool {
        !self.code.behaviours.is_empty()
    }

    /// The components the script is, in its order.
    #[must_use]
    pub fn behaviours(&self) -> Vec<&Arc<Exports>> {
        self.code.behaviours.iter().map(|b| &b.exports).collect()
    }

    /// The component fields the script reads or writes, one entry each (resolved at load), unit
    /// by unit, in the order of its components and then of the paths: `(component, path)`.
    #[must_use]
    pub fn fields(&self) -> Vec<(&str, &str)> {
        let mut found = Vec::new();
        for part in &self.parts {
            for field in &part.fields {
                if let Some(view) = part.unit.views.get(field.view) {
                    let field = (view.component.as_str(), field.path.as_str());
                    if !found.contains(&field) {
                        found.push(field);
                    }
                }
            }
        }
        found
    }

    /// Sets the budgets of each call (one call per entity per tick).
    #[must_use]
    pub fn limits(mut self, limits: Limits) -> Self {
        self.code.limits = limits;
        self
    }

    /// The file the script was loaded from.
    #[must_use]
    pub fn file(&self) -> &str {
        &self.file
    }

    /// Whether every unit of the script writes only the components of the entity it runs for,
    /// so [`reads`](Self::reads) and [`writes`](Self::writes) are all it touches of the world.
    #[must_use]
    pub fn writes_only_its_entity(&self) -> bool {
        self.parts.iter().all(|part| part.own)
    }

    /// The components of every unit, once each in the order of the text, that a unit writes
    /// (`write`) or that every unit only reads.
    fn components(&self, write: bool) -> Vec<&str> {
        let views = || self.parts.iter().flat_map(|part| &part.unit.views);
        let written = |name: &str| views().any(|v| v.write && v.component == name);
        let mut found = Vec::new();
        for view in views() {
            let name = view.component.as_str();
            if written(name) == write && !found.contains(&name) {
                found.push(name);
            }
        }
        found
    }

    /// The components the script only reads, in the order it declares them.
    #[must_use]
    pub fn reads(&self) -> Vec<&str> {
        self.components(false)
    }

    /// The components the script writes, in the order it declares them.
    #[must_use]
    pub fn writes(&self) -> Vec<&str> {
        self.components(true)
    }

    /// Live reload (slice S4b): this script, loaded from the new text of the file `old` was
    /// loaded from, takes over `old`'s state by the rules of script-debugger-and-hot-reload 6.3:
    /// module variables with the same name and type keep their values (a value of several numbers
    /// is kept whole or not at all), a changed type and a new variable start at this script's
    /// initial value, a removed one is dropped. A `const` is code, as in a saved game: one of
    /// `old` gives nothing and one of this script has the value of its text. The per-call
    /// budgets of `old` are kept. Says what happened to each variable; `old` is not changed. The
    /// fields of a component follow by name, then by an earlier name (`was`), and are told
    /// after the variables: each entity takes them at its next call.
    ///
    /// # Errors
    /// `Internal` when the state of either script was lost (a call panicked inside the VM);
    /// `InvalidArgument` when a component is only in one of the two.
    pub fn keep_state_of(&mut self, old: &Self) -> Result<GlobalCarry> {
        let lost = || internal("the module variables were lost".to_owned());
        let fields = Exports::follow(&self.file, &self.behaviours(), &old.behaviours())?;
        let values = self.carried(old.state()?);
        let globals = self.code.globals.take().ok_or_else(lost)?;
        let mut machine = Machine::with_globals(&self.code.program, globals)?;
        let mut carry = machine.restore_globals(&values, &self.code.constants);
        carry.kept.extend(fields.kept);
        carry.reset.extend(fields.reset);
        carry.added.extend(fields.added);
        carry.dropped.extend(fields.dropped);
        self.code.globals = Some(machine.into_globals());
        self.code.limits = old.code.limits;
        Ok(carry)
    }

    /// The current value of the module variable `name`.
    #[must_use]
    pub fn global(&self, name: &str) -> Option<Value> {
        let globals = self.code.globals.clone()?;
        Machine::with_globals(&self.code.program, globals)
            .ok()?
            .global(name)
    }

    /// Runs the tick over `world`; returns the calls that failed, in entity order. One machine
    /// runs every entity, so its buffers serve them all; the module variables keep what each
    /// call that ended well left in them.
    pub fn run(
        &mut self,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
    ) -> Vec<ScriptFailure> {
        self.run_with(None, world, types, frame, EntitySinks::default())
    }

    /// [`run`](Self::run), with the animation calls of each call that ended well sent to
    /// `anims` (AN-6); `run` drops them.
    pub fn run_animated(
        &mut self,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
        anims: &dyn AnimParams,
    ) -> Vec<ScriptFailure> {
        let sinks = EntitySinks {
            anims: Some(anims),
            ..EntitySinks::default()
        };
        self.run_with(None, world, types, frame, sinks)
    }

    /// [`run`](Self::run), with the requests about the entity of each call that ended well
    /// (its animation graph, its physics body) sent to `sinks`; a sink left out drops them.
    pub fn run_with_sinks(
        &mut self,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
        sinks: EntitySinks<'_>,
    ) -> Vec<ScriptFailure> {
        self.run_with(None, world, types, frame, sinks)
    }

    /// [`run_with_sinks`](Self::run_with_sinks), with the entities shared out to the workers of
    /// `jobs` when the entry [writes only its own](Self::writes_only_its_entity). The world, the
    /// failures, the log lines and the requests are the same with any number of workers.
    pub fn run_on(
        &mut self,
        jobs: &JobSystem,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
        sinks: EntitySinks<'_>,
    ) -> Vec<ScriptFailure> {
        self.run_with(Some(jobs), world, types, frame, sinks)
    }

    fn run_with(
        &mut self,
        jobs: Option<&JobSystem>,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
        sinks: EntitySinks<'_>,
    ) -> Vec<ScriptFailure> {
        let paused = sinks.game.is_some_and(GamePause::paused);
        let mut failures = Vec::new();
        for part in self.parts.iter_mut().filter(|p| p.unit.paused == paused) {
            let failed = part.run(&mut self.code, jobs, world, types, frame, sinks);
            failures.extend(failed.into_iter().map(|(entity, error)| ScriptFailure {
                entity,
                error: with_script(error, &self.file),
            }));
        }
        failures
    }
}

impl Part {
    /// Runs the unit over `world`; the calls that failed, in entity order.
    fn run(
        &mut self,
        code: &mut Code,
        jobs: Option<&JobSystem>,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
        sinks: EntitySinks<'_>,
    ) -> Vec<(Option<Entity>, AtlasError)> {
        let behaviour = self.unit.component.and_then(|at| code.behaviours.get(at));
        if behaviour.is_some_and(|b| !self.needs.has_work(world, &b.exports)) {
            return Vec::new();
        }
        let Some(select) = Select::of(&self.unit, types, behaviour.is_some()) else {
            return Vec::new();
        };
        let fields = self.paths.link(&self.fields, &select.views);
        if let (true, Some(globals)) = (self.own, &code.globals) {
            let run = ChunkRun {
                program: &code.program,
                entry: self.entry,
                limits: code.limits,
                globals,
                views: &self.unit.views,
                select: &select,
                fields: &fields,
                links: &self.links,
                behaviour: behaviour.map(|behaviour| (behaviour, &self.needs)),
            };
            return match run.run(jobs, world, frame, &sinks) {
                Ok(failed) => failed.into_iter().map(|(e, r)| (Some(e), r)).collect(),
                Err(error) => vec![(None, error)],
            };
        }
        let targets = self.targets.of(world, &select);
        let machine = code
            .globals
            .take()
            .ok_or_else(|| internal("the module variables were lost".to_owned()))
            .and_then(|globals| Machine::with_globals(&code.program, globals));
        let mut machine = match machine {
            Ok(machine) => machine,
            Err(error) => {
                let message = error.to_string();
                return targets
                    .iter()
                    .map(|entity| (*entity, internal(message.clone())))
                    .collect();
            }
        };
        let answers = ticks(&self.links, frame);
        let mut host = EcsHost {
            world,
            calls: Running::new(frame, sinks),
            ticks: &answers,
            fields: &fields,
            links: &self.links,
            pending: Vec::new(),
        };
        let mut failures = Vec::new();
        let start = host.world.structure();
        for &entity in targets {
            // An entity a call before despawned (SPN-4) has no call.
            if host.world.structure() != start && entity.is_some_and(|e| !host.world.is_alive(e)) {
                continue;
            }
            if let Some(behaviour) = behaviour {
                let needs = &self.needs;
                if !needs.enter(&behaviour.exports, host.world, entity, &mut machine) {
                    continue;
                }
            }
            host.begin(entity);
            let result = machine
                .run_entry_with(self.entry, code.limits, &mut host)
                .and_then(|_| match behaviour {
                    Some(behaviour) => self.needs.fits(&machine, &behaviour.exports),
                    None => Ok(()),
                })
                .and_then(|()| host.commit());
            if let (Ok(()), Some(behaviour)) = (&result, behaviour) {
                let needs = &self.needs;
                needs.leave(&behaviour.exports, host.world, entity, &machine);
            }
            if let Err(error) = result {
                failures.push((entity, error));
            }
        }
        if let Some(Err(error)) = behaviour.map(|behaviour| behaviour.reset(&mut machine)) {
            failures.push((None, error));
        }
        code.globals = Some(machine.into_globals());
        failures
    }
}

impl Needs {
    /// Puts the values `entity` has of the fields of `exports` in the script; `false` when it has no
    /// call: it does not carry them, or had its one call.
    fn enter(
        &self,
        exports: &Arc<Exports>,
        world: &mut World,
        entity: Option<Entity>,
        machine: &mut Machine<'_>,
    ) -> bool {
        let mut runs = false;
        entity.is_some_and(|entity| {
            Behaviours::visit_own(world, entity, exports, |own| {
                runs = self.put(machine, own);
                false
            })
        }) && runs
    }

    /// Gives `entity` the values its call left, unless the call removed it.
    fn leave(
        &self,
        exports: &Arc<Exports>,
        world: &mut World,
        entity: Option<Entity>,
        machine: &Machine<'_>,
    ) {
        if let Some(entity) = entity.filter(|_| self.writes()) {
            Behaviours::visit_own(world, entity, exports, |own| self.take(machine, own));
        }
    }
}

/// Adds the script's file to a refusal's context and, when it has a line, the place in front of
/// its words, as `scripts/a.as:3: `: the form of a Lua error, which the Studio's console opens.
fn with_script(error: AtlasError, file: &str) -> AtlasError {
    let line = refusal_line(&error);
    match error {
        AtlasError::Coded(d) => {
            let mut d = (*d).with_context("script", file.to_owned());
            if let Some(line) = line {
                d.message = format!("{file}:{line}: {}", d.message);
            }
            AtlasError::coded(d)
        }
        other => other,
    }
}
