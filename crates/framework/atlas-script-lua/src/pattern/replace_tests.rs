//! Tests of the text a `gsub` builds: the room it has is exact, and garbage does not take it.

use mlua::Lua;

use super::Built;
use crate::sandbox::Budget;

#[test]
fn a_text_takes_all_the_room_and_no_more() {
    let lua = Lua::new();
    lua.gc_collect().unwrap();
    lua.gc_collect().unwrap();
    lua.gc_stop();
    let budget = Budget::new(u64::MAX);
    let built = |memory| Built {
        text: Vec::new(),
        unpaid: 0,
        lua: &lua,
        budget: &budget,
        memory,
        room: 0,
    };
    let used = lua.used_memory();
    let mut out = built(used + 10);
    out.push(&[1; 10]).unwrap();
    assert_eq!(budget.used(), 0, "there was room without a collection");
    // Garbage of 100 000 bytes is collected when the room is short, and only then.
    lua.create_string(vec![2; 100_000]).unwrap();
    out.push(&[]).unwrap();
    assert_eq!(budget.used(), 0);
    let mut out = built(used + 10);
    out.push(&[1; 10]).unwrap();
    assert!(budget.used() >= 100_000 / 16, "the collection is paid");
    assert!(crate::sandbox::is_memory(&out.push(&[1]).unwrap_err()));
    assert_eq!(out.text, [1; 10]);
}
