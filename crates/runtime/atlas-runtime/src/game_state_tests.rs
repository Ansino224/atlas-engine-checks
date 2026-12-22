//! The game values of a run (GS-1a): the rules of a value, the hash an empty state leaves out,
//! and the `game_state` section of a save (the fixture of every version reads, the text is
//! written as the fixture, values come back bit for bit, a section that is not one is a coded
//! error).

use atlas_script_as::{GameValue, GameValues, MAX_VALUES};

use super::{game_state_of, game_state_text, GameState, ScriptValues};

const V1: &str = include_str!("../tests/fixtures/formats/game_state/v1/game.atl");

fn state() -> GameState {
    let mut state = GameState::default();
    assert!(state.set("options.volume", GameValue::Number(0.1)));
    assert!(state.set("course.on", GameValue::Bool(true)));
    assert!(state.set("course.clock", GameValue::Number(12.5)));
    state
}

#[test]
fn old_game_state_fixtures_load() {
    assert_eq!(game_state_of("slot", V1.as_bytes()).unwrap(), state());
    assert_eq!(game_state_text(&state()).unwrap(), V1, "as it is written");
    let none = GameState::default();
    let text = game_state_text(&none).unwrap();
    assert_eq!(game_state_of("slot", text.as_bytes()).unwrap(), none);
}

#[test]
fn a_paused_state_and_whole_numbers_written_by_hand_read_back() {
    let text = "//! atlas game_state 1\n{ values: [{ name: \"laps\", number: 3 }, \
                { name: \"depth\", number: -2 }], paused: true }\n";
    let state = game_state_of("slot", text.as_bytes()).unwrap();
    assert!(state.paused());
    assert!(!state.is_empty());
    assert_eq!(state.value("laps"), Some(GameValue::Number(3.0)));
    assert_eq!(state.value("depth"), Some(GameValue::Number(-2.0)));
    // A paused state with no value is not empty and is in the hash.
    let paused = GameState {
        paused: true,
        ..GameState::default()
    };
    assert!(!paused.is_empty());
    assert_ne!(paused.hash(), 0);
    let back = game_state_text(&paused).unwrap();
    assert!(game_state_of("slot", back.as_bytes()).unwrap().paused());
    assert!(!GameState::default().paused());
}

#[test]
fn a_game_state_keeps_every_bit() {
    let mut state = GameState::default();
    let odd = [
        0.1,
        -1e-300,
        1.0 / 3.0,
        -0.0,
        123_456.789_012_345_6,
        f64::MIN_POSITIVE,
        f64::MAX,
        -7.0,
    ];
    for (k, v) in odd.iter().enumerate() {
        assert!(state.set(&format!("n{k}"), GameValue::Number(*v)));
        assert!(state.set(&format!("f{k}"), GameValue::Bool(k % 2 == 0)));
    }
    let text = game_state_text(&state).unwrap();
    let back = game_state_of("slot", text.as_bytes()).unwrap();
    let bits = |s: &GameState| -> Vec<(String, u64)> {
        s.values()
            .map(|(name, value)| match value {
                GameValue::Number(n) => (name.to_owned(), n.to_bits()),
                GameValue::Bool(b) => (name.to_owned(), u64::from(b)),
            })
            .collect()
    };
    assert_eq!(bits(&back), bits(&state));
    assert_eq!(back, state);
}

#[test]
fn a_game_state_that_is_not_one_is_a_coded_error() {
    let body = |rest: &str| format!("//! atlas game_state 1\n{rest}\n");
    let one = |item: &str| body(&format!("{{ values: [{item}], paused: false }}"));
    let bad = [
        "//! atlas scene 1\n{ values: [], paused: false }\n".to_owned(),
        body("{}"),
        body("{ values: [] }"),
        body("{ paused: false }"),
        body("{ values: 3, paused: false }"),
        body("{ values: [], paused: 0 }"),
        one("3"),
        one("{ number: 1.0 }"),
        one("{ name: 3, number: 1.0 }"),
        one("{ name: \"a\" }"),
        one("{ name: \"a\", number: true }"),
        one("{ name: \"a\", flag: 1 }"),
        one("{ name: \"a\", number: 1.0, flag: true }"),
        one("{ name: \"a\", number: nan }"),
        one("{ name: \"a\", number: inf }"),
        one("{ name: \"a-b\", number: 1.0 }"),
        one("{ name: \"\", flag: true }"),
        one("{ name: \"a\", number: 1.0 }, { name: \"a\", flag: true }"),
    ];
    for text in &bad {
        let error = game_state_of("slot", text.as_bytes()).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-SAVE-0010", "{text}");
    }
    let newer = "//! atlas game_state 2\n{ values: [], paused: false }\n";
    assert!(game_state_of("slot", newer.as_bytes()).is_err());
    assert!(game_state_of("slot", &[0xff, 0xfe]).is_err());
    assert!(game_state_of("slot", b"not a document").is_err());
    // More values than a run may hold is not a state either.
    let many: Vec<String> = (0..=MAX_VALUES)
        .map(|k| format!("{{ name: \"v{k}\", flag: true }}"))
        .collect();
    let error = game_state_of("slot", one(&many.join(", ")).as_bytes()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SAVE-0010");
}

#[test]
fn a_value_follows_the_rules_and_an_empty_state_hashes_to_nothing() {
    let mut state = GameState::default();
    assert!(state.is_empty());
    assert_eq!(state.hash(), 0, "an empty, unpaused state adds nothing");
    assert!(!state.set("a-b", GameValue::Number(1.0)));
    assert!(!state.set("x", GameValue::Number(f64::NAN)));
    assert!(!state.set("x", GameValue::Number(f64::INFINITY)));
    assert!(state.is_empty());
    assert!(state.set("x", GameValue::Number(2.0)));
    assert!(!state.is_empty());
    let one = state.hash();
    assert_ne!(one, 0);
    assert!(state.set("x", GameValue::Number(3.0)));
    let two = state.hash();
    assert_ne!(two, one, "the number is in the hash");
    assert!(state.set("x", GameValue::Bool(true)));
    assert_eq!(
        state.value("x"),
        Some(GameValue::Bool(true)),
        "the other kind replaces it"
    );
    assert_ne!(state.hash(), two, "the kind is in the hash");
    let mut renamed = GameState::default();
    assert!(renamed.set("y", GameValue::Bool(true)));
    assert_ne!(renamed.hash(), state.hash(), "the name is in the hash");
    // The cap: a new name past it is refused, a known one is still set.
    let mut full = GameState::default();
    for k in 0..MAX_VALUES {
        assert!(full.set(&format!("v{k}"), GameValue::Number(0.0)));
    }
    assert_eq!(full.len(), MAX_VALUES);
    assert!(!full.set("one.more", GameValue::Number(0.0)));
    assert!(full.set("v7", GameValue::Bool(false)));
    assert_eq!(full.len(), MAX_VALUES);
}

#[test]
fn script_values_answer_from_the_state_and_apply_what_a_call_sent() {
    let values = ScriptValues::new(state());
    assert_eq!(values.value("course.clock"), Some(GameValue::Number(12.5)));
    assert_eq!(values.count(), 3);
    values.send(vec![
        ("course.clock".to_owned(), GameValue::Number(13.0)),
        ("new.one".to_owned(), GameValue::Bool(true)),
        ("course.clock".to_owned(), GameValue::Number(14.0)),
    ]);
    assert_eq!(values.count(), 4);
    let state = values.into_state();
    assert_eq!(state.value("course.clock"), Some(GameValue::Number(14.0)));
    assert_eq!(state.value("new.one"), Some(GameValue::Bool(true)));
}
