//! Manifest: canonical text, strict reader, property laws.

use proptest::prelude::*;

use crate::{ApiVersion, EngineApi, Manifest, Trust};

const CANONICAL: &str = "//! atlas project 1
{
  name: \"arena\",
  engine_api: \"0.1..0.2\",
  trust: \"full\",
  entry_scene: \"scenes/main.atl\",
  settings: \"settings.atl\",
}
";

fn code_of<T>(result: atlas_core::Result<T>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(error) => error.code().to_string(),
    }
}

#[test]
fn manifest_roundtrip_is_canonical() {
    let manifest = Manifest::new("arena").unwrap();
    let text = manifest.to_text().unwrap();
    assert_eq!(text, CANONICAL);
    let back = Manifest::parse("project.atl", &text).unwrap();
    assert_eq!(back, manifest);
    assert_eq!(back.to_text().unwrap(), text);
    // Comments, CRLF and a different layout read to the same manifest.
    let loose = "//! atlas project 1\r\n{ name: \"arena\", engine_api: \"0.1..0.2\", trust: \"full\", // note\r\n entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\r\n";
    assert_eq!(Manifest::parse("project.atl", loose).unwrap(), manifest);
}

#[test]
fn manifest_rejects_unknown_key_with_coded_error() {
    let text = CANONICAL.replace("  settings:", "  extra: 1,\n  settings:");
    assert_eq!(
        code_of(Manifest::parse("project.atl", &text)),
        "ATL-PROJECT-0001"
    );
    let error = Manifest::parse("project.atl", &text)
        .unwrap_err()
        .to_string();
    assert!(error.contains("extra"), "{error}");
}

#[test]
fn manifest_rejects_missing_and_wrong_fields() {
    let missing = CANONICAL.replace("  trust: \"full\",\n", "");
    assert_eq!(
        code_of(Manifest::parse("p.atl", &missing)),
        "ATL-PROJECT-0001"
    );
    let wrong_type = CANONICAL.replace("\"full\"", "3");
    assert_eq!(
        code_of(Manifest::parse("p.atl", &wrong_type)),
        "ATL-PROJECT-0001"
    );
    let bad_trust = CANONICAL.replace("\"full\"", "\"maybe\"");
    assert_eq!(
        code_of(Manifest::parse("p.atl", &bad_trust)),
        "ATL-PROJECT-0001"
    );
    let other_type = CANONICAL.replace("project 1", "scene 1");
    assert_eq!(
        code_of(Manifest::parse("p.atl", &other_type)),
        "ATL-PROJECT-0001"
    );
    let not_a_struct = "//! atlas project 1\n[1, 2]\n";
    assert_eq!(
        code_of(Manifest::parse("p.atl", not_a_struct)),
        "ATL-PROJECT-0001"
    );
    let newer = CANONICAL.replace("project 1", "project 2");
    assert_eq!(code_of(Manifest::parse("p.atl", &newer)), "ATL-FORMAT-0007");
    assert_eq!(
        code_of(Manifest::parse("p.atl", "garbage")),
        "ATL-FORMAT-0003"
    );
}

#[test]
fn manifest_rejects_bad_names_and_paths() {
    for name in ["", "Arena", "a b", "-x", "x/y", &"a".repeat(65)] {
        assert_eq!(code_of(Manifest::new(name)), "ATL-PROJECT-0001", "{name:?}");
    }
    for path in [
        "",
        "/abs.atl",
        "a\\b.atl",
        "../up.atl",
        "a/../b.atl",
        "a//b.atl",
        "c:x.atl",
        "a.txt",
        "./a.atl",
        "a/.",
        "a\u{0}.atl",
    ] {
        let mut manifest = Manifest::new("ok").unwrap();
        manifest.entry_scene = path.to_owned();
        assert_eq!(code_of(manifest.to_text()), "ATL-PROJECT-0001", "{path:?}");
        let mut manifest = Manifest::new("ok").unwrap();
        manifest.settings = path.to_owned();
        assert_eq!(code_of(manifest.validate()), "ATL-PROJECT-0001", "{path:?}");
    }
    let mut manifest = Manifest::new("ok").unwrap();
    manifest.entry_scene = format!("{}.atl", "a".repeat(253));
    assert_eq!(code_of(manifest.validate()), "ATL-PROJECT-0001");
    manifest.entry_scene = format!("{}.atl", "a".repeat(252));
    assert_eq!(code_of(manifest.validate()), "ok");
    assert_eq!(code_of(Manifest::new(&"a".repeat(64))), "ok");
}

/// PJ-1 (L-project-19): spaces and letters of any language, in one form (NFC), and nothing that
/// would name a different file, or no file, on another system.
#[test]
fn paths_take_spaces_and_letters_of_any_language_in_one_form() {
    let check = |path: &str| {
        let mut manifest = Manifest::new("ok").unwrap();
        manifest.entry_scene = path.to_owned();
        manifest.settings = path.to_owned();
        code_of(manifest.validate())
    };
    for path in [
        "scenes/Level 1.atl",
        "escenas/Nivel único/Año 2.atl", // lang-ignore
        "シーン/最初の面.atl",           // lang-ignore
        "сцены/уровень.atl",             // lang-ignore
        "a (2) [b], c & d + e'f!g#h.atl",
        "console.atl",
        "com10.atl",
        "nulx/conx.atl",
    ] {
        assert_eq!(check(path), "ok", "{path:?}");
    }
    for path in [
        "cafe\u{301}.atl",      // e and a combining accent: NFC is one letter
        "\u{1100}\u{1161}.atl", // Hangul written in jamo: NFC is one syllable
        "\u{212b}.atl",         // the angstrom sign: NFC is the letter
        "\u{1f71}.atl",         // Greek alpha with oxia: NFC is alpha with tonos
        "\u{f900}.atl",         // a CJK compatibility ideograph
        "\u{fb1d}.atl",         // a Hebrew presentation form
        "\u{958}.atl",          // a Devanagari letter with nukta, excluded from composition
        " a.atl",
        "scenes /a.atl",
        "scenes./a.atl",
        "a b./c.atl",
        "con.atl",
        "CON.atl",
        "Nul.x.atl",
        "aux .atl",
        "com1.atl",
        "LPT9/a.atl",
        "prn/a.atl",
        "a:b.atl",
        "a*b.atl",
        "a?b.atl",
        "a<b.atl",
        "a>b.atl",
        "a|b.atl",
        "a\"b.atl",
        "a\tb.atl",
        "a\u{7f}.atl",
        "a\u{a0}b.atl",
        "a\u{200b}b.atl",
        "a/\u{1f600}.atl",
    ] {
        assert_eq!(check(path), "ATL-PROJECT-0001", "{path:?}");
    }
    // The bound counts bytes, as the pack stores them.
    let long = format!("{}.atl", "é".repeat(126)); // lang-ignore
    assert_eq!((long.len(), check(&long).as_str()), (256, "ok"));
    let long = format!("a{long}");
    assert_eq!(check(&long), "ATL-PROJECT-0001");
}

#[test]
fn manifest_rejects_bad_engine_api_range() {
    for text in [
        "",
        "0.1",
        "0.1..",
        "..0.2",
        "0.2..0.1",
        "0.1..0.1",
        "a.b..c.d",
        "0.1.2..0.2",
        "0.1 .. 0.2",
        "-1.0..2.0",
        "0.1...0.2",
        "99999999999.0..99999999999.1",
        "0.1..0.2..0.3",
        "+1.0..+2.0",
        "1.+0..2.0",
    ] {
        assert_eq!(
            code_of(EngineApi::parse(text)),
            "ATL-PROJECT-0002",
            "{text:?}"
        );
        let bad = CANONICAL.replace("0.1..0.2", text);
        assert_eq!(
            code_of(Manifest::parse("p.atl", &bad)),
            "ATL-PROJECT-0002",
            "{text:?}"
        );
    }
    let range = EngineApi::parse("1.2..3.0").unwrap();
    assert_eq!(range.to_string(), "1.2..3.0");
    let v = |major, minor| ApiVersion { major, minor };
    assert!(range.contains(v(1, 2)));
    assert!(range.contains(v(2, 99)));
    assert!(!range.contains(v(1, 1)));
    assert!(!range.contains(v(3, 0)));
}

prop_compose! {
    fn path()(segments in prop::collection::vec("[a-z0-9_]{1,8}", 1..4)) -> String {
        format!("{}.atl", segments.join("/"))
    }
}

prop_compose! {
    fn manifest()(
        name in "[a-z0-9][a-z0-9_-]{0,63}",
        min in (0_u32..50, 0_u32..50),
        span in (0_u32..3, 1_u32..50),
        locked in any::<bool>(),
        entry_scene in path(),
        settings in path(),
        id in proptest::option::of("id-[a-z0-9_-]{0,61}"),
        old_name in proptest::option::of("old[a-z0-9_-]{0,61}"),
    ) -> Manifest {
        let min = ApiVersion { major: min.0, minor: min.1 };
        let max = if span.0 == 0 {
            ApiVersion { major: min.major, minor: min.minor + span.1 }
        } else {
            ApiVersion { major: min.major + span.0, minor: span.1 - 1 }
        };
        Manifest {
            name,
            engine_api: EngineApi { min, max },
            trust: if locked { Trust::Locked } else { Trust::Full },
            entry_scene,
            settings,
            old_name: id.as_ref().and(old_name),
            id,
        }
    }
}

proptest! {
    #[test]
    fn random_manifests_round_trip_and_write_is_a_fixpoint(m in manifest()) {
        let text = m.to_text().unwrap();
        let back = Manifest::parse("p.atl", &text).unwrap();
        prop_assert_eq!(&back, &m);
        prop_assert_eq!(back.to_text().unwrap(), text);
    }
}

#[test]
fn a_manifest_over_the_size_limit_is_refused_before_parsing() {
    let padded = format!("{CANONICAL}// {}\n", "x".repeat(70_000));
    assert_eq!(
        code_of(Manifest::parse("p.atl", &padded)),
        "ATL-FORMAT-0002"
    );
    let ok = format!("{CANONICAL}// {}\n", "x".repeat(60_000));
    assert_eq!(code_of(Manifest::parse("p.atl", &ok)), "ok");
}

/// RR-26: the id is optional, stays through a rename, and names the folder of the people's data.
#[test]
fn an_id_is_optional_and_a_rename_keeps_it() {
    let plain = Manifest::parse("p.atl", CANONICAL).unwrap();
    assert_eq!((plain.id.as_ref(), plain.old_name.as_ref()), (None, None));
    assert_eq!(plain.data_folder(), "arena", "as before there were ids");
    let text = CANONICAL.replace(
        "  engine_api:",
        "  id: \"arena-0123456789abcdef\", // never changed\n  old_name: \"pit\",\n  engine_api:",
    );
    let mut manifest = Manifest::parse("p.atl", &text).unwrap();
    assert_eq!(manifest.id.as_deref(), Some("arena-0123456789abcdef"));
    assert_eq!(manifest.old_name.as_deref(), Some("pit"));
    assert_eq!(manifest.data_folder(), "arena-0123456789abcdef");
    manifest.name = "ring".to_owned();
    let renamed = manifest.text_over(&text).unwrap();
    assert!(renamed.contains("name: \"ring\""), "{renamed}");
    assert!(renamed.contains("// never changed"), "{renamed}");
    let back = Manifest::parse("p.atl", &renamed).unwrap();
    assert_eq!(back, manifest);
    assert_eq!(back.data_folder(), "arena-0123456789abcdef");
}

#[test]
fn a_bad_id_and_an_old_name_without_an_id_are_refused() {
    let with = |lines: &str| {
        let text = CANONICAL.replace("  engine_api:", &format!("  {lines}\n  engine_api:"));
        let error = Manifest::parse("p.atl", &text).unwrap_err();
        (error.code().to_string(), error.to_string())
    };
    let long = format!("id: \"{}\",", "a".repeat(65));
    for (lines, says) in [
        ("id: \"\",", "id"),
        ("id: \"../other\",", "id"),
        ("id: \"Arena\",", "id"),
        ("id: \"con\",", "id"),
        ("id: 3,", "id"),
        (long.as_str(), "id"),
        ("id: \"a-1\", old_name: \"../b\",", "old_name"),
        ("id: \"a-1\", old_name: \"nul\",", "old_name"),
        ("old_name: \"arena\",", "old_name"),
    ] {
        let (code, text) = with(lines);
        assert_eq!(code, "ATL-PROJECT-0001", "{lines}");
        assert!(text.contains(says), "{lines}: {text}");
    }
}
