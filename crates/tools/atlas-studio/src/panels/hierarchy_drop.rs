//! Reparenting in the hierarchy: a drag of a row's name onto another row (the entity goes under
//! it) or onto the line between two rows (it goes beside the row below or above the line), and
//! the "Reparent to..." menu of targets. A drop onto the entity itself or onto anything under
//! it is refused (no marker shows); every drop is one `scene.entity.reparent` (one undo step).

use std::collections::BTreeSet;

use atlas_reflect::Value;
use atlas_ui::input::HitMode;
use atlas_ui::layout::{Edges, LayoutStyle, Len, Position};
use atlas_ui::widgets::{MenuItemSpec, Metrics, Widget};
use atlas_ui::{Decl, LocalKey, NodeKind, NodeProps, StyleOverrides, UiNode};
use atlas_ui_style::Rgba;

use super::hierarchy::{
    several, Hierarchy, Row, DROP, LIST, REPARENT, ROOT, TARGETS, TARGETS_SEARCH,
};
use super::pick_list::{found, pick_list, PickList};
use crate::panel::{arg_text, FieldDecl, PanelCx, Shared};
use crate::project::{obj, text};

/// The thickness of a drop marker line, logical pixels.
const MARK: f32 = 2.0; // fixed: studio-visual-language, the drop zone outline
/// The part of a row's height, at its top and its bottom, that is a drop between rows.
const EDGE: f32 = 0.25; // fixed: a quarter of the row each side, the middle half is onto

/// The width of the list of targets, logical pixels.
const TARGETS_W: f32 = 240.0; // fixed: a name and some air, like the other menus

/// The argument of a reparent: the new parent's id, empty for the root.
pub const TO: &str = "to"; // fixed: an argument name

/// Where a dragged row would go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Drop {
    /// Under the row's entity.
    Onto(String),
    /// On the line above the row: beside it.
    Above(String),
    /// On the line below the row: beside it, or its first child when it shows children.
    Below(String),
}

impl Drop {
    /// The row the marker is drawn on.
    #[must_use]
    pub fn row(&self) -> &str {
        match self {
            Self::Onto(id) | Self::Above(id) | Self::Below(id) => id,
        }
    }
}

/// A row being dragged.
#[derive(Clone, Debug)]
pub struct RowDrag {
    /// The entity whose row is dragged.
    pub id: String,
    /// The entities that move: the topmost selected ones when the row is one of the selection,
    /// else the row's alone.
    pub ids: Vec<String>,
    /// Where it would go now; none over a refused place.
    pub target: Option<Drop>,
}

/// The parent a drop gives (`None`: a root).
fn new_parent(
    rows: &[Row],
    parents: &dyn Fn(&str) -> Option<String>,
    drop: &Drop,
) -> Option<String> {
    match drop {
        Drop::Onto(id) => Some(id.clone()),
        Drop::Above(id) => parents(id),
        Drop::Below(id) => {
            let shows_children = rows
                .iter()
                .any(|r| r.id == *id && r.has_children && r.expanded);
            if shows_children {
                Some(id.clone())
            } else {
                parents(id)
            }
        }
    }
}

/// An accent line placed inside a row.
fn line(name: &str, inset: Edges, w: Len, h: Len, accent: Rgba) -> Widget {
    let mut style = LayoutStyle::column();
    style.position = Position::Absolute(inset);
    style.width = w;
    style.height = h;
    Widget::new(
        Decl::named(name, NodeKind::Panel).overrides(StyleOverrides {
            bg: Some(accent),
            border: Some(accent),
            ..StyleOverrides::NONE
        }),
    )
    .with_layout(style)
}

/// Insets of a line: `Some` sides are pinned at that distance, `None` sides are free.
fn inset(start: Option<f32>, end: Option<f32>, top: Option<f32>, bottom: Option<f32>) -> Edges {
    let at = |v: Option<f32>| v.map_or(Len::Auto, Len::Px);
    Edges {
        start: at(start),
        end: at(end),
        top: at(top),
        bottom: at(bottom),
    }
}

/// The marker of `drop` on a row `height` high whose content starts at `indent`: an outline of the row for
/// onto, a line at its top or bottom for between.
#[must_use]
pub fn marker(drop: &Drop, indent: f32, height: f32, accent: Rgba) -> Widget {
    let mut style = LayoutStyle::column();
    style.position = Position::Absolute(inset(Some(0.0), None, Some(0.0), None));
    style.width = Len::Pct(1.0);
    style.height = Len::Px(height);
    // The frame of the lines paints nothing: the row shows through.
    let clear = Rgba { a: 0, ..accent };
    let w = Widget::new(
        Decl::named(DROP, NodeKind::Container).overrides(StyleOverrides {
            bg: Some(clear),
            border: Some(clear),
            ..StyleOverrides::NONE
        }),
    )
    .with_layout(style)
    .with_props(NodeProps::new().hit(HitMode::Pass));
    let (z, thick) = (Some(0.0), Len::Px(MARK));
    match drop {
        Drop::Onto(_) => w
            .child(line("t", inset(z, z, z, None), Len::Auto, thick, accent))
            .child(line("b", inset(z, z, None, z), Len::Auto, thick, accent))
            .child(line("l", inset(z, None, z, z), thick, Len::Auto, accent))
            .child(line("r", inset(None, z, z, z), thick, Len::Auto, accent)),
        Drop::Above(_) => w.child(line(
            "t",
            inset(Some(indent), z, z, None),
            Len::Auto,
            thick,
            accent,
        )),
        Drop::Below(_) => w.child(line(
            "b",
            inset(Some(indent), z, None, z),
            Len::Auto,
            thick,
            accent,
        )),
    }
}

impl Hierarchy {
    /// The list node above `node`.
    fn list_of(cx: &PanelCx<'_>, node: Option<UiNode>) -> Option<UiNode> {
        let mut n = node?;
        loop {
            if cx.tree.local_key(n) == Some(LocalKey::named(LIST)) {
                return Some(n);
            }
            n = cx.tree.parent(n)?;
        }
    }

    /// The drop under the pointer at `y`, if allowed for the dragged entities.
    fn drop_at(&self, cx: &PanelCx<'_>, list: UiNode, drag: &RowDrag, y: f32) -> Option<Drop> {
        let (row, rect) = cx.tree.children(list).find_map(|n| {
            let r = cx.tree.layout_abs_rect(n)?;
            let row = self.names.get(&cx.tree.local_key(n)?)?;
            (y >= r.y && y < r.y + r.h).then(|| (row.clone(), r))
        })?;
        let t = (y - rect.y) / rect.h.max(1.0);
        let drop = if t < EDGE {
            Drop::Above(row)
        } else if t > 1.0 - EDGE {
            Drop::Below(row)
        } else {
            Drop::Onto(row)
        };
        let scene = cx.shared.project.as_ref()?.scene()?;
        let parents = |e: &str| scene.entity(e).and_then(|row| row.parent.clone());
        let parent = new_parent(&self.rows, &parents, &drop);
        let refused = parent.as_deref().is_some_and(|p| {
            let holds = |id: &String| scene.subtree(id).contains(&p);
            drag.ids.iter().any(holds)
        });
        let onto_itself = drop.row() == drag.id && matches!(drop, Drop::Onto(_));
        (!refused && !onto_itself).then_some(drop)
    }

    /// A drag of a row starts, moves or ends.
    pub(super) fn drag_event(
        &mut self,
        cx: &mut PanelCx<'_>,
        node: Option<UiNode>,
        position: Option<[f32; 2]>,
        end: bool,
    ) {
        if let (Some(at), false) = (position, end) {
            if self.drag.is_none() {
                if let Some((id, false)) = self.row_at(cx, node) {
                    let ids = if cx.shared.selection.contains(&id) {
                        several::selected(cx.shared)
                    } else {
                        vec![id.clone()]
                    };
                    self.drag = Some(RowDrag {
                        id,
                        ids,
                        target: None,
                    });
                }
            }
            let list = Self::list_of(cx, node);
            if let (Some(drag), Some(list)) = (self.drag.as_ref(), list) {
                let target = self.drop_at(cx, list, drag, at[1]);
                if let Some(drag) = self.drag.as_mut() {
                    drag.target = target;
                }
            }
            return;
        }
        let Some(drag) = self.drag.take() else { return };
        let Some(drop) = drag.target else { return };
        let Some(scene) = cx.shared.project.as_ref().and_then(|p| p.scene()) else {
            return;
        };
        let parents = |e: &str| scene.entity(e).and_then(|row| row.parent.clone());
        let parent = new_parent(&self.rows, &parents, &drop);
        self.reparent(cx, &drag.ids, parent.as_deref());
        // What was dropped is what the person goes on with.
        several::select(cx.shared, &drag.ids);
    }

    /// Moves the topmost selected entities as `args` say ([`TO`]).
    pub(super) fn reparent_selected(&mut self, cx: &mut PanelCx<'_>, args: &Value) {
        let to = arg_text(args, TO).filter(|t| !t.is_empty());
        let ids = several::selected(cx.shared);
        self.reparent(cx, &ids, to.as_deref());
    }

    /// Moves `ids` under `parent` (roots without one) as one undo step; those that are there
    /// already stay.
    fn reparent(&mut self, cx: &mut PanelCx<'_>, ids: &[String], parent: Option<&str>) {
        let Some(scene) = cx.shared.project.as_ref().and_then(|p| p.scene()) else {
            return;
        };
        let current = |id: &String| scene.entity(id).and_then(|row| row.parent.as_deref());
        let moved: Vec<String> = ids
            .iter()
            .filter(|id| current(id) != parent)
            .cloned()
            .collect();
        if moved.is_empty() {
            return;
        }
        let more: Vec<(&str, Value)> = parent.map(|p| ("parent", text(p))).into_iter().collect();
        if let Some(p) = parent {
            self.expand(p);
        }
        several::run_each(cx.shared, "scene.entity.reparent", &moved, &more);
    }

    /// The marker of the drag on the row `id`, if it is the target.
    #[must_use]
    pub(super) fn drop_on(&self, id: &str) -> Option<&Drop> {
        self.drag
            .as_ref()
            .and_then(|d| d.target.as_ref())
            .filter(|t| t.row() == id)
    }
}

/// The list of the places the selected entities can move to: the root, then every entity of the
/// scene that is not one of them or under one, in file order, that `query` finds.
#[must_use]
pub fn targets_menu(
    m: &Metrics,
    shared: &Shared,
    query: &str,
    fields: &mut Vec<FieldDecl>,
) -> Widget {
    let (mut all, mut items) = (0, Vec::new());
    let scene = shared.project.as_ref().and_then(|p| p.scene());
    let tops = several::selected(shared);
    if let (Some(scene), false) = (scene, tops.is_empty()) {
        let under: BTreeSet<&str> = tops.iter().flat_map(|id| scene.subtree(id)).collect();
        let mut item = |id: &str, name: &str, to: &str| {
            all += 1;
            if found(query, &[name, to]) {
                let mut item = MenuItemSpec::new(id, name);
                item.command = Some((REPARENT.to_owned(), obj(&[(TO, text(to))])));
                items.push(item);
            }
        };
        item(ROOT, &shared.text("hierarchy.root", &[]), "");
        let others = scene.entities().iter();
        for e in others.filter(|e| !under.contains(e.id.as_str())) {
            item(&e.id, e.name.as_deref().unwrap_or(&e.id), &e.id);
        }
    }
    let of = PickList {
        name: TARGETS,
        search: TARGETS_SEARCH,
        query,
        all,
        width: TARGETS_W,
    };
    pick_list(of, &items, shared, m, fields)
}
