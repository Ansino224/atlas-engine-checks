//! The keys of a table against a table of Lua: what is paid is never less than what Lua built.

use std::collections::BTreeSet;

use mlua::{Lua, Value};
use proptest::prelude::*;

use super::{slice, Keys};

fn int(key: i64) -> Value {
    Value::Integer(key)
}

fn keys(of: impl IntoIterator<Item = i64>) -> Keys {
    let mut keys = Keys::default();
    of.into_iter().for_each(|key| keys.count(&int(key)));
    keys
}

#[test]
fn a_key_of_a_list_is_in_the_slice_of_its_power() {
    for (key, want) in [
        (int(1), Some((1, 0))),
        (int(2), Some((2, 1))),
        (int(3), Some((3, 2))),
        (int(4), Some((4, 2))),
        (int(5), Some((5, 3))),
        (int(1 << 31), Some((1 << 31, 31))),
        (int((1 << 31) + 1), None),
        (int(i64::MAX), None),
        (int(0), None),
        (int(-1), None),
        (Value::Number(3.0), Some((3, 2))),
        (Value::Number(0.0), None),
        (Value::Number(2.5), None),
        (Value::Number(f64::INFINITY), None),
        (Value::Boolean(true), None),
    ] {
        assert_eq!(slice(&key), want, "{key:?}");
    }
}

#[test]
fn a_table_is_built_as_lua_builds_it() {
    // The list, the places of the rest, and the free ones.
    assert_eq!(keys([]).built(), (0, 0, 0));
    assert_eq!(keys([1]).built(), (1, 0, 0));
    assert_eq!(keys(1..=3).built(), (4, 0, 0));
    assert_eq!(keys(1..=5).built(), (8, 0, 0));
    // Just half of 8 is no list of 8.
    assert_eq!(keys([1, 2, 5, 6]).built(), (2, 2, 0));
    assert_eq!(keys([1, 2, 3, 5, 6]).built(), (8, 0, 0));
    assert_eq!(keys((1..=4).chain([100, 200, 300])).built(), (4, 4, 1));
    assert_eq!(keys(-4..=0).built(), (0, 8, 3));
}

#[test]
fn a_full_table_pays_for_each_swap_and_one_with_room_does_not() {
    let mut full = keys((0..64).map(|i| -i));
    for i in 64..80 {
        full.went(&int(64 - i));
        assert_eq!(full.came(&int(-i)), 64, "{i}");
    }
    // 48 keys of 64 places: built again once for each 17.
    let mut roomy = keys((0..48).map(|i| -i));
    let paid: Vec<u64> = (48..99)
        .map(|i| {
            roomy.went(&int(48 - i));
            roomy.came(&int(-i))
        })
        .collect();
    let built: Vec<usize> = (0..paid.len()).filter(|i| paid[*i] > 0).collect();
    assert_eq!(built, [0, 17, 34]);
    assert_eq!(paid[17], 64);
}

#[test]
fn a_list_takes_and_gives_its_last_for_nothing() {
    let mut list = keys(1..=100);
    assert_eq!(list.came(&int(101)), 128);
    for _ in 0..10 {
        list.went(&int(101));
        assert_eq!(list.came(&int(101)), 0);
    }
    // The last place of the list part is one of it.
    let mut whole = keys(1..=127);
    assert_eq!(whole.came(&int(128)), 128);
    whole.went(&int(128));
    assert_eq!(whole.came(&int(128)), 0);
    // What is no longer a list has no places for one.
    for key in 65..=101 {
        list.went(&int(key));
    }
    assert_eq!(list.came(&int(200)), 65);
}

/// A table of Lua, as `ltable.c` keeps it: the worst it can do, as each new key finds its own
/// place taken.
#[derive(Default)]
struct Real {
    keys: BTreeSet<i64>,
    list: u64,
    free: u64,
    /// Keys with a node, there or gone.
    nodes: BTreeSet<i64>,
}

impl Real {
    /// Puts `key` in; the places it went through to build itself again.
    fn put(&mut self, key: i64) -> u64 {
        self.keys.insert(key);
        let in_list = u64::try_from(key).is_ok_and(|key| (1..=self.list).contains(&key));
        if in_list || self.nodes.contains(&key) {
            return 0;
        }
        if self.free > 0 {
            self.free -= 1;
            self.nodes.insert(key);
            return 0;
        }
        let (list, places, free) = keys(self.keys.iter().copied()).built();
        (self.list, self.free) = (list, free);
        self.nodes = self.keys.clone();
        self.nodes
            .retain(|key| u64::try_from(*key).map_or(true, |key| !(1..=list).contains(&key)));
        list + places
    }
}

proptest! {
    #[test]
    fn lua_builds_no_more_than_what_is_paid(
        first in prop::collection::btree_set(-40_i64..80, 0..80),
        spent in 0_u64..64,
        changes in prop::collection::vec((any::<bool>(), -40_i64..80), 1..400),
    ) {
        let mut real = Real::default();
        for key in &first {
            real.put(*key);
        }
        // Lua may have less room than a table built now.
        real.free = real.free.saturating_sub(spent);
        let mut model = keys(first);
        let (mut builds, mut payments) = (0, 0);
        for (put, key) in changes {
            if put && !real.keys.contains(&key) {
                payments += u64::from(model.came(&int(key)) > 0);
                builds += u64::from(real.put(key) > 0);
            } else if !put && real.keys.remove(&key) {
                model.went(&int(key));
            }
            prop_assert!(builds <= 2 * payments + 1, "{builds} builds, {payments} payments");
            let (list, _, free) = model.built();
            prop_assert!(model.list <= list && model.room <= free);
            prop_assert_eq!(model.count, real.keys.len() as u64);
        }
    }
}

/// The collector marks the key of an emptied place, even of a text that is in use; when the key
/// came back, `next` took the old place for the new, so `pairs` began again and again, and so did
/// the look for a name that Lua makes for each error (L-script-lua-29).
#[test]
fn a_table_whose_keys_went_and_came_back_is_gone_through_once() {
    // The places follow the seed of the state.
    for _ in 0..200 {
        let turns: Vec<i64> = Lua::new()
            .load(
                "local t, turns = {}, {}
                t.a, t.b, t.c, t.d, t.e = 1, 2, 3, 4, 5
                for back = 1, 2 do -- the two places that are left: a full table is built again
                    t.c = nil collectgarbage() t.c = back
                    local n = 0
                    for _ in next, t do n = n + 1 if n > 100 then break end end
                    turns[back] = n
                end
                return turns",
            )
            .eval()
            .unwrap();
        assert_eq!(turns, [5; 2]);
    }
}
