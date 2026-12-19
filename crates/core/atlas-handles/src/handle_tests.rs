//! Tests of `handle`.

use std::cmp::Ordering;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use super::Handle;

fn hash_of(handle: Handle<u8>) -> u64 {
    let mut hasher = DefaultHasher::new();
    handle.hash(&mut hasher);
    hasher.finish()
}

#[test]
fn the_bits_hold_the_generation_high_and_the_index_low() {
    let handle = Handle::<u8>::new(0x0000_0007, 0x0000_0003);
    assert_eq!(handle.to_bits(), 0x0000_0003_0000_0007);
    let full = Handle::<u8>::new(u32::MAX, u32::MAX);
    assert_eq!(full.to_bits(), u64::MAX);
}

#[test]
fn equal_handles_hash_alike_and_different_handles_do_not() {
    let a = Handle::<u8>::new(4, 1);
    assert_eq!(hash_of(a), hash_of(Handle::new(4, 1)));
    assert_ne!(hash_of(a), hash_of(Handle::new(4, 2)));
    assert_ne!(hash_of(a), hash_of(Handle::new(5, 1)));
}

#[test]
fn handles_order_by_index_then_generation() {
    let low = Handle::<u8>::new(1, 9);
    let high = Handle::<u8>::new(2, 0);
    assert_eq!(low.partial_cmp(&high), Some(Ordering::Less));
    assert_eq!(high.partial_cmp(&low), Some(Ordering::Greater));
    assert_eq!(low.partial_cmp(&low), Some(Ordering::Equal));
    assert!(Handle::<u8>::new(1, 1) < Handle::<u8>::new(1, 2));
}
