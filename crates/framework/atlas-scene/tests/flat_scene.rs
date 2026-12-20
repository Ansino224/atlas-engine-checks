//! Tests of the flat scale scenes and of the flat-scene load benchmark. The generator and the
//! stages are the files the benchmark uses (`benches/scale/`), so the benchmark measures what
//! these tests check.

#[path = "../benches/scale/flat.rs"]
mod flat;
#[path = "../benches/scale/load.rs"]
mod load;

use std::collections::BTreeSet;

use atlas_format::Limits;

#[test]
fn generator_makes_flat_scene_of_requested_size_with_unique_ids() {
    for entities in [1, 2, 1_000, 10_000] {
        let text = flat::scene_text(entities, flat::SEED);
        let scene = load::parse_scene(&text, &Limits::default()).unwrap();
        assert_eq!(scene.entities.len(), entities);
        assert!(scene.instances.is_empty(), "a flat scene has no instances");
        let ids: BTreeSet<&str> = scene.entities.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids.len(), entities, "identifiers are unique");
        // Every relation is a parent to an earlier entity: a forest, never a cycle.
        let order: Vec<&str> = scene.entities.iter().map(|e| e.id.as_str()).collect();
        for relation in &scene.relations {
            assert_eq!(relation.kind, "parent");
            let at = |chain: &[atlas_format::StableId]| {
                order
                    .iter()
                    .position(|id| *id == chain[0].as_str())
                    .unwrap()
            };
            assert!(at(&relation.to) < at(&relation.from));
        }
        if entities >= 1_000 {
            // About four entities out of five have a parent.
            let share = scene.relations.len() as f64 / entities as f64;
            assert!((0.75..0.85).contains(&share), "parent share {share}");
        }
        let flat = load::flatten_scene(&scene).unwrap();
        assert_eq!(flat.entities.len(), entities);
        assert_eq!(flat.relations.len(), scene.relations.len());
    }
}

#[test]
fn generator_output_is_deterministic_for_same_seed() {
    let first = flat::scene_text(1_000, flat::SEED);
    assert_eq!(first, flat::scene_text(1_000, flat::SEED));
    assert_ne!(first, flat::scene_text(1_000, flat::SEED + 1));
    // The pinned start of the text: a change of the generator shows up here, not in a number.
    assert!(first.starts_with("//! atlas scene 1\n"), "{}", &first[..64]);
    let dir = std::env::temp_dir().join(format!("atlas-scene-flat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    flat::write_scene(&dir, flat::SCALES[0], flat::SEED).unwrap();
    let written = std::fs::read_to_string(dir.join(flat::SCENE_PATH)).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(written, first);
}

#[test]
fn flat_scene_load_bench_runs_at_1k_10k_100k() {
    assert_eq!(load::BENCH_SIZES, [1_000, 10_000, 100_000]);
    assert_eq!(&flat::SCALES[..3], &load::BENCH_SIZES[..]);
    for entities in [1_000, 10_000] {
        let (stages, world) = load::load_once(entities, flat::SEED).unwrap();
        assert_eq!(world.len(), entities);
        assert!(stages.load() >= stages.flatten);
    }
    // 100 000 entities: the strict default format limit refuses the scene (ATL-FORMAT-0002,
    // a column of the report); the measurement and project limits read it. The full load of
    // this size runs in the release benchmark.
    let text = flat::scene_text(100_000, flat::SEED);
    let refusal = load::limit_refusal(&text, &Limits::default()).unwrap();
    assert!(refusal.contains("ATL-FORMAT-0002"), "{refusal}");
    let scene = load::parse_scene(&text, &load::measurement_limits()).unwrap();
    assert_eq!(scene.entities.len(), 100_000);
    // The limits a project scene is read with: sized per entity, so the same budget that reads
    // 100 000 of these entities reads a million (AP-22).
    let scene = load::parse_scene(&text, &Limits::for_entities(100_000)).unwrap();
    assert_eq!(scene.entities.len(), 100_000);
    assert_eq!(load::limit_refusal(&text, &Limits::project()), None);
}
