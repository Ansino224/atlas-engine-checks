//! The person's editor preferences (CU-2): theme, accent and interface scale saved in the state
//! folder and read at start; the zoom keys by their place on the keyboard, so they work on a
//! Spanish layout.

use std::path::PathBuf;

use atlas_platform::{Key as PKey, PlatformEvent};
use atlas_reflect::Value;
use atlas_ui_style::theme::Accent;
use atlas_ui_style::{ColorRole, Theme};

use crate::commands::ACCENT;
use crate::prefs::{Prefs, PREFS_FILE, PREFS_VERSION};
use crate::project::obj;
use crate::session::{Session, ThemeChoice};
use crate::shell::Studio;
use crate::strings::Lang;
use crate::studio_support::{components, key, options, CTRL, FRAME};

/// A state folder of the person, deleted on drop.
struct State(PathBuf);

impl State {
    fn new(test: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("atlas-studio-prefs-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join(PREFS_FILE)
    }

    fn saved(&self) -> Prefs {
        let (prefs, problem) = Prefs::load(&self.file());
        assert!(problem.is_none(), "{problem:?}");
        prefs
    }
}

impl Drop for State {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A Studio with no project over the person's `state` folder, as the window starts it.
fn studio(state: &State) -> Session<Studio> {
    let mut s = crate::cli::studio_session(
        crate::tests::bridge(),
        &options((1280, 720), Lang::En, ThemeChoice::Dark),
        None,
        Some(&state.0),
    )
    .unwrap();
    s.app_mut().set_components(components());
    frames(&mut s, &[]);
    s
}

fn frames(s: &mut Session<Studio>, events: &[PlatformEvent]) {
    s.frame(events, FRAME);
    s.frame(&[], FRAME);
    s.frame(&[], FRAME);
    assert!(s.app().fault().is_none(), "{:?}", s.app().fault());
}

/// `Ctrl` and the key at the place `k`, as the keyboard sends it.
fn ctrl(s: &mut Session<Studio>, k: PKey) {
    frames(
        s,
        &[
            key(CTRL, true),
            key(k, true),
            key(k, false),
            key(CTRL, false),
        ],
    );
}

fn percent(s: &Session<Studio>) -> u32 {
    s.app().prefs().ui_scale
}

fn shown_theme(s: &Session<Studio>) -> Theme {
    *s.host().tree().style_context().theme()
}

#[test]
fn ui_scale_is_a_saved_preference() {
    let state = State::new("scale");
    let mut s = studio(&state);
    assert_eq!(percent(&s), 100);
    assert!((s.app().ui_scale() - 1.0).abs() < 1e-9);
    assert!(!state.file().exists(), "nothing is written before a change");
    ctrl(&mut s, PKey::named("Equal"));
    ctrl(&mut s, PKey::named("Equal"));
    assert_eq!(percent(&s), 120);
    assert!((s.app().ui_scale() - 1.2).abs() < 1e-9);
    assert_eq!(state.saved().ui_scale, 120);
    drop(s);

    // A new Studio over the same folder starts at the saved scale.
    let mut s = studio(&state);
    assert_eq!(percent(&s), 120);
    // The range is 100 to 200 percent.
    for _ in 0..20 {
        ctrl(&mut s, PKey::named("Equal"));
    }
    assert_eq!(percent(&s), 200);
    ctrl(&mut s, PKey::Char('0'));
    assert_eq!(percent(&s), 100);
    ctrl(&mut s, PKey::named("Minus"));
    assert_eq!(percent(&s), 100, "never under 100 percent");
    assert_eq!(state.saved().ui_scale, 100);

    // The theme and the accent are saved the same way and shown at start.
    ctrl(&mut s, PKey::Char('T'));
    s.app_mut()
        .shared_mut()
        .run(ACCENT, obj(&[("accent", Value::Str("teal".into()))]))
        .unwrap();
    // A queued Studio command runs on the next frame.
    frames(&mut s, &[PlatformEvent::MouseMove { x: 640.0, y: 360.0 }]);
    let teal = Theme::light()
        .with_type_bump(Theme::studio().type_bump())
        .with_accent(Accent::Teal);
    assert_eq!(shown_theme(&s), teal);
    drop(s);
    let saved = state.saved();
    assert_eq!(
        (saved.theme, saved.accent, saved.ui_scale),
        (ThemeChoice::Light, Accent::Teal, 100)
    );
    let s = studio(&state);
    assert_eq!(s.app().theme(), ThemeChoice::Light);
    assert_eq!(shown_theme(&s), teal);
    assert_ne!(
        teal.color(ColorRole::Accent),
        Theme::light().color(ColorRole::Accent)
    );
}

#[test]
fn zoom_keys_work_on_spanish_layout() {
    // A Spanish keyboard sends the places, not the printed signs: the key right of `0` prints
    // `'` (the US minus), the next one `¡` (the US equals), and the keypad is the same on both. // lang-ignore
    let state = State::new("spanish");
    let mut s = studio(&state);
    ctrl(&mut s, PKey::named("Equal"));
    assert_eq!(percent(&s), 110, "Ctrl and the key two right of 0");
    ctrl(&mut s, PKey::named("NumpadAdd"));
    assert_eq!(percent(&s), 120, "Ctrl and keypad plus");
    ctrl(&mut s, PKey::named("Minus"));
    assert_eq!(percent(&s), 110, "Ctrl and the key right of 0");
    ctrl(&mut s, PKey::named("NumpadSubtract"));
    assert_eq!(percent(&s), 100, "Ctrl and keypad minus");
    ctrl(&mut s, PKey::named("NumpadAdd"));
    ctrl(&mut s, PKey::named("Numpad0"));
    assert_eq!(percent(&s), 100, "Ctrl and keypad 0 resets");
    ctrl(&mut s, PKey::named("Equal"));
    ctrl(&mut s, PKey::Char('0'));
    assert_eq!(percent(&s), 100, "Ctrl and 0 resets");
    // AltGr is Ctrl+Alt on Windows: a Spanish sign typed with it never zooms.
    frames(
        &mut s,
        &[
            key(CTRL, true),
            key(PKey::Alt, true),
            key(PKey::named("Equal"), true),
            key(PKey::named("Equal"), false),
            key(PKey::Alt, false),
            key(CTRL, false),
        ],
    );
    assert_eq!(percent(&s), 100);
    // Without Ctrl the keys type: no zoom.
    frames(
        &mut s,
        &[
            key(PKey::named("Equal"), true),
            key(PKey::named("Equal"), false),
        ],
    );
    assert_eq!(percent(&s), 100);
}

#[test]
fn damaged_prefs_start_with_the_defaults_and_a_console_line() {
    let state = State::new("damaged");
    std::fs::write(state.file(), "//! atlas prefs 1\n{ ui_scale: 999 }\n").unwrap();
    let s = studio(&state);
    assert_eq!(*s.app().prefs(), Prefs::default());
    assert!(s
        .app()
        .shared()
        .diagnostics
        .iter()
        .any(|d| d.code == "ATL-STUDIO-0013"));
    // The file is kept for the person to fix.
    assert!(std::fs::read_to_string(state.file())
        .unwrap()
        .contains("999"));
}

#[test]
fn prefs_round_trip_and_reject_wrong_fields() {
    let prefs = Prefs {
        theme: ThemeChoice::Light,
        accent: Accent::Orange,
        ui_scale: 130,
    };
    let text = prefs.to_text().unwrap();
    assert!(text.starts_with(&format!("//! atlas prefs {PREFS_VERSION}")));
    assert_eq!(Prefs::parse("p.atl", &text).unwrap(), prefs);
    // A field that is missing takes its default.
    let only = Prefs::parse("p.atl", "//! atlas prefs 1\n{ accent: \"violet\" }\n").unwrap();
    assert_eq!(
        only,
        Prefs {
            accent: Accent::Violet,
            ..Prefs::default()
        }
    );
    for bad in [
        "//! atlas prefs 1\n{ theme: \"pink\" }\n",
        "//! atlas prefs 1\n{ accent: 3 }\n",
        "//! atlas prefs 1\n{ ui_scale: 99 }\n",
        "//! atlas prefs 1\n{ ui_scale: \"big\" }\n",
        "//! atlas recent 1\n{ projects: [] }\n",
    ] {
        let e = Prefs::parse("p.atl", bad).unwrap_err();
        assert_eq!(e.code().to_string(), "ATL-STUDIO-0013", "{bad}");
    }
    assert!(Prefs::parse("p.atl", "//! atlas prefs 2\n{}\n").is_err());
}

#[test]
fn old_prefs_fixtures_load() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats/prefs/v1/studio-prefs.atl");
    let text = std::fs::read_to_string(path).unwrap();
    let prefs = Prefs::parse(PREFS_FILE, &text).unwrap();
    assert_eq!(
        prefs,
        Prefs {
            theme: ThemeChoice::Light,
            accent: Accent::Violet,
            ui_scale: 115,
        }
    );
}

/// L-format-07: preferences a person wrote keep their comments and order; a save changes only
/// the changed value.
#[test]
fn a_save_keeps_what_a_person_wrote_in_the_prefs() {
    let state = State::new("hand");
    let hand = "//! atlas prefs 1\n// Mine.\n{\n  ui_scale: 120, // bigger\n\n  // the colour\n  accent: \"teal\",\n  theme: \"light\",\n}\n";
    std::fs::write(state.file(), hand).unwrap();
    let mut prefs = state.saved();
    prefs.save(&state.file()).unwrap();
    assert_eq!(std::fs::read_to_string(state.file()).unwrap(), hand);
    prefs.ui_scale = 150;
    prefs.save(&state.file()).unwrap();
    assert_eq!(
        std::fs::read_to_string(state.file()).unwrap(),
        hand.replace("120", "150")
    );
}
