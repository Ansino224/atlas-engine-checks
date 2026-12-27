//! The input half of the widget driver: what a click, a key, a pointer press, a drag or a wheel
//! does to the widgets on its path. Widgets are data, so everything here reads the router's
//! [`Action`]s and answers with changes to the tree, the router and [`Output`] events.

use atlas_ui_style::component::StateFlags;

use super::driver::{Drag, Output, Tip, WidgetEvent, Widgets};
use super::field::FieldInput;
use super::placement::Side;
use super::spec::Behavior;
use crate::input::{
    Action, Dispatch, EventKind, FocusReason, InputRouter, PointerEvent, PointerKind,
};
use crate::key::WidgetKey;
use crate::layout::{Axis, Len, Position, Rect};
use crate::UiTree;

/// The room between a tooltip and the pointer or the control it is over.
const TOOLTIP_GAP: f32 = 4.0; // fixed: studio-visual-language, the small gap
/// The height of the pointer's arrow, which a tooltip below it does not cover.
const POINTER_HEIGHT: f32 = 20.0; // fixed: the arrow of the desktop systems at 100 percent

impl Widgets {
    /// Handles the actions the router returned for one input event: widgets react, and `out`
    /// collects what the host must know. `now_ms` is the input clock.
    pub fn handle(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        actions: &[Action],
        now_ms: u64,
        out: &mut Output,
    ) {
        for action in actions {
            if let Action::FocusChanged {
                from, to, reason, ..
            } = action
            {
                self.focus_tip(tree, *to, *reason, now_ms, out);
                self.show_item(tree, *to);
                for (key, on) in [(*from, false), (*to, true)] {
                    if let Some(node) = key.filter(|k| self.is_field(*k)) {
                        out.events.push(WidgetEvent::Field {
                            node,
                            input: FieldInput::Focus(on),
                        });
                    }
                }
                continue;
            }
            let Action::Event(d) = action else { continue };
            if self.field_event(d, now_ms, out) {
                continue;
            }
            match &d.event {
                EventKind::Click { .. } | EventKind::Activate => {
                    self.hide_tooltip(tree, out);
                    self.activate(tree, router, d, out);
                }
                EventKind::Key(k) if k.pressed => self.key(tree, router, d, k, out),
                EventKind::Pointer(p) => {
                    self.pointer(tree, router, d, p, out);
                    if p.kind == PointerKind::Move {
                        self.disabled_tip(tree, d, now_ms, out);
                    }
                }
                EventKind::DragStart { .. } => self.drag_start(tree, d),
                EventKind::DragMove { origin, position } => {
                    self.drag_move(tree, d, *origin, *position, out);
                }
                EventKind::DragEnd { .. } => self.drag = None,
                EventKind::Enter { .. } => self.enter(tree, router, d, now_ms, out),
                EventKind::Leave { .. }
                    if self
                        .tip
                        .as_ref()
                        .is_some_and(|t| !t.focus && t.target == d.target) =>
                {
                    self.hide_tooltip(tree, out);
                }
                _ => {}
            }
        }
    }

    /// Advances time: a tooltip whose delay has passed shows. `false` when nothing changed.
    pub fn tick(&mut self, tree: &mut UiTree, now_ms: u64, out: &mut Output) -> bool {
        let delay = self.tip_delay_ms;
        let Some(tip) = self.tip.as_mut().filter(|t| !t.shown) else {
            return false;
        };
        if now_ms.saturating_sub(tip.since) < delay {
            return false;
        }
        tip.shown = true;
        let (target, focus) = (tip.target, tip.focus);
        if let (Some(host), Some(tnode)) = (self.tip_host, tree.find(target)) {
            if let (Some(hnode), Some(anchor)) = (tree.find(host), tree.layout_abs_rect(tnode)) {
                let [x, y] = self.pointer;
                let by = if focus {
                    anchor
                } else {
                    // Below the pointer's arrow; one pixel wide, so a place over it is seen.
                    Rect {
                        x,
                        y: y - TOOLTIP_GAP,
                        w: 1.0,
                        h: TOOLTIP_GAP + POINTER_HEIGHT,
                    }
                };
                if let Some(tip) = self.tip.as_mut() {
                    tip.anchor = by;
                }
                let _ = tree.set_visible(hnode, true);
                self.place_tooltip(tree);
                self.needs_layout = true;
            }
        }
        out.events.push(WidgetEvent::TooltipShown(target));
        true
    }

    /// Places the shown tooltip next to the pointer (or the control the keyboard focused) inside
    /// the surface, by the size its last layout gave it: call it after each layout pass. `true`
    /// when it moved, so a layout is due.
    pub fn place_tooltip(&mut self, tree: &mut UiTree) -> bool {
        let Some(tip) = self.tip.as_ref().filter(|t| t.shown) else {
            return false;
        };
        let Some(host) = self.tip_host.and_then(|k| tree.find(k)) else {
            return false;
        };
        let before = tree.layout_style(host).map(|s| s.position);
        Self::place_node(tree, host, tip.anchor, Side::Below);
        before != tree.layout_style(host).map(|s| s.position)
    }

    /// Keyboard focus on a node with a tooltip starts its delay; focus that goes elsewhere takes
    /// a focus tooltip away.
    fn focus_tip(
        &mut self,
        tree: &mut UiTree,
        to: Option<WidgetKey>,
        reason: FocusReason,
        now_ms: u64,
        out: &mut Output,
    ) {
        if self.tip.as_ref().is_some_and(|t| t.focus) {
            self.hide_tooltip(tree, out);
        }
        let target = to.filter(|k| self.tips.contains_key(k) && self.open.is_empty());
        if let (Some(target), FocusReason::Keyboard) = (target, reason) {
            self.hide_tooltip(tree, out);
            self.tip = Some(Tip {
                target,
                since: now_ms,
                shown: false,
                focus: true,
                disabled: false,
                anchor: Rect::default(),
            });
        }
    }

    pub(super) fn hide_tooltip(&mut self, tree: &mut UiTree, out: &mut Output) {
        let Some(tip) = self.tip.take() else { return };
        if !tip.shown {
            return;
        }
        if let Some(h) = self.tip_host.and_then(|k| tree.find(k)) {
            let _ = tree.set_visible(h, false);
        }
        self.needs_layout = true;
        out.events.push(WidgetEvent::TooltipHidden);
    }

    /// The nearest node of the path, from the target up, that has a behaviour.
    pub(super) fn on_path(&self, d: &Dispatch) -> Option<(WidgetKey, &Behavior)> {
        d.path
            .iter()
            .rev()
            .find_map(|k| self.nodes.get(k).map(|n| (*k, &n.behavior)))
    }

    fn enter(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        d: &Dispatch,
        now_ms: u64,
        out: &mut Output,
    ) {
        if self.tips.contains_key(&d.target) && self.open.is_empty() {
            self.hide_tooltip(tree, out);
            self.tip = Some(Tip {
                target: d.target,
                since: now_ms,
                shown: false,
                focus: false,
                disabled: false,
                anchor: Rect::default(),
            });
        }
        // A menu is open and the pointer moves to another title: that menu opens instead.
        let link = match self.nodes.get(&d.target) {
            Some(n) if matches!(n.behavior, Behavior::MenuTitle { .. }) => n.link,
            _ => None,
        };
        if let (Some(popup), false) = (link, self.open.is_empty()) {
            if !self.is_open(popup) {
                self.close_all(tree, router, out);
                self.open_title(tree, router, d.target, popup, out);
            }
        }
    }

    pub(super) fn open_title(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        title: WidgetKey,
        popup: WidgetKey,
        out: &mut Output,
    ) {
        let Some(anchor) = tree.find(title).and_then(|n| tree.layout_abs_rect(n)) else {
            return;
        };
        self.open_popup(tree, router, popup, anchor, Side::Below, Some(title), out);
    }

    fn activate(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        d: &Dispatch,
        out: &mut Output,
    ) {
        let Some((key, behavior)) = self.on_path(d).map(|(k, b)| (k, b.clone())) else {
            return;
        };
        match behavior {
            Behavior::Press => out.events.push(WidgetEvent::Pressed(key)),
            Behavior::Toggle => self.toggle(tree, key, out),
            Behavior::Radio => self.choose(tree, router, key, false, out),
            Behavior::Tab => self.select_tab(tree, router, key, false, out),
            Behavior::MenuTitle { .. } => {
                let link = self.nodes.get(&key).and_then(|n| n.link);
                let was_open = link.is_some_and(|p| self.is_open(p));
                self.close_all(tree, router, out);
                if let (Some(popup), false) = (link, was_open) {
                    self.open_title(tree, router, key, popup, out);
                }
            }
            Behavior::MenuItem { submenu, .. } => {
                if submenu.is_some() {
                    self.open_submenu(tree, router, key, out);
                } else {
                    self.close_all(tree, router, out);
                    out.events.push(WidgetEvent::Pressed(key));
                }
            }
            _ => {}
        }
    }

    pub(super) fn open_submenu(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        item: WidgetKey,
        out: &mut Output,
    ) {
        let Some(popup) = self.nodes.get(&item).and_then(|n| n.link) else {
            return;
        };
        let Some(anchor) = tree.find(item).and_then(|n| tree.layout_abs_rect(n)) else {
            return;
        };
        self.open_popup(tree, router, popup, anchor, Side::Right, Some(item), out);
    }

    fn toggle(&mut self, tree: &mut UiTree, key: WidgetKey, out: &mut Output) {
        let Some(n) = self.nodes.get_mut(&key) else {
            return;
        };
        let checked = !n.access.checked.unwrap_or(false);
        n.access.checked = Some(checked);
        InputRouter::set_flag(tree, key, StateFlags::SELECTED, checked);
        out.events.push(WidgetEvent::Toggled { node: key, checked });
    }

    /// The siblings of a node (its parent's children) that have this behaviour, in order.
    pub(super) fn siblings(
        &self,
        tree: &UiTree,
        key: WidgetKey,
        want: &Behavior,
    ) -> (WidgetKey, Vec<WidgetKey>) {
        let parent = tree
            .find(key)
            .and_then(|n| tree.parent(n))
            .and_then(|p| tree.key(p));
        let list = parent
            .and_then(|p| tree.find(p))
            .map(|p| {
                tree.children(p)
                    .filter_map(|c| tree.key(c))
                    .filter(|k| {
                        self.nodes.get(k).is_some_and(|n| {
                            std::mem::discriminant(&n.behavior) == std::mem::discriminant(want)
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        (parent.unwrap_or(key), list)
    }

    pub(super) fn choose(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        key: WidgetKey,
        focus: bool,
        out: &mut Output,
    ) {
        let (group, radios) = self.siblings(tree, key, &Behavior::Radio);
        let mut index = 0;
        for (i, r) in radios.iter().enumerate() {
            let on = *r == key;
            if on {
                index = i;
            }
            if let Some(n) = self.nodes.get_mut(r) {
                n.access.checked = Some(on);
            }
            InputRouter::set_flag(tree, *r, StateFlags::SELECTED, on);
            let props = router.props(*r).cloned().unwrap_or_default();
            router.set_props(*r, props.tab_index(if on { 0 } else { -1 }));
        }
        if focus {
            let _ = router.focus(tree, key, &mut Vec::new());
        }
        out.events.push(WidgetEvent::Chose { group, index });
    }

    pub(super) fn select_tab(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        key: WidgetKey,
        focus: bool,
        out: &mut Output,
    ) {
        let (strip, tabs) = self.siblings(tree, key, &Behavior::Tab);
        let Some(index) = tabs.iter().position(|t| *t == key) else {
            return;
        };
        if let Some(vs) = tree.find(strip).and_then(|n| tree.view_state(n)) {
            vs.selected = u32::try_from(index).unwrap_or(0);
        }
        self.sync_tabs(tree, router, strip);
        if focus {
            let mut sink = Vec::new();
            let _ = router.focus(tree, key, &mut sink);
            out.actions.extend(sink);
        }
        out.events.push(WidgetEvent::TabSelected { strip, index });
    }

    // ---- pointer -------------------------------------------------------------------------------

    fn pointer(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        d: &Dispatch,
        p: &PointerEvent,
        out: &mut Output,
    ) {
        self.pointer = p.position;
        match p.kind {
            PointerKind::Down => {
                self.hide_tooltip(tree, out);
                let inside = d.path.iter().any(|k| {
                    self.open
                        .iter()
                        .any(|o| o.popup == *k || o.opener == Some(*k))
                });
                if !self.open.is_empty() && !inside {
                    self.close_all(tree, router, out);
                }
                if let Some((key, behavior)) = self.on_path(d).map(|(k, b)| (k, b.clone())) {
                    match behavior {
                        Behavior::Slider { .. } => self.slider_to(tree, key, p.position, out),
                        Behavior::ScrollBar { axis } if key == d.target => {
                            self.page(tree, key, axis, p.position, out);
                        }
                        _ => {}
                    }
                }
            }
            PointerKind::Wheel => {
                if let Some(popup) = self.popup_on(d) {
                    let at = tree.find(popup).and_then(|n| tree.layout_abs_rect(n));
                    let top = at.map_or(0.0, |r| r.y);
                    self.move_popup(tree, popup, top - p.wheel[1]);
                }
                if let Some((key, Behavior::ScrollBar { .. })) =
                    self.on_path(d).map(|(k, b)| (k, b.clone()))
                {
                    if let Some(s) = self.links.get(&key).and_then(|s| tree.find(*s)) {
                        if let Some(offset) = tree.scroll_by(s, p.wheel) {
                            out.events.push(WidgetEvent::Scrolled { bar: key, offset });
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// The innermost open popup on the path of a dispatch.
    fn popup_on(&self, d: &Dispatch) -> Option<WidgetKey> {
        let on = |o: &&super::driver::Open| d.path.contains(&o.popup);
        self.open.iter().rev().find(on).map(|o| o.popup)
    }

    /// Moves an open popup taller than the surface so that its top is at `top`, both ends kept
    /// at the surface's.
    fn move_popup(&mut self, tree: &mut UiTree, popup: WidgetKey, top: f32) {
        let Some(node) = tree.find(popup) else { return };
        let Some(rect) = tree.layout_abs_rect(node) else {
            return;
        };
        let least = tree.layout_surface().height - rect.h;
        let to = top.clamp(least.min(0.0), 0.0);
        if least >= 0.0 || (to - rect.y).abs() < f32::EPSILON {
            return;
        }
        let Some(mut style) = tree.layout_style(node).cloned() else {
            return;
        };
        let parent = tree.parent(node).and_then(|p| tree.layout_abs_rect(p));
        let Position::Absolute(edges) = &mut style.position else {
            return;
        };
        edges.top = Len::Px(to - parent.map_or(0.0, |p| p.y));
        if tree.set_layout_style(node, style).is_ok() {
            self.needs_layout = true;
        }
    }

    /// Brings an item the focus went to into the surface, when its menu is taller than that.
    fn show_item(&mut self, tree: &mut UiTree, to: Option<WidgetKey>) {
        let Some(node) = to.and_then(|k| tree.find(k)) else {
            return;
        };
        let Some(popup) = tree.parent(node).and_then(|p| tree.key(p)) else {
            return;
        };
        if !self.is_open(popup) {
            return;
        }
        let Some(item) = tree.layout_abs_rect(node) else {
            return;
        };
        let top = tree
            .find(popup)
            .and_then(|n| tree.layout_abs_rect(n))
            .map_or(0.0, |r| r.y);
        let over = (item.y + item.h - tree.layout_surface().height).max(0.0);
        let under = item.y.min(0.0);
        if over > 0.0 || under < 0.0 {
            self.move_popup(tree, popup, top - over - under);
        }
    }

    /// The tooltip of a disabled control under the pointer, which takes no hit itself: what the
    /// pointer hits is a node that holds it.
    fn disabled_tip(&mut self, tree: &mut UiTree, d: &Dispatch, now_ms: u64, out: &mut Output) {
        let disabled = |k: &WidgetKey| {
            let node = tree.find(*k)?;
            let off = tree.flags(node)?.contains(StateFlags::DISABLED);
            let mut rect = tree.layout_abs_rect(node)?;
            let mut held = false;
            let mut up = Some(node);
            while let Some(n) = up {
                let shift = tree.scroll_offset(n).filter(|_| n != node);
                let [x, y] = shift.unwrap_or([0.0; 2]);
                rect.x -= x;
                rect.y -= y;
                held |= tree.key(n) == Some(d.target);
                if tree.is_visible(n) != Some(true) {
                    return None;
                }
                up = tree.parent(n);
            }
            let [x, y] = self.pointer;
            let over = x >= rect.x && x < rect.x + rect.w && y >= rect.y && y < rect.y + rect.h;
            (off && held && over).then_some(*k)
        };
        let found = if self.open.is_empty() {
            self.tips.keys().find_map(disabled)
        } else {
            None
        };
        let mine = self.tip.as_ref().filter(|t| t.disabled).map(|t| t.target);
        if found == mine {
            return;
        }
        if found.is_some() || mine.is_some() {
            self.hide_tooltip(tree, out);
        }
        self.tip = found.map(|target| Tip {
            target,
            since: now_ms,
            shown: false,
            focus: false,
            disabled: true,
            anchor: Rect::default(),
        });
    }

    fn slider_to(
        &mut self,
        tree: &mut UiTree,
        key: WidgetKey,
        position: [f32; 2],
        out: &mut Output,
    ) {
        let Some(Behavior::Slider { min, max, .. }) = self.behavior(key).cloned() else {
            return;
        };
        let Some(rect) = tree.find(key).and_then(|n| tree.layout_abs_rect(n)) else {
            return;
        };
        let thumb = tree
            .find(key)
            .and_then(|n| tree.children(n).nth(1))
            .and_then(|t| tree.layout_rect(t))
            .map_or(0.0, |r| r.w);
        let usable = (rect.w - thumb).max(f32::EPSILON);
        let frac = f64::from(((position[0] - rect.x - thumb / 2.0) / usable).clamp(0.0, 1.0));
        self.set_value(tree, key, min + frac * (max - min), out);
    }

    fn page(
        &mut self,
        tree: &mut UiTree,
        bar: WidgetKey,
        axis: Axis,
        position: [f32; 2],
        out: &mut Output,
    ) {
        let Some(scroll) = self.links.get(&bar).and_then(|s| tree.find(*s)) else {
            return;
        };
        let Some(thumb) = tree
            .find(bar)
            .and_then(|n| tree.children(n).nth(1))
            .and_then(|t| tree.layout_abs_rect(t))
        else {
            return;
        };
        let Some(view) = tree.layout_rect(scroll) else {
            return;
        };
        let (at, start, extent) = match axis {
            Axis::Column => (position[1], thumb.y, view.h),
            Axis::Row => (position[0], thumb.x, view.w),
        };
        let sign = if at < start { -1.0 } else { 1.0 };
        let delta = match axis {
            Axis::Column => [0.0, sign * extent],
            Axis::Row => [sign * extent, 0.0],
        };
        if let Some(offset) = tree.scroll_by(scroll, delta) {
            out.events.push(WidgetEvent::Scrolled { bar, offset });
        }
    }

    fn drag_start(&mut self, tree: &UiTree, d: &Dispatch) {
        let Some((key, behavior)) = self.on_path(d).map(|(k, b)| (k, b.clone())) else {
            return;
        };
        let start = match &behavior {
            Behavior::ScrollBar { .. } => self
                .links
                .get(&key)
                .and_then(|s| tree.find(*s))
                .and_then(|s| tree.scroll_offset(s))
                .unwrap_or([0.0; 2]),
            _ => [0.0; 2],
        };
        let sizes = match &behavior {
            Behavior::SplitHandle { spec, .. } => tree
                .find(key)
                .and_then(|n| tree.parent(n))
                .map_or_else(Vec::new, |split| tree.pane_sizes(split, spec.axis)),
            _ => Vec::new(),
        };
        self.drag = Some(Drag {
            node: key,
            start,
            sizes,
        });
    }

    fn drag_move(
        &mut self,
        tree: &mut UiTree,
        d: &Dispatch,
        origin: [f32; 2],
        position: [f32; 2],
        out: &mut Output,
    ) {
        let Some((key, behavior)) = self.on_path(d).map(|(k, b)| (k, b.clone())) else {
            return;
        };
        match behavior {
            Behavior::Slider { .. } => self.slider_to(tree, key, position, out),
            Behavior::ScrollBar { axis } => {
                let Some(drag) = self.drag.as_ref().filter(|g| g.node == key) else {
                    return;
                };
                let start = drag.start;
                let Some(scroll) = self.links.get(&key).and_then(|s| tree.find(*s)) else {
                    return;
                };
                let (Some(content), Some(track)) = (
                    tree.scroll_content(scroll),
                    tree.find(key).and_then(|n| tree.layout_abs_rect(n)),
                ) else {
                    return;
                };
                let (moved, length, total, from) = match axis {
                    Axis::Column => (position[1] - origin[1], track.h, content.h, start[1]),
                    Axis::Row => (position[0] - origin[0], track.w, content.w, start[0]),
                };
                let to = from + moved * total / length.max(f32::EPSILON);
                let target = match axis {
                    Axis::Column => [start[0], to],
                    Axis::Row => [to, start[1]],
                };
                if let Some(offset) = tree.scroll_to(scroll, target) {
                    out.events.push(WidgetEvent::Scrolled { bar: key, offset });
                }
            }
            Behavior::SplitHandle { spec, divider } => {
                let Some(drag) = self.drag.as_ref().filter(|g| g.node == key) else {
                    return;
                };
                let (now, was) = match spec.axis {
                    Axis::Row => (position[0], origin[0]),
                    Axis::Column => (position[1], origin[1]),
                };
                let Some(split) = tree.find(key).and_then(|n| tree.parent(n)) else {
                    return;
                };
                if let Ok(weights) =
                    tree.resize_divider_from(split, &spec, divider, &drag.sizes, now - was)
                {
                    self.needs_layout = true;
                    if let Some(sk) = tree.key(split) {
                        out.events.push(WidgetEvent::Resized { split: sk, weights });
                    }
                }
            }
            _ => {}
        }
    }
}
