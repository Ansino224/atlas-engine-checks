//! View state: what the user sees change (scroll, expanded, caret) and the model must never own.
//! It is kept by [`WidgetKey`] outside the node, so a rebuilt list keeps its scroll. When a node
//! disappears its state stays for a grace period of frames, then is dropped unless the node was
//! declared persistent. Model state (the value being edited, the selection) is never stored here.

use std::collections::HashMap; // api-style: allow(hash) key lookups and an order-free retain, never iterated for output with a keyed hasher without a seed

use crate::key::{KeyBuild, WidgetKey};

/// How many frames view state outlives its node unless tuned (about 130 ms at 60 Hz).
pub const DEFAULT_GRACE_FRAMES: u32 = 8; // fixed: the "few frames" of the design, tunable per tree

/// The view state of one node.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewState {
    /// Scroll offset in logical pixels.
    pub scroll: [f32; 2],
    /// Expanded (tree rows, groups).
    pub expanded: bool,
    /// Caret position in a text input.
    pub caret: u32,
    /// The weights of the panes of a split, in pane order (empty: equal).
    pub split: Vec<f32>,
    /// The selected index of a tab strip.
    pub selected: u32,
}

#[derive(Debug)]
struct Entry {
    state: ViewState,
    /// The frame in which the node disappeared, while it is gone.
    gone: Option<u64>,
    persistent: bool,
}

/// The state store of one surface.
#[derive(Debug)]
pub(crate) struct StateStore {
    map: HashMap<WidgetKey, Entry, KeyBuild>,
    grace: u32,
}

impl StateStore {
    pub(crate) fn new() -> Self {
        Self {
            map: HashMap::default(),
            grace: DEFAULT_GRACE_FRAMES,
        }
    }

    pub(crate) fn set_grace(&mut self, frames: u32) {
        self.grace = frames;
    }

    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }

    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.map.capacity()
    }

    pub(crate) fn peek(&self, key: WidgetKey) -> Option<&ViewState> {
        self.map.get(&key).map(|e| &e.state)
    }

    /// The state of a live node, created on first use.
    pub(crate) fn get_or_create(&mut self, key: WidgetKey, persistent: bool) -> &mut ViewState {
        let entry = self.map.entry(key).or_insert(Entry {
            state: ViewState::default(),
            gone: None,
            persistent,
        });
        &mut entry.state
    }

    /// The node of this key appeared (again): its state, if kept, belongs to it.
    pub(crate) fn attach(&mut self, key: WidgetKey, persistent: bool) {
        if let Some(entry) = self.map.get_mut(&key) {
            entry.gone = None;
            entry.persistent = persistent;
        }
    }

    pub(crate) fn set_persistent(&mut self, key: WidgetKey, persistent: bool) {
        if let Some(entry) = self.map.get_mut(&key) {
            entry.persistent = persistent;
        }
    }

    /// The node of this key was removed in `frame`.
    pub(crate) fn detach(&mut self, key: WidgetKey, frame: u64) {
        if let Some(entry) = self.map.get_mut(&key) {
            entry.gone = Some(frame);
        }
    }

    /// Drops what the grace period no longer covers at the start of `frame`.
    pub(crate) fn sweep(&mut self, frame: u64) {
        if self.map.is_empty() {
            return;
        }
        let grace = u64::from(self.grace);
        self.map
            .retain(|_, e| e.persistent || e.gone.is_none_or(|gone| frame <= gone + grace));
    }
}
