//! Old files keep loading (docs/design/foundations/format-upgrades.md): every fixture of the
//! format under `tests/fixtures/formats/<format>/v<N>/` is read and a few values are checked.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own fixtures must give"
)]

use atlas_anim::{Motion, ParamValue, Test};
use atlas_import::{anim_graph_of, ColourSpace, ImportSettings};

fn fixture(format: &str, version: u32, file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats")
        .join(format)
        .join(format!("v{version}"))
        .join(file);
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn old_settings_fixtures_load() {
    let settings =
        ImportSettings::parse("texture.atl", &fixture("settings", 1, "texture.atl")).unwrap();
    assert_eq!(settings.colour_space, ColourSpace::Linear);
    assert_eq!(settings.max_side, 4096);
    assert_eq!(settings.max_size, 1024);
    assert!((settings.unit_scale - 0.01).abs() < 1e-12);
}

#[test]
fn old_anim_graph_fixtures_load() {
    let text = fixture("anim_graph", 1, "locomotion.atl");
    let graph = anim_graph_of("locomotion.atl", &text).unwrap();
    assert_eq!(graph.parameters.len(), 3);
    assert_eq!(graph.parameters[1].default, ParamValue::Bool(true));
    assert_eq!(graph.states.len(), 3);
    assert!(matches!(graph.states[1].motion, Motion::Blend1d { .. }));
    assert!((graph.states[1].speed - 1.25).abs() < 1e-6);
    assert!(!graph.states[2].looping);
    assert_eq!(graph.transitions.len(), 5);
    assert_eq!(graph.transitions[2].conditions[0].test, Test::Trigger);
    assert_eq!(graph.transitions[4].exit_time, Some(1.0));
    atlas_anim::compile(&graph, &["Idle", "Walk", "Jump"]).unwrap();
}
