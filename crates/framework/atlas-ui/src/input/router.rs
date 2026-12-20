//! The router value of one surface: its configuration, the node properties and the state that
//! the other files of this module work on (pointers, hover, focus). Nothing is global: a router
//! belongs to one [`UiTree`] and a project builds as many as it has surfaces.

use std::collections::{BTreeMap, HashMap}; // api-style: allow(hash) key lookups only, never iterated

use atlas_ui_style::component::StateFlags;

use crate::input::event::{Action, Dispatch, EventKind};
use crate::input::focus::FocusState;
use crate::input::pointer::PointerState;
use crate::input::props::NodeProps;
use crate::key::{KeyBuild, WidgetKey};
use crate::{UiNode, UiTree};

/// The thresholds of the gestures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputConfig {
    /// The longest time between two clicks of a double click, in milliseconds.
    pub double_click_ms: u64,
    /// The farthest the second click may be from the first, in logical pixels.
    pub double_click_distance: f32,
    /// How far a pressed pointer must move before a drag starts, in logical pixels.
    pub drag_threshold: f32,
}

impl Default for InputConfig {
    fn default() -> Self {
        Self {
            double_click_ms: 500,       // fixed: the usual platform double-click time
            double_click_distance: 4.0, // fixed: the usual platform double-click slop in logical pixels
            drag_threshold: 4.0,        // fixed: the usual drag slop in logical pixels
        }
    }
}

/// A direction of spatial navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavDir {
    /// Up.
    Up,
    /// Down.
    Down,
    /// Left.
    Left,
    /// Right.
    Right,
}

/// A hit: the node and the path from the root to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// The topmost node under the pointer.
    pub node: UiNode,
    /// The nodes from the root down to `node`.
    pub path: Vec<UiNode>,
}

/// The input state of one surface.
#[derive(Debug, Default)]
pub struct InputRouter {
    pub(super) config: InputConfig,
    pub(super) props: HashMap<WidgetKey, NodeProps, KeyBuild>, // api-style: allow(hash) lookups only
    /// How many nodes have the `overflow` property (zero lets hit testing skip a lookup).
    pub(super) overflow_nodes: usize,
    pub(super) pointers: BTreeMap<u32, PointerState>,
    /// The hovered path of the mouse, root first.
    pub(super) hover: Vec<WidgetKey>,
    pub(super) focus: FocusState,
}

impl InputRouter {
    /// A router with the default thresholds.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A router with these thresholds.
    #[must_use]
    pub fn with_config(config: InputConfig) -> Self {
        Self {
            config,
            ..Self::default()
        }
    }

    /// The thresholds.
    #[must_use]
    pub fn config(&self) -> InputConfig {
        self.config
    }

    /// Sets the properties of a node by key; they stay while the key lives, also across a
    /// reconcile that moves the node.
    pub fn set_props(&mut self, key: WidgetKey, props: NodeProps) {
        let add = usize::from(props.overflow);
        let old = self.props.insert(key, props);
        self.overflow_nodes += add;
        self.overflow_nodes -= old.map_or(0, |p| usize::from(p.overflow));
    }

    /// The properties of a node.
    #[must_use]
    pub fn props(&self, key: WidgetKey) -> Option<&NodeProps> {
        self.props.get(&key)
    }

    /// Forgets the properties of a node.
    pub fn remove_props(&mut self, key: WidgetKey) {
        if let Some(p) = self.props.remove(&key) {
            self.overflow_nodes -= usize::from(p.overflow);
        }
    }

    /// Forgets the properties of the nodes that no longer exist.
    pub fn retain_live(&mut self, tree: &UiTree) {
        self.props.retain(|k, _| tree.find(*k).is_some());
        self.overflow_nodes = self.props.values().filter(|p| p.overflow).count();
    }

    /// The hovered path, root first.
    #[must_use]
    pub fn hovered(&self) -> &[WidgetKey] {
        &self.hover
    }

    /// The node a pointer has captured.
    #[must_use]
    pub fn captured(&self, pointer_id: u32) -> Option<WidgetKey> {
        self.pointers.get(&pointer_id).and_then(|p| p.capture)
    }

    /// Captures a pointer for a node until up or cancel (what a drag handle does when a drag
    /// starts). `false` when the node does not exist.
    pub fn capture(&mut self, tree: &UiTree, pointer_id: u32, key: WidgetKey) -> bool {
        if tree.find(key).is_none() {
            return false;
        }
        self.pointers.entry(pointer_id).or_default().capture = Some(key);
        true
    }

    /// Releases the capture of a pointer without any event.
    pub fn release_capture(&mut self, pointer_id: u32) {
        if let Some(p) = self.pointers.get_mut(&pointer_id) {
            p.capture = None;
        }
    }

    // ---- helpers shared by the files of this module ------------------------------------------

    /// The keys from the root down to a node, `None` when the node does not exist.
    pub(super) fn path_of(tree: &UiTree, key: WidgetKey) -> Option<Vec<WidgetKey>> {
        let mut up = tree.find(key)?;
        let mut path = vec![key];
        while let Some(p) = tree.parent(up) {
            path.push(tree.key(p)?);
            up = p;
        }
        path.reverse();
        Some(path)
    }

    /// The path of a node, or just the key when the node is gone.
    pub(super) fn path_or_self(tree: &UiTree, key: WidgetKey) -> Vec<WidgetKey> {
        Self::path_of(tree, key).unwrap_or_else(|| vec![key])
    }

    /// Delivers an event to the last key of a path; the path of an event that does not bubble
    /// is reduced to its target.
    pub(super) fn dispatch(out: &mut Vec<Action>, mut path: Vec<WidgetKey>, event: EventKind) {
        let Some(target) = path.last().copied() else {
            return;
        };
        if !event.bubbles() {
            path = vec![target];
        }
        out.push(Action::Event(Dispatch {
            target,
            path,
            event,
        }));
    }

    /// Sets or clears a state flag of a node by key; nothing changes (and nothing is marked)
    /// when it already is so.
    pub(crate) fn set_flag(tree: &mut UiTree, key: WidgetKey, flag: StateFlags, on: bool) {
        let Some(node) = tree.find(key) else { return };
        let Some(now) = tree.flags(node) else { return };
        if now.contains(flag) == on {
            return;
        }
        let mut next = StateFlags::NONE;
        for f in ALL_FLAGS {
            if (now.contains(f) && f != flag) || (on && f == flag) {
                next = next.with(f);
            }
        }
        let _ = tree.set_flags(node, next);
    }

    /// The keys that show a hover or press: the target and the ancestors that react (those that
    /// take focus or request a command).
    pub(super) fn reacting(&self, tree: &UiTree, path: &[WidgetKey]) -> Vec<WidgetKey> {
        let last = path.len().saturating_sub(1);
        path.iter()
            .enumerate()
            .filter(|(i, k)| {
                *i == last
                    || self
                        .props
                        .get(k)
                        .is_some_and(|p| p.command.is_some() || p.reacts)
                    || self.is_focusable_key(tree, **k)
            })
            .map(|(_, k)| *k)
            .collect()
    }
}

const ALL_FLAGS: [StateFlags; 7] = [
    StateFlags::HOVER,
    StateFlags::PRESSED,
    StateFlags::FOCUSED,
    StateFlags::DISABLED,
    StateFlags::SELECTED,
    StateFlags::ERROR,
    StateFlags::LOADING,
]; // fixed: every state flag, to rebuild a set without one
