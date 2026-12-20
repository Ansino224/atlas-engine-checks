//! What the host does with its layout (CU-1, CU-6): reads and writes the document, opens and
//! closes panels where they were, moves them by command, fills the dock with one, switches to a
//! preset or a named layout and puts a splitter back.

use atlas_core::Result;
use atlas_ui::containers::{DockNode, DockSide, DockTarget, DockTree};
use atlas_ui::layout::Axis;
use atlas_ui::{UiNode, UiTree, WidgetKey};

use super::dock::{default_layout, own_size, REFERENCE};
use super::drag::Place;
use super::PanelHost;
use crate::layouts::{shape, Preset};

/// The main panel: its panes take the free room of the window.
const MAIN: &str = crate::viewport::panel::ID; // fixed: the canvas's columns keep their width, the view grows

/// Where a command moves a panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveTo {
    /// Split off a side.
    Side(DockSide),
    /// Made a tab.
    Tab,
}

impl MoveTo {
    /// The word of a move: `left`, `right`, `up`, `down` or `tab`.
    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        Some(match word {
            "left" => Self::Side(DockSide::Left),
            "right" => Self::Side(DockSide::Right),
            "up" => Self::Side(DockSide::Top),
            "down" => Self::Side(DockSide::Bottom),
            "tab" => Self::Tab,
            _ => return None,
        })
    }
}

fn refused(reason: &str) -> atlas_core::AtlasError {
    atlas_core::err!(atlas_ui::errors::INVALID_CONSTRAINT, reason = reason)
}

/// The stacks of a dock, in tree order.
fn stacks<'a>(node: &'a DockNode, out: &mut Vec<&'a [String]>) {
    match node {
        DockNode::Stack(s) => out.push(&s.tabs),
        DockNode::Split { children, .. } => children.iter().for_each(|c| stacks(c, out)),
    }
}

impl PanelHost {
    /// The built-in layout over the panels of this host.
    pub(super) fn builtin_layout(ids: &[&str]) -> DockTree {
        let mut dock = default_layout(ids);
        dock.to_pixels(REFERENCE, crate::look::PANEL_GAP);
        dock.set_main(MAIN);
        dock
    }

    /// Loads a layout document (the `atlas-dock` text); one of version 1 had shares and gets the
    /// pixels of the default window. Panel ids this host does not have are not shown and keep
    /// their places; panels the document leaves out stay closed.
    ///
    /// # Errors
    /// `ATL-UI-0011` for a newer version, `ATL-UI-0012` for a damaged document; the current
    /// layout is kept.
    pub fn load_layout(&mut self, text: &str) -> Result<()> {
        let mut dock = DockTree::from_text(text)?;
        dock.to_pixels(REFERENCE, self.layout.divider);
        dock.set_main(MAIN);
        let ids = self.ids();
        let absent: Vec<String> = dock
            .all_panels()
            .into_iter()
            .filter(|id| !ids.contains(id))
            .map(str::to_owned)
            .collect();
        dock.set_absent(absent.clone());
        *self.dock = dock;
        *self.dormant = absent;
        *self.drag = None;
        Ok(())
    }

    /// Back to the project's layout when it has one, else the built-in one.
    pub fn reset_layout(&mut self) {
        if let Some(text) = Option::clone(&self.project_layout) {
            if self.load_layout(&text).is_ok() {
                return;
            }
        }
        *self.dock = Self::builtin_layout(&self.ids());
        self.dormant.clear();
        *self.drag = None;
    }

    /// Shows a preset.
    ///
    /// # Errors
    /// The preset's document does not read (a bug).
    pub fn show_preset(&mut self, preset: Preset) -> Result<()> {
        if let Some(text) = preset.text() {
            return self.load_layout(text);
        }
        *self.dock = Self::builtin_layout(&self.ids());
        self.dormant.clear();
        Ok(())
    }

    /// The preset the layout has the shape of, whatever its sizes.
    #[must_use]
    pub fn preset(&self) -> Option<Preset> {
        let now = shape(&self.layout_text());
        Preset::ALL.into_iter().find(|p| match p.text() {
            Some(text) => shape(text) == now,
            None => shape(&Self::builtin_layout(&self.ids()).to_text()) == now,
        })
    }

    /// The layout document of the current layout (never the maximised state).
    #[must_use]
    pub fn layout_text(&self) -> String {
        self.dock.to_text()
    }

    /// Whether a panel is shown.
    #[must_use]
    pub fn is_open(&self, id: &str) -> bool {
        self.dock.contains(id)
    }

    /// Shows a closed panel where it was (or at its own place the first time), or closes a shown
    /// one.
    ///
    /// # Errors
    /// No panel has this id (`ATL-UI-0004`).
    pub fn toggle(&mut self, id: &str) -> Result<()> {
        if self.dock.contains(id) {
            return self.dock.hide(id);
        }
        self.open_panel(id)
    }

    /// Shows a panel in front: where it was, or the first time at its own place.
    ///
    /// # Errors
    /// No panel has this id (`ATL-UI-0004`).
    pub fn open_panel(&mut self, id: &str) -> Result<()> {
        if self.dock.contains(id) || self.dock.show(id) {
            return self.dock.activate_tab(id);
        }
        if !self.ids().contains(&id) {
            return Err(refused("no panel has this id"));
        }
        let (beside, side) = super::dock::own_place(id);
        let shown = beside.filter(|b| self.dock.contains(b));
        let (target, side) = match shown {
            Some(b) => (DockTarget::Panel(b), side),
            None if side == DockSide::Center => (DockTarget::Root, DockSide::Bottom),
            None => (DockTarget::Root, side),
        };
        self.dock
            .dock_in(id, target, side, self.extent, self.layout.divider)
    }

    /// Shows panel `id` in front: where it was when it was closed, else a tab of `beside`'s stack
    /// (or of the dock's first stack when `beside` is closed).
    ///
    /// # Errors
    /// The dock refuses the id (`ATL-UI-0004`).
    pub fn show_tab(&mut self, id: &str, beside: &str) -> Result<()> {
        if !self.dock.contains(id) && !self.dock.show(id) {
            let target = if self.dock.contains(beside) {
                DockTarget::Panel(beside)
            } else {
                DockTarget::Root
            };
            let (extent, gap) = (self.extent, self.layout.divider);
            self.dock
                .dock_in(id, target, DockSide::Center, extent, gap)?;
        }
        self.dock.activate_tab(id)
    }

    /// Puts back the layout `before` a panel was shown, when it is still the one right `after`;
    /// else closes panel `id` when `before` did not show it.
    ///
    /// # Errors
    /// As [`PanelHost::load_layout`].
    pub fn give_back(&mut self, before: &str, after: &str, id: &str) -> Result<()> {
        if self.layout_text() == after {
            return self.load_layout(before);
        }
        let was = DockTree::from_text(before)?;
        if !was.contains(id) && self.dock.contains(id) {
            self.dock.hide(id)?;
        }
        Ok(())
    }

    /// Every tab of the stack that holds `id`, the closed ones included.
    pub(super) fn all_tabs(&self, id: &str) -> Vec<String> {
        let mut all = Vec::new();
        if let Some(root) = self.dock.root() {
            stacks(root, &mut all);
        }
        all.into_iter()
            .find(|tabs| tabs.iter().any(|t| t == id))
            .map_or_else(Vec::new, <[String]>::to_vec)
    }

    /// The shown tabs of the stack that holds `id`.
    pub(super) fn mates(&self, id: &str) -> Vec<String> {
        let mut tabs = self.all_tabs(id);
        tabs.retain(|t| self.dock.contains(t));
        tabs
    }

    /// Brings a shown panel to the front of its stack.
    ///
    /// # Errors
    /// It is not shown (`ATL-UI-0004`).
    pub fn activate(&mut self, id: &str) -> Result<()> {
        self.dock.activate_tab(id)?;
        self.focus(id);
        Ok(())
    }

    /// Fills the dock with a panel, or gives the layout back when it does already.
    ///
    /// # Errors
    /// The panel is not shown (`ATL-UI-0004`).
    pub fn toggle_maximise(&mut self, id: &str) -> Result<()> {
        if self.dock.maximised().is_some() {
            self.dock.restore();
            return Ok(());
        }
        self.dock.maximise(id)?;
        self.focus(id);
        Ok(())
    }

    /// Moves a panel by command: to a side of `target`'s pane or of the window, or to a tab of
    /// `target`'s stack or of the next one. A closed panel opens there.
    ///
    /// # Errors
    /// A panel does not exist or is not shown, or there is no other stack (`ATL-UI-0004`); the
    /// layout is unchanged.
    pub fn move_panel(&mut self, id: &str, to: MoveTo, target: Option<&str>) -> Result<()> {
        if !self.ids().contains(&id) {
            return Err(refused("no panel has this id"));
        }
        if let Some(t) = target {
            if t == id || !self.dock.contains(t) {
                return Err(refused("the dock target is not in the layout"));
            }
        }
        let place = match (to, target) {
            (MoveTo::Side(side), None) => Place::Window(side),
            (MoveTo::Side(side), Some(t)) => Place::Pane(t.to_owned(), side),
            (MoveTo::Tab, Some(t)) => Place::Tab(t.to_owned(), None),
            (MoveTo::Tab, None) => {
                let mut all = Vec::new();
                if let Some(root) = self.dock.root() {
                    stacks(root, &mut all);
                }
                let own = all.iter().position(|tabs| tabs.iter().any(|t| t == id));
                let from = own.map_or(0, |i| i + 1);
                let next = all
                    .iter()
                    .cycle()
                    .skip(from)
                    .take(all.len())
                    .filter(|tabs| !tabs.iter().any(|t| t == id))
                    .find_map(|tabs| tabs.iter().find(|t| self.dock.contains(t)));
                let next = next.ok_or_else(|| refused("there is no other stack of tabs"))?;
                Place::Tab(next.clone(), None)
            }
        };
        if !self.dock.contains(id) {
            self.open_panel(id)?;
        }
        self.drop_panel(id, &place)
    }

    /// Takes the sizes a drag of a divider gave the split with this key into the layout; `true`
    /// when it was a split of the dock at `root`.
    pub fn resized(
        &mut self,
        tree: &UiTree,
        root: UiNode,
        split: WidgetKey,
        weights: &[f32],
    ) -> bool {
        let per = tree.layout_surface().scale.max(f32::EPSILON);
        let sizes: Vec<f32> = weights.iter().map(|w| w / per).collect();
        let splits = self.dock.splits(tree, root, &self.layout);
        let path = splits.iter().find(|s| tree.key(s.node) == Some(split));
        let Some(split) = path else { return false };
        // No declaration reads a size: the styles of the dock follow it (the next configure).
        let resize = |dock: &mut DockTree| dock.resize(&split.path, &sizes).is_ok();
        let taken = self.dock.change_if(resize, |_| false);
        self.due.sizes |= taken;
        taken
    }

    /// Puts the two panes of the divider at `key` back to their own sizes: a panel with a size of
    /// its own takes it, two panes of neither share their room; `true` when it was a divider.
    pub fn reset_divider(&mut self, tree: &UiTree, root: UiNode, key: WidgetKey) -> bool {
        let Some(node) = tree.find(key) else {
            return false;
        };
        for split in self.dock.splits(tree, root, &self.layout) {
            let kids: Vec<UiNode> = tree.children(split.node).collect();
            let Some(at) = kids.iter().position(|k| *k == node).filter(|i| i % 2 == 1) else {
                continue;
            };
            let shown = |i: &usize| tree.is_visible(kids[2 * i]) == Some(true);
            let before = (0..=at / 2).rev().find(shown);
            let after = (at / 2 + 1..=kids.len() / 2).find(shown);
            if let Some((a, b)) = before.zip(after) {
                return self.reset_pair(&split.path, a, b);
            }
        }
        false
    }

    fn reset_pair(&mut self, path: &[usize], a: usize, b: usize) -> bool {
        let Some((axis, weights, panes)) = self.split_panes(path) else {
            return false;
        };
        let flexible = panes.iter().position(|ids| ids.iter().any(|id| id == MAIN));
        let own = |i: usize| panes[i].iter().find_map(|id| own_size(id, axis));
        let mut sizes = weights;
        let total = sizes[a] + sizes[b];
        match (own(a), own(b)) {
            _ if flexible == Some(a) || flexible == Some(b) => {
                let other = if flexible == Some(a) { b } else { a };
                if let Some(size) = own(other) {
                    sizes[other] = size;
                }
            }
            (Some(x), Some(y)) => {
                sizes[a] = total * x / (x + y);
                sizes[b] = total - sizes[a];
            }
            _ => {
                sizes[a] = total / 2.0;
                sizes[b] = total / 2.0;
            }
        }
        self.dock.set_weights(path, &sizes).is_ok()
    }

    /// The axis, the sizes and the panels of each pane of the split at `path`.
    fn split_panes(&self, path: &[usize]) -> Option<(Axis, Vec<f32>, Vec<Vec<String>>)> {
        let mut node = self.dock.root()?;
        for step in path {
            node = match node {
                DockNode::Split { children, .. } => children.get(*step)?,
                DockNode::Stack(_) => return None,
            };
        }
        let DockNode::Split {
            axis,
            weights,
            children,
        } = node
        else {
            return None;
        };
        let panes = children.iter().map(|c| {
            let mut all = Vec::new();
            stacks(c, &mut all);
            let ids = all.into_iter().flatten();
            ids.filter(|id| self.dock.contains(id)).cloned().collect()
        });
        Some((*axis, weights.clone(), panes.collect()))
    }
}
