//! The host's dock: the built-in layout (the columns of the approved canvas, studio-ux-v2
//! section 6 row 3), each panel's own size and place, and the tabs a panel's header shows (the
//! viewport's is the open scene, row 5), as many as fit.

use std::collections::BTreeMap;

use atlas_ui::containers::{DockNode, DockSide, DockTarget, DockTree, TabStack};
use atlas_ui::layout::{Avail, Axis, Constraint, MeasureCall, Size};
use atlas_ui::widgets::{split_handle, Widgets};
use atlas_ui::{InputRouter, NodeKind, UiNode, UiTree};
use atlas_ui_host::Seen;
use atlas_ui_style::{Component, State, StudioIcon};
use atlas_ui_text::{NodeText, TextBridge};

use super::{PanelHost, Shared, ON_DEMAND};
use crate::look::{
    Tab, BAR_BUTTON_GAP, BAR_PAD, CONSOLE_H, DOT, GROUP_GAP, HEADER_PAD, ICON_BUTTON, ICON_LIST,
    INSPECTOR_W, LEFT_COLUMN_W, LEFT_SHARES, PANEL_GAP,
};

/// The window size the built-in layout's shares are measured at (the Studio's default window):
/// at this size the columns and the console have the canvas's widths and height.
const WINDOW: [f32; 2] = [
    crate::cli::DEFAULT_SIZE.0 as f32,
    crate::cli::DEFAULT_SIZE.1 as f32,
]; // fixed: the default window of the Studio

/// The size of the dock in the default window: the bars and the gaps around it taken out. A
/// layout of shares (version 1 of the document) becomes pixels at this size.
pub(super) const REFERENCE: [f32; 2] = [
    WINDOW[0] - 2.0 * PANEL_GAP,
    WINDOW[1]
        - crate::look::TITLE_BAR_H
        - crate::look::TOOLBAR_H
        - crate::chrome::STATUS_H
        - 2.0 * PANEL_GAP,
]; // fixed: follows from the window and the bars

/// The height a panel of the left column has in the default window.
fn left_height(i: usize) -> f32 {
    (REFERENCE[1] - PANEL_GAP) * LEFT_SHARES[i] / (LEFT_SHARES[0] + LEFT_SHARES[1])
}

/// The size a panel has of its own along an axis: what the canvas gives it (a splitter that is
/// reset goes back to it).
pub(super) fn own_size(id: &str, axis: Axis) -> Option<f32> {
    use crate::panels::{console, files, hierarchy, inspector};
    match (id, axis) {
        (hierarchy::ID | files::ID, Axis::Row) => Some(LEFT_COLUMN_W),
        (inspector::ID, Axis::Row) => Some(INSPECTOR_W),
        (console::ID, Axis::Column) => Some(CONSOLE_H),
        (hierarchy::ID, Axis::Column) => Some(left_height(0)),
        (files::ID, Axis::Column) => Some(left_height(1)),
        _ => None,
    }
}

/// Where a panel opens the first time: beside a panel, or with none of it at a side of the
/// window.
pub(super) fn own_place(id: &str) -> (Option<&'static str>, DockSide) {
    use crate::panels::{console, files, game, hierarchy, inspector};
    use crate::viewport::panel as viewport;
    match id {
        hierarchy::ID => (None, DockSide::Left),
        files::ID => (Some(hierarchy::ID), DockSide::Bottom),
        inspector::ID => (None, DockSide::Right),
        console::ID => (Some(viewport::ID), DockSide::Bottom),
        game::ID => (Some(viewport::ID), DockSide::Center),
        _ => (None, DockSide::Bottom),
    }
}

/// The columns of the canvas, left to right, each a list of panels top to bottom.
const COLUMNS: [&[&str]; 3] = [
    &[crate::panels::hierarchy::ID, crate::panels::files::ID],
    &[crate::viewport::panel::ID, crate::panels::console::ID],
    &[crate::panels::inspector::ID],
]; // fixed: the canvas's columns (studio-ux-v2 section 6, row 3)

/// The width of each column and the height shares of its panels, at [`REFERENCE`].
fn shares() -> [(f32, Vec<f32>); 3] {
    let centre = REFERENCE[0] - 2.0 * PANEL_GAP - LEFT_COLUMN_W - INSPECTOR_W;
    let view = REFERENCE[1] - PANEL_GAP - CONSOLE_H;
    [
        (LEFT_COLUMN_W, LEFT_SHARES.to_vec()),
        (centre, vec![view, CONSOLE_H]),
        (INSPECTOR_W, vec![1.0]),
    ]
}

/// The built-in layout over the panels a host has: the canvas's columns (the hierarchy over
/// Files, the viewport over the console, the inspector full height), then any other panel under
/// them.
pub(super) fn default_layout(ids: &[&str]) -> DockTree {
    let ids: Vec<&str> = ids
        .iter()
        .copied()
        .filter(|id| !ON_DEMAND.contains(id))
        .collect();
    let has = |id: &str| ids.contains(&id);
    let mut dock = DockTree::new();
    // The top panel of each column side by side first, then the panels under them, so a column
    // is a split inside the row.
    let mut last: Option<&str> = None;
    let mut columns = Vec::new();
    for (column, (width, shares)) in COLUMNS.iter().zip(shares()) {
        let shown: Vec<&str> = column.iter().copied().filter(|id| has(id)).collect();
        let Some(top) = shown.first().copied() else {
            continue;
        };
        let target = last.map_or(DockTarget::Root, DockTarget::Panel);
        let side = if last.is_some() {
            DockSide::Right
        } else {
            DockSide::Center
        };
        if dock.dock(top, target, side).is_ok() {
            last = Some(top);
            columns.push((*column, shown, width, shares));
        }
    }
    let mut widths = Vec::new();
    let mut heights = Vec::new();
    for (column, shown, width, shares) in columns {
        let mut placed = vec![shown[0]];
        for below in &shown[1..] {
            if dock
                .dock(below, DockTarget::Panel(shown[0]), DockSide::Bottom)
                .is_ok()
            {
                placed.push(below);
            }
        }
        let column_shares: Vec<f32> = placed
            .iter()
            .filter_map(|id| column.iter().position(|c| c == id))
            .map(|i| shares.get(i).copied().unwrap_or(1.0))
            .collect();
        heights.push((placed.len() > 1).then_some(column_shares));
        widths.push(width);
    }
    if widths.len() > 1 {
        let _ = dock.set_weights(&[], &widths);
    }
    for (i, shares) in heights.iter().enumerate() {
        if let Some(shares) = shares {
            let path: Vec<usize> = if widths.len() > 1 {
                vec![i]
            } else {
                Vec::new()
            };
            let _ = dock.set_weights(&path, shares);
        }
    }
    let mut bottom = 0;
    for id in &ids {
        if !dock.contains(id) {
            let side = if dock.root().is_some() {
                bottom += 1;
                DockSide::Bottom
            } else {
                DockSide::Center
            };
            let _ = dock.dock(id, DockTarget::Root, side);
        }
    }
    // A panel under the columns takes a quarter of the height.
    if bottom == 1 && !widths.is_empty() {
        let _ = dock.set_weights(&[], &[3.0, 1.0]);
    }
    dock
}

impl PanelHost {
    /// Binds a handle to every divider of the dock at `root`, so a drag moves it.
    pub(super) fn bind_dividers(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        widgets: &mut Widgets,
        root: UiNode,
    ) {
        for split in self.dock.splits(tree, root, &self.layout) {
            let dividers: Vec<UiNode> = tree.children(split.node).skip(1).step_by(2).collect();
            for (i, node) in dividers.into_iter().enumerate() {
                let handle = split_handle("divider", &split.spec, i, "panel.divider");
                if let Err(e) = widgets.bind(tree, router, node, &handle, None) {
                    self.fault = Some(e.to_string());
                }
            }
        }
    }
}

/// The tabs of the stack that holds `id`, the active one marked; the viewport's tab is the open
/// scene: its file name, the scene icon and, while unsaved, the dot.
pub(super) fn tabs_of(
    dock: &DockTree,
    titles: &BTreeMap<&str, &str>,
    shared: &Shared,
    id: &str,
) -> Vec<Tab> {
    fn stack<'a>(node: &'a DockNode, id: &str) -> Option<&'a TabStack> {
        match node {
            DockNode::Stack(s) => s.tabs.iter().any(|t| t == id).then_some(s),
            DockNode::Split { children, .. } => children.iter().find_map(|c| stack(c, id)),
        }
    }
    let project = shared.project.as_ref();
    let scene = project.and_then(crate::project::Project::scene);
    let dirty = project.is_some_and(crate::project::Project::is_dirty);
    let tab = |p: &str, active: bool| match scene.filter(|_| p == crate::viewport::panel::ID) {
        Some(s) => Tab {
            id: p.to_owned(),
            title: crate::chrome::file_name(s.path()).to_owned(),
            active,
            icon: Some(StudioIcon::Entity),
            dirty,
        },
        None => Tab {
            id: p.to_owned(),
            title: shared.text(titles.get(p).copied().unwrap_or(p), &[]),
            active,
            icon: None,
            dirty: false,
        },
    };
    match dock.root().and_then(|r| stack(r, id)) {
        Some(s) => s
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| dock.contains(t))
            .map(|(i, t)| tab(t, i == s.active))
            .collect(),
        None => vec![tab(id, true)],
    }
}

/// What ends a title that does not fit.
pub(crate) const ELLIPSIS: char = '\u{2026}'; // fixed: one character, the usual mark of a cut text
/// Room left over in a tab for the rounding of its text.
const SLACK: f32 = 2.0; // fixed: a pixel at each side

/// The width of `title` as a tab shows it.
fn title_width(title: &str, text: &TextBridge, tree: &Seen<'_>) -> f32 {
    label_width(Component::Text, title, text, tree)
}

/// The width of `title` as a label of `component`.
pub(crate) fn label_width(
    component: Component,
    title: &str,
    text: &TextBridge,
    tree: &Seen<'_>,
) -> f32 {
    text_size(component, title, text, tree).0.w
}

/// The size of `title` as a label of `component`, with the padding of its style.
pub(crate) fn label_size(
    component: Component,
    title: &str,
    text: &TextBridge,
    tree: &Seen<'_>,
) -> Size {
    let (size, [x, y]) = text_size(component, title, text, tree);
    Size {
        w: size.w + 2.0 * x,
        h: size.h + 2.0 * y,
    }
}

/// The size of the text alone, and the padding its style puts round it.
fn text_size(
    component: Component,
    title: &str,
    text: &TextBridge,
    tree: &Seen<'_>,
) -> (Size, [f32; 2]) {
    let Some(node) = tree.root() else {
        return (Size::default(), [0.0; 2]);
    };
    let ctx = tree.style_context();
    let style = atlas_ui_style::resolve(component, State::Rest, ctx.theme(), ctx.density());
    let call = MeasureCall {
        node,
        kind: NodeKind::Label,
        text: title,
        constraint: Constraint {
            known_w: None,
            known_h: None,
            avail_w: Avail::MaxContent,
            avail_h: Avail::MaxContent,
        },
    };
    let size = text.clone().measure_node(&call, NodeText::of(&style));
    (size, [f32::from(style.pad_x), f32::from(style.pad_y)])
}

/// The room of a tab around its title: the padding, the icon and the unsaved dot.
fn around_title(tab: &Tab) -> f32 {
    let mut w = 2.0 * BAR_PAD + SLACK;
    if tab.icon.is_some() {
        w += ICON_LIST + BAR_BUTTON_GAP;
    }
    if tab.dirty {
        w += DOT + BAR_BUTTON_GAP;
    }
    w
}

/// The tabs that fit a header `room` wide, in their order, and whether some did not (they are in
/// the tabs menu). The active one always shows, its title cut when it alone is too long.
pub(super) fn fit_tabs(
    tabs: Vec<Tab>,
    room: Option<f32>,
    text: &TextBridge,
    tree: &Seen<'_>,
) -> (Vec<Tab>, bool) {
    let Some(room) = room.filter(|r| *r > 0.0) else {
        return (tabs, false);
    };
    // The grip, the panel's button and the spacer between, with the gap after each part.
    let fixed = HEADER_PAD[0] + HEADER_PAD[1] + ICON_LIST + ICON_BUTTON + 2.0 * GROUP_GAP;
    let width = |t: &Tab| around_title(t) + title_width(&t.title, text, tree) + GROUP_GAP;
    let widths: Vec<f32> = tabs.iter().map(width).collect();
    if fixed + widths.iter().sum::<f32>() <= room {
        return (tabs, false);
    }
    let folds = tabs.len() > 1;
    let mut left = room - fixed;
    if folds {
        left -= ICON_BUTTON + GROUP_GAP;
    }
    let active = tabs.iter().position(|t| t.active).unwrap_or(0);
    left -= widths[active];
    let mut keep = vec![false; tabs.len()];
    keep[active] = true;
    for i in 0..tabs.len() {
        if i != active && widths[i] <= left {
            left -= widths[i];
            keep[i] = true;
        }
    }
    let mut shown: Vec<Tab> = tabs
        .into_iter()
        .zip(&keep)
        .filter_map(|(t, k)| k.then_some(t))
        .collect();
    if left < 0.0 {
        if let Some(t) = shown.iter_mut().find(|t| t.active) {
            let title = widths[active] - GROUP_GAP - around_title(t) + left;
            t.title = cut(&t.title, title, text, tree);
        }
    }
    (shown, folds && keep.contains(&false))
}

/// `title` cut to `width` with its ellipsis: the longest start that fits.
pub(crate) fn cut(title: &str, width: f32, text: &TextBridge, tree: &Seen<'_>) -> String {
    let ends: Vec<usize> = title.char_indices().map(|(at, _)| at).collect();
    let short = |end: usize| format!("{}{ELLIPSIS}", &title[..end]);
    let fits = ends.partition_point(|end| title_width(&short(*end), text, tree) <= width);
    short(fits.checked_sub(1).map_or(0, |i| ends[i]))
}
