//! What a table costs when keys come and go (L-script-lua-21).
//!
//! A new key in a table with no free place makes Lua count all its keys and build it again, in
//! one instruction. While a table only grows that is little for each key, as it doubles. But one
//! that is full to its last place is built again for each key that takes the place of another.
//!
//! So a table that lost a key and gets one is counted here, by the rules of Lua's `rehash`: its
//! list part is the largest power of two of which more than half is in use, and its other keys
//! have the next power of two of places. The model builds the table again no later than Lua may,
//! and never asks where a key lies, which follows the hash seed: a call pays the same on every
//! run.
//!
//! Why Lua builds a table at most twice for each time it is paid here: `room` and `list` never
//! are more than what a table built now would have, so after Lua built one, it has at least that
//! room, and every key that takes a place there takes one here.

use std::sync::Arc;

use mlua::{AnyUserData, Lua, Table, Value};

use crate::sandbox::Budget;

/// Powers of two that a list may have as its length.
const POWERS: usize = 32; // fixed: Lua's MAXABITS and one

/// The keys of a table, and the room it has at least.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Keys {
    count: u64,
    /// The whole numbers above `2^(i - 1)` and up to `2^i`.
    slices: [u64; POWERS],
    /// The list part holds the keys up to this.
    list: u64,
    /// The keys that the other part takes before it may be full.
    room: u64,
}

/// The slice of a key that can be in a list.
fn slice(key: &Value) -> Option<(u64, usize)> {
    let key = match key {
        Value::Integer(key) => u64::try_from(*key).ok()?,
        // Lua keeps a float that is whole as an integer. No list holds one too large for an i64.
        Value::Number(key) if key.fract() == 0.0 && *key >= 1.0 => *key as u64,
        _ => return None,
    };
    let power = key.checked_next_power_of_two()?.trailing_zeros() as usize;
    (key > 0 && power < POWERS).then_some((key, power))
}

impl Keys {
    fn count(&mut self, key: &Value) {
        self.count += 1;
        if let Some(n) = slice(key).and_then(|(_, at)| self.slices.get_mut(at)) {
            *n += 1;
        }
    }

    /// The length of the list part and the places of the other, were the table built now, and
    /// how many of those are free.
    fn built(&self) -> (u64, u64, u64) {
        let (mut list, mut in_list, mut sum) = (0, 0, 0);
        for (at, n) in self.slices.iter().enumerate() {
            sum += n;
            if sum > (1 << at) / 2 {
                (list, in_list) = (1 << at, sum);
            }
        }
        let others = self.count - in_list;
        let places = match others {
            0 => 0,
            n => n.next_power_of_two(),
        };
        (list, places, places - others)
    }

    /// Keeps `list` and `room` no more than those of a table built now.
    fn lower(&mut self) {
        let (list, _, free) = self.built();
        self.list = self.list.min(list);
        self.room = self.room.min(free);
    }

    /// The key is new in the table; the places Lua may go through to build it again.
    fn came(&mut self, key: &Value) -> u64 {
        self.count(key);
        let mut places = 0;
        if slice(key).is_none_or(|(key, _)| key > self.list) {
            if self.room == 0 {
                let (list, others, free) = self.built();
                (self.list, self.room) = (list, free);
                places = list + others;
            } else {
                self.room -= 1;
            }
        }
        self.lower();
        places
    }

    /// The key is no more in the table.
    fn went(&mut self, key: &Value) {
        self.count = self.count.saturating_sub(1);
        if let Some(n) = slice(key).and_then(|(_, at)| self.slices.get_mut(at)) {
            *n = n.saturating_sub(1);
        }
        self.lower();
    }
}

/// The functions of the sandbox that keep the keys of a table: `tally(t)` counts them, `came`
/// and `went` tell it of one; and `meta(t)`, its metatable whatever that says in `__metatable`.
pub(crate) fn install(lua: &Lua, budget: &Arc<Budget>) -> mlua::Result<Table> {
    let out = lua.create_table()?;
    let paying = Arc::clone(budget);
    out.raw_set(
        "tally",
        lua.create_function(move |lua, table: Table| {
            let mut keys = Keys::default();
            table.for_each(|key: Value, _: Value| {
                keys.count(&key);
                Ok(())
            })?;
            // What Lua itself has free is not known here, so nothing is.
            paying.charge(keys.count)?;
            lua.create_any_userdata(keys)
        })?,
    )?;
    let paying = Arc::clone(budget);
    out.raw_set(
        "came",
        lua.create_function(move |_, (keys, key): (AnyUserData, Value)| {
            paying.charge(keys.borrow_mut::<Keys>()?.came(&key))
        })?,
    )?;
    out.raw_set(
        "went",
        lua.create_function(|_, (keys, key): (AnyUserData, Value)| {
            keys.borrow_mut::<Keys>()?.went(&key);
            Ok(())
        })?,
    )?;
    out.raw_set(
        "meta",
        lua.create_function(|_, table: Table| Ok(table.metatable()))?,
    )?;
    Ok(out)
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
