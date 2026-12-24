//! Dragging a panel by the grip of its header or by its tab (studio-ux-v2 section 7, CU-1): where
//! it would land (a half of a pane, a whole side of the window, a tab among a stack's tabs), the
//! preview of it above everything, and the drop. Nothing moves until the button goes up; `Esc`
//! ends the drag with nothing done.

use atlas_ui::containers::{DockSide, DockTarget, DockTree};
use atlas_ui::input::{EventKind, HitMode};
use atlas_ui::layout::{Edges, LayoutStyle, Len, Position, Rect};
use atlas_ui::widgets::Widget;
use atlas_ui::{Decl, LocalKey, NodeKind, NodeProps, StyleOverrides, UiNode, UiTree, WidgetKey};
use atlas_ui_style::{ColorRole, Component, Rgba, Theme};

use super::{path_from, PanelHost, Shared};
use crate::look::{tab_name, CARD_EDGE, GRIP, HEADER, HEADER_H};

/// The name of the preview of a drop.
pub const DROP: &str = "dockdrop";
/// The name of the card with the panel's title by the pointer.
pub const CHIP: &str = "dockchip";
/// The part of a pane at each edge that splits it; the rest makes a tab.
const EDGE: f32 = 0.25; // fixed: the canvas's drop zones, a quarter of the pane at each side
/// The band at the edges of the window that takes a whole side.
const WINDOW_EDGE: f32 = 14.0; // fixed: the panel gap and a little of the card behind it
/// The width of the line between two tabs.
const LINE: f32 = 2.0; // fixed: studio-visual-language, the drop zone outline
/// How opaque the preview is, of 255.
const TINT: u8 = 77; // fixed: the canvas's drop zone, 30 percent of the accent
/// The room between the pointer and the card by it.
const CHIP_AT: f32 = 14.0; // fixed: clear of the pointer's own picture

/// Where a dragged panel would go.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// A whole side of the window.
    Window(DockSide),
    /// A half of the pane that shows a panel.
    Pane(String, DockSide),
    /// A tab of the stack that shows a panel, before one of its tabs (else last).
    Tab(String, Option<String>),
}

/// A panel being dragged.
#[derive(Clone, Debug)]
pub struct PanelDrag {
    /// The panel.
    pub panel: String,
    /// Where it would land now and the rectangle of it; none over a refused place.
    pub drop: Option<(Place, Rect)>,
    /// The pointer.
    at: [f32; 2],
}

fn inside(r: Rect, p: [f32; 2]) -> bool {
    p[0] >= r.x && p[0] < r.x + r.w && p[1] >= r.y && p[1] < r.y + r.h
}

/// The half of `r` at a side.
fn half(r: Rect, side: DockSide, gap: f32) -> Rect {
    share(r, side, |whole| ((whole - gap) / 2.0).max(0.0))
}

/// The part of `r` at a side, as big as `part` gives for the room along it.
fn share(r: Rect, side: DockSide, part: impl Fn(f32) -> f32) -> Rect {
    let (w, h) = (part(r.w), part(r.h));
    match side {
        DockSide::Left => Rect { w, ..r },
        DockSide::Right => Rect {
            x: r.x + r.w - w,
            w,
            ..r
        },
        DockSide::Top => Rect { h, ..r },
        DockSide::Bottom => Rect {
            y: r.y + r.h - h,
            h,
            ..r
        },
        DockSide::Center => r,
    }
}

/// The side nearest to `p` in `r`, when it is within `[x, y]` pixels of that edge.
fn near_side(r: Rect, p: [f32; 2], within: [f32; 2]) -> Option<DockSide> {
    let gaps = [
        (DockSide::Left, (p[0] - r.x) / within[0]),
        (DockSide::Right, (r.x + r.w - p[0]) / within[0]),
        (DockSide::Top, (p[1] - r.y) / within[1]),
        (DockSide::Bottom, (r.y + r.h - p[1]) / within[1]),
    ];
    let (side, gap) = gaps
        .into_iter()
        .fold((DockSide::Left, f32::MAX), |best, g| {
            if g.1 < best.1 {
                g
            } else {
                best
            }
        });
    (gap < 1.0).then_some(side)
}

fn is_row(side: DockSide) -> bool {
    matches!(side, DockSide::Left | DockSide::Right)
}

impl PanelHost {
    /// The panel being dragged.
    #[must_use]
    pub fn dragged(&self) -> Option<&PanelDrag> {
        self.drag.as_ref()
    }

    /// The panel the grip or the tab at `key` stands for.
    fn handle_of(&self, tree: &UiTree, key: WidgetKey) -> Option<String> {
        let mut node = tree.find(key);
        while let Some(n) = node {
            let local = tree.local_key(n);
            if local == Some(LocalKey::named(GRIP)) {
                let slot = tree
                    .parent(n)
                    .filter(|h| tree.local_key(*h) == Some(LocalKey::named(HEADER)))
                    .and_then(|h| tree.parent(h))?;
                let id = self
                    .ids()
                    .into_iter()
                    .find(|id| tree.local_key(slot) == Some(LocalKey::named(id)));
                return id.map(str::to_owned);
            }
            let id = self
                .ids()
                .into_iter()
                .find(|id| local == Some(LocalKey::named(&tab_name(id))));
            if let Some(id) = id {
                return Some(id.to_owned());
            }
            node = tree.parent(n);
        }
        None
    }

    /// Takes a drag event of the grip or a tab of a header: the drag starts, follows the pointer
    /// and ends. `dock` is the dock's node and `body` the room around it. `true` when a drop
    /// changed the layout.
    ///
    /// # Errors
    /// The layout refuses the drop (`ATL-UI-0004`); it is unchanged.
    pub fn drag_event(
        &mut self,
        tree: &UiTree,
        dock: Option<UiNode>,
        body: Option<UiNode>,
        target: WidgetKey,
        event: &EventKind,
    ) -> atlas_core::Result<bool> {
        match event {
            EventKind::DragStart { origin } => {
                let drag = self.handle_of(tree, target).map(|panel| PanelDrag {
                    panel,
                    drop: None,
                    at: *origin,
                });
                // Most drags are of something else.
                if drag.is_some() || self.drag.is_some() {
                    *self.drag = drag;
                }
            }
            EventKind::DragMove { position, .. } => {
                if let Some(panel) = self.drag.as_ref().map(|d| d.panel.clone()) {
                    let drop = dock
                        .zip(body)
                        .and_then(|(d, b)| self.place_at(tree, d, b, &panel, *position));
                    *self.drag = Some(PanelDrag {
                        panel,
                        drop,
                        at: *position,
                    });
                }
            }
            EventKind::DragEnd { cancelled, .. } => {
                if self.drag.is_none() {
                    return Ok(false);
                }
                let Some(drag) = self.drag.take() else {
                    return Ok(false);
                };
                if let Some((place, _)) = drag.drop.filter(|_| !cancelled) {
                    self.drop_panel(&drag.panel, &place)?;
                    return Ok(true);
                }
            }
            _ => {}
        }
        Ok(false)
    }

    /// Whether a divider of the dock at `dock` is dragged after this event; `None` for an event of
    /// no drag. The router ends every drag it started, also one that is cut short (`Esc`, a window
    /// that loses the focus, a divider that goes); a divider hidden with its panel is dragged no
    /// more from the next move on.
    #[must_use]
    pub fn divider_held(
        &self,
        tree: &UiTree,
        dock: Option<UiNode>,
        target: WidgetKey,
        event: &EventKind,
    ) -> Option<bool> {
        match event {
            EventKind::DragStart { .. } | EventKind::DragMove { .. } => {
                let shown = |n: &UiNode| tree.is_visible(*n) == Some(true);
                let Some(node) = tree.find(target).filter(shown) else {
                    return Some(false);
                };
                let splits = self.dock.splits(tree, dock?, &self.layout);
                let divides = |split: UiNode| {
                    let mut strips = tree.children(split).skip(1).step_by(2);
                    strips.any(|strip| strip == node)
                };
                Some(splits.iter().any(|s| divides(s.node)))
            }
            EventKind::DragEnd { .. } => Some(false),
            _ => None,
        }
    }

    /// Puts a panel at a place and gives it the focus.
    ///
    /// # Errors
    /// The layout refuses it (`ATL-UI-0004`); it is unchanged.
    pub fn drop_panel(&mut self, panel: &str, place: &Place) -> atlas_core::Result<()> {
        let (extent, gap) = (self.extent, self.layout.divider);
        match place {
            Place::Window(side) => {
                self.dock
                    .dock_in(panel, DockTarget::Root, *side, extent, gap)?;
            }
            Place::Pane(of, side) => {
                // Beside its own stack: against another tab of it.
                let target = if of == panel {
                    self.mates(of).into_iter().find(|t| t != panel)
                } else {
                    Some(of.clone())
                };
                let target = target.unwrap_or_else(|| of.clone());
                let target = DockTarget::Panel(&target);
                self.dock.dock_in(panel, target, *side, extent, gap)?;
            }
            Place::Tab(of, before) => {
                let tabs = self.all_tabs(of);
                let to = tabs.iter().find(|t| *t != panel && self.dock.contains(t));
                let Some(to) = to.cloned() else {
                    return Ok(());
                };
                let rest: Vec<&String> = tabs.iter().filter(|t| *t != panel).collect();
                let at = before
                    .as_ref()
                    .and_then(|b| rest.iter().position(|t| *t == b))
                    .unwrap_or(rest.len());
                self.dock.move_tab(panel, &to, at)?;
            }
        }
        self.focus(panel);
        Ok(())
    }

    /// Where a panel would land at `p`, and the rectangle of it.
    fn place_at(
        &self,
        tree: &UiTree,
        dock: UiNode,
        body: UiNode,
        panel: &str,
        p: [f32; 2],
    ) -> Option<(Place, Rect)> {
        let (whole, around) = (tree.layout_abs_rect(dock)?, tree.layout_abs_rect(body)?);
        if !inside(around, p) {
            return None;
        }
        let alone = self.dock.panels() == [panel];
        if let Some(side) = near_side(around, p, [WINDOW_EDGE; 2]).filter(|_| !alone) {
            if let Some(drop) = self.window_place(whole, panel, side) {
                return Some(drop);
            }
        }
        for id in self.dock.panels() {
            let Some(slot) = Self::panel_node(tree, Some(dock), id) else {
                continue;
            };
            let Some(card) = tree.parent(slot) else {
                continue;
            };
            let shown = tree.is_visible(slot) == Some(true);
            let Some(r) = tree
                .layout_abs_rect(card)
                .filter(|r| shown && inside(*r, p))
            else {
                continue;
            };
            return self.pane_place(tree, slot, r, id, panel, p);
        }
        None
    }

    /// A whole side of the window, when everything still fits beside it.
    fn window_place(&self, whole: Rect, panel: &str, side: DockSide) -> Option<(Place, Rect)> {
        let mut next = DockTree::clone(&self.dock);
        let target = DockTarget::Root;
        let gap = self.layout.divider;
        next.dock_in(panel, target, side, [whole.w, whole.h], gap)
            .ok()?;
        let least = next.least_room(&self.layout);
        if least[0] > whole.w || least[1] > whole.h {
            return None;
        }
        let room = next.room(panel, [whole.w, whole.h], gap)?;
        let rect = share(
            whole,
            side,
            |_| if is_row(side) { room[0] } else { room[1] },
        );
        Some((Place::Window(side), rect))
    }

    /// A place in the stack of the shown panel `id`, whose card is `r`.
    fn pane_place(
        &self,
        tree: &UiTree,
        slot: UiNode,
        r: Rect,
        id: &str,
        panel: &str,
        p: [f32; 2],
    ) -> Option<(Place, Rect)> {
        let mates = self.mates(id);
        let own = mates.iter().any(|t| t == panel);
        let only = own && mates.len() == 1;
        if p[1] < r.y + CARD_EDGE + HEADER_H {
            return (!only).then(|| self.tab_place(tree, slot, id, p)).flatten();
        }
        let side = near_side(r, p, [r.w * EDGE, r.h * EDGE]).filter(|side| {
            let (room, least) = if is_row(*side) {
                (r.w, self.layout.min_pane)
            } else {
                (r.h, self.layout.min_height)
            };
            room >= 2.0 * least + self.layout.divider
        });
        match side {
            Some(_) if only => None,
            Some(side) => Some((
                Place::Pane(id.to_owned(), side),
                half(r, side, self.layout.divider),
            )),
            None if own => None,
            None => Some((Place::Tab(id.to_owned(), None), r)),
        }
    }

    /// Between the tabs of a header: a line where the tab would go.
    fn tab_place(
        &self,
        tree: &UiTree,
        slot: UiNode,
        id: &str,
        p: [f32; 2],
    ) -> Option<(Place, Rect)> {
        let header = path_from(tree, slot, &[HEADER.to_owned()])?;
        let mut line = None;
        for mate in self.mates(id) {
            let Some(tab) = path_from(tree, header, &[tab_name(&mate)]) else {
                continue;
            };
            let Some(t) = tree.layout_abs_rect(tab) else {
                continue;
            };
            let bar = |x: f32| Rect {
                x,
                y: t.y,
                w: LINE,
                h: t.h,
            };
            if p[0] < t.x + t.w / 2.0 {
                let place = Place::Tab(id.to_owned(), Some(mate));
                return Some((place, bar(t.x - LINE)));
            }
            line = Some((Place::Tab(id.to_owned(), None), bar(t.x + t.w)));
        }
        line
    }

    /// The preview of the drop and the card with the panel's title by the pointer, while a panel
    /// is dragged: popups of the window, declared last, so they are above the panels, the 3D
    /// picture and the run's frame, and never hit.
    #[must_use]
    pub fn drag_preview(&self, shared: &Shared, theme: &Theme) -> Vec<Widget> {
        let Some(drag) = &*self.drag else {
            return Vec::new();
        };
        let accent = theme.color(ColorRole::Accent);
        let mut out = Vec::new();
        if let Some((_, r)) = &drag.drop {
            let line = r.w <= LINE;
            let fill = if line {
                accent
            } else {
                Rgba { a: TINT, ..accent }
            };
            let decl = Decl::named(DROP, NodeKind::Popup).component(Component::DockPanel);
            out.push(over(decl, *r, fill, accent));
        }
        let title = self
            .panels
            .iter()
            .find(|p| p.id() == drag.panel)
            .map_or_else(String::new, |p| shared.text(p.title_key, &[]));
        let mut style = placed([drag.at[0] + CHIP_AT, drag.at[1] + CHIP_AT]);
        style.padding = Edges::xy(Len::Px(crate::look::BAR_PAD), Len::Px(6.0));
        let label = Widget::new(
            Decl::named("title", NodeKind::Label)
                .component(Component::Text)
                .text(title),
        )
        .with_layout(LayoutStyle::for_kind(NodeKind::Label));
        out.push(
            Widget::new(Decl::named(CHIP, NodeKind::Popup).component(Component::Tooltip))
                .with_layout(style)
                .with_props(NodeProps::new().hit(HitMode::Pass))
                .child(label),
        );
        out
    }
}

/// The style of a node placed at a point of the window.
fn placed(at: [f32; 2]) -> LayoutStyle {
    let mut style = LayoutStyle::column();
    style.position = Position::Absolute(Edges {
        start: Len::Px(at[0]),
        end: Len::Auto,
        top: Len::Px(at[1]),
        bottom: Len::Auto,
    });
    style
}

/// A node over the rectangle `r` of the window.
fn over(decl: Decl, r: Rect, fill: Rgba, edge: Rgba) -> Widget {
    let mut style = placed([r.x, r.y]);
    style.width = Len::Px(r.w);
    style.height = Len::Px(r.h);
    Widget::new(decl.overrides(StyleOverrides {
        bg: Some(fill),
        border: Some(edge),
        ..StyleOverrides::NONE
    }))
    .with_layout(style)
    .with_props(NodeProps::new().hit(HitMode::Pass))
}
