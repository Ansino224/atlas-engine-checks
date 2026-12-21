//! The game value calls of a script (GS-1a, [game script calls](../../../docs/design/foundations/game-script-calls.md)
//! section 2.2), the same for the `.as` and Lua scripts: a game value is a named number or flag
//! that belongs to the run, not to a script, so another script and a screen can read it.
//!
//! - `value_set_number(name, number)` and `value_set_bool(name, flag)` set it and return whether
//!   it was taken: refused (`false`, nothing written) for a name that breaks [`value_name_ok`],
//!   a number that is not finite, a new name past [`MAX_VALUES`], and in a run without values.
//!   Setting the other kind replaces the value.
//! - `value_number(name)` and `value_bool(name)` return the value at the start of the call:
//!   `0` and `false` when it was never set or holds the other kind.
//!
//! The writes of a call wait in [`ValueWrites`] and reach [`GameValues::send`] in call order only
//! when it ends well; the calls after it see them.

/// The host calls of the game values (the setters take a name and a value, the readers a name).
pub const VALUE_CALLS: [&str; 4] = [
    "value_set_number",
    "value_set_bool",
    "value_number",
    "value_bool",
]; // fixed: the value calls of both script languages

/// How many values a run holds at most.
pub const MAX_VALUES: usize = 1024; // fixed: the cap of game-script-calls section 2.2
/// The longest name of a value, in bytes.
pub const MAX_VALUE_NAME: usize = 64; // fixed: the name rule of game-script-calls section 2.2

/// A game value: a number or a flag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GameValue {
    /// A finite number.
    Number(f64),
    /// A flag.
    Bool(bool),
}

impl GameValue {
    /// The number `value_number` answers: the number, `0` for a flag.
    #[must_use]
    pub fn number(self) -> f64 {
        match self {
            Self::Number(n) => n,
            Self::Bool(_) => 0.0,
        }
    }

    /// The flag `value_bool` answers: the flag, `false` for a number.
    #[must_use]
    pub fn flag(self) -> bool {
        matches!(self, Self::Bool(true))
    }

    /// Whether a run takes this value: a flag, or a finite number.
    #[must_use]
    pub fn is_valid(self) -> bool {
        match self {
            Self::Number(n) => n.is_finite(),
            Self::Bool(_) => true,
        }
    }
}

/// Whether `name` follows the name rule: 1 to [`MAX_VALUE_NAME`] bytes of ASCII letters,
/// digits, `_` and `.` (a dot only groups by convention: `course.clock`).
#[must_use]
pub fn value_name_ok(name: &str) -> bool {
    (1..=MAX_VALUE_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))
}

/// The game values of a run, as scripts read and write them.
pub trait GameValues {
    /// The value called `name` now; `None` when it was never set.
    fn value(&self, name: &str) -> Option<GameValue>;
    /// How many values the run holds.
    fn count(&self) -> usize;
    /// The writes of a call that ended well, in call order (each already taken).
    fn send(&self, writes: Vec<(String, GameValue)>);
}

/// The number `value_number(name)` answers from `values` (`0` without values).
#[must_use]
pub fn read_number(values: Option<&dyn GameValues>, name: &str) -> f64 {
    values
        .and_then(|v| v.value(name))
        .map_or(0.0, GameValue::number)
}

/// The flag `value_bool(name)` answers from `values` (`false` without values).
#[must_use]
pub fn read_flag(values: Option<&dyn GameValues>, name: &str) -> bool {
    values
        .and_then(|v| v.value(name))
        .is_some_and(GameValue::flag)
}

/// Which value call an import of an `.as` script is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ValueCall {
    SetNumber,
    SetBool,
    Number,
    Bool,
}

impl ValueCall {
    /// The call named `name` (one of [`VALUE_CALLS`]).
    pub(crate) fn of(name: &str) -> Option<Self> {
        let [set_number, set_bool, number, flag] = VALUE_CALLS;
        Some(match name {
            n if n == set_number => Self::SetNumber,
            n if n == set_bool => Self::SetBool,
            n if n == number => Self::Number,
            n if n == flag => Self::Bool,
            _ => return None,
        })
    }

    /// The answer of this call of the value `name` with `args`; a write waits in `writes`.
    ///
    /// # Errors
    /// `Internal` for arguments the compiler would not have given.
    pub(crate) fn answer(
        self,
        values: Option<&dyn GameValues>,
        writes: &mut ValueWrites,
        name: &str,
        args: &[atlas_lang::Value],
    ) -> atlas_core::Result<atlas_lang::Value> {
        use atlas_lang::Value as V;
        Ok(match (self, args) {
            (Self::Number, []) => V::F64(read_number(values, name)),
            (Self::Bool, []) => V::Bool(read_flag(values, name)),
            (Self::SetNumber, [V::F64(n)]) => {
                V::Bool(writes.set(values, name, GameValue::Number(*n)))
            }
            (Self::SetBool, [V::Bool(b)]) => V::Bool(writes.set(values, name, GameValue::Bool(*b))),
            _ => {
                let what = "a value call has the wrong arguments".to_owned();
                return Err(atlas_core::AtlasError::Internal(what));
            }
        })
    }
}

/// The writes of one call, waiting until it ends well.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ValueWrites {
    writes: Vec<(String, GameValue)>,
}

impl ValueWrites {
    /// Takes the write of `value` to `name` when the rules allow it (see the module); returns
    /// whether it was taken.
    pub fn set(&mut self, values: Option<&dyn GameValues>, name: &str, value: GameValue) -> bool {
        let Some(values) = values else {
            return false;
        };
        if !value_name_ok(name) || !value.is_valid() {
            return false;
        }
        let known = |n: &str| values.value(n).is_some();
        let new = |n: &str, before: &[(String, GameValue)]| {
            !known(n) && !before.iter().any(|(b, _)| b == n)
        };
        if new(name, &self.writes) {
            let added = (0..self.writes.len())
                .filter(|&i| new(&self.writes[i].0, &self.writes[..i]))
                .count();
            if values.count() + added >= MAX_VALUES {
                return false;
            }
        }
        self.writes.push((name.to_owned(), value));
        true
    }

    /// Forgets the writes of the last call (one that failed sends none).
    pub fn clear(&mut self) {
        self.writes.clear();
    }

    /// Sends the writes of a call that ended well to `values`, if it took any.
    pub fn send(&mut self, values: Option<&dyn GameValues>) {
        if let (Some(values), false) = (values, self.writes.is_empty()) {
            values.send(std::mem::take(&mut self.writes));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{value_name_ok, GameValue, MAX_VALUE_NAME};

    #[test]
    #[expect(clippy::float_cmp, reason = "the values are exact")]
    fn a_value_answers_its_own_kind_and_the_default_for_the_other() {
        assert_eq!(GameValue::Number(2.5).number(), 2.5);
        assert!(!GameValue::Number(1.0).flag());
        assert_eq!(GameValue::Bool(true).number(), 0.0);
        assert!(GameValue::Bool(true).flag());
        assert!(!GameValue::Bool(false).flag());
        assert!(GameValue::Number(f64::MAX).is_valid());
        assert!(!GameValue::Number(f64::NAN).is_valid());
        assert!(!GameValue::Number(f64::NEG_INFINITY).is_valid());
        assert!(value_name_ok(&"x".repeat(MAX_VALUE_NAME)));
        assert!(!value_name_ok(&"x".repeat(MAX_VALUE_NAME + 1)));
    }
}
