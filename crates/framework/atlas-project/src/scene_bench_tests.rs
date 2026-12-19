//! Numbers for the M4b commands (run with `cargo test --release -p atlas-project bench -- --ignored --nocapture`).
//! No gate: they print what a machine measures.

use std::fmt::Write;
use std::time::Instant;

use atlas_reflect::Value;

use crate::scene_rig::{text, Rig};

fn big_scene(n: usize) -> String {
    let mut out = String::from(
        "//! atlas scene 1\n{\n  entities: [\n    { id: \"ent_root0\", name: \"Root\" },\n",
    );
    for i in 1..n {
        let _ = writeln!(out, "    {{ id: \"ent_{i:05}\", name: \"Part {i}\" }},");
    }
    out.push_str("  ],\n  relations: [\n");
    for i in 1..n {
        let _ = writeln!(
            out,
            "    {{ kind: \"parent\", from: \"ent_{i:05}\", to: \"ent_root0\" }},"
        );
    }
    out.push_str("  ],\n}\n");
    out
}

#[test]
#[ignore = "benchmark"]
fn bench_duplicate_a_1000_entity_subtree() {
    let mut rig = Rig::with_scene(&big_scene(1000));
    let start = Instant::now();
    rig.run("scene.entity.duplicate", &[("id", text("ent_root0"))])
        .unwrap();
    eprintln!("duplicate 1000 entities: {:?}", start.elapsed());
    let copy = match rig.run("scene.find", &[("name", text("Root (2)"))]) {
        Ok(found) => crate::scene_rig::texts_of_ids(&found.value),
        Err(error) => panic!("{error}"),
    };
    let start = Instant::now();
    rig.run("scene.entity.delete", &[("id", text(&copy[0]))])
        .unwrap();
    eprintln!("delete the 1000-entity copy: {:?}", start.elapsed());
}

#[test]
#[ignore = "benchmark"]
fn bench_changes_with_a_10000_record_log_and_find_after_1000_edits() {
    let mut rig = Rig::new();
    for n in 0..10_000 {
        let name = format!("N{n}");
        rig.run(
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text(&name))],
        )
        .unwrap();
    }
    let start = Instant::now();
    let all = rig
        .run(
            "scene.changes",
            &[("since", Value::Int(0)), ("limit", Value::Int(1000))],
        )
        .unwrap();
    eprintln!(
        "scene.changes since 0 (page of 1000) over 10000 records: {:?}",
        start.elapsed()
    );
    assert!(matches!(
        all.value.field("truncated"),
        Some(Value::Bool(true))
    ));
    let start = Instant::now();
    rig.run("scene.changes", &[("since", Value::Int(9990))])
        .unwrap();
    eprintln!("scene.changes since 9990: {:?}", start.elapsed());
    let mut rig = Rig::new();
    for n in 0..1000 {
        rig.run("scene.entity.create", &[("name", text(&format!("E{n}")))])
            .unwrap();
    }
    let start = Instant::now();
    rig.run("scene.find", &[("name", text("E99"))]).unwrap();
    eprintln!(
        "scene.find after 1000 edits (1002 entities): {:?}",
        start.elapsed()
    );
}
