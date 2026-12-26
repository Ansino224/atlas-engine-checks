//! The heavy scene that `benches/heavy.rs` measures (SCL-1), at a size a test can run: every axis
//! of the scale plan gives its figures, and a seed gives one scene.

use std::time::Duration;

use atlas_rhi::Gpu;
use atlas_runtime::run_project;

#[path = "../../benches/heavy/axes.rs"]
mod axes;
#[path = "../../benches/heavy/card.rs"]
mod card;
#[path = "../../benches/heavy/scene.rs"]
mod scene;

use axes::{measure, Row, Value};
use card::Card;
use scene::{scene_text, Folder, Sizes};

/// A scene of every kind of thing, small; every frame is over its budget of nothing.
const TINY: Sizes = Sizes {
    bodies: 27,
    lights: 12,
    instances: 64,
    triangles: 8,
    picture: 16,
    settle: 5,
    ticks: 4,
    samples: 4,
    frame: (64, 36),
    budget: Duration::ZERO,
};

fn count(rows: &[Row], what: &str) -> Option<u64> {
    match &rows.iter().find(|r| r.what == what)?.value {
        Value::Count(n) => Some(*n),
        _ => None,
    }
}

#[test]
fn heavy_scene_reports_each_axis() {
    let folder = Folder::new(&TINY, 7).unwrap();
    let mut rows = measure(&folder, &TINY, None).unwrap();
    // The scene holds what was asked for, and the axes see all of it.
    assert_eq!(count(&rows, "bodies"), Some(27));
    assert!(count(&rows, "touching pairs") > Some(0));
    assert_eq!(count(&rows, "lights"), Some(12));
    assert_eq!(count(&rows, "lights dropped"), Some(4), "today's cap is 8");
    assert_eq!(count(&rows, "instances in view"), Some(64));
    assert!(count(&rows, "frames until the model is drawn") > Some(0));
    // Every frame is over a budget of nothing: the record keeps the last eight.
    assert_eq!(count(&rows, "hitches kept"), Some(8));
    if let Ok(gpu) = Gpu::shared_headless_software() {
        let card = Card::new(gpu);
        assert!(!card.name().is_empty());
        let drawn = measure(&folder, &TINY, Some(&card)).unwrap();
        let said = drawn
            .iter()
            .find(|r| r.what == "the renderer says")
            .unwrap();
        let Value::Text(said) = &said.value else {
            panic!("{said:?}")
        };
        assert!(said.starts_with("ATL-RENDER-0013: 12 "), "{said}");
        assert!(drawn.len() > rows.len(), "the card has rows of its own");
        rows.extend(drawn);
    }
    for goal in ["T-195", "T-196", "T-197", "T-198", "T-199"] {
        assert!(rows.iter().any(|r| r.goal == goal), "{goal} has no row");
    }
    for row in &rows {
        if let Value::Times(t) = &row.value {
            assert!(t.samples > 0, "{}: nothing was timed", row.what);
            let sorted = t.fastest <= t.median && t.median <= t.p99 && t.p99 <= t.worst;
            assert!(sorted, "{}: {t:?}", row.what);
        }
    }
}

#[test]
fn heavy_scene_is_the_same_scene_for_a_seed() {
    let text = scene_text(&TINY, 7);
    assert_eq!(text, scene_text(&TINY, 7));
    assert_ne!(text, scene_text(&TINY, 8), "the seed says where things are");
    // And it runs to the same state.
    let end = |seed| {
        let folder = Folder::new(&TINY, seed).unwrap();
        let mut run = run_project(folder.path(), |_| {}).unwrap();
        for _ in 0..30 {
            run.step().unwrap();
        }
        assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
        run.report().unwrap().hash.to_string()
    };
    assert_eq!(end(7), end(7));
    assert_ne!(end(7), end(8));
}
