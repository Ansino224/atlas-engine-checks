//! What the UI knows about commands: a title key, an icon, a shortcut text and a `when`
//! availability, as data ([`CommandInfo`], [`CommandTable`]), behind the narrow traits
//! [`CommandCatalog`] (ask) and [`CommandSink`] (run). The registry of `atlas-command` is the
//! home of the presentation data: [`RegistryCatalog`] reads it from there, and a table is only
//! the override layer (tests, the remapping of one project). [`RegistrySink`] runs commands.

use std::collections::{BTreeMap, BTreeSet};

use atlas_command::{Actor, CommandSpec, Dispatcher, Request};
use atlas_core::{err, Result};
use atlas_reflect::Value;

use super::when::{Context, When};
use crate::errors::COMMAND_UNKNOWN;

/// What a menu item or a button shows about a command. Texts are keys: the host translates.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandInfo {
    /// The command id.
    pub id: String,
    /// The localisation key of the title.
    pub title_key: String,
    /// The icon name, if any.
    pub icon: Option<String>,
    /// The default shortcut text; the live shortcut comes from the binding table.
    pub shortcut: Option<String>,
    /// The tooltip key shown while the command is unavailable.
    pub disabled_tooltip_key: Option<String>,
    /// The command is available only where this holds.
    pub when: Option<When>,
    /// The group the command is listed under.
    pub category: Option<String>,
}

impl CommandInfo {
    /// A command with an id and a title key.
    #[must_use]
    pub fn new(id: &str, title_key: &str) -> Self {
        Self {
            id: id.to_owned(),
            title_key: title_key.to_owned(),
            icon: None,
            shortcut: None,
            disabled_tooltip_key: None,
            when: None,
            category: None,
        }
    }

    /// The data a registered command declares, or `None` when it declares nothing. A command
    /// without a title key gets `cmd.<id>`. The `when` text is read here (the registry only
    /// stores it): the error is `ATL-UI-0013`.
    fn from_spec(spec: &CommandSpec) -> Option<Result<Self>> {
        let shown = &spec.presentation;
        if shown.is_empty() {
            return None;
        }
        let title = shown
            .title_key
            .clone()
            .unwrap_or_else(|| format!("cmd.{}", spec.id));
        let mut info = Self::new(&spec.id, &title);
        info.icon.clone_from(&shown.icon);
        info.shortcut.clone_from(&shown.default_shortcut);
        info.category.clone_from(&shown.category);
        Some(match shown.when.as_deref().map(When::parse).transpose() {
            Ok(when) => {
                info.when = when;
                Ok(info)
            }
            Err(error) => Err(error),
        })
    }
}

/// Whether a command can run now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    /// It can run.
    Enabled,
    /// It exists but not here or not for this actor.
    Disabled,
    /// No such command.
    Unknown,
}

/// The questions the UI asks about commands.
pub trait CommandCatalog {
    /// The presentation data of a command.
    fn info(&self, id: &str) -> Option<&CommandInfo>;
    /// Whether the command exists and can run in this context.
    fn availability(&self, id: &str, ctx: &Context) -> Availability;
}

/// What the UI asks a host to run; the host answers with the registry's result.
pub trait CommandSink {
    /// Runs a command with its arguments.
    ///
    /// # Errors
    /// The error of the command or of the registry.
    fn run(&mut self, id: &str, args: &Value) -> Result<()>;
}

/// A catalog held as data.
#[derive(Clone, Debug, Default)]
pub struct CommandTable {
    infos: BTreeMap<String, CommandInfo>,
}

impl CommandTable {
    /// An empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds or replaces a command.
    pub fn add(&mut self, info: CommandInfo) {
        self.infos.insert(info.id.clone(), info);
    }

    /// The data of a command that must exist.
    ///
    /// # Errors
    /// `ATL-UI-0007` when the id is not in the table.
    pub fn require(&self, id: &str) -> Result<&CommandInfo> {
        self.infos
            .get(id)
            .ok_or_else(|| err!(COMMAND_UNKNOWN, id = id))
    }

    fn when_holds(&self, id: &str, ctx: &Context) -> bool {
        self.infos
            .get(id)
            .and_then(|i| i.when.as_ref())
            .is_none_or(|w| w.eval(ctx))
    }
}

impl CommandCatalog for CommandTable {
    fn info(&self, id: &str) -> Option<&CommandInfo> {
        self.infos.get(id)
    }

    fn availability(&self, id: &str, ctx: &Context) -> Availability {
        if !self.infos.contains_key(id) {
            Availability::Unknown
        } else if self.when_holds(id, ctx) {
            Availability::Enabled
        } else {
            Availability::Disabled
        }
    }
}

/// The registry as a catalog: a command exists when the registry has it, is available when the
/// actor's grants allow its tier and its `when` holds. Presentation data is what each command
/// registered; an entry of the override table replaces the whole entry of its command.
pub struct RegistryCatalog<'a, S> {
    dispatcher: &'a Dispatcher<S>,
    actor: &'a Actor,
    infos: CommandTable,
    unreadable: BTreeSet<String>,
}

impl<'a, S> RegistryCatalog<'a, S> {
    /// A catalog over a dispatcher, for an actor. `overrides` may be empty.
    #[must_use]
    pub fn new(dispatcher: &'a Dispatcher<S>, actor: &'a Actor, overrides: &CommandTable) -> Self {
        let mut infos = CommandTable::new();
        let mut unreadable = BTreeSet::new();
        for spec in dispatcher.specs() {
            if overrides.infos.contains_key(&spec.id) {
                continue;
            }
            match CommandInfo::from_spec(spec) {
                Some(Ok(info)) => infos.add(info),
                Some(Err(_)) => {
                    unreadable.insert(spec.id.clone());
                }
                None => {}
            }
        }
        for info in overrides.infos.values() {
            infos.add(info.clone());
        }
        Self {
            dispatcher,
            actor,
            infos,
            unreadable,
        }
    }

    /// The commands whose registered `when` is not an expression of the language. They are
    /// never available and have no entry, so a defect cannot enable a command by accident.
    #[must_use]
    pub fn unreadable(&self) -> &BTreeSet<String> {
        &self.unreadable
    }
}

impl<S> CommandCatalog for RegistryCatalog<'_, S> {
    fn info(&self, id: &str) -> Option<&CommandInfo> {
        self.infos.info(id)
    }

    fn availability(&self, id: &str, ctx: &Context) -> Availability {
        let Some(spec) = self.dispatcher.spec(id) else {
            return Availability::Unknown;
        };
        if self.dispatcher.grants_of(self.actor).allows(spec.tier)
            && !self.unreadable.contains(id)
            && self.infos.when_holds(id, ctx)
        {
            Availability::Enabled
        } else {
            Availability::Disabled
        }
    }
}

/// The registry as a sink: runs the command for the actor on the state.
pub struct RegistrySink<'a, S> {
    dispatcher: &'a mut Dispatcher<S>,
    state: &'a mut S,
    actor: &'a Actor,
}

impl<'a, S> RegistrySink<'a, S> {
    /// A sink that runs commands of a dispatcher on a state.
    pub fn new(dispatcher: &'a mut Dispatcher<S>, state: &'a mut S, actor: &'a Actor) -> Self {
        Self {
            dispatcher,
            state,
            actor,
        }
    }
}

impl<S> CommandSink for RegistrySink<'_, S> {
    fn run(&mut self, id: &str, args: &Value) -> Result<()> {
        self.dispatcher
            .run(self.state, self.actor, &Request::new(id, args.clone()))
            .map(|_| ())
    }
}
