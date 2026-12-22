//! The mouse pointer a script holds (`pointer_hold`, `pointer_held`; see
//! `atlas_script_as::Pointer`). The run's scripts and its window or view share one
//! [`PointerShare`]: the scripts leave their wish there, and the window's [`PointerGate`]
//! decides each frame whether the pointer is held and says so back.
//!
//! The gate holds the pointer while a script wants it and the game can have it: the window is
//! shown and has the focus (a view: the Studio gave the game its input), the run is not paused
//! (a control line or a pause on error), and no release key has let it go. Losing the focus
//! (Alt+Tab, the Windows key) or a pause lets it go, and it is held again when they end, if the
//! script still wants it. A key, mouse or controller button of the project's `pointer_release`
//! action (none by default, reserved-input section 4.1: Escape is a plain key of the game) lets
//! it go until a left click in the game or a new `pointer_hold(true)`; the game reads the same
//! press. The end of the run lets it go. A run with no window or view (headless, a test) has no
//! gate: `pointer_hold` answers `false` and the wish stays in the share.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use atlas_platform::{ButtonState, GamepadButton, Key, MouseButton, PlatformEvent};

/// A press that lets the pointer go: a binding of `pointer_release` that is a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Release {
    Key(Key),
    Mouse(MouseButton),
    Pad(GamepadButton),
}

/// What the scripts of a run asked of the pointer and what its window gives them; shared by the
/// simulation and the window, so every field that changes is atomic.
#[derive(Debug, Default)]
pub struct PointerShare {
    wish: AtomicBool,
    asks: AtomicU64,
    grants: AtomicBool,
    held: AtomicBool,
    /// The in-game console has the keys (CN-6a): no hold is given and the gate reads no event.
    console: AtomicBool,
    /// The presses of the project's `pointer_release` action, set when the run is made.
    releases: Vec<Release>,
}

/// The bindings of the `pointer_release` action of `map` (none when it has no key).
#[cfg(feature = "project")]
#[must_use]
pub fn release_keys(map: &atlas_input::InputMap) -> Vec<atlas_input::Binding> {
    atlas_project::engine_bindings(map, atlas_project::POINTER_RELEASE_ACTION).unwrap_or_default()
}

impl PointerShare {
    /// A share whose gate lets the pointer go on a press of `bindings` (the project's
    /// `pointer_release`, [`release_keys`]); a binding that is an axis cannot press and is left
    /// out.
    #[cfg(feature = "project")]
    #[must_use]
    pub fn releasing(bindings: &[atlas_input::Binding]) -> Self {
        use atlas_input::Binding;
        let releases = bindings
            .iter()
            .filter_map(|b| match *b {
                Binding::Key(key) => Some(Release::Key(key)),
                Binding::Mouse(button) => Some(Release::Mouse(button)),
                Binding::GamepadButton(button) => Some(Release::Pad(button)),
                _ => None,
            })
            .collect();
        Self {
            releases,
            ..Self::default()
        }
    }

    /// Whether `event` is a press of a `pointer_release` binding.
    fn releases(&self, event: &PlatformEvent) -> bool {
        let press = match *event {
            PlatformEvent::Key {
                key,
                state: ButtonState::Pressed,
                repeat: false,
            } => Release::Key(key),
            PlatformEvent::MouseButton {
                button,
                state: ButtonState::Pressed,
            } => Release::Mouse(button),
            PlatformEvent::GamepadButton {
                button,
                state: ButtonState::Pressed,
                ..
            } => Release::Pad(button),
            _ => return false,
        };
        self.releases.contains(&press)
    }

    /// The last wish of a script: hold (`true`) or let go.
    #[must_use]
    pub fn wished(&self) -> bool {
        self.wish.load(Ordering::Relaxed)
    }

    /// How many wishes scripts sent (a new ask after Escape takes the pointer back).
    #[must_use]
    pub fn asks(&self) -> u64 {
        self.asks.load(Ordering::Relaxed)
    }

    /// Whether a hold asked now would be given.
    #[must_use]
    pub fn grants(&self) -> bool {
        self.grants.load(Ordering::Relaxed)
    }

    /// Whether the pointer is held.
    #[must_use]
    pub fn held(&self) -> bool {
        self.held.load(Ordering::Relaxed)
    }

    /// A script's wish (a call that ended well).
    pub fn ask(&self, hold: bool) {
        self.wish.store(hold, Ordering::Relaxed);
        self.asks.fetch_add(1, Ordering::Relaxed);
    }

    /// Whether the in-game console has the keys.
    #[must_use]
    pub fn console(&self) -> bool {
        self.console.load(Ordering::Relaxed)
    }

    /// The run's source says, each frame, whether the in-game console has the keys: while it
    /// has them the pointer is freed and shown, and held again after if a script still wants it.
    pub fn set_console(&self, on: bool) {
        self.console.store(on, Ordering::Relaxed);
    }

    /// What the window gives: whether it would hold the pointer now, and whether it holds it.
    pub fn give(&self, grants: bool, held: bool) {
        self.grants.store(grants, Ordering::Relaxed);
        self.held.store(held, Ordering::Relaxed);
    }
}

/// The resource of a run that holds its [`PointerShare`].
#[cfg(feature = "project")]
#[derive(Clone, Debug, Default)]
pub(crate) struct PointerShared(pub(crate) std::sync::Arc<PointerShare>);

/// The scripts' side of the share (`atlas_script_as::Pointer`).
#[cfg(any(feature = "scripts", feature = "lua"))]
impl atlas_script_as::Pointer for PointerShare {
    fn grants(&self) -> bool {
        PointerShare::grants(self)
    }

    fn held(&self) -> bool {
        PointerShare::held(self)
    }

    fn send(&self, hold: bool) {
        self.ask(hold);
    }
}

/// Decides, frame by frame, whether a window or a view holds the pointer.
#[derive(Debug)]
pub struct PointerGate {
    /// The game has the focus.
    focused: bool,
    /// The window is shown (a hidden window never takes the person's pointer).
    shown: bool,
    /// A `pointer_release` press let the pointer go when the scripts had sent this many wishes.
    released: Option<u64>,
    /// The run ended.
    ended: bool,
}

impl PointerGate {
    /// A gate for a game that starts with the focus (`focused`: a window that opens has it, a
    /// view gets it from the Studio) in a window that is `shown`.
    #[must_use]
    pub fn new(focused: bool, shown: bool) -> Self {
        Self {
            focused,
            shown,
            released: None,
            ended: false,
        }
    }

    /// Reads the frame's `events` and says whether the pointer is held for it; `share` learns
    /// whether a hold would be given and whether it is held.
    pub fn frame(&mut self, events: &[PlatformEvent], paused: bool, share: &PointerShare) -> bool {
        // The keys and clicks of the in-game console are its own (CN-6a), not the game's.
        let console = share.console();
        for event in events {
            match event {
                PlatformEvent::FocusGained => self.focused = true,
                PlatformEvent::FocusLost => self.focused = false,
                _ if console => {}
                _ if share.releases(event) => self.released = Some(share.asks()),
                PlatformEvent::MouseButton {
                    button: MouseButton::Left,
                    state: ButtonState::Pressed,
                } if self.focused => self.released = None,
                _ => {}
            }
        }
        if self.released.is_some_and(|at| share.asks() > at) {
            self.released = None;
        }
        let grants = !self.ended
            && self.shown
            && self.focused
            && !paused
            && !console
            && self.released.is_none();
        let hold = grants && share.wished();
        share.give(grants, hold);
        hold
    }

    /// The run ended: the pointer is let go and stays free.
    pub fn end(&mut self, share: &PointerShare) {
        self.ended = true;
        share.give(false, false);
    }
}
