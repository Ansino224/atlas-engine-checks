//! Input as plain data: what the platform layer delivers ([`InputEvent`]) and what the router
//! returns ([`Action`]). Widgets are data, so the router never calls a closure: the host applies
//! the actions, in order.

use crate::key::WidgetKey;

/// A pointer button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Button {
    /// The primary button (touch contact, pen tip).
    Left,
    /// The wheel button.
    Middle,
    /// The secondary button.
    Right,
    /// Any other button by its platform index.
    Other(u8),
}

/// The modifier keys held during an event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Modifiers(u8);

impl Modifiers {
    /// None held.
    pub const NONE: Self = Self(0);
    /// Shift.
    pub const SHIFT: Self = Self(1);
    /// Control.
    pub const CTRL: Self = Self(2);
    /// Alt (option).
    pub const ALT: Self = Self(4);
    /// The platform key (command, windows).
    pub const META: Self = Self(8);

    /// These modifiers plus the ones in `other`.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// True when every modifier of `other` is held.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The raw bits.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }
}

/// What a pointer event reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerKind {
    /// A button went down.
    Down,
    /// A button went up.
    Up,
    /// The pointer moved.
    Move,
    /// The wheel (or a touch scroll) turned.
    Wheel,
    /// The platform took the pointer away (focus loss, touch interrupted).
    Cancel,
}

/// One pointer event: mouse, touch or pen, told apart by `pointer_id`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerEvent {
    /// What happened.
    pub kind: PointerKind,
    /// Where, in logical pixels of the surface.
    pub position: [f32; 2],
    /// The button of a down or up.
    pub button: Option<Button>,
    /// The modifiers held.
    pub modifiers: Modifiers,
    /// Which pointer (0 for the mouse).
    pub pointer_id: u32,
    /// The distance the content should move for a wheel event, in logical pixels (positive
    /// moves the content offset up, the same sign as `scroll_by`).
    pub wheel: [f32; 2],
    /// The input clock in milliseconds: a value of the event, never read from the wall clock.
    pub time_ms: u64,
}

impl PointerEvent {
    /// An event of this kind at a position and time, pointer 0, no button, no modifiers.
    #[must_use]
    pub const fn new(kind: PointerKind, position: [f32; 2], time_ms: u64) -> Self {
        Self {
            kind,
            position,
            button: None,
            modifiers: Modifiers::NONE,
            pointer_id: 0,
            wheel: [0.0; 2],
            time_ms,
        }
    }

    /// The same event with this button.
    #[must_use]
    pub const fn button(mut self, button: Button) -> Self {
        self.button = Some(button);
        self
    }

    /// The same event with these modifiers.
    #[must_use]
    pub const fn modifiers(mut self, modifiers: Modifiers) -> Self {
        self.modifiers = modifiers;
        self
    }

    /// The same event for another pointer.
    #[must_use]
    pub const fn pointer(mut self, pointer_id: u32) -> Self {
        self.pointer_id = pointer_id;
        self
    }

    /// The same event with this wheel distance.
    #[must_use]
    pub const fn wheel(mut self, wheel: [f32; 2]) -> Self {
        self.wheel = wheel;
        self
    }
}

/// A logical key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    /// Tab.
    Tab,
    /// Enter (return).
    Enter,
    /// The space bar.
    Space,
    /// Escape.
    Escape,
    /// Arrow up.
    Up,
    /// Arrow down.
    Down,
    /// Arrow left.
    Left,
    /// Arrow right.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// A function key.
    F(u8),
    /// A character key.
    Char(char),
}

/// One key event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    /// The logical key (layout dependent).
    pub key: Key,
    /// The physical key code (layout independent, opaque to the UI).
    pub code: u32,
    /// The modifiers held.
    pub modifiers: Modifiers,
    /// Down (`true`) or up (`false`).
    pub pressed: bool,
    /// The platform repeated a held key.
    pub repeat: bool,
}

impl KeyEvent {
    /// A key press with no modifiers.
    #[must_use]
    pub const fn press(key: Key) -> Self {
        Self {
            key,
            code: 0,
            modifiers: Modifiers::NONE,
            pressed: true,
            repeat: false,
        }
    }

    /// The same event with these modifiers.
    #[must_use]
    pub const fn modifiers(mut self, modifiers: Modifiers) -> Self {
        self.modifiers = modifiers;
        self
    }

    /// The release of the same key.
    #[must_use]
    pub const fn release(mut self) -> Self {
        self.pressed = false;
        self
    }
}

/// Input-method composition, as data only; editing the text is not the router's job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImeEvent {
    /// Composition started.
    Start,
    /// The preedit text changed; the cursor is a byte range inside it.
    Update {
        /// The text being composed.
        text: String,
        /// The cursor or selection inside `text`, in bytes.
        cursor: Option<[usize; 2]>,
    },
    /// The composition ended with this text.
    Commit(String),
    /// The composition was abandoned.
    End,
}

/// What the platform layer hands the router.
#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    /// A pointer event.
    Pointer(PointerEvent),
    /// A key event.
    Key(KeyEvent),
    /// Committed text from the keyboard or an input method.
    Text(String),
    /// Composition.
    Ime(ImeEvent),
}

/// What reaches a node.
#[derive(Clone, Debug, PartialEq)]
pub enum EventKind {
    /// The raw pointer event (down, up, move, wheel or cancel).
    Pointer(PointerEvent),
    /// The pointer entered the node or one of its descendants (does not bubble).
    Enter {
        /// Which pointer.
        pointer_id: u32,
    },
    /// The pointer left the node and all its descendants (does not bubble).
    Leave {
        /// Which pointer.
        pointer_id: u32,
    },
    /// Down and up on the same node.
    Click {
        /// The button.
        button: Button,
    },
    /// The second click of a double click, after its `Click`.
    DoubleClick {
        /// The button.
        button: Button,
    },
    /// The pointer moved past the drag threshold with a button down.
    DragStart {
        /// Where the button went down.
        origin: [f32; 2],
    },
    /// The pointer moved during a drag.
    DragMove {
        /// Where the button went down.
        origin: [f32; 2],
        /// Where the pointer is.
        position: [f32; 2],
    },
    /// The drag ended: the button went up, or the drag was cancelled.
    DragEnd {
        /// Where the pointer is.
        position: [f32; 2],
        /// True for a cancel (`Esc`, platform cancel, node removed).
        cancelled: bool,
    },
    /// A key event.
    Key(KeyEvent),
    /// Committed text.
    Text(String),
    /// Composition.
    Ime(ImeEvent),
    /// `Enter` or `Space` on the focused node.
    Activate,
}

impl EventKind {
    /// Whether the event goes up through the ancestors of its target after the target.
    #[must_use]
    pub const fn bubbles(&self) -> bool {
        !matches!(self, Self::Enter { .. } | Self::Leave { .. })
    }
}

/// The phase of a delivery step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Going down, before the target.
    Capture,
    /// At the target.
    Target,
    /// Going up, after the target.
    Bubble,
}

/// An event with the nodes it travels through.
#[derive(Clone, Debug, PartialEq)]
pub struct Dispatch {
    /// The node the event is for.
    pub target: WidgetKey,
    /// The keys from the root down to the target (the target is last). Only the target for an
    /// event that does not bubble, and for a target that no longer exists.
    pub path: Vec<WidgetKey>,
    /// What happened.
    pub event: EventKind,
}

impl Dispatch {
    /// The delivery order: capture from the root down to the parent of the target, the target,
    /// then bubble from its parent up to the root (only the target when the event does not
    /// bubble). A host stops when a node handles the event.
    pub fn visits(&self) -> impl Iterator<Item = (WidgetKey, Phase)> + '_ {
        let up = self.path.len().saturating_sub(1);
        let (above, rest) = self.path.split_at(up);
        let capture = above.iter().map(|k| (*k, Phase::Capture));
        let target = rest.iter().map(|k| (*k, Phase::Target));
        let bubble = above
            .iter()
            .rev()
            .filter(|_| self.event.bubbles())
            .map(|k| (*k, Phase::Bubble));
        capture
            .filter(|_| self.event.bubbles())
            .chain(target)
            .chain(bubble)
    }
}

/// Why focus moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusReason {
    /// Tab or an arrow key.
    Keyboard,
    /// A pointer press.
    Pointer,
    /// A call of the host.
    Program,
    /// A focus scope opened or closed.
    Scope,
    /// The focused node disappeared, was hidden, disabled or stopped being focusable.
    Lost,
}

/// What the host must do after an input event, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Deliver an event through a path.
    Event(Dispatch),
    /// A node that declares a command was activated: send `cmd.run(id)` (slice UI-R6 resolves it).
    Command(String),
    /// A wheel scrolled a viewport; the offset is the one now stored.
    Scrolled {
        /// The scrolled node.
        node: WidgetKey,
        /// Its new offset.
        offset: [f32; 2],
    },
    /// Keyboard focus moved.
    FocusChanged {
        /// The node that had focus.
        from: Option<WidgetKey>,
        /// The node that has focus now.
        to: Option<WidgetKey>,
        /// Whether the focus ring shows (keyboard focus) or not (pointer focus).
        visible: bool,
        /// Why.
        reason: FocusReason,
    },
}
