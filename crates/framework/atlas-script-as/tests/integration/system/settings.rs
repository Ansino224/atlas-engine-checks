//! The setting calls of a script (`setting_set_number`, `setting_set_text`, `setting_number`,
//! `setting_is`, RR-2): a call reads what the settings hold at its start, its changes reach the
//! run in call order only when it ends well, and a change that is not allowed answers `false`.

use std::cell::RefCell;

use super::{at_rest, get, load, load_error, mover, types};
use atlas_ecs::World;
use atlas_script_as::{EntitySinks, Frame, RunSettings, SettingValue};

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

const OPTIONS: &str = "void tick(Mover& m) {
    m.speed = setting_number(\"audio.volume\");
    m.count = 0;
    if (setting_is(\"display.mode\", \"windowed\")) m.count += 1;
    if (setting_set_number(\"audio.volume\", setting_number(\"audio.volume\") / 2)) m.count += 2;
    if (setting_set_text(\"display.mode\", \"borderless\")) m.count += 4;
    // Inside the call the settings are still the ones at its start.
    if (setting_is(\"display.mode\", \"borderless\")) m.count += 8;
    if (setting_number(\"audio.volume\") != m.speed) m.count += 16;
    if (setting_set_number(\"audio.volume\", 2)) m.count += 32;
    if (setting_set_text(\"display.mode\", \"sideways\")) m.count += 64;
    if (setting_set_number(\"no.such\", 1)) m.count += 128;
    if (setting_set_text(\"audio.volume\", \"loud\")) m.count += 256;
    if (setting_is(\"no.such\", \"windowed\") || setting_number(\"display.mode\") != 0) m.count += 512;
    if (m.offset.x > 9) { int zero = 0; m.count = 1 / zero; }
}";

#[test]
fn a_setting_changed_by_a_call_is_read_by_the_next_call() {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let failing = world.spawn((mover(0.0, 10.0, 0),)).unwrap();
    let c = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let store = Store::default();
    let sinks = EntitySinks {
        settings: Some(&store),
        ..EntitySinks::default()
    };
    let failures = load(OPTIONS).run_with_sinks(&mut world, &types(), &frame(), sinks);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].entity, Some(failing));
    assert_eq!(
        (get(&world, a).speed, get(&world, a).count),
        (1.0, 1 + 2 + 4)
    );
    // The failed call changed nothing: the next one starts from the first.
    assert_eq!(
        (get(&world, c).speed, get(&world, c).count),
        (0.5, 2 + 4 + 8)
    );
    assert_eq!(*store.volume.borrow(), 0.25);
    assert_eq!(
        store.sent.borrow().as_slice(),
        [0.5, 0.25].map(|volume| vec![
            ("audio.volume".to_owned(), SettingValue::Number(volume)),
            (
                "display.mode".to_owned(),
                SettingValue::Text("borderless".to_owned())
            ),
        ])
    );
}

#[test]
fn a_run_without_settings_refuses_and_reads_the_defaults() {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let failures =
        load(OPTIONS).run_with_sinks(&mut world, &types(), &frame(), EntitySinks::default());
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!((get(&world, a).speed, get(&world, a).count), (0.0, 0));
    // The names are string literals, as an action's.
    for call in [
        "setting_set_text(\"a\", \"b\" + \"c\")",
        "setting_number(5)",
    ] {
        let error = load_error(&format!("void tick() {{ {call}; }}"));
        assert!(error.code().to_string().starts_with("ATL-LANG-"), "{call}");
    }
}
