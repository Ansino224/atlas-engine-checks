//! What a command declares (id, schemas, tier, host, example), the grants, and the registry.

use std::collections::BTreeMap;

use atlas_core::{err, Result};
use atlas_reflect::Value;

use crate::actor::Actor;
use crate::errors::{DUPLICATE_ID, INVALID_COMMAND};
use crate::schema::Schema;

/// The longest command id.
const MAX_ID: usize = 64; // fixed: an id is shown in tool lists and the audit log
/// The longest summary.
const MAX_SUMMARY: usize = 200; // fixed: a `cmd.find` hit at summary level costs about 30 tokens

/// The four capability tiers the user sees (design: MCP headless and editor, section 5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    /// T0: reads. Granted by default.
    Read,
    /// T1: changes project files through the session.
    Edit,
    /// T2: builds, tests, headless runs.
    Run,
    /// T3: dangerous; every use also needs an approval.
    Dangerous,
}

impl Tier {
    /// The name shown to people and in the audit log.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Edit => "edit",
            Self::Run => "build and run",
            Self::Dangerous => "dangerous",
        }
    }

    /// Every tier, lowest first.
    pub const ALL: [Self; 4] = [Self::Read, Self::Edit, Self::Run, Self::Dangerous];

    /// The short key used in files, tool arguments and results: `read`, `edit`, `run`,
    /// `dangerous`.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Edit => "edit",
            Self::Run => "run",
            Self::Dangerous => "dangerous",
        }
    }

    /// The tier of a short key.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.key() == key)
    }

    fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// Where a command can run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    /// Headless or editor.
    Any,
    /// Only inside the editor (selection, camera, panels).
    Editor,
}

/// The tiers an actor may use. Read is always included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grants(u8);

impl Grants {
    /// Only reads (the default of every host).
    #[must_use]
    pub fn read_only() -> Self {
        Self(Tier::Read.bit())
    }

    /// Every tier (a dangerous command still needs an approval per use).
    #[must_use]
    pub fn all() -> Self {
        Self::read_only()
            .with(Tier::Edit)
            .with(Tier::Run)
            .with(Tier::Dangerous)
    }

    /// These grants plus `tier`.
    #[must_use]
    pub fn with(self, tier: Tier) -> Self {
        Self(self.0 | tier.bit())
    }

    /// Whether `tier` is granted.
    #[must_use]
    pub fn allows(self, tier: Tier) -> bool {
        self.0 & tier.bit() != 0
    }

    /// What both grant: a project file may only reduce, and a forwarded call gets the intersection.
    #[must_use]
    pub fn intersect(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }
}

/// The longest text of one presentation field.
const MAX_PRESENTATION: usize = 128; // fixed: a key, an icon name, a chord or a short expression

/// How a command presents itself in a menu, a palette or a tool list. Every field is optional
/// and is data only: the registry stores and returns it, and nothing here is evaluated (the
/// language of `when` and the reading of a shortcut belong to the UI).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Presentation {
    /// The localisation key of the title, such as `cmd.scene.entity.rename`.
    pub title_key: Option<String>,
    /// The icon name.
    pub icon: Option<String>,
    /// The default shortcut as text, such as `Ctrl+D`.
    pub default_shortcut: Option<String>,
    /// The availability expression as text, such as `scene.open && !playing`.
    pub when: Option<String>,
    /// The group the command is listed under, such as `scene`.
    pub category: Option<String>,
}

impl Presentation {
    fn fields(&self) -> [&Option<String>; 5] {
        [
            &self.title_key,
            &self.icon,
            &self.default_shortcut,
            &self.when,
            &self.category,
        ]
    }

    /// Whether no field is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fields().iter().all(|field| field.is_none())
    }

    fn problem(&self) -> Option<String> {
        let bad = |text: &String| {
            text.is_empty() || text.len() > MAX_PRESENTATION || text.chars().any(char::is_control)
        };
        self.fields().into_iter().flatten().any(bad).then(|| {
            format!(
                "a presentation text has 1 to {MAX_PRESENTATION} bytes and no control characters"
            )
        })
    }
}

/// The declaration of a command.
#[derive(Clone, Debug)]
pub struct CommandSpec {
    /// Dotted lowercase id such as `scene.create_entity`.
    pub id: String,
    /// One line for `cmd.find`.
    pub summary: String,
    /// Shape of the arguments.
    pub args: Schema,
    /// Shape of the result.
    pub result: Schema,
    /// Capability tier.
    pub tier: Tier,
    /// Where it can run.
    pub host: Host,
    /// Whether it is exposed to remote clients (MCP).
    pub remote: bool,
    /// Whether it gives an inverse, so it can be undone and used in an atomic batch.
    pub undoable: bool,
    /// Example arguments; they must match `args`.
    pub example: Value,
    /// How it presents itself (empty unless the builders set it).
    pub presentation: Presentation,
}

impl CommandSpec {
    /// A declaration for any host, not remote, not undoable; refine it with the builders.
    #[must_use]
    pub fn new(
        id: &str,
        summary: &str,
        tier: Tier,
        args: Schema,
        result: Schema,
        example: Value,
    ) -> Self {
        Self {
            id: id.to_owned(),
            summary: summary.to_owned(),
            args,
            result,
            tier,
            host: Host::Any,
            remote: false,
            undoable: false,
            example,
            presentation: Presentation::default(),
        }
    }

    /// The localisation key of the title.
    #[must_use]
    pub fn title(mut self, key: &str) -> Self {
        self.presentation.title_key = Some(key.to_owned());
        self
    }

    /// The icon name.
    #[must_use]
    pub fn icon(mut self, name: &str) -> Self {
        self.presentation.icon = Some(name.to_owned());
        self
    }

    /// The default shortcut as text.
    #[must_use]
    pub fn shortcut(mut self, chord: &str) -> Self {
        self.presentation.default_shortcut = Some(chord.to_owned());
        self
    }

    /// The availability expression as text (stored, not evaluated).
    #[must_use]
    pub fn when(mut self, expression: &str) -> Self {
        self.presentation.when = Some(expression.to_owned());
        self
    }

    /// The group the command is listed under.
    #[must_use]
    pub fn category(mut self, name: &str) -> Self {
        self.presentation.category = Some(name.to_owned());
        self
    }

    /// Needs the editor host.
    #[must_use]
    pub fn editor_only(mut self) -> Self {
        self.host = Host::Editor;
        self
    }

    /// Exposed to remote clients.
    #[must_use]
    pub fn remote(mut self) -> Self {
        self.remote = true;
        self
    }

    /// Gives an inverse on success.
    #[must_use]
    pub fn undoable(mut self) -> Self {
        self.undoable = true;
        self
    }

    fn problem(&self) -> Option<String> {
        let id_ok = self.id.len() <= MAX_ID
            && self.id.contains('.')
            && self.id.split('.').all(|part| {
                part.starts_with(|c: char| c.is_ascii_lowercase())
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            });
        if !id_ok {
            return Some(
                "the id must be dotted lowercase words such as `scene.create_entity`".into(),
            );
        }
        if self.summary.trim().is_empty() || self.summary.len() > MAX_SUMMARY {
            return Some(format!(
                "the summary must be 1 to 200 characters, not {}",
                self.summary.len()
            ));
        }
        if self.undoable && self.tier == Tier::Read {
            return Some("a read command changes nothing, so it cannot be undoable".into());
        }
        if let Some(reason) = self.presentation.problem() {
            return Some(reason);
        }
        if let Err(e) = self.args.check() {
            return Some(format!("argument schema: {e}"));
        }
        if let Err(e) = self.result.check() {
            return Some(format!("result schema: {e}"));
        }
        self.args
            .validate(&self.example)
            .err()
            .map(|e| format!("the example does not match the argument schema: {e}"))
    }
}

/// One part of an inverse: the optional check and the action.
struct Part<S> {
    probe: Option<Probe<S>>,
    apply: Apply<S>,
}

type Probe<S> = Box<dyn Fn(&mut S) -> Result<()> + Send>;
type Apply<S> = Box<dyn FnOnce(&mut S) -> Result<()> + Send>;

/// An inverse: undoes what a command did. With a probe, an undo that would be refused is
/// refused before the step leaves the actor's stack, so the step is kept for a later try.
pub struct Inverse<S> {
    /// In the order the commands ran; probed and applied last first.
    parts: Vec<Part<S>>,
}

impl<S> Inverse<S> {
    /// An inverse without a probe: if it fails, its step is gone.
    #[must_use]
    pub fn new(apply: impl FnOnce(&mut S) -> Result<()> + Send + 'static) -> Self {
        Self {
            parts: vec![Part {
                probe: None,
                apply: Box::new(apply),
            }],
        }
    }

    /// An inverse with a probe. The probe changes nothing a caller can see and returns the
    /// error `apply` would return; `apply` runs only after the probe passed.
    #[must_use]
    pub fn checked(
        probe: impl Fn(&mut S) -> Result<()> + Send + 'static,
        apply: impl FnOnce(&mut S) -> Result<()> + Send + 'static,
    ) -> Self {
        Self {
            parts: vec![Part {
                probe: Some(Box::new(probe)),
                apply: Box::new(apply),
            }],
        }
    }

    /// One inverse for the inverses of several commands, given in the order the commands ran.
    #[must_use]
    pub fn join(inverses: Vec<Self>) -> Self {
        Self {
            parts: inverses.into_iter().flat_map(|i| i.parts).collect(),
        }
    }

    /// Asks the probes, last part first, one after another on the same state (a state that keeps
    /// a trial copy between probes sees each part on top of the ones undone before it). A part
    /// without a probe passes.
    ///
    /// # Errors
    /// The first refusal.
    pub fn probe(&self, state: &mut S) -> Result<()> {
        self.parts
            .iter()
            .rev()
            .filter_map(|part| part.probe.as_ref())
            .try_for_each(|probe| probe(state))
    }

    /// Undoes, last part first, without asking the probes.
    ///
    /// # Errors
    /// The first error; the parts after it did not run.
    pub fn apply(self, state: &mut S) -> Result<()> {
        self.parts
            .into_iter()
            .rev()
            .try_for_each(|part| (part.apply)(state))
    }
}

/// A command body: changes the state and answers.
pub type Handler<S> = Box<dyn Fn(&mut S, &Value) -> Result<Done<S>> + Send + Sync>;

/// What a handler returns.
pub struct Done<S> {
    /// The result; it must match the result schema.
    pub value: Value,
    /// How to undo what was done (required for an undoable command).
    pub inverse: Option<Inverse<S>>,
}

impl<S> Done<S> {
    /// A result with nothing to undo.
    #[must_use]
    pub fn new(value: Value) -> Self {
        Self {
            value,
            inverse: None,
        }
    }

    /// A result with its inverse.
    #[must_use]
    pub fn with_inverse(
        value: Value,
        inverse: impl FnOnce(&mut S) -> Result<()> + Send + 'static,
    ) -> Self {
        Self {
            value,
            inverse: Some(Inverse::new(inverse)),
        }
    }

    /// A result with an inverse that is asked first whether it would be refused
    /// ([`Inverse::checked`]): a refused undo keeps its step.
    #[must_use]
    pub fn with_checked_inverse(
        value: Value,
        probe: impl Fn(&mut S) -> Result<()> + Send + 'static,
        apply: impl FnOnce(&mut S) -> Result<()> + Send + 'static,
    ) -> Self {
        Self {
            value,
            inverse: Some(Inverse::checked(probe, apply)),
        }
    }
}

pub(crate) struct Entry<S> {
    pub(crate) spec: CommandSpec,
    pub(crate) handler: Handler<S>,
}

/// The commands of a process, by id.
pub struct Registry<S> {
    pub(crate) entries: BTreeMap<String, Entry<S>>,
    pub(crate) actor_hook: Option<fn(&mut S, &Actor)>,
    pub(crate) dry_run_hook: Option<DryRunCheck<S>>,
}

/// What a dry run checks besides the arguments' schema: the refusals the state can foresee
/// without changing anything (an open document, an existing target), as the real call gives them.
pub type DryRunCheck<S> = fn(&S, &CommandSpec, &Value) -> Result<()>;

impl<S> Default for Registry<S> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            actor_hook: None,
            dry_run_hook: None,
        }
    }
}

impl<S> Registry<S> {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a command.
    ///
    /// # Errors
    /// `ATL-CMD-0002` if the id exists; `ATL-CMD-0003` if the declaration is not valid.
    pub fn register(
        &mut self,
        spec: CommandSpec,
        handler: impl Fn(&mut S, &Value) -> Result<Done<S>> + Send + Sync + 'static,
    ) -> Result<()> {
        if self.entries.contains_key(&spec.id) {
            return Err(err!(DUPLICATE_ID, id = spec.id));
        }
        if let Some(reason) = spec.problem() {
            return Err(err!(INVALID_COMMAND, id = spec.id, reason = reason));
        }
        let handler: Handler<S> = Box::new(handler);
        self.entries
            .insert(spec.id.clone(), Entry { spec, handler });
        Ok(())
    }

    /// Sets the function the dispatcher calls with the state and the caller before every run,
    /// batch and undo, so a handler can know who is calling (the hook is a plain function: no
    /// state is captured, and a later call replaces the earlier one).
    pub fn on_actor(&mut self, hook: fn(&mut S, &Actor)) {
        self.actor_hook = Some(hook);
    }

    /// Sets the check a dry run makes after the arguments' schema, so a dry run refuses what the
    /// real call would refuse for the state it finds (a later call replaces the earlier one).
    pub fn on_dry_run(&mut self, check: DryRunCheck<S>) {
        self.dry_run_hook = Some(check);
    }

    /// The declaration of a command.
    #[must_use]
    pub fn spec(&self, id: &str) -> Option<&CommandSpec> {
        self.entries.get(id).map(|e| &e.spec)
    }

    /// Every declaration, by id.
    pub fn specs(&self) -> impl Iterator<Item = &CommandSpec> {
        self.entries.values().map(|e| &e.spec)
    }
}
