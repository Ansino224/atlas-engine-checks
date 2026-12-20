//! How Play shows the run ([`PlayMode`]) and the person's play choices of a project (the user
//! layer, like the layout): the mode, *Maximise on play* and *Pause on error*.

use std::path::Path;

use atlas_core::{err, Result};

/// How Play shows the run, chosen per project.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayMode {
    /// The Game panel beside the viewport: the run draws off screen and sends its frames to
    /// the Studio (`atlas run --control --view <address> --view-token <hex>`, studio-ux-v2
    /// PT-3).
    #[default]
    Game,
    /// The run's own window (`atlas run --window --control`), with the debug overlay
    /// (studio-ux-v2 PT-1).
    Window,
    /// No window: the run's lines in the console only.
    Headless,
}

impl PlayMode {
    /// The word of the mode in the mode file and the `mode` argument of `studio.play.mode`.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Game => "game",
            Self::Window => "window",
            Self::Headless => "headless",
        }
    }

    /// The mode a word names.
    #[must_use]
    pub fn from_key(word: &str) -> Option<Self> {
        match word {
            "game" => Some(Self::Game),
            "window" => Some(Self::Window),
            "headless" => Some(Self::Headless),
            _ => None,
        }
    }

    /// The mode the Run menu's *Play in Separate Window* switches to: the separate window from
    /// the Game panel, the Game panel from the others.
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::Game => Self::Window,
            Self::Window | Self::Headless => Self::Game,
        }
    }
}

/// The file of the person's play mode in a project (the user layer, like the layout).
pub const MODE_FILE: &str = ".atlas/studio-play.atl"; // fixed: the user layer of the project folder
/// The first line of the mode file, with its version.
const MODE_HEADER: &str = "atlas-play 1"; // fixed: the version of the mode file

/// The optional line of *Maximise on play*.
const MAXIMISE_ON: &str = "maximise on"; // fixed: a line of the mode file
/// The optional line of *Pause on error*.
const PAUSE_ON_ERROR_ON: &str = "pause-on-error on"; // fixed: a line of the mode file

/// What the mode file holds.
#[derive(Clone, Copy, Debug, Default)]
struct Choice {
    mode: PlayMode,
    maximise: bool,
    pause_on_error: bool,
}

/// The play choices saved in the project at `root`: the defaults when none is saved, or the
/// file is damaged or of another version. After the mode the `maximise on` and
/// `pause-on-error on` lines are optional and in any order, so a file written before one of
/// them reads the same.
fn load_choice(root: &Path) -> Choice {
    let none = Choice::default();
    let Ok(text) = std::fs::read_to_string(root.join(MODE_FILE)) else {
        return none;
    };
    let mut lines = text.lines();
    if lines.next() != Some(MODE_HEADER) {
        return none;
    }
    let mode = lines
        .next()
        .and_then(|l| l.strip_prefix("mode "))
        .and_then(PlayMode::from_key);
    let Some(mode) = mode else { return none };
    let rest: Vec<&str> = lines.collect();
    Choice {
        mode,
        maximise: rest.contains(&MAXIMISE_ON),
        pause_on_error: rest.contains(&PAUSE_ON_ERROR_ON),
    }
}

/// The play mode saved in the project at `root`; [`PlayMode::default`] when none is saved, or
/// the file is damaged or of another version.
#[must_use]
pub fn load_mode(root: &Path) -> PlayMode {
    load_choice(root).mode
}

/// Whether *Maximise on play* is saved on in the project at `root`.
#[must_use]
pub fn load_maximise(root: &Path) -> bool {
    load_choice(root).maximise
}

/// Whether *Pause on error* is saved on in the project at `root`.
#[must_use]
pub fn load_pause_on_error(root: &Path) -> bool {
    load_choice(root).pause_on_error
}

/// Saves `mode` as the play mode of the project at `root` (its other choices kept).
///
/// # Errors
/// `ATL-PROJECT-0005` when the file cannot be written.
pub fn save_mode(root: &Path, mode: PlayMode) -> Result<()> {
    let choice = load_choice(root);
    save_choice(root, Choice { mode, ..choice })
}

/// Saves *Maximise on play* in the project at `root` (its other choices kept).
///
/// # Errors
/// `ATL-PROJECT-0005` when the file cannot be written.
pub fn save_maximise(root: &Path, on: bool) -> Result<()> {
    let choice = load_choice(root);
    save_choice(
        root,
        Choice {
            maximise: on,
            ..choice
        },
    )
}

/// Saves *Pause on error* in the project at `root` (its other choices kept).
///
/// # Errors
/// `ATL-PROJECT-0005` when the file cannot be written.
pub fn save_pause_on_error(root: &Path, on: bool) -> Result<()> {
    let choice = load_choice(root);
    save_choice(
        root,
        Choice {
            pause_on_error: on,
            ..choice
        },
    )
}

fn save_choice(root: &Path, choice: Choice) -> Result<()> {
    let path = root.join(MODE_FILE);
    let mut text = format!("{MODE_HEADER}\nmode {}\n", choice.mode.key());
    for (on, line) in [
        (choice.maximise, MAXIMISE_ON),
        (choice.pause_on_error, PAUSE_ON_ERROR_ON),
    ] {
        if on {
            text.push_str(line);
            text.push('\n');
        }
    }
    path.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, text))
        .map_err(|e| {
            err!(
                atlas_project::errors::PROJECT_IO,
                action = "write",
                path = path.display(),
                reason = e
            )
        })
}
