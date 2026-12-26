//! Old files keep loading (docs/design/foundations/format-upgrades.md): every fixture of the
//! format under `tests/fixtures/formats/<format>/v<N>/` is read and a few values are checked.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own fixtures must give"
)]

use atlas_ui_runtime::{parse_document, ElementKind, DOC_VERSION};

fn fixture(format: &str, version: u32, file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats")
        .join(format)
        .join(format!("v{version}"))
        .join(file);
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn old_ui_fixtures_load() {
    let document = parse_document("hud.atl", &fixture("ui", 1, "hud.atl")).unwrap();
    assert_eq!(document.name, "hud");
    assert!(
        (document.reference[0] - 320.0).abs() < 1e-3
            && (document.reference[1] - 180.0).abs() < 1e-3
    );
    assert_eq!(document.count(ElementKind::Button), 2);
    assert_eq!(document.count(ElementKind::Bar), 1);
}

#[test]
fn ui_newer_version_is_refused() {
    let text = fixture("ui", 1, "hud.atl");
    let (_, rest) = text.split_once('\n').unwrap();
    let newer = format!("//! atlas ui {}\n{rest}", DOC_VERSION + 1);
    let error = parse_document("hud.atl", &newer).err().unwrap();
    assert_eq!(error.code().to_string(), "ATL-FORMAT-0007");
}

/// The text sizes of GUI1-1 are optional fields: a v1 file without them loads with none, so
/// the format stays at version 1.
#[test]
fn ui_v1_fixture_still_loads() {
    fn sizes(list: &[atlas_ui_runtime::Element]) -> Vec<Option<u8>> {
        list.iter()
            .flat_map(|e| std::iter::once(e.size).chain(sizes(&e.children)))
            .collect()
    }
    let document = parse_document("hud.atl", &fixture("ui", 1, "hud.atl")).unwrap();
    assert_eq!(DOC_VERSION, 1);
    assert_eq!(
        (document.theme.size, document.theme.font.as_deref()),
        (None, None)
    );
    let all = sizes(&document.elements);
    assert_eq!(all.len(), 6);
    assert!(all.iter().all(Option::is_none));
}

/// The game value bindings of GS-1b are an optional key: a v1 document written before them
/// still loads with its component and resource bindings as they were.
#[test]
fn a_v1_document_without_values_keeps_its_bindings() {
    use atlas_ui_runtime::{BindMax, BindSource};
    let document = parse_document("hud.atl", &fixture("ui", 1, "hud.atl")).unwrap();
    let bar = document.element(&["status", "progress"]).unwrap();
    let bind = bar.bind.as_ref().unwrap();
    assert_eq!(
        bind.source,
        BindSource::Component {
            entity: "ent_meter1".to_owned(),
            component: "Meter".to_owned()
        }
    );
    assert_eq!(bind.max, Some(BindMax::Field("max".to_owned())));
    let label = document.element(&["status", "score"]).unwrap();
    assert_eq!(
        label.bind.as_ref().unwrap().source,
        BindSource::Resource("Score".to_owned())
    );
}
