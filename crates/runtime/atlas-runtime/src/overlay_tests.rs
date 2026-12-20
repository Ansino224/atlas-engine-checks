//! Tests of the in-game debug overlay (feature `debug-overlay`): the toggle from the project's
//! input map, the console's level filter and copy, the read-only commands, the draw list and its
//! pixels, and that the overlay never changes the simulation.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use atlas_core::{LogLine, LogTail, Severity};
use atlas_input::{Binding, InputMap};
use atlas_platform::{ButtonState, Clipboard, InputState, Key, MemoryClipboard, PlatformEvent};

use crate::overlay::{paint, toggles_of, DebugOverlay, OVERLAY_ACTION};
use crate::project::{run_project, ProjectRun};
use crate::{ProjectSource, ViewSource as _};

mod template {
    //! The setup of the native template, compiled from the same text the template writes.
    use crate::project::reflect;
    use crate::project::{LocalTransform, Project, System, TickInput};

    include!("native_template_setup.rs");

    pub(super) fn run(project: &mut Project) {
        setup(project);
    }
}

/// A native project made by the template (the keys move its walker), removed on drop.
struct Game(PathBuf);

impl Game {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("atlas-runtime-overlay-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        atlas_project::create_native_project(&root.join("game"), &root).unwrap();
        Self(root)
    }

    fn path(&self) -> PathBuf {
        self.0.join("game")
    }

    fn run(&self) -> ProjectRun {
        run_project(&self.path(), template::run).unwrap()
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn press(key: Key) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state: ButtonState::Pressed,
        repeat: false,
    }
}

fn release(key: Key) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state: ButtonState::Released,
        repeat: false,
    }
}

fn map(text: &str) -> InputMap {
    atlas_project::input_map_of("input.atl", &format!("//! atlas input 1\n{text}\n")).unwrap()
}

fn tail(lines: &[(Severity, &str)]) -> Arc<LogTail> {
    let tail = Arc::new(LogTail::new(64));
    for (level, message) in lines {
        tail.push(LogLine {
            time_s: 0,
            level: *level,
            code: String::new(),
            message: (*message).to_owned(),
            source: "run".to_owned(),
        });
    }
    tail
}

#[test]
fn overlay_toggle_key_from_the_input_map() {
    // A map without the action: F3.
    assert_eq!(toggles_of(&InputMap::defaults()), [Binding::Key(Key::F(3))]);
    // The project's map names its own keys for the action (any context).
    let own = map(&format!(
        "{{ contexts: [ {{ name: \"debug\", actions: [ {{ name: \"{OVERLAY_ACTION}\", \
         bindings: [\"key:F1\", \"key:Tab\"] }} ] }} ] }}"
    ));
    assert_eq!(
        toggles_of(&own),
        [Binding::Key(Key::F(1)), Binding::Key(Key::Tab)]
    );
    let mut overlay = DebugOverlay::new(toggles_of(&own), tail(&[]));
    let mut clip = MemoryClipboard::default();
    let mut raw = InputState::default();
    assert!(!overlay.shown(), "off at start");
    raw.apply(&press(Key::F(3)));
    overlay.frame(&raw, &mut clip);
    assert!(!overlay.shown(), "F3 is not the project's key");
    raw.begin_frame();
    raw.apply(&press(Key::F(1)));
    overlay.frame(&raw, &mut clip);
    assert!(overlay.shown());
    // Held, it does not toggle again.
    raw.begin_frame();
    overlay.frame(&raw, &mut clip);
    assert!(overlay.shown());
    raw.begin_frame();
    raw.apply(&release(Key::F(1)));
    raw.apply(&press(Key::Tab));
    overlay.frame(&raw, &mut clip);
    assert!(!overlay.shown());
    // Remapped at run time.
    overlay.rebind(vec![Binding::Key(Key::F(9))]);
    raw.begin_frame();
    raw.apply(&press(Key::F(9)));
    overlay.frame(&raw, &mut clip);
    assert!(overlay.shown());
}

#[test]
fn overlay_console_filters_and_copies() {
    let lines = tail(&[
        (Severity::Info, "atlas run: started"),
        (Severity::Warning, "atlas run: warning: no sound"),
        (Severity::Error, "error: it broke"),
    ]);
    let mut overlay = DebugOverlay::new(vec![Binding::Key(Key::F(3))], lines);
    assert_eq!(overlay.visible_lines().len(), 3);
    overlay.set_filter(Severity::Warning);
    let shown: Vec<String> = overlay
        .visible_lines()
        .into_iter()
        .map(|l| l.message)
        .collect();
    assert_eq!(shown, ["atlas run: warning: no sound", "error: it broke"]);
    let mut clip = MemoryClipboard::default();
    overlay.copy(&mut clip).unwrap();
    assert_eq!(
        clip.read().unwrap(),
        "00:00:00 warning atlas run: warning: no sound run\n00:00:00 error error: it broke run"
    );
    overlay.set_filter(Severity::Fatal);
    assert!(overlay.visible_lines().is_empty());
    // Ctrl+C while shown copies too.
    overlay.set_filter(Severity::Error);
    let mut raw = InputState::default();
    raw.apply(&press(Key::F(3)));
    overlay.frame(&raw, &mut clip);
    raw.begin_frame();
    raw.apply(&release(Key::F(3)));
    raw.apply(&press(Key::Control));
    raw.apply(&press(Key::Char('C')));
    overlay.frame(&raw, &mut clip);
    assert_eq!(clip.read().unwrap(), "00:00:00 error error: it broke run");
}

#[test]
fn overlay_commands_only_read_the_run() {
    let game = Game::new();
    let mut run = game.run();
    let console = tail(&[]);
    let mut overlay = DebugOverlay::new(Vec::new(), Arc::clone(&console));
    for _ in 0..3 {
        run.step().unwrap();
    }
    let before = run.report().unwrap();
    let help = overlay.command("help", &mut run).join("\n");
    for name in [
        "help", "stats", "tick", "hash", "entities", "systems", "filter",
    ] {
        assert!(help.contains(name), "{help}");
    }
    assert_eq!(overlay.command("tick", &mut run), ["tick 3"]);
    assert_eq!(
        overlay.command("hash", &mut run),
        [format!("hash {}", before.hash)]
    );
    assert_eq!(
        overlay.command("entities", &mut run),
        [format!("entities {}", before.entities)]
    );
    let systems = overlay.command("systems", &mut run).join(" ");
    assert!(
        systems.contains("gameplay, transform.propagate"),
        "{systems}"
    );
    assert_eq!(
        overlay.command("filter warning", &mut run),
        ["filter warning"]
    );
    assert_eq!(overlay.filter(), Severity::Warning);
    let bad = overlay.command("filter loud", &mut run).join(" ");
    assert!(bad.contains("info, warning, error, fatal"), "{bad}");
    let unknown = overlay.command("spawn cube", &mut run).join(" ");
    assert!(unknown.contains("`spawn`"), "{unknown}");
    assert!(overlay.command("   ", &mut run).is_empty());
    // Commands are echoed into the console with their replies, as `console` lines.
    let echoed: Vec<String> = console
        .lines()
        .into_iter()
        .filter(|l| l.source == "console")
        .map(|l| l.message)
        .collect();
    assert!(echoed.iter().any(|l| l == "> tick"), "{echoed:?}");
    assert_eq!(run.report().unwrap(), before, "reading changed nothing");
}

#[test]
fn overlay_draw_list_and_pixels() {
    let mut overlay = DebugOverlay::new(
        vec![Binding::Key(Key::F(3))],
        tail(&[(Severity::Error, "error: it broke")]),
    );
    assert!(overlay.draw((1280, 720)).is_empty(), "hidden draws nothing");
    let mut clip = MemoryClipboard::default();
    let mut raw = InputState::default();
    raw.apply(&press(Key::F(3)));
    overlay.frame(&raw, &mut clip);
    overlay.set_stats(crate::overlay::OverlayStats {
        frame: Duration::from_micros(16_667),
        tick: Duration::from_micros(420),
        ticks: 60,
        entities: 12,
        draw_items: 10,
        over_budget: vec!["physics 2.10 > 1.50 ms".into()],
        zones: true,
    });
    let draw = overlay.draw((1280, 720));
    assert_eq!(draw.scale, 2, "720 rows draw the font twice as large");
    let panel = draw.rects[0];
    assert_eq!((panel.x, panel.y), (0, 0));
    assert!(panel.w <= 1280 && panel.h <= 720);
    let texts: Vec<&str> = draw.texts.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(texts[0], "frame 16.67 ms  tick 0.420 ms  ticks 60");
    assert_eq!(texts[1], "entities 12  draw items 10");
    assert_eq!(texts[2], "over budget physics 2.10 > 1.50 ms");
    assert!(texts.contains(&"error: it broke"), "{texts:?}");
    assert_eq!(*texts.last().unwrap(), "> _");
    // Each row sits one cell under the one before.
    assert_eq!(draw.texts[1].y - draw.texts[0].y, 9 * 2);
    // A line wider than the panel is cut, never wrapped.
    let narrow = overlay.draw((120, 720));
    assert!(narrow.texts.iter().all(|t| t.text.len() <= 120 / (6 * 2)));

    // The pixels: the glyph `H` in the corner of a small surface.
    let mut one = crate::overlay::OverlayDraw {
        scale: 1,
        ..Default::default()
    };
    one.texts.push(crate::overlay::OverlayText {
        x: 0,
        y: 0,
        rgba: [255, 255, 255, 255],
        text: "H".into(),
    });
    let mut surface = atlas_ui::paint::Surface::new(8, 8, 1.0);
    paint(&one, &mut surface);
    assert_eq!(surface.pixel(0, 0), [255, 255, 255, 255], "left stem");
    assert_eq!(surface.pixel(1, 0), [0, 0, 0, 0], "open top");
    assert_eq!(surface.pixel(2, 3), [255, 255, 255, 255], "the bar");
    assert_eq!(surface.pixel(4, 6), [255, 255, 255, 255], "right stem");
    assert_eq!(surface.pixel(5, 0), [0, 0, 0, 0], "the gap between cells");
    // A half-transparent panel is blended over what is there, premultiplied.
    let mut panel = crate::overlay::OverlayDraw {
        scale: 1,
        ..Default::default()
    };
    panel.rects.push(crate::overlay::OverlayRect {
        x: 0,
        y: 0,
        w: 2,
        h: 1,
        rgba: [0, 0, 0, 128],
    });
    let mut surface = atlas_ui::paint::Surface::new(2, 1, 1.0);
    surface
        .data
        .copy_from_slice(&[200, 100, 0, 255, 0, 0, 0, 0]);
    paint(&panel, &mut surface);
    assert_eq!(surface.pixel(0, 0), [100, 50, 0, 255]);
    assert_eq!(surface.pixel(1, 0), [0, 0, 0, 128]);
}

/// The raw input of each frame: D held for frames 3 to 8, F3 on frames 2 and 10, the command
/// `hash` typed and entered on frames 4 and 5.
fn frame_events(frame: u64) -> Vec<PlatformEvent> {
    match frame {
        2 | 10 => vec![press(Key::F(3))],
        3 => vec![release(Key::F(3)), press(Key::Char('D'))],
        4 => vec![PlatformEvent::Text("hash".into())],
        5 => vec![press(Key::Enter)],
        8 => vec![release(Key::Char('D')), release(Key::Enter)],
        _ => Vec::new(),
    }
}

/// `frames` frames of 1/60 s through a window source; `shown` false keeps the overlay hidden.
fn windowed(game: &Game, frames: u64, shown: bool) -> (atlas_history::Hash, String) {
    let mut run = game.run();
    run.record();
    let mut source = ProjectSource::new(run).unwrap();
    if !shown {
        source.overlay_mut().rebind(Vec::new());
    }
    let mut raw = InputState::default();
    let mut ever_shown = false;
    for frame in 0..frames {
        raw.begin_frame();
        for event in frame_events(frame) {
            raw.apply(&event);
        }
        // A frame a hair over 1/60 s: exactly one tick each.
        let view = source
            .next_view(Duration::from_nanos(16_666_667), &raw)
            .unwrap()
            .unwrap();
        assert_eq!(view.ticks, 1);
        ever_shown |= source.overlay().shown();
        let _ = source.overlay().draw((640, 360));
    }
    assert_eq!(ever_shown, shown);
    let run = source.run_mut();
    let hash = run.report().unwrap().hash;
    let recording = run.take_recording().unwrap().to_atl().unwrap();
    (hash, recording)
}

#[test]
fn overlay_does_not_change_the_world_hash() {
    let game = Game::new();
    let frames = 16;
    let (shown_hash, shown_rec) = windowed(&game, frames, true);
    let (hidden_hash, hidden_rec) = windowed(&game, frames, false);
    assert_eq!(shown_hash, hidden_hash);
    assert_eq!(shown_rec, hidden_rec, "the recorded input is the same");
    // And the same as a headless run fed the same input.
    let mut run = game.run();
    let mut raw = InputState::default();
    for frame in 0..frames {
        raw.begin_frame();
        for event in frame_events(frame) {
            raw.apply(&event);
        }
        run.feed(&raw);
        run.step().unwrap();
    }
    assert_eq!(run.report().unwrap().hash, shown_hash);
}
