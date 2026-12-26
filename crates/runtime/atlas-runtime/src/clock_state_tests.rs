//! The `clock_state` section of a save: the fixture of every version reads, the text is written
//! as the fixture, an event keeps the exact identifier of its entity (also one that is gone),
//! and a section that is not one, or a clock that never was, is a coded error.

use atlas_sim::{Clock, Event, SystemClock};

use super::{clock_state_of, clock_state_text, entities_at};

const V1: &str = include_str!("../tests/fixtures/formats/clock_state/v1/clock.atl");

fn clock() -> Clock {
    let entities = entities_at(&[(3, 2), (3, 1)]).unwrap();
    let event = |kind, data, key: Option<(u32, u32)>| Event {
        kind,
        entity: key.map(|key| entities[&key]),
        data,
    };
    let system = |name: &str, runs, last_run, deferred_since| SystemClock {
        name: name.to_owned(),
        runs,
        last_run,
        deferred_since,
    };
    Clock {
        tick: 300,
        events: vec![
            (300, event(2, 0, None)),
            (340, event(1, 7, Some((3, 2)))),
            (340, event(1, 9, Some((3, 1)))),
        ],
        systems: vec![
            system("anim.play", 300, Some(299), None),
            system("costly", 120, Some(297), Some(298)),
            system("menu", 0, None, None),
        ],
    }
}

#[test]
fn old_clock_state_fixtures_load() {
    assert_eq!(clock_state_of("slot", V1.as_bytes()).unwrap(), clock());
    assert_eq!(clock_state_text(&clock()).unwrap(), V1, "as it is written");
    let fresh = Clock::default();
    let text = clock_state_text(&fresh).unwrap();
    assert_eq!(clock_state_of("slot", text.as_bytes()).unwrap(), fresh);
}

#[test]
fn an_identifier_is_made_from_its_parts() {
    let keys = [(0, 0), (5, 3), (5, 4), (2, 9), (5, 3)];
    let entities = entities_at(&keys).unwrap();
    assert_eq!(entities.len(), 4);
    for (key, entity) in &entities {
        assert_eq!(*key, (entity.index(), entity.generation()));
    }
    assert!(entities_at(&[(super::MAX_INDEX, 0)]).is_none(), "too far");
    assert!(entities_at(&[(super::MAX_INDEX - 1, 0)]).is_some());
    assert!(entities_at(&[]).unwrap().is_empty());
}

#[test]
fn what_is_not_a_clock_is_refused() {
    let refused = [
        "not a document".to_owned(),
        V1.replace("clock_state 1", "physics_state 1"),
        V1.replace("clock_state 1", "clock_state 2"),
        V1.replace("tick: 300,\n  events", "tick: -1,\n  events"),
        V1.replace("runs: 0,", "runs: \"none\","),
        V1.replace("name: \"menu\",", "name: 4,"),
        V1.replace("deferred_since: 298", "deferred_since: \"x\""),
        V1.replace("generation: 2", "generation: 4294967296"),
        V1.replace("kind: 2,", "kind: 4294967296,"),
        V1.replace("data: 0,", ""),
        V1.replace("  systems: [", "  systems: 3,\n  old: ["),
        // A clock that never was: an event before its tick, a system that ran at or after it.
        V1.replace("tick: 300,\n      kind: 2", "tick: 299,\n      kind: 2"),
        V1.replace("last_run: 299", "last_run: 300"),
        V1.replace("deferred_since: 298", "deferred_since: 300"),
    ];
    for text in &refused {
        assert_ne!(text, V1);
        let error = clock_state_of("slot", text.as_bytes()).unwrap_err();
        assert!(error.code().to_string().starts_with("ATL-"), "{text}");
    }
    assert_eq!(
        clock_state_of("slot", &[0xff, 0xfe])
            .unwrap_err()
            .code()
            .to_string(),
        "ATL-SAVE-0010"
    );
}
