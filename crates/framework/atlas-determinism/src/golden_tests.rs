//! Golden hashes: a run recorded in a file, to be compared with another run on another day, in
//! another process or on another machine.

use atlas_core::Result;
use atlas_reflect::{reflect, TypeRegistry};
use atlas_sim::{SimConfig, Simulation, System};

use crate::{check_golden, Golden, GoldenMismatch, GoldenMode, GoldenOutcome};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Counter {
    value: u64,
}
reflect!(Counter { value: u64 });

fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Counter>().unwrap();
    registry
}

fn build_with(step: u64) -> impl Fn(usize) -> Result<Simulation> {
    move |threads| {
        let mut sim = Simulation::new(SimConfig {
            threads,
            ..SimConfig::default()
        })?;
        sim.world
            .spawn_batch((0..200).map(|i| (Counter { value: i },)))?;
        sim.add(System::new("grow", move |ctx| {
            let tick = ctx.tick;
            ctx.world.for_each::<(&mut Counter,)>(|_, (c,)| {
                c.value = c.value.wrapping_mul(31).wrapping_add(tick + step);
            })
        }));
        Ok(sim)
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the signature is that of a script"
)]
fn nothing(_: u64, _: &mut Simulation) -> Result<()> {
    Ok(())
}

fn record(step: u64, threads: usize, ticks: u64, stride: u64) -> Golden {
    Golden::record(
        "counters",
        &build_with(step),
        &registry(),
        threads,
        ticks,
        stride,
        &nothing,
    )
    .unwrap()
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("atlas-golden-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("counters.golden.atl")
}

#[test]
fn a_recording_keeps_every_stride_th_tick_and_the_last_one() {
    let g = record(1, 1, 10, 4);
    let ticks: Vec<u64> = g.checkpoints.iter().map(|c| c.0).collect();
    assert_eq!(ticks, [3, 7, 9], "ticks 4 and 8 of 10, and the last");
    assert_eq!(
        record(1, 1, 8, 4)
            .checkpoints
            .iter()
            .map(|c| c.0)
            .collect::<Vec<_>>(),
        [3, 7],
        "no repeat when the last tick is on the stride"
    );
    assert_eq!(
        record(1, 1, 3, 100).checkpoints.len(),
        1,
        "a run shorter than the stride keeps its end"
    );
    assert!(record(1, 1, 0, 4).checkpoints.is_empty());
    assert_eq!(g.name, "counters");
    assert_ne!(g.schedule_hash, 0);
}

#[test]
fn the_golden_of_a_deterministic_simulation_is_the_same_on_every_thread_count() {
    let one = record(1, 1, 20, 5);
    for threads in [2, 4, 8] {
        assert_eq!(record(1, threads, 20, 5), one, "{threads} threads");
    }
}

#[test]
fn a_stride_of_zero_is_refused() {
    let error = Golden::record("x", &build_with(1), &registry(), 1, 5, 0, &nothing)
        .unwrap_err()
        .to_string();
    assert!(error.contains("stride"), "{error}");
}

#[test]
fn text_round_trips_and_is_canonical() {
    let g = record(1, 1, 12, 3);
    let text = g.to_atl().unwrap();
    assert!(text.starts_with("//! atlas golden 1"), "{text}");
    let back = Golden::from_atl(&text).unwrap();
    assert_eq!(back, g);
    assert_eq!(back.to_atl().unwrap(), text);
}

#[test]
fn damaged_files_are_refused_with_a_code_and_never_panic() {
    let good = record(1, 1, 6, 3).to_atl().unwrap();
    let bad_hash = good.replacen(
        &good[good.find("hash: \"").unwrap() + 7..good.find("hash: \"").unwrap() + 23],
        "zzzzzzzzzzzzzzzz",
        1,
    );
    for (what, text) in [
        ("empty", String::new()),
        ("not a document", "{".to_owned()),
        ("another type", "//! atlas scene 1\n{}\n".to_owned()),
        ("no fields", "//! atlas golden 1\n{}\n".to_owned()),
        ("a bad hash", bad_hash),
        (
            "a future version",
            good.replace("atlas golden 1", "atlas golden 9"),
        ),
    ] {
        let error = Golden::from_atl(&text).unwrap_err().to_string();
        assert!(error.contains("ATL-"), "{what}: {error}");
    }
    for short in ["abc", "00000000000000001", ""] {
        let text = format!(
            "//! atlas golden 1
{{ name: \"x\", schedule: \"{short}\", checkpoints: [] }}
"
        );
        let error = Golden::from_atl(&text).unwrap_err().to_string();
        assert!(
            error.contains("16 hexadecimal digits"),
            "{short:?}: {error}"
        );
    }
    let unordered = "//! atlas golden 1\n{ name: \"x\", schedule: \"0000000000000001\", checkpoints: [ { tick: 5, hash: \"0000000000000001\" }, { tick: 5, hash: \"0000000000000002\" } ] }\n";
    assert!(Golden::from_atl(unordered)
        .unwrap_err()
        .to_string()
        .contains("order"));
}

#[test]
fn comparing_names_the_schedule_or_the_first_tick_that_differs() {
    let g = record(1, 1, 12, 3);
    assert_eq!(g.compare(&g), None);
    let mut other_schedule = g.clone();
    other_schedule.schedule_hash ^= 1;
    assert!(matches!(
        g.compare(&other_schedule),
        Some(GoldenMismatch::Schedule { .. })
    ));
    let changed = record(2, 1, 12, 3);
    match g.compare(&changed) {
        Some(GoldenMismatch::Checkpoint {
            tick,
            expected,
            actual,
        }) => {
            assert_eq!(
                tick, g.checkpoints[0].0,
                "the first checkpoint already differs"
            );
            assert_ne!(expected, actual);
        }
        other => panic!("{other:?}"),
    }
    // A change that only starts later is found at the first checkpoint after it.
    let mut late = g.clone();
    late.checkpoints[2].1 ^= 1;
    assert!(
        matches!(g.compare(&late), Some(GoldenMismatch::Checkpoint { tick, .. }) if tick == g.checkpoints[2].0)
    );
    // A run that stops early, or goes on longer, differs at the first tick only one has.
    let shorter = record(1, 1, 9, 3);
    let longer = record(1, 1, 15, 3);
    assert!(
        matches!(
            g.compare(&shorter),
            Some(GoldenMismatch::Checkpoint {
                tick: 11,
                expected: Some(_),
                actual: None
            })
        ),
        "{:?}",
        g.compare(&shorter)
    );
    assert!(
        matches!(
            g.compare(&longer),
            Some(GoldenMismatch::Checkpoint {
                tick: 14,
                expected: None,
                actual: Some(_)
            })
        ),
        "{:?}",
        g.compare(&longer)
    );
}

#[test]
fn goldens_taken_at_different_ticks_differ_at_the_earliest_tick_only_one_of_them_has() {
    let every_third = record(1, 1, 12, 3); // ticks 2, 5, 8, 11
    let every_fourth = record(1, 1, 12, 4); // ticks 3, 7, 11
    assert!(matches!(
        every_third.compare(&every_fourth),
        Some(GoldenMismatch::Checkpoint {
            tick: 2,
            expected: Some(_),
            actual: None
        })
    ));
    assert!(matches!(
        every_fourth.compare(&every_third),
        Some(GoldenMismatch::Checkpoint {
            tick: 2,
            expected: None,
            actual: Some(_)
        })
    ));
}

#[test]
fn the_modes_come_from_a_flag() {
    assert_eq!(GoldenMode::from_flag(None), GoldenMode::Verify);
    assert_eq!(GoldenMode::from_flag(Some("")), GoldenMode::Verify);
    assert_eq!(GoldenMode::from_flag(Some("0")), GoldenMode::Verify);
    assert_eq!(GoldenMode::from_flag(Some("1")), GoldenMode::Update);
    assert_eq!(GoldenMode::from_flag(Some("true")), GoldenMode::Update);
}

#[test]
fn verifying_needs_the_file_updating_writes_it_and_a_change_is_reported_until_updated() {
    let path = temp("flow");
    let g = record(1, 1, 12, 3);
    let missing = check_golden(&path, &g, GoldenMode::Verify)
        .unwrap_err()
        .to_string();
    assert!(
        missing.contains("ATL-DETERM-0003") && missing.contains("counters.golden.atl"),
        "{missing}"
    );
    assert!(!path.exists(), "verifying never writes");

    assert_eq!(
        check_golden(&path, &g, GoldenMode::Update).unwrap(),
        GoldenOutcome::Created
    );
    assert!(path.exists());
    assert_eq!(
        check_golden(&path, &g, GoldenMode::Verify).unwrap(),
        GoldenOutcome::Matches
    );
    assert_eq!(
        check_golden(&path, &g, GoldenMode::Update).unwrap(),
        GoldenOutcome::Matches,
        "nothing to update"
    );

    let changed = record(2, 1, 12, 3);
    let outcome = check_golden(&path, &changed, GoldenMode::Verify).unwrap();
    assert!(
        matches!(
            outcome,
            GoldenOutcome::Mismatch(GoldenMismatch::Checkpoint { .. })
        ),
        "{outcome:?}"
    );
    let on_disk = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        on_disk,
        g.to_atl().unwrap(),
        "a mismatch leaves the file alone"
    );

    assert_eq!(
        check_golden(&path, &changed, GoldenMode::Update).unwrap(),
        GoldenOutcome::Updated
    );
    assert_eq!(
        check_golden(&path, &changed, GoldenMode::Verify).unwrap(),
        GoldenOutcome::Matches
    );
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn an_unreadable_golden_is_a_coded_error() {
    let path = temp("bad");
    std::fs::write(&path, "not a golden").unwrap();
    let g = record(1, 1, 4, 2);
    let error = check_golden(&path, &g, GoldenMode::Verify)
        .unwrap_err()
        .to_string();
    assert!(error.contains("ATL-"), "{error}");
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}
