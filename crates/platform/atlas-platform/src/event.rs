//! Platform-neutral events, keys and mouse buttons. Events are owned plain values.

/// Whether a key or button went down or up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonState {
    /// The key or button went down.
    Pressed,
    /// The key or button went up.
    Released,
}

/// A physical key (position on the keyboard, independent of the layout).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// A letter (uppercase `A` to `Z`) or a digit (`0` to `9`).
    Char(char),
    /// Space bar.
    Space,
    /// Enter or Return.
    Enter,
    /// Escape.
    Escape,
    /// Tab.
    Tab,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// Insert.
    Insert,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// Arrow left.
    Left,
    /// Arrow right.
    Right,
    /// Arrow up.
    Up,
    /// Arrow down.
    Down,
    /// Either shift key.
    Shift,
    /// Either control key.
    Control,
    /// Either alt key.
    Alt,
    /// Either super (logo) key.
    Super,
    /// A function key, `F(1)` to `F(24)`.
    F(u8),
    /// Any other key, identified by a platform code.
    Other(u32),
}

impl Key {
    /// A key without its own variant, by the name of its place on the keyboard (`"Period"`,
    /// `"Numpad7"`, `"NumpadDecimal"`): the [`Key::Other`] code the window gives that key, an
    /// FNV-1a hash of the name, the same on every run and machine.
    #[must_use]
    pub fn named(name: &str) -> Self {
        let mut hash: u32 = 0x811c_9dc5;
        for byte in name.bytes() {
            hash ^= u32::from(byte);
            hash = hash.wrapping_mul(0x0100_0193);
        }
        Self::Other(hash)
    }
}

/// A mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
    /// Primary button.
    Left,
    /// Secondary button.
    Right,
    /// Wheel button.
    Middle,
    /// Side button towards the user ("back").
    Back,
    /// Side button away from the user ("forward").
    Forward,
    /// Any other button.
    Other(u16),
}

/// A game controller; the number is assigned by the platform and stays the same while the pad
/// is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GamepadId(pub u32);

/// A button of the standard controller layout (named by position, not by the logo on it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GamepadButton {
    /// Bottom face button (A on Xbox, cross on `PlayStation`).
    South,
    /// Right face button (B, circle).
    East,
    /// Left face button (X, square).
    West,
    /// Top face button (Y, triangle).
    North,
    /// Left shoulder button.
    LeftBumper,
    /// Right shoulder button.
    RightBumper,
    /// Back, select or view button.
    Back,
    /// Start or menu button.
    Start,
    /// The central logo button.
    Guide,
    /// Pressing the left stick.
    LeftStick,
    /// Pressing the right stick.
    RightStick,
    /// Directional pad up.
    DPadUp,
    /// Directional pad down.
    DPadDown,
    /// Directional pad left.
    DPadLeft,
    /// Directional pad right.
    DPadRight,
}

/// An analogue axis of the standard controller layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GamepadAxis {
    /// Left stick, left to right (`-1` to `1`).
    LeftX,
    /// Left stick, down to up (`-1` to `1`).
    LeftY,
    /// Right stick, left to right.
    RightX,
    /// Right stick, down to up.
    RightY,
    /// Left trigger (`0` to `1`).
    LeftTrigger,
    /// Right trigger (`0` to `1`).
    RightTrigger,
}

/// One thing that happened in the window or on an input device.
#[derive(Clone, Debug, PartialEq)]
pub enum PlatformEvent {
    /// A key changed state. `repeat` is true for operating-system key repeat.
    Key {
        /// The key.
        key: Key,
        /// New state.
        state: ButtonState,
        /// Whether this is an auto-repeat.
        repeat: bool,
    },
    /// Text typed (already composed by the keyboard layout and input methods).
    Text(String),
    /// The pointer moved to a position in physical pixels from the window's top-left corner.
    MouseMove {
        /// Horizontal position.
        x: f64,
        /// Vertical position.
        y: f64,
    },
    /// Raw relative pointer motion (unaffected by acceleration and window edges).
    MouseDelta {
        /// Horizontal motion.
        dx: f64,
        /// Vertical motion.
        dy: f64,
    },
    /// A mouse button changed state.
    MouseButton {
        /// The button.
        button: MouseButton,
        /// New state.
        state: ButtonState,
    },
    /// Wheel or trackpad scrolling, in lines.
    Scroll {
        /// Horizontal amount.
        dx: f64,
        /// Vertical amount.
        dy: f64,
    },
    /// The window lost keyboard focus.
    FocusLost,
    /// The window gained keyboard focus.
    FocusGained,
    /// The drawable area changed size (physical pixels).
    Resized {
        /// New width.
        width: u32,
        /// New height.
        height: u32,
    },
    /// The display scale factor changed.
    ScaleChanged(f64),
    /// The user asked to close the window.
    CloseRequested,
    /// A controller was connected.
    GamepadConnected(GamepadId),
    /// A controller was disconnected: what it held is released.
    GamepadDisconnected(GamepadId),
    /// A controller button changed state.
    GamepadButton {
        /// Which controller.
        id: GamepadId,
        /// Which button.
        button: GamepadButton,
        /// New state.
        state: ButtonState,
    },
    /// A controller axis moved: the new absolute position (not a change).
    GamepadAxis {
        /// Which controller.
        id: GamepadId,
        /// Which axis.
        axis: GamepadAxis,
        /// New position; values that are not finite count as 0 and the rest is limited to
        /// `-1..=1`.
        value: f64,
    },
}
