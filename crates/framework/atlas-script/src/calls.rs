//! The engine calls a script can make: what a row of the table is, and how a call is found when
//! a script loads. The rows are in `calls/table.rs`.
//!
//! **A new call is one row and one Rust function.** Every language builds its calls from the
//! rows, so nothing else names the call: `AngelScript` and Lua show its [`flat`](Call::flat) name,
//! `AtlasScript` its grouped [`name`](Call::name).
//!
//! What the function of a row can reach says what the call is ([`Does`]), so a row cannot claim
//! to be safer than it is: only a function that sees neither the run nor the world lets the
//! entities of a script be shared out between workers.

mod table;

use atlas_core::{Result, Severity};
use atlas_lang::{Type, Value};

pub use table::CALLS;

use crate::bindings::Bindings;
use crate::requests::AnimCall;
use crate::run::{Ask, Frame, Running};

/// What a script writes as one argument of a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    /// A name in a string literal (an input action, a screen, a sound file, a bus): part of the
    /// call's link, not a value.
    Name,
    /// Collision layers in a string literal, separated by commas, empty for every layer: part of
    /// the call's link, as a name is.
    Layers,
    /// A value of this type (implicitly converted).
    Value(Type),
}

/// One argument of a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arg {
    /// Its name, for the documentation.
    pub name: &'static str,
    /// What a script writes for it.
    pub takes: Param,
    /// The unit of a number (`m`, `rad/s`); empty without one.
    pub unit: &'static str,
}

/// Whether the order of the entities shows in what a call does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The answer is the same for every order, and nothing is asked of the run.
    Pure,
    /// It asks for something about the entity alone, which the run gives in entity order.
    Ordered,
    /// It reads or changes what the entities share: they run one after another, on one thread.
    Single,
}

/// What a script must be allowed to make a call ([`Permissions`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    /// The length of the tick and the maths.
    Basic,
    /// The input actions.
    Input,
    /// The mouse pointer.
    Pointer,
    /// The screens of the game interface and the events of its buttons.
    Interface,
    /// The sounds.
    Sound,
    /// The save slots.
    Saves,
    /// The animation graph of the entity.
    Animation,
    /// The bodies, the casts and the contacts.
    Physics,
    /// The game values.
    Values,
    /// The settings of the person who plays.
    Settings,
    /// The pause and the end of the game.
    Game,
    /// The prefabs of the project, and entities taken away.
    Spawn,
    /// The log.
    Log,
}

impl Permission {
    /// Its name, as a refusal says it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Basic => "basic",
            Self::Input => "input",
            Self::Pointer => "pointer",
            Self::Interface => "interface",
            Self::Sound => "sound",
            Self::Saves => "saves",
            Self::Animation => "animation",
            Self::Physics => "physics",
            Self::Values => "values",
            Self::Settings => "settings",
            Self::Game => "game",
            Self::Spawn => "spawn",
            Self::Log => "log",
        }
    }
}

/// The calls a script may make, as a set of [`Permission`]s. A script that uses another one is
/// refused when it loads, by the name of the call (`ATL-SCR-0078`). In
/// [deterministic mode](Self::deterministic) so is a call whose answer is not the same on every
/// machine (`ATL-SCR-0031`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Permissions(u32);

/// The bit of the deterministic mode, past those of the permissions.
const DETERMINISTIC: u32 = 1 << 31; // fixed: the last bit, so a new permission takes the next one

impl Permissions {
    /// No call at all.
    pub const NONE: Self = Self(0); // fixed: the empty set
    /// What the scripts of a project may do: everything, as its own code is trusted.
    pub const PROJECT: Self = Self::NONE
        .with(Permission::Basic)
        .with(Permission::Input)
        .with(Permission::Pointer)
        .with(Permission::Interface)
        .with(Permission::Sound)
        .with(Permission::Saves)
        .with(Permission::Animation)
        .with(Permission::Physics)
        .with(Permission::Values)
        .with(Permission::Settings)
        .with(Permission::Game)
        .with(Permission::Spawn)
        .with(Permission::Log); // fixed: every permission of today, so no script stops loading

    /// This set and `permission`.
    #[must_use]
    pub const fn with(self, permission: Permission) -> Self {
        Self(self.0 | 1 << permission as u32)
    }

    /// This set without `permission`.
    #[must_use]
    pub const fn without(self, permission: Permission) -> Self {
        Self(self.0 & !(1 << permission as u32))
    }

    /// Whether `permission` is in the set.
    #[must_use]
    pub const fn has(self, permission: Permission) -> bool {
        self.0 & 1 << permission as u32 != 0
    }

    /// This set for a module in deterministic mode: it may make only the calls that are
    /// ([`Call::deterministic`]).
    #[must_use]
    pub const fn deterministic(self) -> Self {
        Self(self.0 | DETERMINISTIC)
    }

    /// Whether a script with this set may make `call`.
    #[must_use]
    pub const fn allow(self, call: &Call) -> bool {
        self.has(call.permission) && (self.0 & DETERMINISTIC == 0 || call.deterministic())
    }
}

impl Default for Permissions {
    fn default() -> Self {
        Self::PROJECT
    }
}

/// What the function of a call answers: `None` for a call that answers nothing.
pub type Answer = Result<Option<Value>>;

/// The function of a call. The names it gets are the [`Param::Name`] and [`Param::Layers`]
/// arguments, the values the others, each in order.
#[derive(Clone, Copy, Debug)]
pub enum Does {
    /// Pure: what the tick says, the same for every entity. A run may ask once.
    Tick(fn(&Frame<'_>, &[String]) -> Value),
    /// Pure: what the arguments alone give.
    Maths(fn(&[Value]) -> Result<Value>),
    /// Ordered: a request to the animation graph of the entity, sent when the call of the
    /// script ends well.
    Animate(fn(&[String], &[Value]) -> Result<AnimCall>),
    /// Ordered: a log line of this level, written at once. The arguments are the text, a value,
    /// or a category, a name, and the text.
    Line(Severity),
    /// Single: everything else.
    Single(fn(&mut Running<'_>, &Ask<'_>) -> Answer),
    /// Single, and not deterministic: the answer is of this machine or of the person who plays (a
    /// setting, the focus of the window, the filter of the log), and no replay has it.
    Machine(fn(&mut Running<'_>, &Ask<'_>) -> Answer),
}

/// One engine call: a row of [`CALLS`].
#[derive(Clone, Copy, Debug)]
pub struct Call {
    /// The grouped name of `AtlasScript` (`input.pressed`).
    pub name: &'static str,
    /// The flat name of `AngelScript` and Lua (`action_pressed`). Two rows with one flat name are
    /// two forms of the call, told apart by the count of their arguments, or by the types of
    /// their values ([`Bindings::forms`]).
    pub flat: &'static str,
    /// Its arguments, in order.
    pub params: &'static [Arg],
    /// The type of the answer (`None` for a call that answers nothing).
    pub ret: Option<Type>,
    /// The unit of the answer; empty without one.
    pub unit: &'static str,
    /// What it does, in one or two sentences.
    pub doc: &'static str,
    /// What a script must be allowed to make it.
    pub permission: Permission,
    /// Its function.
    pub does: Does,
}

impl Call {
    /// Whether the order of the entities shows in what it does.
    #[must_use]
    pub const fn kind(&self) -> Kind {
        match self.does {
            Does::Tick(_) | Does::Maths(_) => Kind::Pure,
            Does::Animate(_) | Does::Line(_) => Kind::Ordered,
            Does::Single(_) | Does::Machine(_) => Kind::Single,
        }
    }

    /// Whether the same world, input and recorded answers give the same answer on every machine.
    #[must_use]
    pub const fn deterministic(&self) -> bool {
        !matches!(self.does, Does::Machine(_))
    }

    /// Whether it takes `names` names (layers included), then values of the types
    /// `values`, and answers `ret`.
    fn is(&self, names: usize, values: &[Type], ret: Option<Type>) -> bool {
        let of = self.params.iter().filter_map(|p| match p.takes {
            Param::Value(ty) => Some(ty),
            _ => None,
        });
        self.ret == ret
            && self.params.len() == names + values.len()
            && of.eq(values.iter().copied())
    }
}

impl Bindings {
    /// The form of the call `flat` that takes `count` arguments, else its first form
    /// (`log_info(text)` and `log_info(category, text)` are two forms).
    #[must_use]
    pub fn call(&self, flat: &str, count: usize) -> Option<&'static Call> {
        let mut forms = self.calls().iter().filter(|c| c.flat == flat);
        let first = forms.clone().next();
        forms.find(|c| c.params.len() == count).or(first)
    }

    /// The forms of the call `flat` that take `count` arguments, those that lose the least first
    /// (`min` of `i32`, of `i64`, of `f64`): a script gets the first that takes its values.
    pub fn forms<'a>(
        &'a self,
        flat: &'a str,
        count: usize,
    ) -> impl DoubleEndedIterator<Item = &'static Call> + Clone + 'a {
        let forms = self.calls().iter();
        forms.filter(move |c| c.flat == flat && c.params.len() == count)
    }

    /// The forms of the call with the grouped `name` (`input.pressed`), in the order of the table.
    pub fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'static Call> + Clone + 'a {
        self.calls().iter().filter(move |c| c.name == name)
    }

    /// The call an import of a module is (its name and types), with its names. The import carries
    /// them in its own name, each after a `:` (`action_down:jump`).
    #[must_use]
    pub fn linked(
        &self,
        import: &str,
        params: &[Type],
        ret: Option<Type>,
    ) -> Option<(&'static Call, Vec<String>)> {
        let mut parts = import.split(':');
        let flat = parts.next()?;
        let names: Vec<String> = parts.map(str::to_owned).collect();
        let mut rows = self.calls().iter().filter(|c| c.flat == flat);
        let call = rows.find(|c| c.is(names.len(), params, ret))?;
        Some((call, names))
    }
}

#[cfg(test)]
#[path = "calls_tests.rs"]
mod tests;
