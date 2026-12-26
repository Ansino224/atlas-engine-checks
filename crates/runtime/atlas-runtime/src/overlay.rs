//! The in-game debug overlay (feature `debug-overlay`, off by default): a console of the run's
//! log and a few stats, drawn over the window.
//!
//! - **Toggle:** the action [`OVERLAY_ACTION`] of the project's input map, in any context, with
//!   its key, mouse or controller buttons (F3 from the engine's context unless the project
//!   defines the action; defined with no binding, there is no key: [`toggles_of`]); remapped
//!   at run time with [`DebugOverlay::rebind`].
//! - **Console:** the run's [`LogTail`] (the lines `atlas run` prints, in the plain format of the
//!   Studio console, [`LogLine::plain`]), filtered by a lowest level and copied as plain text
//!   (`Ctrl+C` while shown, or [`DebugOverlay::copy`]). A command line takes read-only commands
//!   ([`DebugOverlay::command`]): `help`, `stats`, `tick`, `hash`, `entities`, `systems`,
//!   `filter <level>`. No command changes the world (design `dev-console.md` section 6: a
//!   command that only reads is not an input and is not recorded).
//! - **Stats:** frame time, tick time, ticks, entities, draw items, and with the `profile`
//!   feature the zones over the project's budgets ([`OverlayStats`]).
//!
//! While it is shown the console has the keys: its host (`ProjectSource`) feeds the game an idle
//! input and keeps keys held through its close from the game until released, before the tick
//! input is sampled, so a run with it open replays to its own hash and a hidden overlay changes
//! nothing (console-commands section 7.4, CN-6a). It draws with a built-in
//! 5x7 font ([`paint`]) into a picture laid over the scene, so it needs no font file and looks
//! the same on every machine.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use atlas_core::{LogLine, LogTail, Result, Severity};
use atlas_input::{Binding, InputMap};
use atlas_platform::{Clipboard, InputState, Key};

use crate::project::ProjectRun;

pub use crate::overlay_font::paint;

/// The input map action that shows and hides the overlay.
pub const OVERLAY_ACTION: &str = atlas_project::DEBUG_OVERLAY_ACTION; // fixed: the engine action's name
/// The key of the toggle when no context of the input map defines [`OVERLAY_ACTION`].
pub const DEFAULT_TOGGLE: Key = Key::F(3); // fixed: the usual debug key of games
/// Console lines shown at once (the newest).
const CONSOLE_ROWS: usize = 12; // fixed: a third of a 1080p screen at the default scale
/// Characters in the command line at most.
const INPUT_MAX: usize = 120; // fixed: longer than any read command
/// Width of a character cell in font pixels (five of glyph, one of gap).
pub(crate) const CELL_W: u32 = 6; // fixed: the 5x7 font and its gap
/// Height of a character cell in font pixels (seven of glyph, two of gap).
pub(crate) const CELL_H: u32 = 9; // fixed: the 5x7 font and its line gap
/// Window rows per font scale step: the font is drawn at `height / 360` (at least 1).
const ROWS_PER_SCALE: u32 = 360; // fixed: 3x at 1080p, 2x at 720p
/// Most characters in a row.
const MAX_COLS: u32 = 100; // fixed: the panel never covers a wide window whole
/// The panel behind the text (premultiplied).
const PANEL: [u8; 4] = [0, 0, 0, 176]; // fixed: dark, the scene still shows
/// Colours of the text (opaque).
const STAT: [u8; 4] = [235, 235, 235, 255]; // fixed: palette of the overlay
const INFO: [u8; 4] = [190, 190, 190, 255]; // fixed: palette of the overlay
const WARNING: [u8; 4] = [240, 200, 80, 255]; // fixed: palette of the overlay
const ERROR: [u8; 4] = [240, 90, 80, 255]; // fixed: palette of the overlay
const FATAL: [u8; 4] = [230, 80, 230, 255]; // fixed: palette of the overlay
const CONSOLE: [u8; 4] = [150, 200, 255, 255]; // fixed: palette of the overlay
const PROMPT: [u8; 4] = [255, 255, 255, 255]; // fixed: palette of the overlay

/// The source name of the console's own lines (commands and their replies).
const CONSOLE_SOURCE: &str = "console"; // fixed: the `source` of a console line

/// The bindings of [`OVERLAY_ACTION`] in every context of `map`, in order; F3 only when no
/// context defines it (a project's action with no binding has no key; a project's map as a run
/// reads it always has the action, from the engine's context, reserved-input section 4.1).
#[must_use]
pub fn toggles_of(map: &InputMap) -> Vec<Binding> {
    atlas_project::engine_bindings(map, OVERLAY_ACTION)
        .unwrap_or_else(|| vec![Binding::Key(DEFAULT_TOGGLE)])
}

/// Whether `binding` was pressed in this frame of `input` (keys, mouse and controller buttons;
/// an axis cannot toggle).
fn pressed(binding: &Binding, input: &InputState) -> bool {
    match *binding {
        Binding::Key(key) => input.key_just_pressed(key),
        Binding::Mouse(button) => input.mouse_just_pressed(button),
        Binding::GamepadButton(button) => input
            .gamepads()
            .into_iter()
            .any(|pad| input.gamepad_button_just_pressed(pad, button)),
        _ => false,
    }
}

/// The figures the overlay shows, set each frame by its host.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverlayStats {
    /// The last frame's time.
    pub frame: Duration,
    /// The last tick's time.
    pub tick: Duration,
    /// Ticks run.
    pub ticks: u64,
    /// Entities in the world.
    pub entities: usize,
    /// Items the last picture draws.
    pub draw_items: usize,
    /// The zones over their budgets in the last frame (`name spent > budget ms`).
    pub over_budget: Vec<String>,
    /// Whether the build records profiler zones (the `profile` feature).
    pub zones: bool,
}

impl OverlayStats {
    fn lines(&self) -> Vec<String> {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let zones = if !self.zones {
            "zones need the profile feature".to_owned()
        } else if self.over_budget.is_empty() {
            "over budget none".to_owned()
        } else {
            format!("over budget {}", self.over_budget.join(", "))
        };
        vec![
            format!(
                "frame {:.2} ms  tick {:.3} ms  ticks {}",
                ms(self.frame),
                ms(self.tick),
                self.ticks
            ),
            format!("entities {}  draw items {}", self.entities, self.draw_items),
            zones,
        ]
    }
}

/// One row of text of the overlay, laid out by [`layout`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayRow {
    /// The colour (premultiplied RGBA).
    pub rgba: [u8; 4],
    /// The text.
    pub text: String,
}

/// A filled rectangle of a draw list, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverlayRect {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
    /// The colour (premultiplied RGBA).
    pub rgba: [u8; 4],
}

/// A run of text of a draw list: its top-left corner in physical pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayText {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// The colour (premultiplied RGBA).
    pub rgba: [u8; 4],
    /// The text (characters the font lacks are drawn as a box).
    pub text: String,
}

/// What the overlay draws in one frame: rectangles, then text, at a whole font scale.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverlayDraw {
    /// Font pixels per physical pixel side.
    pub scale: u32,
    /// The rectangles, drawn first.
    pub rects: Vec<OverlayRect>,
    /// The text, drawn over them.
    pub texts: Vec<OverlayText>,
}

impl OverlayDraw {
    /// Whether it draws nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty() && self.texts.is_empty()
    }
}

/// The rows laid out in the top-left corner of a target of `size` physical pixels: a panel
/// behind them, one cell per character, rows cut (never wrapped) at the panel's width.
#[must_use]
pub fn layout(rows: &[OverlayRow], size: (u32, u32)) -> OverlayDraw {
    let scale = (size.1 / ROWS_PER_SCALE).max(1);
    let (cw, ch, margin) = (CELL_W * scale, CELL_H * scale, 2 * scale);
    let cols = (size.0.saturating_sub(2 * margin) / cw).min(MAX_COLS);
    let fit = (size.1.saturating_sub(2 * margin) / ch) as usize;
    if rows.is_empty() || cols == 0 || fit == 0 {
        return OverlayDraw::default();
    }
    let shown = &rows[..rows.len().min(fit)];
    let widest = shown
        .iter()
        .map(|r| r.text.chars().count().min(cols as usize))
        .max()
        .unwrap_or(0) as u32;
    let panel = OverlayRect {
        x: 0,
        y: 0,
        w: (widest * cw + 2 * margin).min(size.0),
        h: (shown.len() as u32 * ch + 2 * margin).min(size.1),
        rgba: PANEL,
    };
    let texts = shown
        .iter()
        .enumerate()
        .map(|(i, row)| OverlayText {
            x: margin,
            y: margin + i as u32 * ch,
            rgba: row.rgba,
            text: row.text.chars().take(cols as usize).collect(),
        })
        .collect();
    OverlayDraw {
        scale,
        rects: vec![panel],
        texts,
    }
}

/// The text colour of a console line.
fn colour(line: &LogLine) -> [u8; 4] {
    if line.source == CONSOLE_SOURCE && line.level == Severity::Info {
        return CONSOLE;
    }
    match line.level {
        Severity::Trace | Severity::Debug | Severity::Info => INFO,
        Severity::Warning => WARNING,
        Severity::Error => ERROR,
        Severity::Fatal => FATAL,
    }
}

/// The name of a level the `filter` command takes.
fn level_of(name: &str) -> Option<Severity> {
    Severity::from_name(name)
}

/// The in-game debug overlay: whether it is shown, its toggle, the console and the stats.
#[derive(Debug)]
pub struct DebugOverlay {
    shown: bool,
    toggles: Vec<Binding>,
    filter: Severity,
    tail: Arc<LogTail>,
    stats: OverlayStats,
    input: String,
    entered: Vec<String>,
}

impl DebugOverlay {
    /// A hidden overlay toggled by `toggles`, showing the lines of `tail`.
    #[must_use]
    pub fn new(toggles: Vec<Binding>, tail: Arc<LogTail>) -> Self {
        Self {
            shown: false,
            toggles,
            filter: Severity::Info,
            tail,
            stats: OverlayStats {
                zones: atlas_profile::ENABLED,
                ..OverlayStats::default()
            },
            input: String::new(),
            entered: Vec::new(),
        }
    }

    /// Whether it is shown.
    #[must_use]
    pub fn shown(&self) -> bool {
        self.shown
    }

    /// The bindings that show and hide it.
    #[must_use]
    pub fn toggles(&self) -> &[Binding] {
        &self.toggles
    }

    /// Changes the bindings that show and hide it (none: it stays as it is).
    pub fn rebind(&mut self, toggles: Vec<Binding>) {
        self.toggles = toggles;
    }

    /// The lowest level the console shows.
    #[must_use]
    pub fn filter(&self) -> Severity {
        self.filter
    }

    /// Shows only lines of `level` and above.
    pub fn set_filter(&mut self, level: Severity) {
        self.filter = level;
    }

    /// Sets the figures shown.
    pub fn set_stats(&mut self, stats: OverlayStats) {
        self.stats = stats;
    }

    /// The figures shown.
    #[must_use]
    pub fn stats(&self) -> &OverlayStats {
        &self.stats
    }

    /// One frame of the window's input: a toggle press shows or hides it; while shown, typed
    /// text goes to the command line (Backspace removes, Enter submits, see
    /// [`DebugOverlay::take_entered`]) and Ctrl+C copies the console to `clipboard`. The text of
    /// the frame that shows it is dropped; what the game reads is its host's choice
    /// (`ProjectSource` keeps the keys from it while shown). Returns whether it is shown.
    pub fn frame(&mut self, input: &InputState, clipboard: &mut dyn Clipboard) -> bool {
        if self.toggles.iter().any(|b| pressed(b, input)) {
            self.shown = !self.shown;
            return self.shown;
        }
        if !self.shown {
            return false;
        }
        let ctrl = input.key_down(Key::Control);
        if ctrl && input.key_just_pressed(Key::Char('C')) {
            // A clipboard that refuses the text leaves the console as it is.
            let _ = self.copy(clipboard);
            return true;
        }
        if !ctrl {
            for c in input.text().chars().filter(|c| !c.is_control()) {
                if self.input.chars().count() < INPUT_MAX {
                    self.input.push(c);
                }
            }
        }
        if input.key_just_pressed(Key::Backspace) {
            self.input.pop();
        }
        if input.key_just_pressed(Key::Enter) {
            self.entered.push(std::mem::take(&mut self.input));
        }
        true
    }

    /// The command lines submitted since the last call, in order.
    pub fn take_entered(&mut self) -> Vec<String> {
        std::mem::take(&mut self.entered)
    }

    /// The console lines at or above the filter, oldest first.
    #[must_use]
    pub fn visible_lines(&self) -> Vec<LogLine> {
        self.tail
            .lines()
            .into_iter()
            .filter(|l| l.level >= self.filter)
            .collect()
    }

    /// The visible lines as plain text, one per line, oldest first.
    #[must_use]
    pub fn copy_text(&self) -> String {
        self.visible_lines()
            .iter()
            .map(LogLine::plain)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Puts [`DebugOverlay::copy_text`] on `clipboard`.
    ///
    /// # Errors
    /// The clipboard refused the text (`ATL-PLATFORM-0004`).
    pub fn copy(&self, clipboard: &mut dyn Clipboard) -> Result<()> {
        clipboard.write(&self.copy_text())
    }

    fn say(&self, level: Severity, message: String) {
        self.tail.push(LogLine {
            time_s: crate::report::now_s(),
            level,
            category: String::new(),
            code: String::new(),
            message,
            source: CONSOLE_SOURCE.to_owned(),
        });
    }

    /// Runs one command line against `run`, only reading it, and returns the reply lines (also
    /// written to the console after the echoed command). An empty line does nothing.
    pub fn command(&mut self, line: &str, run: &mut ProjectRun) -> Vec<String> {
        let mut words = line.split_whitespace();
        let Some(name) = words.next() else {
            return Vec::new();
        };
        let arg = words.next();
        self.say(Severity::Info, format!("> {}", line.trim()));
        let (level, replies) = match (name, arg) {
            ("help", _) => (
                Severity::Info,
                vec!["commands: help, stats, tick, hash, entities, systems, filter <info|warning|error|fatal>".to_owned()],
            ),
            ("stats", _) => (Severity::Info, self.stats.lines()),
            ("tick", _) => (Severity::Info, vec![format!("tick {}", run.ticks())]),
            ("hash", _) => match run.report() {
                Ok(report) => (Severity::Info, vec![format!("hash {}", report.hash)]),
                Err(error) => (Severity::Error, vec![error.to_string()]),
            },
            ("entities", _) => (
                Severity::Info,
                vec![format!("entities {}", run.host().sim().world.len())],
            ),
            ("systems", _) => match run.system_order() {
                Ok(order) => (Severity::Info, vec![format!("systems {}", order.join(", "))]),
                Err(error) => (Severity::Error, vec![error.to_string()]),
            },
            ("filter", Some(level)) if level_of(level).is_some() => {
                self.filter = level_of(level).unwrap_or(self.filter);
                (Severity::Info, vec![format!("filter {level}")])
            }
            ("filter", _) => (
                Severity::Warning,
                vec!["filter needs one of info, warning, error, fatal".to_owned()],
            ),
            (other, _) => (
                Severity::Warning,
                vec![format!(
                    "`{other}` is not a command of the overlay; help lists them"
                )],
            ),
        };
        for reply in &replies {
            self.say(level, reply.clone());
        }
        replies
    }

    /// The rows it shows: the stats, the newest visible console lines and the command line;
    /// none while hidden.
    #[must_use]
    pub fn rows(&self) -> Vec<OverlayRow> {
        if !self.shown {
            return Vec::new();
        }
        let mut rows: Vec<OverlayRow> = self
            .stats
            .lines()
            .into_iter()
            .map(|text| OverlayRow { rgba: STAT, text })
            .collect();
        let lines = self.visible_lines();
        let start = lines.len().saturating_sub(CONSOLE_ROWS);
        rows.extend(lines[start..].iter().map(|l| OverlayRow {
            rgba: colour(l),
            text: l.message.clone(),
        }));
        rows.push(OverlayRow {
            rgba: PROMPT,
            text: format!("> {}_", self.input),
        });
        rows
    }

    /// What it draws on a target of `size` physical pixels (nothing while hidden).
    #[must_use]
    pub fn draw(&self, size: (u32, u32)) -> OverlayDraw {
        layout(&self.rows(), size)
    }
}

/// The rows of the overlay as last published by the window's source, for its presenter
/// (`None` while hidden).
pub(crate) type SharedRows = Arc<Mutex<Option<Vec<OverlayRow>>>>;

/// The shared rows, locked.
pub(crate) fn lock_rows(shared: &SharedRows) -> MutexGuard<'_, Option<Vec<OverlayRow>>> {
    // Plain values: a panic elsewhere cannot leave them half-written.
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(all(test, feature = "game-ui", feature = "window"))]
#[path = "overlay_capture_tests.rs"]
mod capture_tests;
