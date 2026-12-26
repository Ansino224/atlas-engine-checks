//! The `spawn_state` section of a save: the fixture of every version reads and is written as it
//! is, and what is not a spawn state is a coded error.

use super::{spawn_state_of, spawn_state_text};

const V1: &str = include_str!("../tests/fixtures/formats/spawn_state/v1/spawns.atl");

#[test]
fn old_spawn_state_fixtures_load() {
    assert_eq!(spawn_state_of("slot", V1.as_bytes()).unwrap(), 15_000);
    assert_eq!(spawn_state_text(15_000).unwrap(), V1, "as it is written");
    let text = spawn_state_text(u64::MAX).unwrap();
    assert_eq!(spawn_state_of("slot", text.as_bytes()).unwrap(), u64::MAX);
}

#[test]
fn what_is_not_a_spawn_state_is_refused() {
    let refused = [
        "not a document".to_owned(),
        V1.replace("spawn_state 1", "clock_state 1"),
        V1.replace("counter", "count"),
        V1.replace("15000", "-1"),
        V1.replace("15000", "1.5"),
        V1.replace("15000,", "15000, more: 1,"),
        V1.replace("spawn_state 1", "spawn_state 2"),
    ];
    for text in refused {
        let error = spawn_state_of("slot", text.as_bytes())
            .unwrap_err()
            .to_string();
        assert!(error.contains("ATL-"), "{text}: {error}");
    }
    assert!(spawn_state_of("slot", &[0xff, 0xfe]).is_err());
}
