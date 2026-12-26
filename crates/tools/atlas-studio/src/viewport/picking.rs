//! What the pointer picks in the viewport: a click, a double-click, a box and the hover, over
//! the pure functions of [`pick`](crate::viewport::pick) and
//! [`grouping`](crate::viewport::grouping) (scene-grouping 3.2). A click selects the outermost
//! group of the part hit, or a part of the group that is entered; a double-click enters the
//! group; `Alt` picks the part itself. Moved out of `panel.rs` (GR-4, 2026-12-20) when that file
//! reached its size budget.

use std::collections::{BTreeMap, BTreeSet};

use atlas_ui::input::Modifiers;

use super::{Viewport, CONTEXT, STILL};
use crate::panel::{PanelCx, Shared};
use crate::viewport::camera::ViewportCamera;
use crate::viewport::icons;
use crate::viewport::pick::{box_pick, click, covered, next_in_level, pick_level};

/// The group the next click picks in.
fn entered(shared: &Shared) -> Option<String> {
    let groups = shared.view.draw.groups();
    groups.entered(shared.selection.primary(), shared.view.entered())
}

/// What a click on each of `parts` selects, once each ([`Groups::outermost`]).
///
/// [`Groups::outermost`]: crate::viewport::grouping::Groups::outermost
fn units(shared: &Shared, parts: &[String]) -> Vec<String> {
    let (groups, entered) = (shared.view.draw.groups(), entered(shared));
    let mut out: Vec<String> = Vec::new();
    for part in parts {
        let unit = groups.outermost(part, entered.as_deref());
        if !out.iter().any(|u| u == unit) {
            out.push(unit.to_owned());
        }
    }
    out
}

/// Selects `id` alone and shows its row in the hierarchy.
fn select_one(shared: &mut Shared, id: &str) {
    shared.selection.set(id);
    shared.reveal(id);
}

/// Selects what the box between the view points `a` and `b` covers in a view of `size`
/// ([`covered`], [`box_pick`]: `Shift` adds, `Ctrl` removes), a group when every part of it that
/// can be picked is covered; the hierarchy shows the row of the primary selection.
pub(super) fn box_select(
    shared: &mut Shared,
    span: ([f64; 2], [f64; 2]),
    size: (f64, f64),
    modifiers: Modifiers,
) {
    let view = &shared.view;
    let inside = covered(
        view.camera(),
        view.draw.pickable(),
        &view.meshes,
        span,
        size,
    );
    let mut inside: BTreeSet<String> = inside.into_iter().collect();
    inside.extend(icons::covered(shared, span, size));
    let (groups, entered) = (view.draw.groups(), entered(shared));
    let mut whole: BTreeMap<&str, bool> = BTreeMap::new();
    let drawn = view.draw.pickable().map(|i| i.entity.as_str());
    for part in drawn.chain(icons::pickable(shared)) {
        let unit = groups.outermost(part, entered.as_deref());
        *whole.entry(unit).or_insert(true) &= inside.contains(part);
    }
    let ids: Vec<String> = whole
        .into_iter()
        .filter(|(_, all)| *all)
        .map(|(id, _)| id.to_owned())
        .collect();
    box_pick(&mut shared.selection, &ids, modifiers);
    if let Some(id) = shared.selection.primary().map(str::to_owned) {
        shared.reveal(&id);
    }
}

impl Viewport {
    /// Leaves the entered group one level: the group itself is selected, so the next click picks
    /// beside it. `false` outside a group.
    pub(super) fn leave(&self, shared: &mut Shared) -> bool {
        let Some(id) = entered(shared) else {
            return false;
        };
        select_one(shared, &id);
        // What a click would pick changed with no move of the pointer.
        self.hover_at(shared, self.last, Modifiers::NONE);
        true
    }

    /// The entities under `at` that can be picked, nearest first (a level of overlapping ones).
    fn level_at(&self, shared: &Shared, at: [f32; 2]) -> Vec<String> {
        let Some((point, (w, h))) = self.local(at) else {
            return Vec::new();
        };
        let over = icons::level_at(shared, point, (w, h));
        if !over.is_empty() {
            return over;
        }
        let view = &shared.view;
        let ray = view.camera().ray(point[0], point[1], w, h);
        pick_level(&ray, view.draw.pickable(), &view.meshes)
    }

    /// What a click at `at` with `modifiers` held would pick: groups, or with `Alt` the parts.
    fn units_at(&self, shared: &Shared, at: [f32; 2], modifiers: Modifiers) -> Vec<String> {
        let level = self.level_at(shared, at);
        if modifiers.contains(Modifiers::ALT) {
            return level;
        }
        units(shared, &level)
    }

    pub(super) fn select_at(&mut self, cx: &mut PanelCx<'_>, at: [f32; 2], modifiers: Modifiers) {
        let level = self.units_at(cx.shared, at, modifiers);
        let many = modifiers.contains(Modifiers::CTRL) || modifiers.contains(Modifiers::SHIFT);
        let alone = !many && !modifiers.contains(Modifiers::ALT);
        self.clicked = alone.then_some(at);
        if level.is_empty() && !many && self.leave(cx.shared) {
            return;
        }
        let hit = if many {
            level.first().map(String::as_str)
        } else {
            next_in_level(&level, cx.shared.selection.ids())
        };
        let hit = hit.map(str::to_owned);
        click(&mut cx.shared.selection, hit.as_deref(), modifiers);
        // The hierarchy shows the row of what was picked (studio-ux-v2 5.1).
        if let Some(id) = hit.filter(|h| cx.shared.selection.contains(h)) {
            cx.shared.reveal(&id);
        }
    }

    /// The second click of a double-click: enters the group it selected, at the part of it under
    /// the pointer.
    pub(super) fn enter(&mut self, shared: &mut Shared) {
        let (Some(at), Some(group)) = (self.clicked.take(), shared.selection.primary()) else {
            return;
        };
        let groups = shared.view.draw.groups();
        if !groups.is_group(group) {
            return;
        }
        let level = self.level_at(shared, at);
        let part = level
            .iter()
            .map(|hit| groups.outermost(hit, Some(group)))
            .find(|unit| groups.group_above(unit) == Some(group));
        if let Some(part) = part.map(str::to_owned) {
            select_one(shared, &part);
            self.hover_at(shared, at, Modifiers::NONE);
        }
    }

    /// A right click in the picture: what is under it is selected, as in the hierarchy, and the
    /// menu opens. A press that turned or moved the camera (`before` it) was not a click.
    pub(super) fn open_context(&self, cx: &mut PanelCx<'_>, at: [f32; 2], before: &ViewportCamera) {
        let now = cx.shared.view.camera();
        let turned = now.axes().2.dot(before.axes().2) < STILL.0;
        if turned || (now.eye() - before.eye()).length() > STILL.1 {
            return;
        }
        let level = self.level_at(cx.shared, at);
        let groups = cx.shared.view.draw.groups();
        let held = |id: &String| groups.belongs(id, cx.shared.selection.ids());
        if !level.iter().any(held) {
            if let Some(hit) = units(cx.shared, &level).first() {
                select_one(cx.shared, hit);
            }
        }
        cx.open_menu = Some((vec![CONTEXT.to_owned()], at));
    }

    /// Selects what the box between the window points `a` and `b` covers ([`box_select`]).
    pub(super) fn select_box(
        &self,
        shared: &mut Shared,
        a: [f32; 2],
        b: [f32; 2],
        modifiers: Modifiers,
    ) {
        if let (Some((a, size)), Some((b, _))) = (self.local(a), self.local(b)) {
            box_select(shared, (a, b), size, modifiers);
        }
    }

    /// What a click would pick becomes the hovered entity (its row and outline show it).
    pub(super) fn hover_at(&self, shared: &mut Shared, at: [f32; 2], modifiers: Modifiers) {
        let level = self.units_at(shared, at, modifiers);
        shared.view.set_hovered(level.first().map(String::as_str));
    }
}
