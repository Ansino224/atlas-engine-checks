//! The `script_state` document: what is written reads back to the last bit, its limits hold,
//! and the fixtures of every version load.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_script_lua::{STATE_BYTES, STATE_DEPTH, STATE_ENTRIES};
use proptest::prelude::*;

use super::*;

/// A number as a script may hold it: any bits, and the ones that are written in another way.
fn number() -> impl Strategy<Value = f64> {
    prop_oneof![
        any::<u64>().prop_map(f64::from_bits),
        Just(-0.0),
        Just(f64::NEG_INFINITY),
        Just(f64::from_bits(0x7ff0_0000_0000_0001)),
        (-9i32..9).prop_map(f64::from),
    ]
}

fn variable_value() -> impl Strategy<Value = ScriptValue> {
    prop_oneof![
        any::<bool>().prop_map(ScriptValue::Bool),
        any::<i32>().prop_map(ScriptValue::I32),
        any::<i64>().prop_map(ScriptValue::I64),
        any::<u32>().prop_map(ScriptValue::U32),
        any::<u64>().prop_map(ScriptValue::U64),
        any::<u32>().prop_map(|b| ScriptValue::F32(f32::from_bits(b))),
        number().prop_map(ScriptValue::F64),
        ".{0,6}".prop_map(|s| ScriptValue::Str(s.into())),
    ]
}

fn bytes() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        proptest::collection::vec(any::<u8>(), 0..6),
        ".{0,6}".prop_map(String::into_bytes),
    ]
}

fn key() -> impl Strategy<Value = LuaKey> {
    prop_oneof![
        any::<i64>().prop_map(LuaKey::Int),
        bytes().prop_map(LuaKey::Text)
    ]
}

fn lua_value() -> impl Strategy<Value = LuaValue> {
    let leaf = prop_oneof![
        Just(LuaValue::Gone),
        any::<bool>().prop_map(LuaValue::Bool),
        any::<i64>().prop_map(LuaValue::Int),
        number().prop_map(LuaValue::Float),
        bytes().prop_map(LuaValue::Text),
    ];
    leaf.prop_recursive(4, 24, 4, |inner| {
        proptest::collection::btree_map(key(), inner, 0..4)
            .prop_map(|entries| LuaValue::Table(entries.into_iter().collect()))
    })
}

fn known() -> impl Strategy<Value = Known> {
    let variables = proptest::collection::btree_map("[a-z]{1,4}", variable_value(), 0..6)
        .prop_map(|v| Known::Variables(v.into_iter().rev().collect()));
    let random = proptest::option::of(any::<(u64, u64)>().prop_map(|(a, b)| [a, b | 1]));
    let list = proptest::collection::btree_map(key(), (lua_value(), any::<bool>()), 0..6);
    let globals = (random, list).prop_map(|(random, list)| {
        let globals = list
            .into_iter()
            .map(|(name, (value, late))| LuaGlobal {
                name,
                // What a script made while it ran is there, or the save does not say it.
                late: late && value != LuaValue::Gone,
                value,
            })
            .collect();
        Known::Globals(LuaState { random, globals })
    });
    prop_oneof![variables, globals]
}

fn read(text: &str) -> Result<ScriptState> {
    script_state_of("s", text.as_bytes())
}

/// The state of one Lua script whose global `t` is `value`.
fn one(value: LuaValue) -> ScriptState {
    let globals = vec![LuaGlobal {
        name: LuaKey::Text(b"t".to_vec()),
        value,
        late: false,
    }];
    let state = LuaState {
        random: None,
        globals,
    };
    ScriptState {
        scripts: BTreeMap::from([("a.lua".to_owned(), Known::Globals(state))]),
        ..ScriptState::default()
    }
}

/// Equal to the last bit: the text of a state says all of it, and NaN is not equal to itself.
fn same(a: &ScriptState, b: &ScriptState) -> bool {
    // `Debug` writes every NaN alike, so the bits are compared through the text.
    script_state_text(a).unwrap() == script_state_text(b).unwrap()
}

proptest! {
    #[test]
    fn a_state_reads_back_as_it_was_written(
        scripts in proptest::collection::btree_map("[a-z/.]{1,9}", known(), 0..4),
        sounds in 0..=MAX_SOUNDS,
        pointer in any::<bool>(),
    ) {
        let state = ScriptState { scripts, sounds, pointer };
        let back = read(&script_state_text(&state).unwrap()).unwrap();
        prop_assert!(same(&back, &state));
        prop_assert_eq!(back.scripts.len(), state.scripts.len());
        prop_assert_eq!((back.sounds, back.pointer), (sounds, pointer));
    }

    /// All but a NaN, which stays one: its bits are the processor's.
    #[test]
    fn a_number_keeps_its_bits(bits in any::<u64>(), narrow in any::<u32>()) {
        let variables = vec![
            ("wide".to_owned(), ScriptValue::F64(f64::from_bits(bits))),
            ("narrow".to_owned(), ScriptValue::F32(f32::from_bits(narrow))),
        ];
        let state = ScriptState {
            scripts: BTreeMap::from([("a.as".to_owned(), Known::Variables(variables))]),
            ..ScriptState::default()
        };
        let back = read(&script_state_text(&state).unwrap()).unwrap();
        let Some(Known::Variables(read)) = back.scripts.get("a.as") else {
            panic!("variables");
        };
        let found: Vec<u64> = read.iter().map(|(_, v)| v.to_bits()).collect();
        let wide = if f64::from_bits(bits).is_nan() { 0x7ff8_0000_0000_0000 } else { bits };
        let narrow = if f32::from_bits(narrow).is_nan() { 0x7fc0_0000 } else { narrow };
        prop_assert_eq!(found, vec![wide, u64::from(narrow)]);
    }
}

#[test]
fn the_largest_state_of_a_script_is_written_and_read() {
    // The longest text, of the bytes that take most when written, and one that is not UTF-8.
    for byte in [b'"', 0, 0xff] {
        let state = one(LuaValue::Text(vec![byte; STATE_BYTES]));
        assert_eq!(read(&script_state_text(&state).unwrap()).unwrap(), state);
    }
    // The most entries.
    let entries = (1..).take(STATE_ENTRIES);
    let list = entries
        .map(|i| (LuaKey::Int(i), LuaValue::Int(i)))
        .collect();
    let state = one(LuaValue::Table(list));
    assert_eq!(read(&script_state_text(&state).unwrap()).unwrap(), state);
    // The deepest table, with the key that takes most.
    let mut deep = LuaValue::Bool(true);
    for _ in 0..STATE_DEPTH {
        deep = LuaValue::Table(vec![(LuaKey::Text(vec![0xff]), deep)]);
    }
    let state = one(deep);
    assert_eq!(read(&script_state_text(&state).unwrap()).unwrap(), state);
}

/// The longest text the VM makes is no more than what a Lua script may keep.
#[test]
fn the_longest_text_of_a_variable_is_written_and_read() {
    let text = "\0".repeat(1 << 20); // the text limit of a call in atlas-vm
    let variables = vec![("s".to_owned(), ScriptValue::Str(text.into()))];
    let state = ScriptState {
        scripts: BTreeMap::from([("a.as".to_owned(), Known::Variables(variables))]),
        ..ScriptState::default()
    };
    assert_eq!(read(&script_state_text(&state).unwrap()).unwrap(), state);
}

#[test]
fn scripts_that_hold_too_much_together_refuse_the_save() {
    let text = LuaValue::Text(vec![b'"'; STATE_BYTES]);
    let scripts = (0..9).map(|n| {
        let Known::Globals(state) = one(text.clone()).scripts["a.lua"].clone() else {
            panic!("globals");
        };
        (format!("{n}.lua"), Known::Globals(state))
    });
    let state = ScriptState {
        scripts: scripts.collect(),
        ..ScriptState::default()
    };
    let error = script_state_text(&state).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SAVE-0011");
    assert!(error.to_string().contains("16777216 bytes"), "{error}");
}

#[test]
fn a_document_that_is_not_a_script_state_is_refused() {
    let of = |body: &str| format!("//! atlas script_state 1\n{body}\n");
    let variables = |list: &str| {
        of(&format!(
            "{{ scripts: [{{ file: \"a.as\", variables: {list} }}] }}"
        ))
    };
    let globals = |list: &str| {
        of(&format!(
            "{{ scripts: [{{ file: \"a.lua\", globals: {list} }}] }}"
        ))
    };
    let good = [
        of("{ scripts: [] }"),
        variables("[[\"a\", \"u32\", 4294967295], [\"b\", \"f32\", 0.5]]"),
        globals("[[1, \"gone\"], [[\"ff\"], \"hex\", \"c3\"], [\"a\", \"int\", 2, \"late\"]]"),
    ];
    let good = good
        .iter()
        .filter(|text| script_state_of("s", text.as_bytes()).is_ok());
    assert_eq!(good.count(), 2, "integers come before texts");
    let keys =
        globals("[[1, \"gone\"], [\"a\", \"int\", 2, \"late\"], [[\"ff\"], \"hex\", \"c3\"]]");
    read(&keys).unwrap();
    let bad = [
        of("[]"),
        of("{ scripts: 1 }"),
        of("{ scripts: [1] }"),
        of("{ scripts: [{ file: \"a\" }] }"),
        of("{ scripts: [{ file: \"a\", variables: [], globals: [] }] }"),
        of("{ scripts: [{ file: \"a\", variables: [] }, { file: \"a\", variables: [] }] }"),
        of("{ scripts: [], sounds: -1 }"),
        of("{ scripts: [], sounds: 4611686018427387905 }"),
        of("{ scripts: [], pointer: 1 }"),
        variables("[[\"a\", \"i32\", 2147483648]]"),
        variables("[[\"a\", \"u32\", 4294967296]]"),
        variables("[[\"a\", \"u64\", -1]]"),
        variables("[[\"a\", \"f32\", 0.1]]"),
        variables("[[\"a\", \"f64\", nan]]"),
        variables("[[\"a\", \"f64\", 1]]"),
        variables("[[\"a\", \"f64_bits\", 1]]"),
        variables("[[\"a\", \"f32_bits\", 1]]"),
        variables("[[\"a\", \"text\", 1]]"),
        variables("[[\"a\", \"hex\", \"ff\"]]"),
        variables("[[\"a\", \"bool\"]]"),
        variables("[[\"a\", \"bool\", true], [\"a\", \"bool\", true]]"),
        globals("[[\"a\", \"gone\", 1]]"),
        globals("[[\"a\", \"hex\", \"41\"]]"),
        globals("[[\"a\", \"hex\", \"fff\"]]"),
        globals("[[\"a\", \"hex\", \"fg\"]]"),
        globals("[[[\"41\"], \"int\", 1]]"),
        globals("[[1.5, \"int\", 1]]"),
        globals("[[\"b\", \"int\", 1], [\"a\", \"int\", 1]]"),
        globals("[[\"a\", \"table\", [[2, \"int\", 1], [1, \"int\", 1]]]]"),
        globals("[[\"a\", \"table\", [[1, \"int\", 1], [1, \"int\", 1]]]]"),
        of("{ scripts: [{ file: \"a.lua\", random: [1, 2], globals: [] }] }"),
        of("{ scripts: [{ file: \"a.lua\", random: [1], globals: [] }] }"),
    ];
    for text in bad {
        let error = read(&text).expect_err(&text);
        assert_eq!(error.code().to_string(), "ATL-SAVE-0010", "{text}");
    }
    // A later version, another document and what is not text.
    let later = read("//! atlas script_state 2\n{ scripts: [] }\n").unwrap_err();
    assert!(
        later.code().to_string().starts_with("ATL-FORMAT"),
        "{later}"
    );
    assert!(read("//! atlas game_state 1\n{ scripts: [] }\n").is_err());
    assert!(script_state_of("s", &[0xff]).is_err());
    // Deeper than any script can hold: refused by the reader, before anything is built.
    let deep = format!("{}{}", "[".repeat(5000), "]".repeat(5000));
    assert!(read(&globals(&deep)).is_err());
}

/// The state the fixture of version 1 holds.
fn fixture() -> ScriptState {
    let text = |t: &str| LuaKey::Text(t.as_bytes().to_vec());
    let variables = [
        ("open", ScriptValue::Bool(true)),
        ("steps", ScriptValue::I32(-3)),
        ("touched", ScriptValue::I64(4_294_967_297)),
        ("mask", ScriptValue::U32(4_000_000_000)),
        ("seed", ScriptValue::U64(u64::MAX)),
        ("weight", ScriptValue::F32(0.1)),
        ("angle", ScriptValue::F64(-0.0)),
        ("best", ScriptValue::F64(f64::INFINITY)),
        ("ratio", ScriptValue::F32(f32::NAN)),
    ];
    let variables = variables.map(|(name, value)| (name.to_owned(), value));
    let table = |entries: Vec<(LuaKey, LuaValue)>| LuaValue::Table(entries);
    let globals = [
        (LuaKey::Int(1), LuaValue::Bool(false), true),
        (text("coins"), LuaValue::Int(3), false),
        (text("first"), LuaValue::Gone, false),
        (
            text("items"),
            table(vec![
                (LuaKey::Int(1), LuaValue::Text(b"key \"a\"".to_vec())),
                (LuaKey::Int(2), table(vec![])),
                (text("made"), LuaValue::Float(2.0)),
                (LuaKey::Text(vec![0xff, 0x00]), LuaValue::Text(vec![0xfe])),
            ]),
            false,
        ),
        (text("none"), LuaValue::Float(f64::NEG_INFINITY), true),
    ];
    let globals = globals.map(|(name, value, late)| LuaGlobal { name, value, late });
    let lua = LuaState {
        random: Some([9_223_372_036_854_775_809, 43]),
        globals: globals.to_vec(),
    };
    ScriptState {
        scripts: BTreeMap::from([
            ("scripts/bag.lua".to_owned(), Known::Globals(lua)),
            (
                "scripts/door.as".to_owned(),
                Known::Variables(variables.to_vec()),
            ),
        ]),
        sounds: 12,
        pointer: true,
    }
}

#[test]
fn old_script_state_fixtures_load() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats/script_state/v1");
    let text = std::fs::read_to_string(folder.join("every_type.atl")).unwrap();
    assert!(same(&read(&text).unwrap(), &fixture()));
    assert_eq!(text, script_state_text(&fixture()).unwrap());
    // The texts of ASL-1 (2026-12-23) are one more type of the same version.
    let texts = [("name", "caf\u{e9}\n\"x\""), ("none", "")];
    let texts = texts.map(|(name, text)| (name.to_owned(), ScriptValue::Str(text.into())));
    let state = ScriptState {
        scripts: BTreeMap::from([(
            "scripts/sign.as".to_owned(),
            Known::Variables(texts.to_vec()),
        )]),
        ..ScriptState::default()
    };
    let text = std::fs::read_to_string(folder.join("text_variable.atl")).unwrap();
    assert_eq!(read(&text).unwrap(), state);
    assert_eq!(text, script_state_text(&state).unwrap());
}

/// The bits of a number that is none are the processor's (its sign differs between x86-64 and
/// aarch64), and no script reads them: equal states of two machines are equal bytes.
#[test]
fn every_nan_is_written_alike() {
    let written = |wide: u64, narrow: u32| {
        let variables = vec![
            ("wide".to_owned(), ScriptValue::F64(f64::from_bits(wide))),
            (
                "narrow".to_owned(),
                ScriptValue::F32(f32::from_bits(narrow)),
            ),
        ];
        let mut state = one(LuaValue::Table(vec![(
            LuaKey::Int(1),
            LuaValue::Float(f64::from_bits(wide)),
        )]));
        let _ = state
            .scripts
            .insert("a.as".to_owned(), Known::Variables(variables));
        script_state_text(&state).unwrap()
    };
    let aarch64 = written(0x7ff8_0000_0000_0000, 0x7fc0_0000);
    assert_eq!(written(0xfff8_0000_0000_0000, 0xffc0_0000), aarch64);
    assert_eq!(written(0x7ff0_0000_0000_0001, 0xff80_0001), aarch64);
    assert_ne!(written(0x7ff0_0000_0000_0000, 0x7f80_0000), aarch64);
}
