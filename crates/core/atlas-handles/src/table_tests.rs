//! Tests of `table`.

use std::collections::HashMap;

use proptest::prelude::*;

use super::HandleTable;
use crate::Handle;

#[test]
fn create_get_and_remove_round_trip() {
    let mut table = HandleTable::new("t");
    let a = table.create(10);
    let b = table.create(20);
    assert_eq!((table.get(a), table.get(b)), (Some(&10), Some(&20)));
    *table.get_mut(a).unwrap() += 1;
    assert_eq!(table.remove(a).unwrap(), 11);
    assert_eq!(table.len(), 1);
    assert!(table.contains(b) && !table.contains(a));
}

#[test]
fn a_stale_handle_is_rejected_everywhere() {
    let mut table = HandleTable::new("t");
    let a = table.create(1);
    table.remove(a).unwrap();
    assert_eq!(table.get(a), None);
    assert!(table.get_mut(a).is_none());
    assert!(!table.contains(a));
    let error = table.remove(a).unwrap_err().to_string();
    assert!(
        error.contains("HANDLE-0001") && error.contains("`t`"),
        "{error}"
    );
    assert!(table.release(a).is_err());
    assert!(table.insert(a, 5).is_err());
}

#[test]
fn reusing_a_slot_bumps_the_generation_and_keeps_old_handles_dead() {
    let mut table = HandleTable::new("t");
    let a = table.create("a");
    table.remove(a).unwrap();
    let b = table.create("b");
    assert_eq!(a.index(), b.index());
    assert_eq!(b.generation(), a.generation() + 1);
    assert_eq!(
        table.get(a),
        None,
        "the old handle must not reach the new object"
    );
    assert_eq!(table.get(b), Some(&"b"));
}

#[test]
fn the_most_recently_freed_slot_is_reused_first() {
    let mut table = HandleTable::new("t");
    let (a, b, c) = (table.create(0), table.create(1), table.create(2));
    table.remove(a).unwrap();
    table.remove(c).unwrap();
    table.remove(b).unwrap();
    let order: Vec<u32> = (0..3).map(|_| table.create(9).index()).collect();
    assert_eq!(order, [b.index(), c.index(), a.index()]);
}

#[test]
fn a_reserved_handle_has_no_value_until_inserted() {
    let mut table: HandleTable<&str> = HandleTable::new("t");
    let h = table.reserve();
    assert_eq!(
        (table.get(h), table.len(), table.reserved_len()),
        (None, 0, 1)
    );
    assert!(
        table.remove(h).is_err(),
        "a reserved slot is released, not removed"
    );
    table.insert(h, "now").unwrap();
    assert_eq!(
        (table.get(h), table.len(), table.reserved_len()),
        (Some(&"now"), 1, 0)
    );
    let again = table.insert(h, "twice").unwrap_err().to_string();
    assert!(again.contains("HANDLE-0002"), "{again}");
}

#[test]
fn releasing_a_reserved_handle_frees_the_slot() {
    let mut table: HandleTable<u8> = HandleTable::new("t");
    let h = table.reserve();
    table.release(h).unwrap();
    assert_eq!(table.reserved_len(), 0);
    assert!(table.release(h).is_err(), "releasing twice is an error");
    assert!(table.insert(h, 1).is_err(), "the released handle is stale");
    table.finish().unwrap();
}

#[test]
fn finish_reports_what_leaked_with_the_table_label() {
    let mut table = HandleTable::new("meshes");
    let _kept = table.create(1);
    let _pending = table.reserve();
    let report = table.leak_report();
    assert_eq!(
        (report.live, report.reserved, report.is_clean()),
        (1, 1, false)
    );
    let error = table.finish().unwrap_err().to_string();
    assert!(
        error.contains("HANDLE-0003") && error.contains("meshes") && error.contains("1 live"),
        "{error}"
    );
    assert!(HandleTable::<u8>::new("empty").finish().is_ok());
}

#[test]
fn a_reserved_handle_alone_counts_as_a_leak() {
    let mut table: HandleTable<u8> = HandleTable::new("only_reserved");
    let _pending = table.reserve();
    assert!(!table.leak_report().is_clean());
    let error = table.finish().unwrap_err().to_string();
    assert!(
        error.contains("0 live") && error.contains("1 reserved"),
        "{error}"
    );
}

#[test]
fn iteration_is_in_slot_order() {
    let mut table = HandleTable::new("t");
    let handles: Vec<_> = (0..5).map(|i| table.create(i)).collect();
    table.remove(handles[1]).unwrap();
    table.remove(handles[3]).unwrap();
    let seen: Vec<_> = table.iter().map(|(h, v)| (h.index(), *v)).collect();
    assert_eq!(seen, [(0, 0), (2, 2), (4, 4)]);
}

#[test]
fn an_exhausted_generation_retires_the_slot_instead_of_wrapping() {
    let mut table = HandleTable::new("t");
    let first = table.create(1);
    table.set_generation_for_test(first.index(), u32::MAX);
    let last_chance = Handle::new(first.index(), u32::MAX);
    assert_eq!(table.remove(last_chance).unwrap(), 1);
    let next = table.create(2);
    assert_ne!(
        next.index(),
        first.index(),
        "the retired slot is not reused"
    );
    assert_eq!(table.get(last_chance), None);
    assert_eq!(table.get(next), Some(&2));
}

#[test]
fn handles_round_trip_through_bits_and_foreign_handles_are_rejected() {
    let mut table = HandleTable::new("t");
    let h = table.create(7);
    assert_eq!(Handle::<i32>::from_bits(h.to_bits()), h);
    let foreign = Handle::<i32>::from_bits(0xFFFF_FFFF_0000_0100);
    assert_eq!(table.get(foreign), None);
    assert!(table.remove(foreign).is_err());
    assert!(format!("{h:?}").starts_with("Handle("));
}

#[test]
fn is_empty_follows_the_live_count() {
    let mut table = HandleTable::new("t");
    assert!(table.is_empty());
    let a = table.create(1);
    assert!(!table.is_empty());
    table.remove(a).unwrap();
    assert!(table.is_empty());
}

#[test]
fn an_old_handle_cannot_reach_the_new_value_in_a_reused_slot() {
    let mut table = HandleTable::new("t");
    let old = table.create(1);
    table.remove(old).unwrap();
    let new = table.create(2);
    assert_eq!(old.index(), new.index());
    assert!(
        table.get_mut(old).is_none(),
        "get_mut reached through a stale generation"
    );
    assert_eq!(table.get(old), None);
    assert_eq!(table.get(new), Some(&2));
}

#[test]
fn release_only_accepts_a_reserved_slot_of_the_same_generation() {
    let mut table = HandleTable::new("t");
    // An occupied slot with the right generation is not releasable.
    let occupied = table.create(1);
    assert!(table.release(occupied).is_err());
    assert_eq!(table.get(occupied), Some(&1));
    // A reserved slot with the wrong generation is not releasable either.
    let reserved = table.reserve();
    let wrong = Handle::<i32>::from_bits(reserved.to_bits() + (1 << 32));
    assert!(table.release(wrong).is_err());
    assert_eq!(table.reserved_len(), 1);
    table.release(reserved).unwrap();
    assert_eq!(table.reserved_len(), 0);
}

#[derive(Clone, Debug)]
enum Op {
    Create(i64),
    Reserve,
    Insert(usize, i64),
    Remove(usize),
    Release(usize),
}

fn ops() -> impl Strategy<Value = Vec<Op>> {
    proptest::collection::vec(
        prop_oneof![
            any::<i64>().prop_map(Op::Create),
            Just(Op::Reserve),
            (any::<usize>(), any::<i64>()).prop_map(|(i, v)| Op::Insert(i, v)),
            any::<usize>().prop_map(Op::Remove),
            any::<usize>().prop_map(Op::Release),
        ],
        0..200,
    )
}

proptest! {
    /// The table agrees with a naive model, and a handle that died never comes back.
    #[test]
    fn the_table_matches_a_naive_model(ops in ops()) {
        let mut table: HandleTable<i64> = HandleTable::new("model");
        let mut live: HashMap<u64, i64> = HashMap::new();
        let mut reserved: Vec<Handle<i64>> = Vec::new();
        let mut all: Vec<Handle<i64>> = Vec::new();
        let mut dead: Vec<Handle<i64>> = Vec::new();
        for op in ops {
            match op {
                Op::Create(v) => {
                    let h = table.create(v);
                    live.insert(h.to_bits(), v);
                    all.push(h);
                }
                Op::Reserve => {
                    let h = table.reserve();
                    reserved.push(h);
                    all.push(h);
                }
                Op::Insert(i, v) if !reserved.is_empty() => {
                    let h = reserved.remove(i % reserved.len());
                    table.insert(h, v).unwrap();
                    live.insert(h.to_bits(), v);
                }
                Op::Remove(i) if !all.is_empty() => {
                    let h = all[i % all.len()];
                    let expected = live.remove(&h.to_bits());
                    match table.remove(h) {
                        Ok(v) => { prop_assert_eq!(Some(v), expected); dead.push(h); }
                        Err(_) => prop_assert!(expected.is_none()),
                    }
                }
                Op::Release(i) if !reserved.is_empty() => {
                    let h = reserved.remove(i % reserved.len());
                    table.release(h).unwrap();
                    dead.push(h);
                }
                _ => {}
            }
            prop_assert_eq!(table.len(), live.len());
            prop_assert_eq!(table.reserved_len(), reserved.len());
        }
        for h in &dead {
            prop_assert!(table.get(*h).is_none(), "a released handle came back: {:?}", h);
        }
        for (bits, v) in &live {
            prop_assert_eq!(table.get(Handle::from_bits(*bits)), Some(v));
        }
    }
}
