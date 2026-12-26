//! The `audio.preload` list of the settings.

use atlas_core::fuzz::mutations;

use crate::preload_sounds_of;

const TEXT: &str =
    "//! atlas settings 1\n{ audio: { preload: [\"sounds/steps.atl\", \"sounds/hit.wav\"] } }\n";

#[test]
fn the_declared_sounds_are_read_in_their_order() {
    let found = preload_sounds_of("settings.atl", TEXT).unwrap();
    assert_eq!(found, ["sounds/steps.atl", "sounds/hit.wav"]);
    for none in ["{ }", "{ audio: { } }", "{ audio: { preload: [] } }"] {
        let text = format!("//! atlas settings 1\n{none}\n");
        assert!(preload_sounds_of("settings.atl", &text).unwrap().is_empty());
    }
}

#[test]
fn a_bad_list_names_its_key() {
    for (text, key, reason) in [
        ("audio: 3", "`audio`", "struct"),
        ("audio: { loudness: 1 }", "`audio.loudness`", "unknown key"),
        ("audio: { preload: \"a.wav\" }", "`audio.preload`", "a list"),
        ("audio: { preload: [1] }", "`audio.preload`", "in quotes"),
        (
            "audio: { preload: [\"../a.wav\"] }",
            "`audio.preload`",
            "inside",
        ),
        ("audio: { preload: [\"\"] }", "`audio.preload`", "inside"),
        (
            "audio: { preload: [\"a.wav\", \"b.wav\", \"a.wav\"] }",
            "`audio.preload`",
            "twice",
        ),
    ] {
        let text = format!("//! atlas settings 1\n{{ {text} }}\n");
        let error = preload_sounds_of("settings.atl", &text).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0034");
        let message = error.to_string();
        assert!(
            message.contains(key) && message.contains(reason),
            "{message}"
        );
        assert!(message.contains("settings.atl"), "{message}");
    }
}

#[test]
fn damaged_settings_never_panic() {
    let mut read = 0;
    for bytes in mutations(TEXT.as_bytes(), 5_000) {
        if preload_sounds_of("settings.atl", &String::from_utf8_lossy(&bytes)).is_ok() {
            read += 1;
        }
    }
    assert!(read > 50, "only {read} damaged copies still read");
}
