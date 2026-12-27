//! The save marks (studio-ux-v2 section 5.2): whether the work is unsaved, a save or an autosave
//! in progress, and the time of the last save for 3 s after it. A save asked with Save (Ctrl+S)
//! is shown for one frame before it writes, so the saving state is seen; an autosave writes
//! inside one frame, so its state is held a short time after.
//!
//! Also what Windows shows of the window (WID-1): its title and the process id of its mode,
//! both from the identity table of `atlas-cli`; and the name, icon and command of its taskbar
//! menu (WID-3).

use atlas_cli::engine_identity::{EngineIdentity, Role};

use super::Studio;
use crate::chrome::SaveView;

/// How long the time of a save stays in the status bar, milliseconds.
const SAVED_SHOWN_MS: u64 = 3_000; // fixed: studio-ux-v2 5.2, the save time for 3 s
/// How long the saving state of an autosave stays in the status bar, milliseconds.
const AUTOSAVE_SHOWN_MS: u64 = 600; // fixed: long enough to be seen, short enough not to distract

/// Where an asked save is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Asked {
    /// No save asked.
    #[default]
    No,
    /// Asked; the next declaration shows the saving state.
    Yes,
    /// The saving state was declared; the next frame writes.
    Shown,
}

/// The state of the save marks.
#[derive(Clone, Debug, Default)]
pub(super) struct SaveMarks {
    asked: Asked,
    /// The input time (ms) and the wall clock (s) of the last save.
    saved: Option<(u64, u64)>,
    /// The input time (ms) of the last autosave snapshot.
    autosaved: Option<u64>,
    /// What the last declaration showed.
    last: SaveView,
}

impl SaveMarks {
    /// Save was asked: shown first, written the frame after.
    pub(super) fn ask(&mut self) {
        if self.asked == Asked::No {
            self.asked = Asked::Yes;
        }
    }

    /// A declaration was built: an asked save has been shown.
    pub(super) fn declared(&mut self, view: &SaveView) {
        if self.asked == Asked::Yes {
            self.asked = Asked::Shown;
        }
        self.last = view.clone();
    }

    /// Whether the asked save writes now (it was shown); taken once.
    pub(super) fn take_due(&mut self) -> bool {
        let due = self.asked == Asked::Shown;
        if due {
            self.asked = Asked::No;
        }
        due
    }

    /// The project was written at input time `now_ms`, wall clock `clock_s`.
    pub(super) fn saved(&mut self, now_ms: u64, clock_s: u64) {
        self.saved = Some((now_ms, clock_s));
    }

    /// Autosave took a snapshot at input time `now_ms`.
    pub(super) fn autosaved(&mut self, now_ms: u64) {
        self.autosaved = Some(now_ms);
    }

    /// What the marks show at input time `now_ms` for a project that is `dirty` or not.
    pub(super) fn view(&self, now_ms: u64, dirty: bool) -> SaveView {
        let within = |at: u64, span: u64| now_ms.saturating_sub(at) < span;
        let saving = self.asked != Asked::No
            || self
                .autosaved
                .is_some_and(|at| within(at, AUTOSAVE_SHOWN_MS));
        let saved = self
            .saved
            .filter(|(at, _)| !dirty && !saving && within(*at, SAVED_SHOWN_MS))
            .map(|(_, clock)| clock_hm(clock));
        SaveView {
            dirty,
            saving,
            saved,
        }
    }

    /// Whether `view` differs from what the last declaration showed.
    pub(super) fn changed(&self, view: &SaveView) -> bool {
        self.last != *view
    }
}

/// `HH:MM` (UTC, as the versions list) of seconds since the Unix epoch.
fn clock_hm(secs: u64) -> String {
    let day = secs % 86_400;
    format!("{:02}:{:02}", day / 3600, day % 3600 / 60)
}

/// What a Studio process is to Windows (beta-installer design section 2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Started with no project: the start screen, `Atlas Hub`.
    Hub,
    /// Started with `--project`: a project window, `Atlas Studio`.
    Studio,
}

impl Mode {
    /// The mode of a process started with `project` (`--project`).
    #[must_use]
    pub fn of(project: Option<&std::path::Path>) -> Self {
        if project.is_some() {
            Self::Studio
        } else {
            Self::Hub
        }
    }

    /// Its row of the identity table (`atlas-cli` `engine_identity`, the one home, WID-2).
    fn row(self) -> &'static EngineIdentity {
        match self {
            Self::Hub => Role::Hub.entry(),
            Self::Studio => Role::Studio.entry(),
        }
    }
}

/// What a development build adds to the id, so it never groups with an installed release.
const DEV_SUFFIX: &str = ".Dev"; // fixed: beta-installer design section 2.4

/// The process `AppUserModelID` of `mode`; a development build (`release` false) adds `.Dev`.
#[must_use]
pub fn app_id(mode: Mode, release: bool) -> String {
    let id = mode.row().app_id.unwrap_or_default();
    if release {
        id.to_owned()
    } else {
        format!("{id}{DEV_SUFFIX}")
    }
}

/// A release build: the release step sets `ATLAS_RELEASE_CHANNEL` when it compiles; without it
/// the build is a development build (beta-installer 2.4).
pub const RELEASE: bool = option_env!("ATLAS_RELEASE_CHANNEL").is_some(); // fixed: set at compile time by the release step

/// What a development build adds to the taskbar menu's name.
const DEV_NAME: &str = " (dev)"; // fixed: beta-installer design section 10.1

/// The name of the taskbar menu's entry (WID-3): the identity table's product name, with
/// ` (dev)` in a development build.
#[must_use]
pub fn relaunch_name(mode: Mode, release: bool) -> String {
    let name = mode.row().description;
    if release {
        name.to_owned()
    } else {
        format!("{name}{DEV_NAME}")
    }
}

/// The arguments the taskbar menu's entry starts this executable with: none for the Hub, the
/// project for a project window (a project folder that is not Unicode gives the Hub).
#[must_use]
pub fn relaunch_args(project: Option<&std::path::Path>) -> Vec<String> {
    match project.and_then(std::path::Path::to_str) {
        Some(folder) => vec!["--project".to_owned(), folder.to_owned()],
        None => Vec::new(),
    }
}

/// Gives `window` the taskbar menu's name, icon and command of its mode (WID-3), with the id the
/// process has (WID-1). A refusal leaves the system's own entry (the file name); nothing else
/// changes.
#[cfg(feature = "window")]
pub fn mark_window(window: &atlas_platform::Window, project: Option<&std::path::Path>) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
            return;
        };
        let mode = Mode::of(project);
        let _ = atlas_platform_glue::set_window_relaunch(
            win32.hwnd.get(),
            &app_id(mode, RELEASE),
            &relaunch_name(mode, RELEASE),
            &relaunch_args(project),
        );
    }
    #[cfg(not(windows))]
    let _ = (window, project);
}

impl Studio {
    /// What the save marks show now.
    pub(super) fn save_view(&self) -> SaveView {
        let dirty = self
            .shared
            .project
            .as_ref()
            .is_some_and(crate::project::Project::is_dirty);
        self.marks.view(self.time_ms, dirty)
    }

    /// Makes this window the Hub: its title is `Atlas Hub`, and a project it opens (start
    /// screen, Open Project, Open Recent) is handed to `starter` as a new process while this
    /// window closes (beta-installer design section 2.3).
    pub fn set_hub(&mut self, starter: Box<dyn crate::child::ProjectStarter>) {
        self.hub = Some(starter);
    }

    /// What this window is to Windows.
    #[must_use]
    pub fn mode(&self) -> Mode {
        if self.hub.is_some() {
            Mode::Hub
        } else {
            Mode::Studio
        }
    }

    /// The title of the window: the open scene's file name (or the project's name) with `*`
    /// while unsaved, the project, the product; `Atlas Hub` for the Hub.
    #[must_use]
    pub fn window_title(&self) -> String {
        let Some(p) = &*self.shared.project else {
            let name = self.mode().row().window_title;
            return name.unwrap_or(crate::chrome::PRODUCT).to_owned();
        };
        let star = if p.is_dirty() { "*" } else { "" };
        match p.scene().map(|s| crate::chrome::file_name(s.path())) {
            Some(scene) => format!("{scene}{star} - {} - {}", p.name(), crate::chrome::PRODUCT),
            None => format!("{}{star} - {}", p.name(), crate::chrome::PRODUCT),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{clock_hm, SaveMarks, AUTOSAVE_SHOWN_MS, SAVED_SHOWN_MS};

    #[test]
    fn an_asked_save_is_shown_before_it_is_due() {
        let mut m = SaveMarks::default();
        assert!(!m.take_due());
        m.ask();
        assert!(m.view(0, true).saving);
        assert!(!m.take_due(), "not before it was shown");
        m.declared(&m.view(0, true));
        m.ask(); // a second Ctrl+S while shown changes nothing
        assert!(m.take_due());
        assert!(!m.take_due(), "taken once");
        assert!(!m.view(0, true).saving);
    }

    #[test]
    fn the_saved_time_shows_for_three_seconds_while_clean() {
        let mut m = SaveMarks::default();
        m.saved(1_000, 13 * 3600 + 7 * 60 + 59);
        assert_eq!(m.view(1_000, false).saved.as_deref(), Some("13:07"));
        assert!(m.view(1_000 + SAVED_SHOWN_MS - 1, false).saved.is_some());
        assert!(m.view(1_000 + SAVED_SHOWN_MS, false).saved.is_none());
        assert!(m.view(1_000, true).saved.is_none(), "an edit hides it");
        m.autosaved(1_000);
        assert!(m.view(1_000, false).saved.is_none(), "saving hides it");
        assert!(m.view(1_000 + AUTOSAVE_SHOWN_MS - 1, false).saving);
        assert!(!m.view(1_000 + AUTOSAVE_SHOWN_MS, false).saving);
        assert_eq!(clock_hm(86_400 + 59), "00:00");
        assert_eq!(clock_hm(86_399), "23:59");
    }
}
