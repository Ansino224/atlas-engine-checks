//! The identity of a preset (`export.atl` version 2): its fields, what is refused and where, and
//! that version 1 has none.

use crate::export_preset::{export_presets_of, export_presets_text, Preset, EXPORT_FILE};
use crate::{GameIdentity, GameVersion};

fn read(version: u32, identity: &str) -> atlas_core::Result<Vec<Preset>> {
    export_presets_of(
        EXPORT_FILE,
        &format!(
            "//! atlas export {version}\n{{ presets: [ {{ name: \"a\", target: \"windows-x64\", identity: {identity} }} ] }}\n"
        ),
    )
}

#[test]
fn a_version_is_one_to_four_numbers() {
    for (text, parts) in [
        ("1", [1, 0, 0, 0]),
        ("1.2", [1, 2, 0, 0]),
        ("1.2.3", [1, 2, 3, 0]),
        ("0.0.0.65535", [0, 0, 0, 65535]),
        ("10.020.3.4", [10, 20, 3, 4]),
    ] {
        let version = GameVersion::parse(text).unwrap();
        assert_eq!(version.parts(), parts, "{text}");
        assert_eq!(version.to_string(), text);
    }
    for text in [
        "",
        ".",
        "1.",
        ".1",
        "1..2",
        "1.2.3.4.5",
        "65536",
        "-1",
        "+1",
        "1.2-beta",
        "v1",
        "1 ",
        "1,2",
        "100000000000000000000",
        "\u{661}", // lang-ignore
    ] {
        assert_eq!(GameVersion::parse(text), None, "{text:?}");
    }
}

#[test]
fn an_identity_reads_every_field_and_round_trips() {
    let presets = read(
        2,
        "{ icon: \"art/icon.png\", company: \"Acme\", copyright: \"(c) 2026 Acme\", product: \"Fall Game\", version: \"1.2.3\" }",
    )
    .unwrap();
    assert_eq!(
        presets[0].identity,
        GameIdentity {
            icon: Some("art/icon.png".to_owned()),
            company: Some("Acme".to_owned()),
            copyright: Some("(c) 2026 Acme".to_owned()),
            product: Some("Fall Game".to_owned()),
            version: GameVersion::parse("1.2.3"),
        }
    );
    let text = export_presets_text(&presets).unwrap();
    assert_eq!(export_presets_of(EXPORT_FILE, &text).unwrap(), presets);
    // Each field is optional, and an identity that says nothing is not written.
    let one = read(2, "{ company: \"Acme\" }").unwrap();
    assert_eq!(one[0].identity.company.as_deref(), Some("Acme"));
    assert_eq!(one[0].identity.version, None);
    let text = export_presets_text(&one).unwrap();
    assert!(!text.contains("copyright"), "{text}");
    assert_eq!(export_presets_of(EXPORT_FILE, &text).unwrap(), one);
    let none = read(2, "{}").unwrap();
    assert_eq!(none[0].identity, GameIdentity::default());
    assert!(!export_presets_text(&none).unwrap().contains("identity"));
}

#[test]
fn a_bad_identity_is_refused_with_the_key() {
    let long = format!("{{ company: \"{}\" }}", "n".repeat(129));
    for (identity, key) in [
        ("1", "presets[0].identity"),
        ("{ colour: 1 }", "presets[0].identity.colour"),
        ("{ icon: 1 }", "presets[0].identity.icon"),
        ("{ icon: \"\" }", "presets[0].identity.icon"),
        ("{ icon: \"../a.png\" }", "presets[0].identity.icon"),
        ("{ icon: \"C:/a.png\" }", "presets[0].identity.icon"),
        ("{ icon: \"/a.png\" }", "presets[0].identity.icon"),
        ("{ company: \"\" }", "presets[0].identity.company"),
        ("{ company: 1 }", "presets[0].identity.company"),
        ("{ copyright: \"a\\nb\" }", "presets[0].identity.copyright"),
        ("{ product: [] }", "presets[0].identity.product"),
        ("{ version: 1 }", "presets[0].identity.version"),
        ("{ version: \"1.x\" }", "presets[0].identity.version"),
        (long.as_str(), "presets[0].identity.company"),
    ] {
        let error = read(2, identity).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0031", "{error}");
        assert!(
            error.to_string().contains(&format!("at `{key}`")),
            "{identity}: {error}"
        );
    }
    let most = format!("{{ company: \"{}\" }}", "n".repeat(128));
    assert_eq!(
        read(2, &most).unwrap()[0]
            .identity
            .company
            .as_ref()
            .unwrap()
            .len(),
        128
    );
}

#[test]
fn a_version_1_file_has_no_identity() {
    let error = read(1, "{}").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0031", "{error}");
    assert!(
        error.to_string().contains("at `presets[0].identity`"),
        "{error}"
    );
}
