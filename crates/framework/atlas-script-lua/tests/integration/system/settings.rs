//! The setting calls of a Lua script (`setting_set_number`, `setting_set_text`, `setting_number`,
//! `setting_is`), with the semantics of the `.as` ones (RR-2): the same script in both languages
//! answers the same and sends the same changes; an argument of the wrong kind fails the call with
//! `ATL-LUA-0010` and changes nothing.

use std::cell::RefCell;

use atlas_ecs::World;
use atlas_script::{Bindings, EntitySinks, Frame, RunSettings, SettingValue};
use atlas_script_as::ScriptSystem;

use super::common::{self, at_rest, get, load, mover};

/// The settings of a run: a volume from 0 to 1 and a mode of two names.
struct Store {
    volume: RefCell<f64>,
    mode: RefCell<String>,
    sent: RefCell<Vec<Vec<(String, SettingValue)>>>,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            volume: RefCell::new(1.0),
            mode: RefCell::new("windowed".to_owned()),
            sent: RefCell::default(),
        }
    }
}

impl RunSettings for Store {
    fn setting(&self, name: &str) -> Option<SettingValue> {
        match name {
            "audio.volume" => Some(SettingValue::Number(*self.volume.borrow())),
            "display.mode" => Some(SettingValue::Text(self.mode.borrow().clone())),
            _ => None,
        }
    }

    fn takes(&self, name: &str, value: &SettingValue) -> bool {
        match (name, value) {
            ("audio.volume", SettingValue::Number(n)) => (0.0..=1.0).contains(n),
            ("display.mode", SettingValue::Text(t)) => t == "windowed" || t == "borderless",
            _ => false,
        }
    }

    fn send(&self, writes: Vec<(String, SettingValue)>) {
        for (_, value) in &writes {
            match value {
                SettingValue::Number(n) => *self.volume.borrow_mut() = *n,
                SettingValue::Text(t) => t.clone_into(&mut self.mode.borrow_mut()),
            }
        }
        self.sent.borrow_mut().push(writes);
    }
}

fn frame() -> Frame<'static> {
    Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: None,
    }
}

fn sinks(store: &Store) -> EntitySinks<'_> {
    EntitySinks {
        settings: Some(store),
        ..EntitySinks::default()
    }
}

const BOTH_AS: &str = "void tick(Mover& m) {
    m.speed = setting_number(\"audio.volume\");
    m.count = 0;
    if (setting_is(\"display.mode\", \"windowed\")) m.count += 1;
    if (setting_set_number(\"audio.volume\", setting_number(\"audio.volume\") / 2)) m.count += 2;
    if (setting_set_text(\"display.mode\", \"borderless\")) m.count += 4;
    if (setting_is(\"display.mode\", \"borderless\")) m.count += 8;
    if (setting_set_number(\"audio.volume\", 2)) m.count += 16;
    if (setting_set_text(\"display.mode\", \"sideways\")) m.count += 32;
    if (setting_is(\"no.such\", \"windowed\") || setting_number(\"display.mode\") != 0) m.count += 64;
    if (m.offset.x > 9) { int zero = 0; m.count = 1 / zero; }
}";

const BOTH_LUA: &str = r#"
access = { writes = { "Mover" } }
function tick(e)
    local m = e.Mover
    m.speed = setting_number("audio.volume")
    m.count = 0
    if setting_is("display.mode", "windowed") then m.count = m.count + 1 end
    if setting_set_number("audio.volume", setting_number("audio.volume") / 2) then m.count = m.count + 2 end
    if setting_set_text("display.mode", "borderless") then m.count = m.count + 4 end
    if setting_is("display.mode", "borderless") then m.count = m.count + 8 end
    if setting_set_number("audio.volume", 2) then m.count = m.count + 16 end
    if setting_set_text("display.mode", "sideways") then m.count = m.count + 32 end
    if setting_is("no.such", "windowed") or setting_number("display.mode") ~= 0 then m.count = m.count + 64 end
    if m.offset.x > 9 then error("stop") end
end
"#;

#[test]
fn lua_settings_match_the_as_settings() {
    let types = common::types();
    let mut script =
        ScriptSystem::load("both.as", BOTH_AS, &Bindings::from_registry(&types)).unwrap();
    let mut lua = load(BOTH_LUA);
    let outcomes = [true, false].map(|as_script| {
        let mut world = World::new();
        let movers = [0.0, 10.0, 0.0].map(|x| world.spawn((mover(0.0, x, 0),)).unwrap());
        let store = Store::default();
        let failures = if as_script {
            script.run_with_sinks(&mut world, &types, &frame(), sinks(&store))
        } else {
            lua.run_with_sinks(&mut world, &types, &frame(), sinks(&store))
        };
        let failed: Vec<_> = failures.into_iter().map(|f| f.entity).collect();
        (
            movers.map(|e| get(&world, e)),
            store.sent.into_inner(),
            failed,
        )
    });
    let (movers, sent, failed) = &outcomes[0];
    assert_eq!((movers[0].speed, movers[0].count), (1.0, 7));
    assert_eq!((movers[2].speed, movers[2].count), (0.5, 14));
    assert_eq!((sent.len(), failed.len()), (2, 1));
    assert_eq!(outcomes[1], outcomes[0]);
}

#[test]
fn lua_setting_calls_refuse_values_of_the_wrong_kind() {
    for (call, refused) in [
        (r#"setting_set_number("audio.volume", "0.5")"#, true),
        (r#"setting_set_number("audio.volume")"#, true),
        ("setting_set_number(5, 1)", true),
        (r#"setting_set_text("display.mode", 1)"#, true),
        ("setting_set_text(nil, \"windowed\")", true),
        ("setting_number(5)", true),
        (r#"setting_is("display.mode", true)"#, true),
        (r#"setting_is(5, "windowed")"#, true),
        (r#"setting_set_number("audio.volume", 0)"#, false),
    ] {
        let mut world = World::new();
        world.spawn((mover(0.0, 0.0, 0),)).unwrap();
        let store = Store::default();
        let text = format!(
            "access = {{}}\nfunction tick(e)\n    setting_set_number(\"audio.volume\", 0.5)\n    {call}\nend\n"
        );
        let codes: Vec<String> = load(&text)
            .run_with_sinks(&mut world, &common::types(), &frame(), sinks(&store))
            .into_iter()
            .map(|f| f.error.code().to_string())
            .collect();
        if refused {
            assert_eq!(codes, ["ATL-LUA-0010"], "{call}");
            assert!(store.sent.borrow().is_empty(), "{call}: nothing was sent");
        } else {
            assert!(codes.is_empty(), "{call}: {codes:?}");
            assert_eq!(*store.volume.borrow(), 0.0);
        }
    }
}
