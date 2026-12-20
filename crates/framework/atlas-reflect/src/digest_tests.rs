//! Tests of `digest`: every constant and the order of the operations are part of the world hash.

use super::{WordDigest, MIX};
use crate::{reflect, Reflect, TypeRegistry, Value, ValueSink};

/// The digest of one word from `seed`, written from the definition.
fn step(seed: u64, word: u64) -> u64 {
    let x = u128::from(seed ^ word) * u128::from(MIX);
    let low = u64::try_from(x & u128::from(u64::MAX)).unwrap();
    low ^ (low / (1 << 29))
}

fn of(seed: u64, write: impl FnOnce(&mut WordDigest)) -> u64 {
    let mut digest = WordDigest::new(seed);
    write(&mut digest);
    digest.finish()
}

#[test]
fn every_kind_of_value_writes_its_words() {
    assert_eq!(of(7, |_| {}), 7, "an empty digest is its seed");
    let one = |word: u64| step(7, word);
    assert_eq!(of(7, |d| d.word(5)), one(5));
    assert_eq!(of(7, ValueSink::null), one(0xA5A5_A5A5_5A5A_5A5A));
    assert_eq!(of(7, |d| d.bool(true)), one(1));
    assert_eq!(of(7, |d| d.bool(false)), one(0));
    assert_eq!(of(7, |d| d.int(-2)), one(u64::MAX - 1));
    assert_eq!(of(7, |d| d.uint(9)), one(9));
    assert_eq!(of(7, |d| d.float(1.0)), one(0x3ff0_0000_0000_0000));
    assert_eq!(of(7, |d| d.float(-0.0)), one(0));
    assert_eq!(of(7, |d| d.float(-f64::NAN)), one(0x7ff8_0000_0000_0000));
    assert_eq!(of(7, |d| d.begin_list(3)), one(3));
    // The shape of a struct is fixed by its type: it writes nothing.
    assert_eq!(of(7, |d| d.begin_struct(3)), 7);
    assert_eq!(of(7, |d| d.field_name("x")), 7);
    // A text: its length, then its bytes in little-endian words, the last one padded.
    let text = of(7, |d| d.str("abcdefghi"));
    let first = step(one(9), u64::from_le_bytes(*b"abcdefgh"));
    assert_eq!(text, step(first, u64::from(b'i')));
}

#[derive(Debug, Default, Clone)]
struct Tag {
    name: String,
    rank: Option<u8>,
}
reflect!(Tag {
    name: String,
    rank: Option<u8>
});

#[derive(Debug, Default, Clone)]
struct Mark {
    n: u8,
}
reflect!(Mark { n: u8 });

#[test]
fn the_digests_of_a_column_are_those_of_its_values_in_row_order() {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Tag>().unwrap();
    let mut world = atlas_ecs::World::new();
    let tags: Vec<Tag> = (0..5_u8)
        .map(|i| Tag {
            name: "x".repeat(i.into()),
            rank: (i > 2).then_some(i),
        })
        .collect();
    world
        .spawn_batch(tags.iter().map(|t| (t.clone(),)))
        .unwrap();
    // Leftovers of another column are cleared, not appended to.
    let mut out = vec![1, 2];
    registry.for_each_chunk(&world, |_, columns| columns[0].digests(3, &mut out));
    let expected: Vec<u64> = tags.iter().map(|t| of(3, |d| t.visit(d))).collect();
    assert_eq!(out, expected);
    let through_value: Vec<u64> = tags
        .iter()
        .map(|t| of(3, |d| Value::visit(&t.to_value(), d)))
        .collect();
    assert_eq!(out, through_value);
}

#[test]
fn every_chunk_is_in_exactly_one_part() {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Mark>().unwrap();
    let mut world = atlas_ecs::World::new();
    let rows = 4 * atlas_ecs::CHUNK_CAPACITY + 10;
    world
        .spawn_batch((0..rows).map(|_| (Mark { n: 1 },)))
        .unwrap();
    for parts in [1, 2, 3, 8] {
        let mut seen = Vec::new();
        let mut chunks = Vec::new();
        for part in 0..parts {
            let mut count = 0;
            registry.for_each_chunk_of_part(&world, part, parts, |entities, columns| {
                assert_eq!(columns.len(), 1);
                count += 1;
                seen.extend_from_slice(entities);
            });
            chunks.push(count);
        }
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), rows, "{parts} parts");
        let expected: Vec<usize> = (0..parts)
            .map(|part| (0..5).filter(|place| place % parts == part).count())
            .collect();
        assert_eq!(chunks, expected, "{parts} parts");
    }
    // No parts at all is the whole world.
    let mut all = 0;
    registry.for_each_chunk_of_part(&world, 0, 0, |entities, _| all += entities.len());
    assert_eq!(all, rows);
}

#[test]
fn a_chunk_says_whether_anything_in_it_is_disabled() {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Mark>().unwrap();
    let mut world = atlas_ecs::World::new();
    let entity = world.spawn((Mark { n: 1 },)).unwrap();
    let ask = |world: &atlas_ecs::World| {
        let mut answer = None;
        registry.for_each_chunk(world, |_, columns| {
            answer = Some(columns[0].chunk_has_disabled());
        });
        answer
    };
    assert_eq!(ask(&world), Some(false));
    assert!(world.set_enabled::<Mark>(entity, false));
    assert_eq!(ask(&world), Some(true));
}
