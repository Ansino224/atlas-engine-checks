//! Lists and scroll of the game interface, the frame side (GUI1-3). A list declares only the
//! window of rows that show (the [`VirtualList`] of `atlas-ui`: the rows in the viewport, a few
//! more on each side, the focused and the dragged row, spacers for the rest), recycles row
//! nodes by key, and keeps each row's declaration until its row changes. The window follows the
//! scroll offset the tree keeps: a wheel scrolls a list or a scroll element through the router,
//! a drag scrolls the one under the press, and a focus move scrolls the least that shows the
//! focused element. Scrolling is view state: it never reaches the world.

use std::collections::{BTreeMap, BTreeSet};

use atlas_ui::containers::{ListSource, VirtualList, Window};
use atlas_ui::input::EventKind;
use atlas_ui::{Action, Decl, LocalKey, NodeKind, UiNode, UiTree, WidgetKey};
use atlas_ui_host::{Ui, View};

use crate::document::{Element, ElementKind, ROW_HEIGHT};
use crate::model::{BoundValue, UiState};
use crate::view::{node_kind, GameApp};

/// Rows declared beyond each side of the viewport.
const OVERSCAN: usize = 2; // fixed: a focus move or a short drag finds its next row declared

/// Where an element is declared: in a screen, or in the row `row` of the list at the joined
/// key path `list` of a screen.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Ctx<'a> {
    /// A screen, by index.
    Screen(usize),
    /// A list row.
    Row {
        /// The screen.
        screen: usize,
        /// The list's joined key path.
        list: &'a str,
        /// The row's index.
        row: usize,
    },
}

impl Ctx<'_> {
    /// The screen.
    pub(crate) fn screen(self) -> usize {
        match self {
            Self::Screen(s) | Self::Row { screen: s, .. } => s,
        }
    }

    /// The key of the row, `None` outside a list.
    pub(crate) fn row_key(self, state: &UiState) -> Option<&str> {
        match self {
            Self::Screen(_) => None,
            Self::Row { screen, list, row } => state.list_at(screen, list)?.key(row),
        }
    }
}

/// What the element at the joined key path `path` shows in `ctx` (inside a row, the path is
/// relative to the row).
pub(crate) fn value<'s>(state: &'s UiState, ctx: Ctx<'_>, path: &str) -> Option<&'s BoundValue> {
    match ctx {
        Ctx::Screen(screen) => state.value_at(screen, path),
        Ctx::Row { screen, list, row } => state.list_at(screen, list)?.value_at(row, path),
    }
}

/// A declared row: its list node, screen, index and key.
#[derive(Clone, Debug)]
pub(crate) struct RowRef {
    list: WidgetKey,
    screen: usize,
    /// The list's joined key path.
    path: String,
    index: usize,
    key: String,
}

/// The declared state of one list.
#[derive(Debug)]
pub(crate) struct ListSlot {
    screen: usize,
    /// The list's joined key path.
    path: String,
    /// The viewport height when the tree has no node for the list yet.
    height: Option<f32>,
    list: VirtualList,
    window: Window,
    /// Each declared row's declaration by row key, with the row's stamp when it was built.
    rows: BTreeMap<String, (u64, Decl)>,
}

/// The rows of a window for [`VirtualList`]: one height, the window's keys.
struct Rows<'a> {
    count: usize,
    extent: f32,
    keys: &'a BTreeMap<usize, LocalKey>,
}

impl ListSource for Rows<'_> {
    fn item_count(&self) -> usize {
        self.count
    }

    fn key(&self, index: usize) -> LocalKey {
        self.keys
            .get(&index)
            .copied()
            .unwrap_or_else(|| LocalKey::from_id(index as u64))
    }

    fn item_extent(&self, _index: usize) -> f32 {
        self.extent
    }

    fn fixed_extent(&self) -> Option<f32> {
        Some(self.extent)
    }
}

/// Whether a node of `kind` scrolls its children.
fn scrolls(kind: Option<NodeKind>) -> bool {
    matches!(kind, Some(NodeKind::Scroll | NodeKind::List))
}

/// The scroll offset and the viewport height of the list `key` in `tree`; `height` (else the
/// surface's) before it was laid out.
fn viewport(tree: &UiTree, key: WidgetKey, height: Option<f32>, surface: f32) -> (f32, f32) {
    match tree.find(key) {
        Some(node) => (
            tree.scroll_offset(node).map_or(0.0, |o| o[1]),
            tree.layout_rect(node).map_or(0.0, |r| r.h),
        ),
        None => (0.0, height.unwrap_or(surface)),
    }
}

impl GameApp {
    /// The rows of the list `list` that stay declared outside the window: the focused and the
    /// dragged row.
    fn pinned(&self, list: WidgetKey) -> Vec<usize> {
        [self.focus_row, self.drag_row]
            .into_iter()
            .flatten()
            .filter_map(|k| self.rows.get(&k))
            .filter(|r| r.list == list)
            .map(|r| r.index)
            .collect()
    }

    /// The declaration of the list element `e` at `path` of the screen `screen`, node `key`:
    /// the rows of its window between spacers.
    pub(crate) fn list_decl(
        &mut self,
        view: &View<'_>,
        screen: usize,
        e: &Element,
        path: &str,
        key: WidgetKey,
    ) -> Decl {
        let state = self.state.clone();
        let decl = Decl::named(&e.key, NodeKind::List).overrides(self.overrides(screen, e));
        let (Some(rows), Some(template)) = (state.list_at(screen, path), e.template.as_deref())
        else {
            return decl;
        };
        let keep = self.pinned(key);
        let mut before = BTreeSet::new();
        self.rows.retain(|node, r| {
            let other = r.list != key;
            if !other {
                before.insert(*node);
            }
            other
        });
        let mut slot = self.lists.remove(&key).unwrap_or_else(|| ListSlot {
            screen,
            path: path.to_owned(),
            height: e.layout.height,
            list: VirtualList::new(OVERSCAN),
            window: Window::default(),
            rows: BTreeMap::new(),
        });
        let extent = e.row_height.unwrap_or(ROW_HEIGHT);
        let mut locals = BTreeMap::new();
        slot.list.reset(&Rows {
            count: rows.len(),
            extent,
            keys: &locals,
        });
        let (offset, height) = viewport(view.tree, key, slot.height, view.size[1]);
        let window = slot.list.window(offset, height, &keep);
        let mut cache = std::mem::take(&mut slot.rows);
        let mut built = BTreeMap::new();
        let mut used = BTreeSet::new();
        let kind = node_kind(template.kind);
        for index in (window.first()..window.end()).chain(window.keep().iter().copied()) {
            let row_key = rows.key(index).unwrap_or_default();
            let mut local = LocalKey::named(row_key);
            if !used.insert(local) {
                // Two items with one key: the later one is drawn under its index too.
                local = LocalKey::named(&format!("{row_key}#{index}"));
                used.insert(local);
            }
            let node = key.child(local, kind);
            let stamp = rows.stamp(index);
            let kept = cache.remove(row_key).filter(|(s, _)| *s == stamp);
            if kept.is_none() || !before.contains(&node) {
                self.new_rows.insert(node);
            }
            let decl = if let Some((_, d)) = kept {
                d
            } else {
                self.rows_built += 1;
                let ctx = Ctx::Row {
                    screen,
                    list: path,
                    row: index,
                };
                self.decl(view, ctx, template, "", node)
            };
                    self.decl(view, ctx, template, "", node)
                }
            };
            slot.rows.insert(row_key.to_owned(), (stamp, decl.clone()));
            built.insert(index, decl);
            locals.insert(index, local);
            self.rows.insert(
                node,
                RowRef {
                    list: key,
                    screen,
                    path: path.to_owned(),
                    index,
                    key: row_key.to_owned(),
                },
            );
        }
        let source = Rows {
            count: rows.len(),
            extent,
            keys: &locals,
        };
        let decl = slot.list.decl(decl, &source, &window, |index| {
            built
                .remove(&index)
                .unwrap_or_else(|| Decl::named("", NodeKind::Container))
        });
        slot.window = window;
        self.lists.insert(key, slot);
        decl
    }

    /// Declares again, on their own, the lists whose window moved, and keeps the declarations of
    /// their screens in step.
    pub(crate) fn list_parts(&mut self, view: &View<'_>) -> Vec<(WidgetKey, Decl)> {
        let mut parts = Vec::new();
        let state = self.state.clone();
        for key in self.windows_moved(view) {
            let Some((screen, path)) = self.lists.get(&key).map(|s| (s.screen, s.path.clone()))
            else {
                continue;
            };
            let segments: Vec<&str> = path.split('/').collect();
            let Some(e) = state
                .screens()
                .get(screen)
                .and_then(|s| s.document.element(&segments))
            else {
                continue;
            };
            let decl = self.list_decl(view, screen, e, &path, key);
            let held = self.screens.get_mut(screen).and_then(Option::as_mut);
            if let Some(held) = held.and_then(|d| at_path(&mut d.decl, &segments)) {
                *held = decl.clone();
            }
            self.parts.push(key);
            parts.push((key, decl));
        }
        parts
    }

    /// Lays out what is new in the lists [`Self::list_parts`] declared.
    pub(crate) fn configure_parts(&mut self, ui: &mut Ui<'_>) {
        let parts = std::mem::take(&mut self.parts);
        if parts.is_empty() {
            return;
        }
        // The pictures of the rows that left go with their nodes.
        self.image_nodes.retain(|node, _| ui.tree.contains(*node));
        let state = self.state.clone();
        for key in parts {
            let Some((screen, path)) = self.lists.get(&key).map(|s| (s.screen, s.path.clone()))
            else {
                continue;
            };
            let segments: Vec<&str> = path.split('/').collect();
            let e = state
                .screens()
                .get(screen)
                .and_then(|s| s.document.element(&segments));
            if let Some(e) = e {
                self.configure_rows(ui, screen, e, key, &path, true);
            }
        }
        self.new_rows.clear();
    }

    /// Lays out the rows of the list `e` (node `key`), or with `only_new` the rows that are new
    /// since its last declaration, and gives its spacers and rows their heights.
    pub(crate) fn configure_rows(
        &mut self,
        ui: &mut Ui<'_>,
        screen: usize,
        e: &Element,
        key: WidgetKey,
        path: &str,
        only_new: bool,
    ) {
        let (Some(template), Some(node)) = (e.template.as_deref(), ui.tree.find(key)) else {
            return;
        };
        let rows: Vec<(WidgetKey, usize)> = self
            .rows
            .iter()
            .filter(|(k, r)| r.list == key && (!only_new || self.new_rows.contains(k)))
            .map(|(k, r)| (*k, r.index))
            .collect();
        for (row, index) in rows {
            let ctx = Ctx::Row {
                screen,
                list: path,
                row: index,
            };
            self.configure_element(ui, ctx, template, row, "", false);
        }
        if let Some(slot) = self.lists.get(&key) {
            // The children were declared from this window: a refusal keeps the rows unsized.
            let _ = slot.list.style_children(ui.tree, node, &slot.window);
        }
    }

    /// The lists whose window moved: a scroll, a new viewport, a row kept for focus.
    fn windows_moved(&self, view: &View<'_>) -> Vec<WidgetKey> {
        let mut moved = Vec::new();
        for (key, slot) in &self.lists {
            if !self.state.visible_at(slot.screen) {
                continue;
            }
            let (offset, height) = viewport(view.tree, *key, slot.height, view.size[1]);
            if slot.list.window(offset, height, &self.pinned(*key)) != slot.window {
                moved.push(*key);
            }
        }
        moved
    }

    /// Marks the screens whose list window moved for a new declaration.
    pub(crate) fn drop_moved(&mut self, view: &View<'_>) {
        for key in self.windows_moved(view) {
            let screen = self.lists.get(&key).map(|slot| slot.screen);
            if let Some(declared) = screen.and_then(|s| self.screens.get_mut(s)) {
                *declared = None;
            }
        }
    }

    /// Forgets the lists of the screen at `screen` (it was hidden), or of every screen.
    pub(crate) fn forget_lists(&mut self, screen: Option<usize>) {
        let keep = |s: usize| screen.is_some_and(|hidden| hidden != s);
        self.lists.retain(|_, slot| keep(slot.screen));
        self.rows.retain(|_, r| keep(r.screen));
    }

    /// Follows the router's actions for lists: a drag scrolls the list or scroll element under
    /// its press, and the rows of focus and of a drag stay declared.
    pub(crate) fn follow(&mut self, ui: &mut Ui<'_>, action: &Action) {
        match action {
            Action::FocusChanged { to, .. } => {
                self.focus_row = to.and_then(|k| self.row_of(ui.tree, k));
            }
            Action::Event(d) => match d.event {
                EventKind::DragStart { origin } => {
                    let scroller = d
                        .path
                        .iter()
                        .rev()
                        .copied()
                        .find(|k| scrolls(ui.tree.find(*k).and_then(|n| ui.tree.kind(n))));
                    self.drag = scroller.map(|k| (k, origin));
                    self.drag_row = d
                        .path
                        .iter()
                        .rev()
                        .copied()
                        .find(|k| self.rows.contains_key(k));
                }
                EventKind::DragMove { position, .. } => {
                    if let Some((key, last)) = &mut self.drag {
                        if let Some(node) = ui.tree.find(*key) {
                            let delta = [last[0] - position[0], last[1] - position[1]];
                            // A scroll at the edge of the content stays there.
                            let _ = ui.tree.scroll_by(node, delta);
                        }
                        *last = position;
                    }
                }
                EventKind::DragEnd { .. } => {
                    self.drag = None;
                    self.drag_row = None;
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// The declared row that holds the node `key` (or is it).
    fn row_of(&self, tree: &UiTree, key: WidgetKey) -> Option<WidgetKey> {
        let mut node = tree.find(key);
        while let Some(n) = node {
            let k = tree.key(n)?;
            if self.rows.contains_key(&k) {
                return Some(k);
            }
            node = tree.parent(n);
        }
        None
    }

    /// The screen name and the joined key path (`items/alpha/use`) of a node in a list row.
    pub(crate) fn describe_row(&self, key: WidgetKey) -> Option<(String, String)> {
        self.rows.iter().find_map(|(row, r)| {
            let doc = &self.state.screens().get(r.screen)?.document;
            let list: Vec<&str> = r.path.split('/').collect();
            let template = doc.element(&list)?.template.as_deref()?;
            let below = if *row == key {
                Vec::new()
            } else {
                crate::focus::chain(&template.children, *row, key)?
            };
            let mut path = format!("{}/{}", r.path, r.key);
            for e in below {
                path.push('/');
                path.push_str(&e.key);
            }
            Some((doc.name.clone(), path))
        })
    }

    /// The window of the list node `key`: its first row and one past its last.
    pub(crate) fn window_of(&self, key: WidgetKey) -> Option<(usize, usize)> {
        let slot = self.lists.get(&key)?;
        Some((slot.window.first(), slot.window.end()))
    }
}

/// The declaration at the key path `path` under `decl`.
fn at_path<'a>(decl: &'a mut Decl, path: &[&str]) -> Option<&'a mut Decl> {
    path.iter().try_fold(decl, |at, name| {
        let local = LocalKey::named(name);
        at.children.iter_mut().find(|c| c.local == local)
    })
}

/// Scrolls every list or scroll element that holds `key` the least that shows it whole (in a
/// list, its whole row).
pub(crate) fn reveal(tree: &mut UiTree, key: WidgetKey) {
    let Some(target) = tree.find(key) else {
        return;
    };
    let mut child = target;
    let mut up: Option<UiNode> = tree.parent(target);
    while let Some(node) = up {
        let kind = tree.kind(node);
        if scrolls(kind) {
            let shown = if kind == Some(NodeKind::List) {
                child
            } else {
                target
            };
            // Both nodes are live and `shown` is under `node`: the scroll cannot fail.
            let _ = tree.scroll_into_view(node, shown);
        }
        child = node;
        up = tree.parent(node);
    }
}

/// The widget key of the element at the key path `path` of `elements` under the node `key`,
/// through list rows (after a list, the next segment is a row key).
pub(crate) fn key_path(mut key: WidgetKey, elements: &[Element], path: &[&str]) -> WidgetKey {
    let mut list = elements;
    let mut segments = path.iter();
    while let Some(name) = segments.next() {
        let Some(e) = list.iter().find(|e| e.key == *name) else {
            key = key.child(LocalKey::named(name), NodeKind::Panel);
            continue;
        };
        key = key.child(LocalKey::named(name), node_kind(e.kind));
        list = &e.children;
        if let (ElementKind::List, Some(template)) = (e.kind, e.template.as_deref()) {
            if let Some(row) = segments.next() {
                key = key.child(LocalKey::named(row), node_kind(template.kind));
                list = &template.children;
            }
        }
    }
    key
}
