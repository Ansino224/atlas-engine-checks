//! Declaration of a parameter: type, default value and metadata.

use crate::value::Value;

/// What the parameter affects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Changes the simulation result: it enters the configuration hash.
    Simulation,
    /// Graphics, audio, interface.
    Presentation,
    /// Threads, memory, cache, diagnostics.
    Engine,
    /// Window, input, paths.
    Platform,
    /// Limits and permissions: packages cannot change them.
    Security,
}

/// When a change requested at runtime is applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Apply {
    /// Immediately.
    Live,
    /// At the next tick boundary.
    NextTick,
    /// At the next frame boundary.
    NextFrame,
    /// Only after a restart.
    Restart,
    /// Only when building or exporting.
    Build,
}

/// Who owns the value in an online match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Authority {
    /// Each machine decides its own value.
    Local,
    /// The server decides and replicates the value to the clients.
    ServerOwned,
}

/// Who sees the parameter in tools and listings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    /// Everyone.
    Always,
    /// Developer builds and Studio only.
    DevOnly,
    /// Dedicated servers only.
    ServerOnly,
}

/// How settled a parameter is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Part of the contract.
    Stable,
    /// May change or go away without a migration.
    Experimental,
    /// Still read, to be removed: say what replaces it.
    Deprecated {
        /// The key that replaces it, if there is one.
        replaced_by: Option<&'static str>,
        /// What to tell the user.
        note: &'static str,
    },
}

impl Scope {
    /// The name a person reads, as the settings reference shows it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Simulation => "simulation",
            Self::Presentation => "presentation",
            Self::Engine => "engine",
            Self::Platform => "platform",
            Self::Security => "security",
        }
    }
}

impl Apply {
    /// The name a person reads, as the settings reference shows it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::NextTick => "next tick",
            Self::NextFrame => "next frame",
            Self::Restart => "restart",
            Self::Build => "build",
        }
    }
}

/// Declaration of a parameter.
#[derive(Clone, Debug)]
pub struct Spec {
    pub(crate) key: String,
    pub(crate) default: Value,
    pub(crate) range: Option<(f64, f64)>,
    pub(crate) choices: Vec<String>,
    pub(crate) unit: &'static str,
    pub(crate) doc: &'static str,
    pub(crate) scope: Scope,
    pub(crate) apply: Apply,
    pub(crate) authority: Authority,
    pub(crate) visibility: Visibility,
    pub(crate) status: Status,
    pub(crate) read_only: bool,
    pub(crate) cheat: bool,
    /// `None`: decided by the scope.
    pub(crate) user_editable: Option<bool>,
}

impl Spec {
    /// Declares a parameter with its default value; the type is that of the value.
    #[must_use]
    pub fn new(key: impl Into<String>, default: impl Into<Value>) -> Self {
        Self {
            key: key.into(),
            default: default.into(),
            range: None,
            choices: Vec::new(),
            unit: "",
            doc: "",
            scope: Scope::Engine,
            apply: Apply::Live,
            authority: Authority::Local,
            visibility: Visibility::Always,
            status: Status::Stable,
            read_only: false,
            cheat: false,
            user_editable: None,
        }
    }

    /// Allowed range (numbers), both ends included.
    #[must_use]
    pub fn range(mut self, min: f64, max: f64) -> Self {
        self.range = Some((min, max));
        self
    }

    /// Allowed values (text).
    #[must_use]
    pub fn choices(mut self, choices: &[&str]) -> Self {
        self.choices = choices.iter().map(|c| (*c).to_owned()).collect();
        self
    }

    /// Unit, for display.
    #[must_use]
    pub fn unit(mut self, unit: &'static str) -> Self {
        self.unit = unit;
        self
    }

    /// Description, for Studio, the CLI and the Book.
    #[must_use]
    pub fn doc(mut self, doc: &'static str) -> Self {
        self.doc = doc;
        self
    }

    /// What it affects.
    #[must_use]
    pub fn scope(mut self, scope: Scope) -> Self {
        self.scope = scope;
        self
    }

    /// When runtime changes are applied.
    #[must_use]
    pub fn apply(mut self, apply: Apply) -> Self {
        self.apply = apply;
        self
    }

    /// Who owns the value in an online match.
    #[must_use]
    pub fn authority(mut self, authority: Authority) -> Self {
        self.authority = authority;
        self
    }

    /// Who sees the parameter in tools and listings.
    #[must_use]
    pub fn visibility(mut self, visibility: Visibility) -> Self {
        self.visibility = visibility;
        self
    }

    /// How settled the parameter is.
    #[must_use]
    pub fn status(mut self, status: Status) -> Self {
        self.status = status;
        self
    }

    /// No layer may set it: the declared value is the value (an engine constant shown to the
    /// user).
    #[must_use]
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// Changing it gives an unfair advantage: a protected build refuses it from every layer an
    /// end user controls.
    #[must_use]
    pub fn cheat(mut self) -> Self {
        self.cheat = true;
        self
    }

    /// Whether an end user may set it from the user file, the environment or the command line of a
    /// protected build. Without a call this follows the scope: presentation, engine and platform
    /// parameters are the end user's, simulation and security parameters are not.
    #[must_use]
    pub fn user_editable(mut self, editable: bool) -> Self {
        self.user_editable = Some(editable);
        self
    }

    /// Returns the parameter key (for example `sim.tick_rate`).
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Returns the default value.
    #[must_use]
    pub fn default_value(&self) -> &Value {
        &self.default
    }

    /// Returns the description.
    #[must_use]
    pub fn description(&self) -> &str {
        self.doc
    }

    /// Returns the unit.
    #[must_use]
    pub fn unit_name(&self) -> &str {
        self.unit
    }

    /// Returns what it affects.
    #[must_use]
    pub fn scope_of(&self) -> Scope {
        self.scope
    }

    /// Returns the allowed range of a number, both ends included.
    #[must_use]
    pub fn range_of(&self) -> Option<(f64, f64)> {
        self.range
    }

    /// Returns the allowed values of a text; empty when any is.
    #[must_use]
    pub fn choices_of(&self) -> &[String] {
        &self.choices
    }

    /// Returns when a runtime change is applied.
    #[must_use]
    pub fn apply_of(&self) -> Apply {
        self.apply
    }

    /// Returns who owns the value in an online match.
    #[must_use]
    pub fn authority_of(&self) -> Authority {
        self.authority
    }

    /// Returns who sees the parameter.
    #[must_use]
    pub fn visibility_of(&self) -> Visibility {
        self.visibility
    }

    /// Returns how settled the parameter is.
    #[must_use]
    pub fn status_of(&self) -> Status {
        self.status
    }

    /// Returns whether no layer may set it.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Returns whether it is a cheat parameter.
    #[must_use]
    pub fn is_cheat(&self) -> bool {
        self.cheat
    }

    /// Returns whether an end user may set it in a protected build (see [`Spec::user_editable`]).
    #[must_use]
    pub fn is_user_editable(&self) -> bool {
        self.user_editable
            .unwrap_or(!matches!(self.scope, Scope::Simulation | Scope::Security))
    }
}
