//! What the router needs to know about a node besides the tree: how it is hit, whether it takes
//! focus, where it sits in the tab order, whether it scrolls, captures the pointer or activates a
//! command. The properties live in the router keyed by [`crate::WidgetKey`], so they survive a
//! reconcile exactly as view state does and the declaration stays small.

use crate::kind::NodeKind;

/// How a node takes part in hit testing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitMode {
    /// The node and its whole subtree are ignored: the hit goes to what is under them.
    Pass,
    /// The node can be hit, and so can its children above it.
    Solid,
    /// Only its children can be hit; where no child is hit, the hit goes to what is under.
    Children,
}

/// The router properties of one node. Every field left at its default falls back to the default
/// of the node kind.
#[derive(Clone, Debug, Default, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent router flags, each read on its own"
)]
pub struct NodeProps {
    pub(crate) hit: Option<HitMode>,
    pub(crate) focusable: Option<bool>,
    pub(crate) tab_index: Option<i32>,
    pub(crate) clip: Option<bool>,
    pub(crate) overflow: bool,
    pub(crate) scrollable: Option<bool>,
    pub(crate) capture_press: bool,
    pub(crate) directional: bool,
    pub(crate) command: Option<String>,
    pub(crate) takes_keys: Option<bool>,
    pub(crate) reacts: bool,
    pub(crate) takes_wheel: bool,
    pub(crate) keeps_tab: bool,
    pub(crate) keeps_focus: bool,
}

impl NodeProps {
    /// All defaults.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the hit mode.
    #[must_use]
    pub fn hit(mut self, mode: HitMode) -> Self {
        self.hit = Some(mode);
        self
    }

    /// The node takes keyboard focus.
    #[must_use]
    pub fn focusable(mut self, focusable: bool) -> Self {
        self.focusable = Some(focusable);
        self
    }

    /// The place in the tab order: positive values come first in ascending order, zero is the
    /// document order after them, negative takes focus by call or pointer but not by `Tab`.
    #[must_use]
    pub fn tab_index(mut self, index: i32) -> Self {
        self.tab_index = Some(index);
        self
    }

    /// Whether hits on the children must lie inside this node (scroll viewports do by default).
    #[must_use]
    pub fn clip(mut self, clip: bool) -> Self {
        self.clip = Some(clip);
        self
    }

    /// The node is visited by hit testing even when the pointer is outside its rectangle,
    /// because a descendant (a popup, a drop-down) lies outside it.
    #[must_use]
    pub fn overflow(mut self) -> Self {
        self.overflow = true;
        self
    }

    /// Whether a wheel over the node scrolls it.
    #[must_use]
    pub fn scrollable(mut self, scrollable: bool) -> Self {
        self.scrollable = Some(scrollable);
        self
    }

    /// A press on the node (or on a descendant that takes no press itself: no command, no
    /// focus) captures the pointer for it until up or cancel.
    #[must_use]
    pub fn capture_on_press(mut self) -> Self {
        self.capture_press = true;
        self
    }

    /// Arrow keys move focus spatially while focus is on the node or inside it.
    #[must_use]
    pub fn directional(mut self) -> Self {
        self.directional = true;
        self
    }

    /// The command a click or `Enter`/`Space` on the node requests.
    #[must_use]
    pub fn command(mut self, id: impl Into<String>) -> Self {
        self.command = Some(id.into());
        self
    }

    /// The node shows the hover and press of a descendant under the pointer although it takes
    /// no focus and requests no command (a row of a list).
    #[must_use]
    pub fn reacts(mut self) -> Self {
        self.reacts = true;
        self
    }

    /// The node (or a descendant that has focus) wants the plain keys and the editing chords
    /// before the shortcut dispatcher sees them (a text field, an open menu).
    #[must_use]
    pub fn takes_keys(mut self) -> Self {
        self.takes_keys = Some(true);
        self
    }

    /// A wheel over the node (or a descendant) is the node's own (a number field steps with it):
    /// it is still dispatched, but no container around the node scrolls.
    #[must_use]
    pub fn takes_wheel(mut self) -> Self {
        self.takes_wheel = true;
        self
    }

    /// While the node has focus, `Tab` and `Shift+Tab` are its own: they are dispatched to it and
    /// the focus does not move (a viewport reading the next part of a typed value).
    #[must_use]
    pub fn keeps_tab(mut self) -> Self {
        self.keeps_tab = true;
        self
    }

    /// A press on the node leaves the focus where it is (a menu title: the menu it opens gives
    /// the focus back to what had it); `Tab` still reaches the node.
    #[must_use]
    pub fn keeps_focus(mut self) -> Self {
        self.keeps_focus = true;
        self
    }

    /// Whether the node takes keys before the dispatcher.
    #[must_use]
    pub fn takes_keys_value(&self) -> bool {
        self.takes_keys.unwrap_or(false)
    }

    /// The command id, if declared.
    #[must_use]
    pub fn command_id(&self) -> Option<&str> {
        self.command.as_deref()
    }

    /// The hit mode, if set.
    #[must_use]
    pub fn hit_mode(&self) -> Option<HitMode> {
        self.hit
    }

    /// The focusable setting, if set.
    #[must_use]
    pub fn focusable_value(&self) -> Option<bool> {
        self.focusable
    }

    /// The explicit tab index, if set.
    #[must_use]
    pub fn tab_index_value(&self) -> Option<i32> {
        self.tab_index
    }
}

/// The hit mode of a node of this kind with these properties.
pub(crate) fn hit_mode(kind: NodeKind, props: Option<&NodeProps>) -> HitMode {
    props.and_then(|p| p.hit).unwrap_or(match kind {
        NodeKind::Container => HitMode::Children,
        NodeKind::Tooltip => HitMode::Pass,
        _ => HitMode::Solid,
    })
}

/// Whether a node of this kind with these properties takes focus.
pub(crate) fn is_focusable(kind: NodeKind, props: Option<&NodeProps>) -> bool {
    props
        .and_then(|p| p.focusable)
        .unwrap_or(matches!(kind, NodeKind::Button | NodeKind::TextInput))
}

/// Whether the hits on the children must lie inside the node: a scroll viewport, a list, and a
/// stack of the dock, whose panels the paint pass also clips.
pub(crate) fn clips(kind: NodeKind, props: Option<&NodeProps>) -> bool {
    props.and_then(|p| p.clip).unwrap_or(matches!(
        kind,
        NodeKind::Scroll | NodeKind::List | NodeKind::TabGroup
    ))
}

/// Whether a wheel over the node scrolls it.
pub(crate) fn is_scrollable(kind: NodeKind, props: Option<&NodeProps>) -> bool {
    props.and_then(|p| p.scrollable).unwrap_or(matches!(
        kind,
        NodeKind::Scroll | NodeKind::List | NodeKind::Tree | NodeKind::Table
    ))
}
