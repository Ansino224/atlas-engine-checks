//! The reader of the `sound_asset` document: what it reads, what it refuses, and damaged text.

use atlas_audio::{Bus, PickMode, SoundAsset, SoundClip, Span, StealRule};
use atlas_core::fuzz::mutations;

use crate::sound_asset_of;

fn document(body: &str) -> String {
    format!("//! atlas sound_asset 1\n{body}\n")
}

const WHOLE: &str = r#"{
  clips: [
    { sound: "sounds/a.wav", gain: 0.5, pitch: 2, delay_ms: 10.5, weight: 3.0 },
    { sound: "sounds/b.wav" },
  ],
  mode: "random", avoid_repeat: false,
  volume: [0.5, 1], pitch: [0.9, 1.1], delay_ms: [0.0, 20.0],
  cooldown_ms: 50.0, max_instances: 4, steal: "furthest", bus: "music",
}"#;

#[test]
fn a_sound_asset_is_read_with_its_defaults() {
    let whole = sound_asset_of("a.atl", &document(WHOLE)).unwrap();
    let first = SoundClip {
        gain: 0.5,
        pitch: 2.0,
        delay_ms: 10.5,
        weight: 3.0,
        ..SoundClip::new("sounds/a.wav")
    };
    let expected = SoundAsset {
        mode: PickMode::Random,
        avoid_repeat: false,
        volume: Span { min: 0.5, max: 1.0 },
        pitch: Span { min: 0.9, max: 1.1 },
        delay_ms: Span {
            min: 0.0,
            max: 20.0,
        },
        cooldown_ms: 50.0,
        max_instances: Some(4),
        steal: StealRule::Furthest,
        bus: Some(Bus::Music),
        ..SoundAsset::new(vec![first, SoundClip::new("sounds/b.wav")])
    };
    assert_eq!(whole, expected);
    let least = sound_asset_of("a.atl", &document("{ clips: [{ sound: \"a.wav\" }] }")).unwrap();
    assert_eq!(least, SoundAsset::plain("a.wav"));
    for (name, mode) in [
        ("random", PickMode::Random),
        ("shuffle", PickMode::Shuffle),
        ("sequence", PickMode::Sequence),
        ("layer", PickMode::Layer),
    ] {
        let text = document(&format!(
            "{{ clips: [{{ sound: \"a.wav\" }}], mode: \"{name}\" }}"
        ));
        assert_eq!(sound_asset_of("a.atl", &text).unwrap().mode, mode);
    }
    for (name, steal) in [
        ("oldest", StealRule::Oldest),
        ("quietest", StealRule::Quietest),
        ("furthest", StealRule::Furthest),
        ("none", StealRule::None),
    ] {
        let text = document(&format!(
            "{{ clips: [{{ sound: \"a.wav\" }}], steal: \"{name}\" }}"
        ));
        assert_eq!(sound_asset_of("a.atl", &text).unwrap().steal, steal);
    }
    for (name, bus) in [
        ("effects", Bus::Effects),
        ("music", Bus::Music),
        ("master", Bus::Master),
    ] {
        let text = document(&format!(
            "{{ clips: [{{ sound: \"a.wav\" }}], bus: \"{name}\" }}"
        ));
        assert_eq!(sound_asset_of("a.atl", &text).unwrap().bus, Some(bus));
    }
}

#[test]
fn a_sound_asset_with_a_bad_field_is_a_coded_error() {
    let cases = [
        ("the header", "//! atlas scene 1\n{}\n".to_owned()),
        ("clips", document("{}")),
        ("clips", document("{ clips: 3 }")),
        ("clips", document("{ clips: [] }")),
        ("clips[0]", document("{ clips: [3] }")),
        ("clips[0].sound", document("{ clips: [{ gain: 1.0 }] }")),
        ("clips[0].sound", document("{ clips: [{ sound: 3 }] }")),
        (
            "clips[0].sound",
            document("{ clips: [{ sound: \"b.atl\" }] }"),
        ),
        (
            "clips[0].gain",
            document("{ clips: [{ sound: \"a.wav\", gain: \"x\" }] }"),
        ),
        (
            "clips[0].gain",
            document("{ clips: [{ sound: \"a.wav\", gain: -1.0 }] }"),
        ),
        (
            "clips[0].loop",
            document("{ clips: [{ sound: \"a.wav\", loop: true }] }"),
        ),
        (
            "clips[0].weight",
            document("{ clips: [{ sound: \"a.wav\", weight: 1.0 }], mode: \"layer\" }"),
        ),
    ];
    let one = |rest: &str| document(&format!("{{ clips: [{{ sound: \"a.wav\" }}], {rest} }}"));
    let rest = [
        ("priority", "priority: 3"),
        ("mode", "mode: \"first\""),
        ("mode", "mode: 1"),
        ("avoid_repeat", "avoid_repeat: 1"),
        ("avoid_repeat", "mode: \"shuffle\", avoid_repeat: true"),
        ("volume", "volume: 1.0"),
        ("volume", "volume: [1.0]"),
        ("volume", "volume: [1.0, 0.5]"),
        ("pitch", "pitch: [0.0, 1.0]"),
        ("delay_ms", "delay_ms: [\"a\", 1.0]"),
        ("cooldown_ms", "cooldown_ms: -1"),
        ("max_instances", "max_instances: 0"),
        ("max_instances", "max_instances: -1"),
        ("max_instances", "max_instances: 1.5"),
        ("max_instances", "max_instances: 9000000000"),
        ("steal", "steal: \"newest\""),
        ("bus", "bus: \"voices\""),
    ];
    let cases = cases
        .into_iter()
        .chain(rest.map(|(field, text)| (field, one(text))));
    for (field, text) in cases {
        let error = sound_asset_of("sounds/a.atl", &text).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-AUDIO-0013", "{text}");
        let said = error.to_string();
        assert!(
            said.contains("sounds/a.atl") && said.contains(&format!("at {field}:")),
            "{field}: {said}"
        );
    }
    // A version this build does not read and text that is no document keep their own codes.
    let newer = "//! atlas sound_asset 2\n{ clips: [{ sound: \"a.wav\" }] }\n";
    for text in [newer, "clips", ""] {
        let error = sound_asset_of("a.atl", text).unwrap_err();
        assert!(
            error.code().to_string().starts_with("ATL-FORMAT-"),
            "{error}"
        );
    }
}

#[test]
fn damaged_sound_assets_never_panic() {
    let text = document(WHOLE);
    let mut read = 0;
    for bytes in mutations(text.as_bytes(), 20_000) {
        let damaged = String::from_utf8_lossy(&bytes);
        if let Ok(asset) = sound_asset_of("a.atl", &damaged) {
            asset.check("a.atl").unwrap();
            read += 1;
        }
    }
    assert!(read > 100, "{read} damaged documents still read");
}
