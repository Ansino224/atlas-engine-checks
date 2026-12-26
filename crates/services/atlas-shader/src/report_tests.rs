//! The list of accepted variants: what it writes and reads, and what it says changed.

use crate::{VariantList, VARIANTS_FILE};

fn list(entries: &[(&str, &str, u64)]) -> VariantList {
    let mut list = VariantList::default();
    for (ty, options, hash) in entries {
        list.add(ty, options, *hash);
    }
    list
}

#[test]
fn a_changed_output_fails_until_accepted() {
    let accepted = list(&[("rock", "o_moss=true", 1), ("rock", "o_moss=false", 2)]);
    assert!(accepted.changes(&accepted).error(VARIANTS_FILE).is_none());
    let now = list(&[("rock", "o_moss=true", 7), ("wall", "-", 3)]);
    let changes = now.changes(&accepted);
    assert_eq!(changes.changed, ["rock (o_moss=true)"]);
    assert_eq!(changes.new, ["wall (-)"]);
    assert_eq!(changes.gone, ["rock (o_moss=false)"]);
    let error = changes.error(VARIANTS_FILE).unwrap();
    assert_eq!(error.code().to_string(), "ATL-SHADER-0017");
    for said in [VARIANTS_FILE, "1 changed", "1 new", "rock (o_moss=true)"] {
        assert!(error.to_string().contains(said), "{error}");
    }
    // Accepting is writing the list of now.
    let accepted = VariantList::read(VARIANTS_FILE, &now.text()).unwrap();
    assert!(now.changes(&accepted).error(VARIANTS_FILE).is_none());
    // A variant no material needs any more is no fault.
    let fewer = list(&[("wall", "-", 3)]);
    assert!(fewer.changes(&accepted).error(VARIANTS_FILE).is_none());
}

#[test]
fn old_shader_variants_fixtures_load() {
    let text = include_str!("../tests/fixtures/formats/shader_variants/v1/variants.txt");
    let read = VariantList::read(VARIANTS_FILE, text).unwrap();
    let whole = list(&[
        (
            "materials/rock.material-type.atl",
            "o_moss=false,o_quality=low",
            0x00c1_a0b2_c3d4_e5f6,
        ),
        ("materials/old wall.material-type.atl", "-", u64::MAX),
    ]);
    assert_eq!(read, whole);
    assert_eq!((read.len(), read.is_empty()), (2, false));
    let windows = whole.text().replace('\n', "\r\n");
    assert_eq!(VariantList::read(VARIANTS_FILE, &windows).unwrap(), whole);
}

#[test]
fn a_damaged_list_says_the_line() {
    let head = "//! atlas shader_variants 1\n";
    for (text, line) in [
        (String::new(), "line 1"),
        ("//! atlas shader_variants 2\n".to_owned(), "line 1"),
        (format!("{head}\nxyz - rock\n"), "line 3"),
        (format!("{head}00 -\n"), "line 2"),
    ] {
        let error = VariantList::read(VARIANTS_FILE, &text).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-MATERIAL-0001", "{text}");
        assert!(error.to_string().contains(line), "{error}");
    }
}
