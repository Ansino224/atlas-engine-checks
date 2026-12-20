//! Field access resolved at link time (audit 2026-11-28 O8): each component field a script
//! reads or writes is one entry found when the script loads, writes wait in a small list by
//! that entry, and one machine runs every entity of a tick. A property test checks the results
//! against the same arithmetic done in Rust.

use proptest::prelude::*;

use super::{get, load, mover, run, Mover, Tag};
use atlas_ecs::World;

#[test]
fn field_accessor_resolved_at_link() {
    let system = load(
        "void tick(const Tag& t, Mover& m) {
            m.offset.x += m.speed;
            m.offset.x += 1.0;
            m.count = int(t.level) + m.count;
        }",
    );
    // One entry per field, whatever the number of calls: parameter order, then path order.
    assert_eq!(
        system.fields(),
        [
            ("Tag", "level"),
            ("Mover", "count"),
            ("Mover", "offset.x"),
            ("Mover", "speed"),
        ]
    );
    let mut world = World::new();
    let e = world.spawn((mover(2.0, 1.0, 5), Tag { level: 3 })).unwrap();
    let mut system = system;
    assert!(run(&mut system, &mut world).is_empty());
    let m = get(&world, e);
    assert_eq!((m.offset.x, m.count), (4.0, 8));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// Over any entities and ticks, a script that reads back what it wrote in the same call
    /// gives what the same steps give in Rust, entity by entity.
    #[test]
    fn pending_writes_and_one_machine_match_the_plain_arithmetic(
        counts in prop::collection::vec(-20_i32..20, 1..6),
        ticks in 1_usize..4,
    ) {
        let mut system = load(
            "void tick(Mover& m) {
                m.count += 3;
                m.count = m.count * 2;
                if (m.count > 10) { m.speed = m.speed + 1.0; }
            }",
        );
        let mut world = World::new();
        let entities: Vec<_> = counts
            .iter()
            .map(|&c| world.spawn((mover(0.0, 0.0, c),)).unwrap())
            .collect();
        for _ in 0..ticks {
            prop_assert!(run(&mut system, &mut world).is_empty());
        }
        for (&start, &e) in counts.iter().zip(&entities) {
            let (mut count, mut speed) = (start, 0.0_f64);
            for _ in 0..ticks {
                count = (count + 3) * 2;
                if count > 10 {
                    speed += 1.0;
                }
            }
            let m: Mover = get(&world, e);
            prop_assert_eq!((m.count, m.speed), (count, speed));
        }
    }
}
