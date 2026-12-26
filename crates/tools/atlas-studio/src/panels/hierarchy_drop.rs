//! Reparenting in the hierarchy: a drag of a row's name onto another row (the entity goes under
//! it) or onto the line between two rows (it goes beside the row below or above the line), and
//! the "Reparent to..." menu of targets. Every drop is one undo step and keeps the place in the
//! world. A drag that stays on a folded row unfolds it, and near an edge of the list it scrolls
//! (hierarchy-organisation section 7). A drop onto the entity itself or under it is refused, and
//! so is one between rows while the list is sorted by name or kind: no marker shows, the pointer
//! says it, and the status bar says why.

use std::collections::BTreeSet;

use atlas_command::Step;
use atlas_core::{err, AtlasError};
use atlas_project::SceneDoc;
use atlas_reflect::Value;
use atlas_ui::input::HitMode;
use atlas_ui::layout::{Edges, LayoutStyle, Len, Position, Rect};
use atlas_ui::widgets::{MenuItemSpec, Metrics, Widget};
use atlas_ui::{Decl, LocalKey, NodeKind, NodeProps, StyleOverrides, UiNode, UiTree};
use atlas_ui_host::Seen;
use atlas_ui_style::Rgba;

use super::hierarchy::view::Sort;
use super::hierarchy::{
    several, Hierarchy, DROP, LIST, REPARENT, ROOT, ROW_H, TARGETS, TARGETS_SEARCH,
};
use super::pick_list::{found, pick_list, PickList};
use crate::errors::DROP_SORTED;
use crate::panel::{arg_text, Dragging, FieldDecl, PanelCx, PanelView, Shared};
use crate::project::{obj, text};

/// The thickness of a drop marker line, logical pixels.
const MARK: f32 = 2.0; // fixed: studio-visual-language, the drop zone outline
/// The part of a row's height, at its top and its bottom, that is a drop between rows.
const EDGE: f32 = 0.25; // fixed: a quarter of the row each side, the middle half is onto
/// How long a drag stays on a folded row before it unfolds, milliseconds.
const UNFOLD_MS: u64 = 700; // fixed: hierarchy-organisation 7, long enough to pass over a row
/// How near the top or the bottom of the list a drag scrolls it, logical pixels.
const EDGE_ZONE: f32 = 24.0; // fixed: hierarchy-organisation 7
/// How fast the list scrolls with the pointer on its edge, logical pixels a second.
const SCROLL_MOST: f32 = 800.0; // fixed: about 30 rows a second, still read while it moves
/// The longest frame a scroll counts, milliseconds: a slow frame does not jump.
const LONGEST_STEP_MS: u64 = 100; // fixed: ten frames a second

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

/// Why a drop is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// It would go under itself.
    Inside,
    /// It would go between rows that are not in scene order.
    Sorted(Sort),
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
    /// Why it cannot go where the pointer is.
    refused: Option<Refusal>,
    /// Where the pointer is.
    at: [f32; 2],
    /// The folded row under the pointer and since when.
    over: Option<(String, u64)>,
    /// Where the list is while it scrolls by itself (with the part of a pixel it does not show)
    /// and when it came there.
    scroll: Option<(f32, u64)>,
    /// Something goes on while the pointer rests.
    waits: bool,
}

impl RowDrag {
    fn new(id: String, ids: Vec<String>) -> Self {
        Self {
            id,
            ids,
            target: None,
            refused: None,
            at: [0.0; 2],
            over: None,
            scroll: None,
            waits: false,
        }
    }

    /// What it asks of the shell.
    pub(super) fn asks(&self) -> Dragging {
        Dragging {
            waits: self.waits,
            refused: self.refused.is_some(),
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

/// `scene.entity.reparent` of `id` as child `index` of `parent` (a root without one), where it
/// stands in the world.
#[must_use]
pub(super) fn move_step(id: &str, parent: Option<&str>, index: usize) -> Step {
    let index = Value::UInt(u64::try_from(index).unwrap_or(u64::MAX));
    let mut args = vec![("id", text(id)), ("index", index)];
    args.extend(parent.map(|p| ("parent", text(p))));
    Step::new("scene.entity.reparent", obj(&args))
}

/// The ids of the children of `parent` (the roots for `None`) in scene order.
fn children<'a>(scene: &'a SceneDoc, parent: Option<&str>) -> Vec<&'a str> {
    let of = scene.entities().iter();
    of.filter(|e| e.parent.as_deref() == parent)
        .map(|e| e.id.as_str())
        .collect()
}

/// The steps that put `ids`, in their order, after the sibling `after` (first without one) among
/// `siblings`, the children of `parent`. Each index is the one the list has once the steps before
/// it ran; what is there already writes nothing.
fn move_steps<'a>(
    siblings: &[&'a str],
    ids: &'a [String],
    parent: Option<&str>,
    after: Option<&'a str>,
) -> Vec<Step> {
    let (mut order, mut after) = (siblings.to_vec(), after);
    let mut steps = Vec::with_capacity(ids.len());
    for id in ids {
        order.retain(|s| s != id);
        let before = after.and_then(|a| order.iter().position(|s| *s == a));
        let at = before.map_or(0, |i| i + 1);
        order.insert(at, id);
        steps.push(move_step(id, parent, at));
        after = Some(id);
    }
    steps
}

/// The refusal of a drop between two rows while the list is sorted by `order`.
#[must_use]
pub fn sorted(order: &str) -> AtlasError {
    err!(DROP_SORTED, order = order)
}

impl Refusal {
    /// Says it in the status bar, when there is something to say: the pointer and the missing
    /// marker say that an entity does not go under itself.
    pub(super) fn say(self, shared: &mut Shared, time_ms: u64) {
        let Self::Sorted(sort) = self else { return };
        let code = sorted(sort.word()).code().to_string();
        let key = format!("hierarchy.drop.sorted_{}", sort.word());
        let line = shared.text(&key, &[("code", &code)]);
        shared.notice.assign(Some((time_ms, line)));
    }
}

/// How fast the list scrolls with the pointer at `y` in a list `height` high, logical pixels a
/// second: down above zero, nothing away from its edges.
fn edge_speed(y: f32, height: f32) -> f32 {
    let pull = |from_edge: f32| {
        let near = from_edge.abs() < EDGE_ZONE;
        if near {
            SCROLL_MOST * (1.0 - from_edge.max(0.0) / EDGE_ZONE)
        } else {
            0.0
        }
    };
    pull(height - y) - pull(y)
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

    /// The row at `at` of a list at `area` scrolled by `offset`, and how far down it the point is
    /// (0 its top, 1 its bottom).
    fn row_under(&self, area: Rect, offset: f32, at: [f32; 2]) -> Option<(usize, f32)> {
        let inside = |v: f32, from: f32, size: f32| v >= from && v < from + size;
        if !inside(at[0], area.x, area.w) || !inside(at[1], area.y, area.h) {
            return None;
        }
        let rows = (at[1] - area.y + offset) / ROW_H;
        let row = rows.floor().max(0.0) as usize;
        (row < self.rows.len()).then_some((row, rows.fract()))
    }

    /// Whether `ids` can go where `drop` says.
    fn allowed(&self, shared: &Shared, ids: &[String], drop: &Drop) -> Result<(), Refusal> {
        let scene = shared.project.as_ref().and_then(|p| p.scene());
        let parent = self.parent_of(shared, drop);
        let inside = |p: &str| {
            let holds = |id: &String| scene.is_some_and(|s| s.subtree(id).contains(&p));
            ids.iter().any(|id| id == p || holds(id))
        };
        if parent.as_deref().is_some_and(inside) {
            return Err(Refusal::Inside);
        }
        let sort = shared.sort();
        if sort != Sort::Scene && !matches!(drop, Drop::Onto(_)) {
            return Err(Refusal::Sorted(sort));
        }
        Ok(())
    }

    /// Where `ids` dropped at `at` of the `list` would go, or why they cannot; `None` off the
    /// rows.
    pub(super) fn drop_at(
        &self,
        shared: &Shared,
        tree: &UiTree,
        list: UiNode,
        at: [f32; 2],
        ids: &[String],
    ) -> Option<Result<Drop, Refusal>> {
        let offset = tree.scroll_offset(list).map_or(0.0, |o| o[1]);
        self.drop_in(shared, tree.layout_abs_rect(list)?, offset, at, ids)
    }

    fn drop_in(
        &self,
        shared: &Shared,
        area: Rect,
        offset: f32,
        at: [f32; 2],
        ids: &[String],
    ) -> Option<Result<Drop, Refusal>> {
        let (row, down) = self.row_under(area, offset, at)?;
        let id = self.rows.id(row)?.to_owned();
        let drop = if down < EDGE {
            Drop::Above(id)
        } else if down > 1.0 - EDGE {
            Drop::Below(id)
        } else {
            Drop::Onto(id)
        };
        Some(self.allowed(shared, ids, &drop).map(|()| drop))
    }

    /// The folded row at `at`, which a drag that stays there unfolds; not one that is dragged.
    fn folded_under(&self, area: Rect, offset: f32, drag: &RowDrag) -> Option<String> {
        let (row, _) = self.row_under(area, offset, drag.at)?;
        let row = self.rows.get(row)?;
        let folded = row.has_children && !row.expanded;
        (folded && !drag.ids.contains(&row.id)).then_some(row.id)
    }

    /// Reads the place under the pointer again: the rows, the scroll or the pointer moved.
    fn aim(&mut self, shared: &Shared, area: Rect, offset: f32, time_ms: u64) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        let aimed = self.drop_in(shared, area, offset, drag.at, &drag.ids);
        (drag.target, drag.refused) = match aimed {
            Some(Ok(drop)) => (Some(drop), None),
            Some(Err(refusal)) => (None, Some(refusal)),
            None => (None, None),
        };
        let over = self.folded_under(area, offset, &drag);
        if drag.over.as_ref().map(|(id, _)| id) != over.as_ref() {
            drag.over = over.map(|id| (id, time_ms));
        }
        let near = edge_speed(drag.at[1] - area.y, area.h) != 0.0;
        drag.waits = drag.over.is_some() || near;
        self.drag = Some(drag);
    }

    /// Unfolds the row a drag has stayed on long enough.
    pub(super) fn drag_unfold(&mut self, seen: &Seen<'_>) {
        // The clock is read only while a row waits: a declaration that reads it is made again
        // every frame.
        let stayed = self.drag.as_mut().and_then(|d| {
            d.over
                .take_if(|(_, since)| seen.time_ms().saturating_sub(*since) >= UNFOLD_MS)
        });
        if let Some((id, _)) = stayed {
            self.expand(&id);
        }
    }

    /// One frame of a drag over the `list` scrolled by `offset`: scrolls it while the pointer is
    /// near an edge and reads the place under the pointer. The offset to scroll to, if it moves.
    pub(super) fn drag_frame(
        &mut self,
        view: &PanelView<'_>,
        list: Option<UiNode>,
        offset: f32,
    ) -> Option<f32> {
        let drag = self.drag.as_mut()?;
        let now = view.tree.time_ms();
        let area = list.and_then(|l| view.tree.layout_abs_rect(l));
        let (Some(area), Some(_)) = (area, self.rows.position(&drag.id)) else {
            // The row is gone with what holds the pointer: no event ends this drag.
            self.drag = None;
            return None;
        };
        let inside = drag.at[0] >= area.x && drag.at[0] < area.x + area.w;
        let speed = edge_speed(drag.at[1] - area.y, area.h) * f32::from(u8::from(inside));
        let most = (ROW_H * self.rows.len() as f32 - area.h).max(0.0);
        let (from, since) = drag
            .scroll
            // The wheel moved the list meanwhile.
            .filter(|(y, _)| (y - offset).abs() <= 1.0)
            .unwrap_or((offset, now));
        let ms = now.saturating_sub(since).min(LONGEST_STEP_MS);
        let to = (from + speed * ms as f32 / 1000.0).clamp(0.0, most);
        drag.scroll = (speed != 0.0).then_some((to, now));
        self.aim(view.shared, area, to, now);
        let drag = self.drag.as_mut()?;
        // At the end of the list there is nothing more to wait for.
        let moves = (speed < 0.0 && to > 0.0) || (speed > 0.0 && to < most);
        drag.waits = drag.over.is_some() || moves;
        ((to - offset).abs() > 0.0 && speed != 0.0).then_some(to)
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
                    cx.shared.notice.assign(None);
                    let ids = if cx.shared.selection.contains(&id) {
                        several::selected(cx.shared)
                    } else {
                        vec![id.clone()]
                    };
                    self.drag = Some(RowDrag::new(id, ids));
                }
            }
            if let Some(drag) = self.drag.as_mut() {
                drag.at = at;
            }
            if let Some(list) = Self::list_of(cx, node) {
                let offset = cx.tree.scroll_offset(list).map_or(0.0, |o| o[1]);
                if let Some(area) = cx.tree.layout_abs_rect(list) {
                    self.aim(cx.shared, area, offset, cx.time_ms);
                }
            }
            return;
        }
        let Some(drag) = self.drag.take() else { return };
        if let Some(refusal) = drag.refused {
            return refusal.say(cx.shared, cx.time_ms);
        }
        let Some(drop) = drag.target else { return };
        let ids = match &drop {
            // Those that are under the row already stay where they are.
            Drop::Onto(id) => Self::not_under(cx.shared, &drag.ids, Some(id)),
            _ => drag.ids.clone(),
        };
        let parent = self.parent_of(cx.shared, &drop);
        self.move_to(cx.shared, &ids, parent.as_deref(), &drop);
        // What was dropped is what the person goes on with.
        several::select(cx.shared, &drag.ids);
    }

    /// The entities of `ids` whose parent is not `parent`.
    fn not_under(shared: &Shared, ids: &[String], parent: Option<&str>) -> Vec<String> {
        let scene = shared.project.as_ref().and_then(|p| p.scene());
        let of = |id: &String| scene.and_then(|s| s.entity(id)?.parent.as_deref());
        ids.iter().filter(|id| of(id) != parent).cloned().collect()
    }

    /// The sibling that `drop` puts `ids` after (none: first), of the `siblings` at that place.
    fn after<'a>(
        siblings: &[&'a str],
        ids: &[String],
        parent: Option<&str>,
        drop: &Drop,
    ) -> Option<&'a str> {
        let at = |row: &str| siblings.iter().position(|s| *s == row);
        let before = match drop {
            Drop::Onto(_) => siblings.len(),
            Drop::Above(row) => at(row).unwrap_or(0),
            Drop::Below(row) if parent == Some(row) => 0,
            Drop::Below(row) => at(row).map_or(0, |i| i + 1),
        };
        let mut stay = siblings[..before].iter().rev().copied();
        stay.find(|s| !ids.iter().any(|id| id == s))
    }

    /// The parent that `drop` gives (`None`: a root).
    fn parent_of(&self, shared: &Shared, drop: &Drop) -> Option<String> {
        let scene = shared.project.as_ref().and_then(|p| p.scene());
        let beside = |id: &str| scene.and_then(|s| s.entity(id)?.parent.clone());
        match drop {
            Drop::Onto(id) => Some(id.clone()),
            Drop::Above(id) => beside(id),
            Drop::Below(id) => {
                let mut rows = self.rows.iter();
                if rows.any(|(r, open)| r.id == *id && r.has_children && open) {
                    Some(id.clone())
                } else {
                    beside(id)
                }
            }
        }
    }

    /// The parent that `drop` gives something new and its index among the children there.
    pub(super) fn place_of(&self, shared: &Shared, drop: &Drop) -> Option<(Option<String>, usize)> {
        let scene = shared.project.as_ref()?.scene()?;
        let parent = self.parent_of(shared, drop);
        let siblings = children(scene, parent.as_deref());
        let after = Self::after(&siblings, &[], parent.as_deref(), drop);
        let index = after.and_then(|a| siblings.iter().position(|s| *s == a));
        Some((parent, index.map_or(0, |i| i + 1)))
    }

    /// Moves `ids` where `drop` says under `parent`, as one undo step.
    fn move_to(&mut self, shared: &mut Shared, ids: &[String], parent: Option<&str>, drop: &Drop) {
        let Some(scene) = shared.project.as_ref().and_then(|p| p.scene()) else {
            return;
        };
        let siblings = children(scene, parent);
        let after = Self::after(&siblings, ids, parent, drop);
        let steps = move_steps(&siblings, ids, parent, after);
        if steps.is_empty() {
            return;
        }
        if let Some(p) = parent {
            self.expand(p);
        }
        // A refusal is reported, and nothing is written.
        let _ = shared.run_batch(&steps);
    }

    /// Moves the topmost selected entities as `args` say ([`TO`]): the last children of that
    /// entity, or the last roots. Those that are there already stay.
    pub(super) fn reparent_selected(&mut self, cx: &mut PanelCx<'_>, args: &Value) {
        let to = arg_text(args, TO).filter(|t| !t.is_empty());
        let ids = several::selected(cx.shared);
        let ids = Self::not_under(cx.shared, &ids, to.as_deref());
        let last = Drop::Onto(to.clone().unwrap_or_default());
        self.move_to(cx.shared, &ids, to.as_deref(), &last);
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
