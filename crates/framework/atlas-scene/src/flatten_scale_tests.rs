//! Flattening at scale: the work grows with the scene (one lookup table per expansion, not a
//! search per relation endpoint, mark or override), and the tables are the ones the linear
//! searches gave, pinned as digests of reference scenes.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use atlas_math::fnv1a64;

use crate::flatten_tests::{library, read, run, DOOR};
use crate::{flatten, Flat, FlattenLimits};

/// A document of `n` entities of its own, a `parent` relation from four entities out of five to
/// an earlier one, and a locked mark on one entity out of ten.
fn own_scene(n: usize) -> String {
    let mut text = String::from("{ entities: [\n");
    for i in 0..n {
        let _ = writeln!(text, "{{ id: \"ent_{i:06}\", hp: {} }},", i % 97);
    }
    text.push_str("], relations: [\n");
    for i in 1..n {
        if i % 5 != 0 {
            let _ = writeln!(
                text,
                "{{ kind: \"parent\", from: \"ent_{i:06}\", to: \"ent_{:06}\" }},",
                (i * 7) % i
            );
        }
    }
    text.push_str("], marks: [\n");
    for i in (0..n).step_by(10) {
        let _ = writeln!(
            text,
            "{{ entity: \"ent_{i:06}\", path: \"hp\", mark: \"locked\" }},"
        );
    }
    text.push_str("] }");
    text
}

/// A prefab of ten entities in a chain of `parent` relations, one field locked.
const CELL: &str = r#"{
  entities: [
    { id: "ent_a00000", hp: 0, name: "a" }, { id: "ent_a00001", hp: 1, name: "b" },
    { id: "ent_a00002", hp: 2 }, { id: "ent_a00003", hp: 3, stats: { armor: 1 } },
    { id: "ent_a00004", hp: 4 }, { id: "ent_a00005", hp: 5 }, { id: "ent_a00006", hp: 6 },
    { id: "ent_a00007", hp: 7 }, { id: "ent_a00008", hp: 8 }, { id: "ent_a00009", hp: 9, key: 1 },
  ],
  relations: [
    { kind: "parent", from: "ent_a00001", to: "ent_a00000" },
    { kind: "parent", from: "ent_a00002", to: "ent_a00001" },
    { kind: "parent", from: "ent_a00003", to: "ent_a00002" },
    { kind: "link", from: "ent_a00004", to: "ent_a00002" },
    { kind: "parent", from: "ent_a00009", to: "ent_a00000" },
  ],
  marks: [ { entity: "ent_a00009", path: "key", mark: "locked" } ],
}"#;

/// A prefab of two cells and a post, overriding into one of its cells by a chain.
const BLOCK: &str = r#"{
  entities: [ { id: "ent_post1", hp: 1 } ],
  instances: [
    { id: "ins_cell1", prefab: "cell" },
    { id: "ins_cell2", prefab: "cell", overrides: [
      { target: "ent_a00004", op: "set", path: "hp", value: 40 },
      { target: "ent_a00005", op: "remove" },
    ] },
    { id: "ins_door1", prefab: "door" },
  ],
  relations: [ { kind: "parent", from: "ins_cell1/ent_a00000", to: "ent_post1" } ],
}"#;

/// A document of `n` instances, cells and blocks in turn, with sets, a replace, an unset and
/// removes, and relations of its own between entities of its instances.
fn instanced_scene(n: usize) -> String {
    let mut text = String::from("{ entities: [ { id: \"ent_root1\", hp: 0 } ], instances: [\n");
    for i in 0..n {
        if i % 2 == 0 {
            let _ = writeln!(
                text,
                "{{ id: \"ins_{i:06}\", prefab: \"cell\", overrides: [ \
                 {{ target: \"ent_a00001\", op: \"set\", path: \"hp\", value: {i} }}, \
                 {{ target: \"ent_a00003\", op: \"replace\", path: \"stats\", value: {{ weight: 2 }} }}, \
                 {{ target: \"ent_a00006\", op: \"set\", path: \"hp\", value: 60 }}, \
                 {{ target: \"ent_a00006\", op: \"unset\", path: \"hp\" }}, \
                 {{ target: \"ent_a00002\", op: \"remove\" }} ] }},"
            );
        } else {
            let _ = writeln!(
                text,
                "{{ id: \"ins_{i:06}\", prefab: \"block\", overrides: [ \
                 {{ target: \"ins_cell1/ent_a00007\", op: \"set\", path: \"hp\", value: {i} }}, \
                 {{ target: \"ins_cell2/ent_a00008\", op: \"remove\" }}, \
                 {{ target: \"ins_door1\", op: \"remove\" }} ] }},"
            );
        }
    }
    text.push_str("], relations: [\n");
    for i in 1..n {
        if i % 2 == 0 {
            let _ = writeln!(
                text,
                "{{ kind: \"parent\", from: \"ins_{i:06}/ent_a00000\", to: \"ent_root1\" }},"
            );
        } else {
            let _ = writeln!(
                text,
                "{{ kind: \"parent\", from: \"ins_{i:06}/ent_post1\", to: \"ent_root1\" }},"
            );
        }
    }
    text.push_str("] }");
    text
}

fn flatten_own(n: usize) -> Flat {
    flatten(
        &read(&own_scene(n)),
        &library(&[]),
        &FlattenLimits::default(),
    )
    .unwrap()
}

fn flatten_instanced(n: usize) -> Flat {
    run(
        &instanced_scene(n),
        &[("cell", CELL), ("block", BLOCK), ("door", DOOR)],
    )
    .unwrap()
}

/// A digest of everything the table holds, in order.
fn digest(flat: &Flat) -> u64 {
    fnv1a64(format!("{flat:?}").as_bytes())
}

/// How many times slower `large` is than `small`: the fastest of seven runs of each, taken in
/// turn so a busy machine slows both sides alike (a timing ratio under load was flaky, 2026-12-05).
fn slowdown(small: impl Fn(), large: impl Fn()) -> (Duration, Duration, f64) {
    let time = |f: &dyn Fn()| {
        let started = Instant::now();
        f();
        started.elapsed()
    };
    let (mut a, mut b) = (Duration::MAX, Duration::MAX);
    for _ in 0..7 {
        a = a.min(time(&small));
        b = b.min(time(&large));
    }
    (a, b, b.as_secs_f64() / a.as_secs_f64().max(1e-9))
}

#[test]
fn flatten_is_linear_in_own_relations() {
    let (small, large) = (1_000, 10_000);
    let scenes = [read(&own_scene(small)), read(&own_scene(large))];
    let lib = library(&[]);
    let run = |at: usize| {
        let flat = flatten(&scenes[at], &lib, &FlattenLimits::default()).unwrap();
        assert!(flat.relations.len() > flat.entities.len() / 2);
    };
    let (a, b, ratio) = slowdown(|| run(0), || run(1));
    // Ten times the entities: linear is about 10x; the old search per endpoint was about 80x.
    assert!(ratio < 25.0, "{a:?} -> {b:?}: {ratio:.1}x");
}

#[test]
fn flatten_with_instances_is_linear_in_instances() {
    let (small, large) = (200, 2_000);
    let scenes = [read(&instanced_scene(small)), read(&instanced_scene(large))];
    let lib = library(&[("cell", CELL), ("block", BLOCK), ("door", DOOR)]);
    let run = |at: usize| {
        flatten(&scenes[at], &lib, &FlattenLimits::default()).unwrap();
    };
    let (a, b, ratio) = slowdown(|| run(0), || run(1));
    assert!(ratio < 25.0, "{a:?} -> {b:?}: {ratio:.1}x");
}

#[test]
fn flatten_result_unchanged_against_reference_scenes() {
    // Digests of the tables the linear searches gave (before AP-21), for scenes that use every
    // lookup: own relations and marks, overrides of every kind, chains, and removed instances.
    let own = flatten_own(2_000);
    assert_eq!(own.entities.len(), 2_000);
    assert_eq!(own.relations.len(), 1_600);
    let instanced = flatten_instanced(300);
    assert!(!instanced.dropped_relations.is_empty());
    let got = [digest(&own), digest(&instanced)];
    assert_eq!(
        got,
        [0x13fd_ab72_7d7c_67d4, 0x5270_6f76_d324_fd40],
        "{got:#x?}"
    );
}

#[test]
fn a_remove_over_several_locked_entities_names_the_first_in_file_order() {
    let locked = r#"{
      entities: [ { id: "ent_bbbbb", hp: 1 }, { id: "ent_ccccc", hp: 3 }, { id: "ent_aaaaa", hp: 2 } ],
      marks: [
        { entity: "ent_bbbbb", path: "hp", mark: "locked" },
        { entity: "ent_ccccc", path: "hp", mark: "locked" },
        { entity: "ent_aaaaa", path: "hp", mark: "locked" },
      ],
    }"#;
    let scene = r#"{ instances: [ { id: "ins_host1", prefab: "host" } ] }"#;
    let host = r#"{ instances: [ { id: "ins_lock1", prefab: "locked" } ] }"#;
    let removing = scene.replace(
        "prefab: \"host\" }",
        "prefab: \"host\", overrides: [ { target: \"ins_lock1\", op: \"remove\" } ] }",
    );
    let message = run(&removing, &[("locked", locked), ("host", host)])
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    // The rows are checked in file order, not in key order or its reverse.
    assert!(message.contains("locked ent_bbbbb.hp"), "{message}");
}
