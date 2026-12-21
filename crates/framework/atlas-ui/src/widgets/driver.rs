//! The widget driver: binds [`Widget`]s to a reconciled tree and owns the small state that
//! widgets need beside the view-state store (which popups are open, which tooltip waits, which
//! scroll node a bar follows). Input handling is in `drive.rs`; the router stays closure-free:
//! the host passes the router's actions to [`Widgets::handle`] and applies what comes back.

use std::collections::{BTreeMap, BTreeSet};

use atlas_ui_style::component::StateFlags;

use super::field::{FieldInput, LastPress};
use super::placement::{place, Side};
use super::range::thumb_layout;
use super::spec::{Access, Behavior, Role, Widget};
use crate::commands::CommandBridge;
use crate::input::{Action, InputRouter};
use crate::key::WidgetKey;
use crate::layout::{Axis, Edges, LayoutInputError, Len, Position, Rect};
use crate::{Decl, UiNode, UiTree};

/// How long the pointer rests on a node before its tooltip shows, in milliseconds.
pub const DEFAULT_TOOLTIP_DELAY_MS: u64 = 500; // fixed: the usual tooltip delay of desktop tools

/// What a widget reports to the host.
#[derive(Clone, Debug, PartialEq)]
pub enum WidgetEvent {
    /// A button was pressed.
    Pressed(WidgetKey),
    /// A check box, switch or toggle changed.
    Toggled {
        /// The node.
        node: WidgetKey,
        /// Its new state.
        checked: bool,
    },
    /// A radio choice was made.
    Chose {
        /// The group.
        group: WidgetKey,
        /// The index of the choice.
        index: usize,
    },
    /// A tab was selected.
    TabSelected {
        /// The strip.
        strip: WidgetKey,
        /// The index of the tab.
        index: usize,
    },
    /// A slider value changed.
    Changed {
        /// The slider.
        node: WidgetKey,
        /// Its new value.
        value: f64,
    },
    /// A popup opened.
    Opened(WidgetKey),
    /// A popup closed.
    Closed(WidgetKey),
    /// A scroll bar moved its scroll node.
    Scrolled {
        /// The bar.
        bar: WidgetKey,
        /// The new offset of the scroll node.
        offset: [f32; 2],
    },
    /// A split divider moved.
    Resized {
        /// The split.
        split: WidgetKey,
        /// The new weights.
        weights: Vec<f32>,
    },
    /// A tooltip appeared for a node.
    TooltipShown(WidgetKey),
    /// The tooltip went away.
    TooltipHidden,
    /// Input for a text field, for the host's field system.
    Field {
        /// The field.
        node: WidgetKey,
        /// What happened.
        input: FieldInput,
    },
}

/// What [`Widgets::handle`] adds: events for the host and actions (focus changes) to apply.
#[derive(Debug, Default)]
pub struct Output {
    /// What happened to widgets.
    pub events: Vec<WidgetEvent>,
    /// Router actions the driver caused (scope changes).
    pub actions: Vec<Action>,
}

#[derive(Debug)]
pub(super) struct Node {
    pub behavior: Behavior,
    pub access: Access,
    pub link: Option<WidgetKey>,
}

#[derive(Debug)]
pub(super) struct Open {
    pub popup: WidgetKey,
    pub opener: Option<WidgetKey>,
}

#[derive(Debug)]
pub(super) struct Tip {
    pub target: WidgetKey,
    pub since: u64,
    pub shown: bool,
    /// The keyboard focus asked for it: it goes by the control, not by the pointer.
    pub focus: bool,
    /// Its control is disabled: it goes by the pointer's place, the control takes no hit.
    pub disabled: bool,
    /// What the shown tooltip is placed next to.
    pub anchor: Rect,
}

#[derive(Debug)]
pub(super) struct Drag {
    pub node: WidgetKey,
    pub start: [f32; 2],
    /// The physical pane sizes when the drag of a split handle started.
    pub sizes: Vec<i32>,
}

/// The widget state of one surface.
#[derive(Debug)]
pub struct Widgets {
    pub(super) nodes: BTreeMap<WidgetKey, Node>,
    pub(super) open: Vec<Open>,
    pub(super) tips: BTreeMap<WidgetKey, String>,
    pub(super) tip: Option<Tip>,
    pub(super) tip_host: Option<WidgetKey>,
    pub(super) tip_delay_ms: u64,
    /// Where the pointer is, from its last event.
    pub(super) pointer: [f32; 2],
    pub(super) links: BTreeMap<WidgetKey, WidgetKey>,
    pub(super) drag: Option<Drag>,
    pub(super) needs_layout: bool,
    /// A popup opened since the last layout: its nodes are not where they will be.
    pub(super) unplaced: bool,
    pub(super) last_press: Option<LastPress>,
}

impl Default for Widgets {
    fn default() -> Self {
        Self::new()
    }
}

fn child_by_local(tree: &UiTree, parent: UiNode, key: crate::key::LocalKey) -> Option<UiNode> {
    tree.children(parent)
        .find(|c| tree.local_key(*c) == Some(key))
}

/// Whether the declaration `decl`, bound at `at`, names the node `key` (a node under `at`
/// that another widget declares is not this one's).
fn declares(tree: &UiTree, at: UiNode, decl: &Decl, key: WidgetKey) -> bool {
    let mut path = Vec::new();
    let mut node = tree.find(key);
    while let Some(n) = node {
        if n == at {
            let mut d = decl;
            for k in path.iter().rev() {
                match d.children.iter().find(|c| c.local == *k) {
                    Some(c) => d = c,
                    None => return false,
                }
            }
            return true;
        }
        let Some(local) = tree.local_key(n) else {
            return false;
        };
        path.push(local);
        node = tree.parent(n);
    }
    false
}

impl Widgets {
    /// No widgets bound.
    #[must_use]
    pub fn new() -> Self {
        Self {
            nodes: BTreeMap::new(),
            open: Vec::new(),
            tips: BTreeMap::new(),
            tip: None,
            tip_host: None,
            tip_delay_ms: DEFAULT_TOOLTIP_DELAY_MS,
            pointer: [0.0; 2],
            links: BTreeMap::new(),
            drag: None,
            needs_layout: false,
            unplaced: false,
            last_press: None,
        }
    }

    /// Sets how long the pointer must rest before a tooltip shows.
    pub fn set_tooltip_delay(&mut self, ms: u64) {
        self.tip_delay_ms = ms;
    }

    /// The accessibility information of a bound node.
    #[must_use]
    pub fn access(&self, key: WidgetKey) -> Option<&Access> {
        self.nodes.get(&key).map(|n| &n.access)
    }

    /// The behaviour of a bound node.
    #[must_use]
    pub fn behavior(&self, key: WidgetKey) -> Option<&Behavior> {
        self.nodes.get(&key).map(|n| &n.behavior)
    }

    /// Whether the popup is open.
    #[must_use]
    pub fn is_open(&self, popup: WidgetKey) -> bool {
        self.open.iter().any(|o| o.popup == popup)
    }

    /// The open popups, outermost first.
    pub fn open_popups(&self) -> impl Iterator<Item = WidgetKey> + '_ {
        self.open.iter().map(|o| o.popup)
    }

    /// The tooltip showing now: the node it is for and its text key.
    #[must_use]
    pub fn tooltip(&self) -> Option<(WidgetKey, &str)> {
        let tip = self.tip.as_ref().filter(|t| t.shown)?;
        self.tips.get(&tip.target).map(|k| (tip.target, k.as_str()))
    }

    /// Whether a layout pass is due because a popup, tooltip or divider changed (cleared by the
    /// call).
    pub fn take_needs_layout(&mut self) -> bool {
        self.unplaced = false;
        std::mem::take(&mut self.needs_layout)
    }

    /// Whether a popup opened since the last [`Widgets::take_needs_layout`]: until the next
    /// layout a pointer event cannot find its items, so a host holds the events of the frame
    /// back until then.
    #[must_use]
    pub fn popup_unplaced(&self) -> bool {
        self.unplaced
    }

    /// The index of the selected tab of a strip (from its view state).
    #[must_use]
    pub fn selected_tab(&self, tree: &UiTree, strip: WidgetKey) -> Option<usize> {
        tree.view_state_by_key(strip).map(|s| s.selected as usize)
    }

    /// Makes a scroll bar follow a scroll node.
    pub fn attach_scroll(&mut self, bar: WidgetKey, scroll: WidgetKey) {
        self.links.insert(bar, scroll);
    }

    /// Forgets the nodes that went, once more are kept than the tree has: rows that come and go
    /// cost no more than a tree of rows. A node whose view state is kept may come back to it (the
    /// selected tab), so it stays.
    fn forget_gone(&mut self, tree: &UiTree) {
        let most = self.nodes.len().max(self.tips.len()).max(self.links.len());
        if most <= tree.len() {
            return;
        }
        let lives = |key: &WidgetKey| tree.find(*key).is_some();
        self.nodes
            .retain(|key, _| lives(key) || tree.view_state_by_key(*key).is_some());
        self.tips.retain(|key, _| lives(key));
        self.links.retain(|bar, _| lives(bar));
    }

    /// Binds a widget whose root is the node `at`: layout styles, router properties, behaviours,
    /// accessibility data and initial state are applied. Call it after each reconcile; the
    /// declaration is the model, so what the person changed since (a checked box) is set again
    /// from the declaration, except the selected tab, which lives in the view state. Bind
    /// before `CommandBridge::sync`, which sets the disabled flags of command nodes.
    ///
    /// # Errors
    /// An invalid layout style or a stale node.
    pub fn bind(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        at: UiNode,
        widget: &Widget,
        mut bridge: Option<&mut CommandBridge>,
    ) -> Result<(), LayoutInputError> {
        self.forget_gone(tree);
        let tip_shown = self.tip.as_ref().is_some_and(|t| t.shown);
        let mut strips = Vec::new();
        let mut entered = BTreeSet::new();
        for e in &widget.entries {
            let mut node = Some(at);
            for k in &e.path {
                node = node.and_then(|p| child_by_local(tree, p, *k));
            }
            let Some(node) = node else { continue };
            let Some(key) = tree.key(node) else { continue };
            entered.insert(key);
            if let Some(l) = &e.layout {
                let mut l = l.clone();
                // An open popup keeps the place `open_popup` gave it, a shown tooltip its own.
                if self.is_open(key) || (tip_shown && self.tip_host == Some(key)) {
                    if let Some(now) = tree.layout_style(node) {
                        l.position = now.position;
                    }
                }
                tree.set_layout_style(node, l)?;
            }
            // The declaration is the model: its props replace the old ones, and a node that no
            // longer declares a command loses it in the router and the bridge (L-ui-34).
            if let Some(p) = &e.props {
                router.set_props(key, p.clone());
            }
            match (&e.command, bridge.as_deref_mut()) {
                (Some((id, args)), Some(b)) => b.bind(router, key, id, args.clone()),
                (None, Some(b)) => {
                    if b.unbind(router, key) {
                        InputRouter::set_flag(tree, key, StateFlags::DISABLED, false);
                    }
                }
                _ => {}
            }
            if let Some(t) = &e.tooltip {
                self.tips.insert(key, t.clone());
            }
            if e.hidden && !self.is_open(key) {
                let host = matches!(e.behavior, Some(Behavior::TooltipHost));
                let _ = tree.set_visible(node, tip_shown && host);
            }
            let Some(access) = e.access.clone() else {
                continue;
            };
            // A checked menu item has its tick, not the fill of a selected row.
            let ticked = access.role == Role::MenuItemCheckbox;
            let on = access.selected == Some(true) || access.checked == Some(true) && !ticked;
            InputRouter::set_flag(tree, key, StateFlags::SELECTED, on);
            if access.disabled {
                InputRouter::set_flag(tree, key, StateFlags::DISABLED, true);
            } else if e.command.is_none() {
                InputRouter::set_flag(tree, key, StateFlags::DISABLED, false);
            }
            let behavior = e.behavior.clone().unwrap_or(Behavior::Static);
            let first = !self.nodes.contains_key(&key);
            let link = match &behavior {
                Behavior::MenuTitle { popup } => tree
                    .parent(node)
                    .and_then(|p| child_by_local(tree, p, *popup)),
                Behavior::MenuItem {
                    submenu: Some(sub), ..
                } => tree
                    .parent(node)
                    .and_then(|p| child_by_local(tree, p, *sub)),
                _ => None,
            }
            .and_then(|n| tree.key(n));
            match &behavior {
                Behavior::TabList { selected } => {
                    if first {
                        if let Some(vs) = tree.view_state(node) {
                            vs.selected = u32::try_from(*selected).unwrap_or(0);
                        }
                    }
                    strips.push(key);
                }
                Behavior::TooltipHost => self.tip_host = Some(key),
                _ => {}
            }
            self.nodes.insert(
                key,
                Node {
                    behavior,
                    access,
                    link,
                },
            );
        }
        // A node this declaration names without any entry declares no command either.
        if let Some(b) = bridge {
            let bound: Vec<WidgetKey> = b.bound_keys().collect();
            for key in bound {
                if !entered.contains(&key)
                    && declares(tree, at, &widget.decl, key)
                    && b.unbind(router, key)
                {
                    InputRouter::set_flag(tree, key, StateFlags::DISABLED, false);
                }
            }
        }
        for strip in strips {
            self.sync_tabs(tree, router, strip);
        }
        Ok(())
    }

    /// Sets the flags, tab stops and accessibility state of the tabs of a strip from its view
    /// state.
    pub(super) fn sync_tabs(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        strip: WidgetKey,
    ) {
        let Some(snode) = tree.find(strip) else {
            return;
        };
        let selected = tree
            .view_state_by_key(strip)
            .map_or(0, |s| s.selected as usize);
        let tabs: Vec<WidgetKey> = tree
            .children(snode)
            .filter_map(|c| tree.key(c))
            .filter(|k| matches!(self.nodes.get(k).map(|n| &n.behavior), Some(Behavior::Tab)))
            .collect();
        for (i, k) in tabs.iter().enumerate() {
            let on = i == selected;
            InputRouter::set_flag(tree, *k, StateFlags::SELECTED, on);
            if let Some(n) = self.nodes.get_mut(k) {
                n.access.selected = Some(on);
            }
            let props = router.props(*k).cloned().unwrap_or_default();
            router.set_props(*k, props.tab_index(if on { 0 } else { -1 }));
        }
    }

    /// Opens a popup next to an anchor rectangle (in surface coordinates): placed on `side` or
    /// the opposite side when it does not fit, shown, and a focus scope opens on it. `opener`
    /// is the node that gets its `expanded` state set. `false` when the popup does not exist or
    /// is already open.
    #[expect(
        clippy::too_many_arguments,
        reason = "the host passes the anchor, the side and the opener as they are; a parameter struct would only rename them"
    )]
    pub fn open_popup(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        popup: WidgetKey,
        anchor: Rect,
        side: Side,
        opener: Option<WidgetKey>,
        out: &mut Output,
    ) -> bool {
        let Some(node) = tree.find(popup) else {
            return false;
        };
        if self.is_open(popup) {
            return false;
        }
        Self::place_node(tree, node, anchor, side);
        let _ = tree.set_visible(node, true);
        if router
            .push_scope(tree, popup, None, &mut out.actions)
            .is_err()
        {
            let _ = tree.set_visible(node, false);
            return false;
        }
        if let Some(o) = opener {
            if let Some(n) = self.nodes.get_mut(&o) {
                n.access.expanded = Some(true);
            }
        }
        self.open.push(Open { popup, opener });
        self.needs_layout = true;
        self.unplaced = true;
        out.events.push(WidgetEvent::Opened(popup));
        true
    }

    /// Sizes a node from its style or its last rectangle, places it and gives it an absolute
    /// position relative to its parent.
    pub(super) fn place_node(tree: &mut UiTree, node: UiNode, anchor: Rect, side: Side) -> Rect {
        let style = tree.layout_style(node).cloned().unwrap_or_default();
        let prior = tree.layout_abs_rect(node).unwrap_or_default();
        let extent = [
            style.width.px(0).unwrap_or(prior.w),
            style.height.px(0).unwrap_or(prior.h),
        ];
        let surface = tree.layout_surface();
        let rect = place(anchor, extent, [surface.width, surface.height], side);
        let origin = tree
            .parent(node)
            .and_then(|p| tree.layout_abs_rect(p))
            .unwrap_or_default();
        let mut next = style;
        next.position = Position::Absolute(Edges {
            start: Len::Px(rect.x - origin.x),
            end: Len::Auto,
            top: Len::Px(rect.y - origin.y),
            bottom: Len::Auto,
        });
        let _ = tree.set_layout_style(node, next);
        rect
    }

    /// Closes the innermost popup and restores the focus it replaced. `false` when none is open.
    pub fn close_top(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        out: &mut Output,
    ) -> bool {
        let Some(o) = self.open.pop() else {
            return false;
        };
        if let Some(n) = tree.find(o.popup) {
            let _ = tree.set_visible(n, false);
        }
        router.pop_scope(tree, &mut out.actions);
        if let Some(n) = o.opener.and_then(|k| self.nodes.get_mut(&k)) {
            n.access.expanded = Some(false);
        }
        self.needs_layout = true;
        out.events.push(WidgetEvent::Closed(o.popup));
        true
    }

    /// Closes every open popup.
    pub fn close_all(&mut self, tree: &mut UiTree, router: &mut InputRouter, out: &mut Output) {
        while self.close_top(tree, router, out) {}
    }

    /// Sets the size and place of the thumb of every scroll bar from the scroll state of the
    /// node it follows. Run after the layout pass; a style that changed asks for another pass.
    pub fn sync_scroll(&mut self, tree: &mut UiTree) {
        let links: Vec<(WidgetKey, WidgetKey)> = self.links.iter().map(|(b, s)| (*b, *s)).collect();
        for (bar, scroll) in links {
            let (Some(bnode), Some(snode)) = (tree.find(bar), tree.find(scroll)) else {
                continue;
            };
            let Some(Behavior::ScrollBar { axis }) =
                self.nodes.get(&bar).map(|n| n.behavior.clone())
            else {
                continue;
            };
            let (Some(content), Some(view), Some(off)) = (
                tree.scroll_content(snode),
                tree.layout_rect(snode),
                tree.scroll_offset(snode),
            ) else {
                continue;
            };
            let (c, v, o) = match axis {
                Axis::Row => (content.w, view.w, off[0]),
                Axis::Column => (content.h, view.h, off[1]),
            };
            let thickness = tree.layout_style(bnode).map_or(8.0, |s| match axis {
                Axis::Column => s.width.px(0).unwrap_or(8.0),
                Axis::Row => s.height.px(0).unwrap_or(8.0),
            });
            let styles = thumb_layout(axis, c, v, o, thickness);
            let kids: Vec<UiNode> = tree.children(bnode).collect();
            for (k, s) in kids.into_iter().zip(styles) {
                if tree.layout_style(k) != Some(&s) {
                    let _ = tree.set_layout_style(k, s);
                    self.needs_layout = true;
                }
            }
            let max = (c - v).max(0.0);
            if let Some(n) = self.nodes.get_mut(&bar) {
                n.access.value = Some(if max > 0.0 { f64::from(o / max) } else { 0.0 });
            }
        }
    }
}
