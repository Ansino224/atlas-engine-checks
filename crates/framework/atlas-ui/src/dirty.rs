//! Dirty bits: which pass has work for a node.
//!
//! Rules. A change sets the bits it implies on the node that changed and the [`Dirty::CHILDREN`]
//! summary on every ancestor, and nothing else: not the siblings, not the descendants. The
//! summary lets a pass skip a whole subtree without visiting it. Clearing is explicit: a pass
//! clears the bit it owns on the node it handled, the frame clears everything with
//! [`crate::UiTree::clear_dirty_all`], and the summary is never cleared on one node alone (an
//! ancestor must not lose it while a descendant is still marked).

/// A set of invalidation bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Dirty(u8);

impl Dirty {
    /// Nothing is dirty.
    pub const NONE: Self = Self(0);
    /// The children were created, removed or moved.
    pub const STRUCTURE: Self = Self(1);
    /// The size or position may change.
    pub const LAYOUT: Self = Self(2);
    /// The resolved style is out of date.
    pub const STYLE: Self = Self(4);
    /// The drawing is out of date.
    pub const PAINT: Self = Self(8);
    /// Some descendant has a bit set (a summary, not a change of this node).
    pub const CHILDREN: Self = Self(16);

    /// Every bit a change can set on a node itself.
    pub(crate) const OWN: Self = Self(15);

    /// Only the bits a change can set on a node itself (not the summary).
    pub(crate) const fn own(self) -> Self {
        Self(self.0 & Self::OWN.0)
    }

    /// These bits without the ones in `other`.
    pub(crate) const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// These bits plus the ones in `other`.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// True when every bit of `other` is set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// True when no bit is set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The raw bits.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }
}
