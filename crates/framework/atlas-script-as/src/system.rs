//! A script is a system (ADR 0047 decision 2; script-vm-and-runtime sections 8, 12.3 and 12.4).
//!
//! A script's entry is `void tick(...)`; its parameters are the components it reads
//! (`const Tag& t`) and writes (`Mover& m`), and that list is its declared access, as a native
//! system's `reads` and `writes` are. The tick runs once per entity that has every declared
//! component, in entity order; a tick that declares none runs once. Each call has the step and
//! memory budgets of [`Limits`]. Writes go to the world only when the call ends well: a call that
//! fails (over budget, an arithmetic error) leaves the entity as it was and is returned as a
//! [`ScriptFailure`] naming the entity, and the next entity runs.
//!
//! An entry that writes only the components of its own entity (the analyser says so,
//! `Compiled::own_entries`) runs by chunks, on every worker of [`ScriptSystem::run_on`]; any
//! other one runs entity after entity on one thread. What a run leaves does not say which road
//! it took nor how many workers there were.

mod chunks;
mod state;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use atlas_core::{AtlasError, Diagnostic, Result, Severity};
use atlas_ecs::{JobSystem, World};
use atlas_lang::{Type, Value};
use atlas_reflect::{FieldSchema, TypeRegistry};
use atlas_script::{
    script_category, AnimParams, Bindings, Call, Does, EntitySinks, Frame, GamePause, Running,
    ScriptFailure, ENTRY, PAUSED_ENTRY,
};
use atlas_vm::errors::{NOT_LINKED, NO_ENTRY};
use atlas_vm::{refusal_line, Entry, GlobalCarry, Globals, ImportSlot, Limits, Machine, Program};

use crate::sema::{compile_with, View};

mod host;

use chunks::ChunkRun;
use host::{internal, linked_views, EcsHost, Paths, Targets};

/// What an import of the program is linked to.
#[derive(Clone, Debug)]
enum Link {
    /// Reads the field at this index of [`ScriptSystem::fields`].
    Get(usize, Type),
    /// Writes the field at this index.
    Set(usize),
    /// A call that answers what the tick says, asked once for a run ([`ticks`]).
    Tick(TickFn, Vec<String>),
    /// A log line: its level and its category.
    Line(Severity, String),
    /// Any other engine call, with its names.
    Call(&'static Call, Vec<String>),
}

/// The function of a call of the tick ([`Does::Tick`]).
type TickFn = fn(&Frame<'_>, &[String]) -> Value;

/// The answers of the tick by link: `None` for a link of another kind.
fn ticks(links: &[Link], frame: &Frame<'_>) -> Vec<Option<Value>> {
    let answer = |link: &Link| match link {
        Link::Tick(answer, names) => Some(answer(frame, names)),
        _ => None,
    };
    links.iter().map(answer).collect()
}

/// The answer of the tick to the link at `index`. A number (`dt`, on the hot path of most
/// scripts) is made here and not copied whole: the machine reads its parts at once, which
/// waits for a copy of both.
#[inline]
fn tick_answer(ticks: &[Option<Value>], index: usize) -> Option<Value> {
    match ticks.get(index) {
        Some(Some(Value::F64(number))) => Some(Value::F64(*number)),
        other => other.cloned().flatten(),
    }
}

/// A link before the component fields are numbered: a field access names its view and path.
enum Linked {
    Done(Link),
    Get(usize, String, Type),
    Set(usize, String, Type),
}

/// A component field the script reads or writes, resolved when it loads: the view (parameter)
/// it belongs to and its path, split once.
#[derive(Clone, Debug)]
struct Field {
    view: usize,
    path: String,
    segments: Vec<String>,
    /// The type the script has for it.
    ty: Type,
}

/// The program of a script with its module variables, kept from call to call, and its entries
/// found at load: `tick` and `tick_paused` (GS-2a), at least one.
#[derive(Clone, Debug)]
struct Code {
    /// Shared by the copies of a script ([`ScriptSystem::copy`]).
    program: Arc<Program>,
    entry: Option<Entry>,
    paused: Option<Entry>,
    globals: Option<Globals>,
    /// The variables declared `const`: not state.
    constants: BTreeSet<String>,
    limits: Limits,
    /// Whether `tick` and `tick_paused` write only their own entity.
    own: (bool, bool),
}

/// A loaded script, ready to run as a system.
#[derive(Debug)]
pub struct ScriptSystem {
    file: String,
    code: Code,
    views: Vec<View>,
    fields: Vec<Field>,
    links: Vec<Link>,
    exported: Vec<FieldSchema>,
    behaviour: bool,
    targets: Targets,
    paths: Paths,
}

fn refuse(info: &atlas_core::ErrorInfo, args: &[(&str, String)]) -> AtlasError {
    AtlasError::coded(Diagnostic::new(info, args))
}

/// The entries `tick` and `tick_paused` of `program`, each `None` when the script has no such
/// function.
///
/// # Errors
/// `ATL-SCR-0021` when the script has neither, or one takes ordinary parameters or returns a
/// value.
fn entries(program: &Program) -> Result<(Option<Entry>, Option<Entry>)> {
    let refused = |name: &str| {
        AtlasError::coded(Diagnostic::new(
            &NO_ENTRY,
            &[
                ("name", format!("void {name}")),
                ("params", "component references only".to_owned()),
            ],
        ))
    };
    let entry_of = |name: &str| match program.signature(name) {
        None => Ok(None),
        Some((_, None)) => program
            .entry(name, &[])
            .map(Some)
            .ok_or_else(|| refused(name)),
        Some(_) => Err(refused(name)),
    };
    let found = (entry_of(ENTRY)?, entry_of(PAUSED_ENTRY)?);
    match found {
        (None, None) => Err(refused(ENTRY)),
        found => Ok(found),
    }
}

/// The link of an import: an engine call (`dt`, `action_down:jump`) or a field
/// (`get:Mover.count`).
fn link(import: &ImportSlot, views: &[View], bindings: &Bindings) -> Option<Linked> {
    if let Some((call, names)) = bindings.linked(&import.name, &import.params, import.ret) {
        let link = match call.does {
            Does::Tick(answer) => Link::Tick(answer, names),
            Does::Line(level) => {
                match script_category(call.flat, names.first().map(String::as_str)) {
                    Ok(category) => Link::Line(level, category),
                    // A name that is no category is refused when the call is made.
                    Err(_) => Link::Call(call, names),
                }
            }
            _ => Link::Call(call, names),
        };
        return Some(Linked::Done(link));
    }
    let (kind, rest) = import.name.split_once(':')?;
    let (component, path) = rest.split_once('.')?;
    let view = views.iter().position(|v| v.component == component)?;
    match (kind, import.ret, import.params.as_slice()) {
        ("get", Some(ty), []) => Some(Linked::Get(view, path.to_owned(), ty)),
        ("set", None, [ty]) => Some(Linked::Set(view, path.to_owned(), *ty)),
        _ => None,
    }
}

impl ScriptSystem {
    /// Compiles the script `text` of `file` against `bindings`, links its host calls and runs
    /// its module initialiser.
    ///
    /// # Errors
    /// The first diagnostic of the file (`ATL-LANG-*`; `ATL-SCR-0011` for a write to a component
    /// the tick declares read-only, `ATL-SCR-0012` for a component it does not declare);
    /// `ATL-SCR-0021` when the file has no `void tick(...)` taking only components; the refusals
    /// of the initialiser.
    pub fn load(file: &str, text: &str, bindings: &Bindings) -> Result<Self> {
        let compiled = compile_with(file, text, bindings);
        let views = compiled.views.clone();
        let (exported, behaviour) = (compiled.fields.clone(), compiled.behaviour);
        let constants = compiled.constants.clone();
        let own = |entry: &str| compiled.own_entries.contains(entry);
        let own = (own(ENTRY), own(PAUSED_ENTRY));
        let program = compiled.into_program()?;
        let (entry, paused) = entries(&program)?;
        let linked = program
            .imports()
            .iter()
            .map(|i| {
                link(i, &views, bindings)
                    .ok_or_else(|| refuse(&NOT_LINKED, &[("name", i.name.clone())]))
            })
            .collect::<Result<Vec<_>>>()?;
        let (fields, links) = number_fields(linked)?;
        let limits = Limits::default();
        let globals = Machine::new(&program, limits)
            .map_err(|error| with_script(error, file))?
            .into_globals();
        Ok(Self {
            file: file.to_owned(),
            code: Code {
                program: Arc::new(program),
                entry,
                paused,
                globals: Some(globals),
                constants,
                limits,
                own,
            },
            views,
            fields,
            links,
            exported,
            behaviour,
            targets: Targets::default(),
            paths: Paths::default(),
        })
    }

    /// The `[export]` fields of the script, in declaration order (empty for a system script).
    #[must_use]
    pub fn exported(&self) -> &[FieldSchema] {
        &self.exported
    }

    /// Whether `tick` carries `[behaviour]` (the script is a component).
    #[must_use]
    pub fn is_behaviour(&self) -> bool {
        self.behaviour
    }

    /// The component fields the tick reads or writes, one entry each (resolved at load), in
    /// parameter order and then path order: `(component, path)`.
    #[must_use]
    pub fn fields(&self) -> Vec<(&str, &str)> {
        self.fields
            .iter()
            .filter_map(|f| Some((self.views.get(f.view)?.component.as_str(), f.path.as_str())))
            .collect()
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

    /// Whether every entry of the script writes only the components of the entity it runs for,
    /// so [`reads`](Self::reads) and [`writes`](Self::writes) are all it touches of the world.
    #[must_use]
    pub fn writes_only_its_entity(&self) -> bool {
        let Code {
            entry, paused, own, ..
        } = &self.code;
        (entry.is_none() || own.0) && (paused.is_none() || own.1)
    }

    /// The components the tick declares read-only, in parameter order.
    #[must_use]
    pub fn reads(&self) -> Vec<&str> {
        self.views
            .iter()
            .filter(|v| !v.write)
            .map(|v| v.component.as_str())
            .collect()
    }

    /// The components the tick declares for writing, in parameter order.
    #[must_use]
    pub fn writes(&self) -> Vec<&str> {
        self.views
            .iter()
            .filter(|v| v.write)
            .map(|v| v.component.as_str())
            .collect()
    }

    /// Live reload (slice S4b): this script, loaded from the new text of the file `old` was
    /// loaded from, takes over `old`'s state by the rules of script-debugger-and-hot-reload 6.3:
    /// module variables with the same name and type keep their values (a value of several numbers
    /// is kept whole or not at all), a changed type and a new variable start at this script's
    /// initial value, a removed one is dropped. A `const` is code, as in a saved game: one of
    /// `old` gives nothing and one of this script has the value of its text. The per-call
    /// budgets of `old` are kept. Says what happened to each variable; `old` is not changed.
    ///
    /// # Errors
    /// `Internal` when the state of either script was lost (a call panicked inside the VM).
    pub fn keep_state_of(&mut self, old: &Self) -> Result<GlobalCarry> {
        let lost = || internal("the module variables were lost".to_owned());
        let values = self.carried(old.state()?);
        let globals = self.code.globals.take().ok_or_else(lost)?;
        let mut machine = Machine::with_globals(&self.code.program, globals)?;
        let carry = machine.restore_globals(&values, &self.code.constants);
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
        let (entry, own) = if paused {
            (self.code.paused, self.code.own.1)
        } else {
            (self.code.entry, self.code.own.0)
        };
        let Some(entry) = entry else {
            return Vec::new();
        };
        let Some(views) = linked_views(&self.views, types) else {
            return Vec::new();
        };
        let fields = self.paths.link(&self.fields, &views);
        let fail = |entity, error| ScriptFailure {
            entity,
            error: with_script(error, &self.file),
        };
        if let (true, Some(globals)) = (own, &self.code.globals) {
            let run = ChunkRun {
                program: &self.code.program,
                entry,
                limits: self.code.limits,
                globals,
                views: &self.views,
                types: &views,
                fields: &fields,
                links: &self.links,
            };
            return match run.run(jobs, world, frame, &sinks) {
                Ok(failed) => failed.into_iter().map(|(e, r)| fail(Some(e), r)).collect(),
                Err(error) => vec![fail(None, error)],
            };
        }
        let targets = self.targets.of(world, &views);
        let machine = self
            .code
            .globals
            .take()
            .ok_or_else(|| internal("the module variables were lost".to_owned()))
            .and_then(|globals| Machine::with_globals(&self.code.program, globals));
        let mut machine = match machine {
            Ok(machine) => machine,
            Err(error) => {
                let message = error.to_string();
                return targets
                    .iter()
                    .map(|entity| fail(*entity, internal(message.clone())))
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
            host.begin(entity);
            let result = machine
                .run_entry_with(entry, self.code.limits, &mut host)
                .and_then(|_| host.commit());
            if let Err(error) = result {
                failures.push(fail(entity, error));
            }
        }
        self.code.globals = Some(machine.into_globals());
        failures
    }
}

/// Numbers the component fields of `linked` in (view, path) order, one entry per field, and
/// gives the links that use them.
fn number_fields(linked: Vec<Linked>) -> Result<(Vec<Field>, Vec<Link>)> {
    let mut ids: BTreeMap<(usize, String), (usize, Type)> = BTreeMap::new();
    for l in &linked {
        if let Linked::Get(view, path, ty) | Linked::Set(view, path, ty) = l {
            ids.insert((*view, path.clone()), (0, *ty));
        }
    }
    let mut fields = Vec::with_capacity(ids.len());
    for (i, ((view, path), (id, ty))) in ids.iter_mut().enumerate() {
        *id = i;
        fields.push(Field {
            view: *view,
            path: path.clone(),
            segments: path.split('.').map(str::to_owned).collect(),
            ty: *ty,
        });
    }
    let id = |view: usize, path: String| {
        ids.get(&(view, path))
            .map(|(id, _)| *id)
            .ok_or_else(|| internal("a field was not numbered".to_owned()))
    };
    let links = linked
        .into_iter()
        .map(|l| {
            Ok(match l {
                Linked::Done(link) => link,
                Linked::Get(view, path, ty) => Link::Get(id(view, path)?, ty),
                Linked::Set(view, path, _) => Link::Set(id(view, path)?),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((fields, links))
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
