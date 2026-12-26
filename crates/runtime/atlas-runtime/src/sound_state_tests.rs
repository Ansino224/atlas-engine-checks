//! The `sound_state` section: round trip, the version 1 fixture, refusals and damaged bytes.

use std::collections::BTreeMap;

use atlas_audio::{AssetMemory, PickState};
use atlas_core::fuzz::mutations;

use super::{sound_state_of, sound_state_text};

const V1: &str = include_str!("../tests/fixtures/formats/sound_state/v1/sounds.atl");

fn memory() -> BTreeMap<String, AssetMemory> {
    let one = AssetMemory {
        picks: PickState {
            plays: 4,
            last: Some(2),
            order: vec![1, 0],
        },
        wait: 6,
    };
    BTreeMap::from([
        ("sounds/door.wav".to_owned(), AssetMemory::default()),
        ("sounds/steps.atl".to_owned(), one),
    ])
}

#[test]
fn old_sound_state_fixtures_load() {
    assert_eq!(sound_state_of("slot", V1.as_bytes()).unwrap(), memory());
    assert_eq!(sound_state_text(&memory()).unwrap(), V1, "as it is written");
    let none = BTreeMap::new();
    let text = sound_state_text(&none).unwrap();
    assert_eq!(sound_state_of("slot", text.as_bytes()).unwrap(), none);
}

#[test]
fn a_sound_state_that_is_not_one_is_a_coded_error() {
    let body = |rest: &str| format!("//! atlas sound_state 1\n{rest}\n");
    let one = |asset: &str| body(&format!("{{ assets: [{asset}] }}"));
    let bad = [
        "//! atlas scene 1\n{ assets: [] }\n".to_owned(),
        body("{}"),
        body("{ assets: 3 }"),
        one("3"),
        one("{ plays: 1, last: 0, order: [], wait: 0 }"),
        one("{ sound: \"a\", last: 0, order: [], wait: 0 }"),
        one("{ sound: \"a\", plays: 1, order: [], wait: 0 }"),
        one("{ sound: \"a\", plays: 1, last: 0, wait: 0 }"),
        one("{ sound: \"a\", plays: 1, last: 0, order: [] }"),
        one("{ sound: \"a\", plays: -1, last: 0, order: [], wait: 0 }"),
        one("{ sound: \"a\", plays: 1, last: -2, order: [], wait: 0 }"),
        one("{ sound: \"a\", plays: 1, last: 0, order: [-1], wait: 0 }"),
    ];
    for text in bad {
        let error = sound_state_of("slot", text.as_bytes()).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-SAVE-0010", "{text}");
    }
    let error = sound_state_of("slot", &[0xff]).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SAVE-0010");
    let newer = V1.replace("sound_state 1", "sound_state 2");
    let error = sound_state_of("slot", newer.as_bytes()).unwrap_err();
    assert!(error.code().to_string().starts_with("ATL-FORMAT-"));
}

#[test]
fn damaged_sound_states_never_panic() {
    let mut read = 0;
    for bytes in mutations(V1.as_bytes(), 5000) {
        read += usize::from(sound_state_of("slot", &bytes).is_ok());
    }
    assert!(read > 50, "{read} damaged documents still read");
}
