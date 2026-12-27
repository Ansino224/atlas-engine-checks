use std::collections::{BTreeMap, BTreeSet};

use atlas_lang::Type;

use super::{Call, Kind, Param, Permission, Permissions, CALLS};
use crate::Bindings;

fn row(flat: &str) -> &'static Call {
    CALLS.iter().find(|c| c.flat == flat).unwrap()
}

#[test]
fn every_row_is_complete_and_every_name_is_one_call() {
    let mut forms: BTreeMap<&str, Vec<Vec<Param>>> = BTreeMap::new();
    let mut names: BTreeMap<&str, &str> = BTreeMap::new();
    for call in CALLS {
        let Call { name, flat, .. } = *call;
        let word = |w: &str| {
            w.starts_with(|c: char| c.is_ascii_lowercase())
                && w.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        };
        let (group, member) = name.split_once('.').unwrap();
        assert!(word(group) && word(member) && word(flat), "{name} {flat}");
        // The forms of a call differ in the count of their arguments, or in the types of their
        // values, and never in a name: a name is part of the link.
        let takes: Vec<Param> = call.params.iter().map(|a| a.takes).collect();
        let forms = forms.entry(flat).or_default();
        for other in forms.iter().filter(|f| f.len() == takes.len()) {
            assert_ne!(*other, takes, "{flat} has one form twice");
            let value = |p: &Param| matches!(p, Param::Value(_));
            assert!(takes.iter().chain(other).all(value), "{flat}");
        }
        forms.push(takes);
        assert_eq!(*names.entry(name).or_insert(flat), flat, "{name}");
        assert!(call.doc.ends_with('.') && call.doc.len() > 5, "{name}");
        assert!(
            call.unit.is_empty() || call.ret == Some(Type::F64),
            "{name}"
        );
        let args: BTreeSet<&str> = call.params.iter().map(|a| a.name).collect();
        assert_eq!(args.len(), call.params.len(), "{name}");
        for arg in call.params {
            let number = arg.takes == Param::Value(Type::F64);
            assert!(arg.unit.is_empty() || number, "{name}: {}", arg.name);
        }
    }
    let flats: BTreeSet<&str> = names.values().copied().collect();
    assert_eq!(
        flats.len(),
        names.len(),
        "one grouped name for each flat one"
    );
}

#[test]
fn a_call_is_found_by_its_flat_name_and_its_arguments() {
    let bindings = Bindings::default();
    assert_eq!(bindings.call("log_info", 1).unwrap().params.len(), 1);
    assert_eq!(bindings.call("log_info", 2).unwrap().params.len(), 2);
    assert_eq!(bindings.call("log_info", 7).unwrap().params.len(), 1);
    assert!(bindings.call("input.down", 1).is_none());
    // The forms of as many arguments come narrow first, so the first that fits loses nothing.
    let forms = |flat, count| {
        let forms = bindings.forms(flat, count);
        forms.map(|c| c.ret).collect::<Vec<_>>()
    };
    for flat in ["abs", "min", "max", "clamp"] {
        let count = row(flat).params.len();
        let found = forms(flat, count);
        assert_eq!(found, [Type::I32, Type::I64, Type::F64].map(Some), "{flat}");
        assert!(forms(flat, count + 1).is_empty());
    }
    assert_eq!(forms("sqrt", 1), [Some(Type::F64)]);
    assert!(bindings.with_calls(&[]).call("dt", 0).is_none());
}

#[test]
fn an_import_is_the_row_of_its_name_and_types() {
    let bindings = Bindings::default();
    let linked = |name: &str, params: &[Type], ret| {
        let found = bindings.linked(name, params, ret);
        found.map(|(c, n)| (c.name, n))
    };
    let names = |list: &[&str]| list.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        linked("dt", &[], Some(Type::F64)),
        Some(("tick.length", names(&[])))
    );
    assert_eq!(
        linked("setting_is:display.mode:window", &[], Some(Type::Bool)),
        Some(("settings.is", names(&["display.mode", "window"])))
    );
    // The text of a log line is a value; its category is a name.
    let text = [Type::Str];
    assert_eq!(
        linked("log_info:ai", &text, None),
        Some(("log.info", names(&["ai"])))
    );
    assert_eq!(
        linked("log_info", &text, None),
        Some(("log.info", names(&[])))
    );
    let seven = [Type::F64; 7];
    let hit = Some(Type::Bool);
    assert_eq!(
        linked("ray_cast:", &seven, hit),
        Some(("physics.ray", names(&[""])))
    );
    for ty in [Type::I32, Type::I64, Type::F64] {
        let found = bindings.linked("min", &[ty, ty], Some(ty)).unwrap().0;
        assert_eq!((found.name, found.ret), ("math.min", Some(ty)));
    }
    for (name, params, ret) in [
        ("min", &[Type::I32, Type::I64][..], Some(Type::I64)),
        ("dt", &[], None),
        ("dt:a", &[], Some(Type::F64)),
        ("log_info", &[], None),
        ("log_info:ai:b", &text, None),
        ("sin", &[Type::F32], Some(Type::F64)),
        ("ray_cast", &seven, hit),
        ("log_enabled:debug", &text, hit),
        ("get:Mover.speed", &[], Some(Type::F64)),
        ("no_such_call", &[], None),
    ] {
        assert_eq!(linked(name, params, ret), None, "{name}");
    }
}

#[test]
fn a_permission_is_its_own_bit() {
    let mut all: Vec<Permission> = CALLS.iter().map(|c| c.permission).collect();
    all.sort_by_key(|p| p.name());
    all.dedup();
    assert_eq!(all.len(), 13, "every permission has a call");
    for one in &all {
        let only = Permissions::NONE.with(*one);
        let rest = Permissions::PROJECT.without(*one);
        for other in &all {
            assert_eq!(only.has(*other), other == one, "{}", one.name());
            assert_eq!(rest.has(*other), other != one, "{}", one.name());
        }
    }
}

#[test]
fn the_forms_of_a_call_are_of_one_kind_and_permission() {
    for call in CALLS {
        let first = row(call.flat);
        assert_eq!(first.kind(), call.kind(), "{}", call.flat);
        assert_eq!(first.permission, call.permission, "{}", call.flat);
    }
    assert_eq!(row("dt").kind(), Kind::Pure);
}

#[test]
fn a_deterministic_module_may_make_what_the_world_and_its_input_answer() {
    let strict = Permissions::PROJECT.deterministic();
    for call in CALLS {
        assert!(Permissions::PROJECT.allow(call), "{}", call.flat);
        assert_eq!(strict.allow(call), call.deterministic(), "{}", call.flat);
        assert!(
            !strict.without(call.permission).allow(call),
            "{}",
            call.flat
        );
        assert!(!Permissions::NONE.allow(call), "{}", call.flat);
        // Nothing else of the set changes.
        assert!(strict.has(call.permission), "{}", call.flat);
        assert!(!Permissions::NONE.deterministic().has(call.permission));
        if call.kind() != Kind::Single {
            assert!(call.deterministic(), "{}", call.flat);
        }
    }
}

#[test]
fn every_call_of_the_examples_is_in_the_table() {
    // What the programs of the grammar page call and no script could (its section 12).
    let calls = [
        ("input.vector", "action_vector", Permission::Input),
        ("entity.play", "entity_play", Permission::Animation),
        ("entity.face", "entity_face", Permission::Basic),
        ("entity.rotate_y", "entity_rotate_y", Permission::Basic),
        ("ui.set_text", "ui_set_text", Permission::Interface),
        ("game.restart", "restart_game", Permission::Game),
        ("scene.change", "change_scene", Permission::Game),
        ("character.walk", "character_walk", Permission::Physics),
        ("character.jump", "character_jump", Permission::Physics),
        (
            "character.grounded",
            "character_grounded",
            Permission::Physics,
        ),
        ("random.real", "random_real", Permission::Basic),
        ("random.in_circle", "random_in_circle", Permission::Basic),
        ("random.point", "random_point", Permission::Basic),
    ];
    for (name, flat, permission) in calls {
        let call = CALLS.iter().find(|c| c.name == name);
        let call = call.unwrap_or_else(|| panic!("no call {name}"));
        assert_eq!(call.flat, flat);
        assert_eq!(call.permission, permission, "{name}");
        assert!(call.deterministic(), "{name}: a replay repeats it");
    }
}
