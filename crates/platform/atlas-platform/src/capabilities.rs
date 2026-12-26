//! What the running platform supports, so callers query instead of checking the operating system.

use std::ops::BitOr;

/// A set of platform capabilities (combine with `|`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities(u32);

impl Capabilities {
    /// No capability (a headless platform).
    pub const NONE: Self = Self(0);
    /// Can show a window.
    pub const WINDOWS: Self = Self(1);
    /// Can show several windows at once.
    pub const MULTI_WINDOW: Self = Self(2);
    /// Has a text clipboard.
    pub const CLIPBOARD: Self = Self(4);
    /// Has touch input.
    pub const TOUCH: Self = Self(8);
    /// Supports input methods (composed text).
    pub const IME: Self = Self(16);
    /// Has gamepad input.
    pub const GAMEPAD: Self = Self(32);
    /// Delivers raw relative pointer motion.
    pub const RAW_MOUSE: Self = Self(64);
    /// Reports a display scale factor.
    pub const HIGH_DPI: Self = Self(128);

    /// Returns whether every capability in `other` is present.
    #[must_use]
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Returns whether no capability is present.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl BitOr for Capabilities {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}
