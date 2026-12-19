//! The panel API the Studio is built with (module contract section 6): a [`Panel`] declares its
//! content as widgets and text fields, reacts to the events of its own nodes and to commands,
//! contributes commands with their presentation and publishes context keys. Panels never see
//! each other: they share only [`Shared`] (the project session, the selection, the strings and
//! the diagnostics) and talk through commands. [`PanelHost`] owns the panels and the dock
//! layout, finds which panel a node belongs to and routes events, field events and commands.

use std::collections::BTreeMap;

use atlas_command::CommandSpec;
use atlas_reflect::Value;
use atlas_ui::commands::{CommandBridge, Context};
use atlas_ui::containers::{DockLayout, DockTree};
use atlas_ui::layout::{LayoutStyle, Len};
use atlas_ui::widgets::{Widget, WidgetEvent, Widgets};
use atlas_ui::{Action, Decl, InputRouter, LocalKey, NodeKind, UiNode, UiTree, WidgetKey};
use atlas_ui_text::{FieldEvent, FieldSpec, TextBridge, TextFields};

use crate::look::{dock_look, header, rule, rule_style, CARD_EDGE, HEADER, RULE};
pub use crate::shared::{arg_text, Diagnostic, Shared};

/// A text field a panel declares: an id of the panel's choice, the path of names from the
/// panel's widget root to the `text_field` node, how it behaves and the model value.
#[derive(Clone, Debug)]
pub struct FieldDecl {
    /// The panel's name for the field.
    pub id: String,
    /// Names from the widget root (its own name first) to the field node.
    pub path: Vec<String>,
    /// How it behaves.
    pub spec: FieldSpec,
    /// The model value (replaced unless the field is being edited).
    pub value: String,
    /// Show the field as refused (the last edit was refused with a coded error).
    pub invalid: bool,
}

/// What a panel declares for one frame.
#[derive(Debug)]
pub struct PanelDecl {
    /// The content, under the panel's dock node.
    pub widget: Widget,
    /// Its text fields.
    pub fields: Vec<FieldDecl>,
    /// Scroll the node at these names under the widget root to this offset (logical pixels)
    /// once, after the next layout ([`PanelHost::apply_scrolls`]).
    pub scroll: Option<(Vec<String>, f32)>,
}

#[path = "panel_scroll.rs"]
mod scroll;

/// What a panel sees while it declares.
#[derive(Debug)]
pub struct PanelView<'a> {
    /// The document model.
    pub shared: &'a Shared,
    /// The tree of the previous frame.
    pub tree: &'a UiTree,
    /// The panel's content root in that tree, if it was shown.
    pub node: Option<UiNode>,
    /// The input clock.
    pub time_ms: u64,
    /// The text of the interface (what a panel measures with).
    pub text: &'a TextBridge,
}

/// What a panel may do while it reacts.
pub struct PanelCx<'a> {
    /// The document model.
    pub shared: &'a mut Shared,
    /// The tree (read only: the panel declares again instead of editing nodes).
    pub tree: &'a UiTree,
    /// The panel's content root, if shown.
    pub node: Option<UiNode>,
    /// The input clock.
    pub time_ms: u64,
    /// A context menu to open: the path of names under the panel's widget root and the point.
    pub open_menu: Option<(Vec<String>, [f32; 2])>,
    /// Give the focus to the field with this id after the next frame.
    pub focus_field: Option<String>,
    /// The text a field is given while it is typed in: its id and the text (the value a field
    /// declares waits for the end of the edit).
    pub set_field: Option<(String, String)>,
    /// Text to put on the clipboard (the shell writes it through the platform clipboard).
    pub copy: Option<String>,
}

impl std::fmt::Debug for PanelCx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PanelCx").finish_non_exhaustive()
    }
}

/// An event for a panel, from its own nodes only.
#[derive(Debug)]
pub enum PanelEvent<'a> {
    /// A router action whose target is inside the panel (a click, a key, a drag).
    Action(&'a Action),
    /// A widget event of one of its widgets.
    Widget(&'a WidgetEvent),
    /// One of its fields changed, committed or reverted.
    Field {
        /// The field id the panel declared.
        id: &'a str,
        /// What happened.
        event: &'a FieldEvent,
    },
}

/// What a drag inside a panel asks of the shell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dragging {
    /// Something goes on while the pointer rests (a wait, a scroll): the next frame declares.
    pub waits: bool,
    /// What is dragged cannot go where the pointer is: the pointer says so.
    pub refused: bool,
}

/// A panel of the Studio.
pub trait Panel {
    /// The stable slot id (`atlas.hierarchy`).
    fn id(&self) -> &'static str;

    /// The localisation key of the title.
    fn title_key(&self) -> &'static str;

    /// The commands it contributes, with their presentation (title, shortcut, category).
    fn commands(&self) -> Vec<CommandSpec> {
        Vec::new()
    }

    /// The commands the menu of its header lists, each with its tick if it has one: those that
    /// need no argument and nothing under the pointer. `None` lists every one it contributes.
    fn menu(&self, _shared: &Shared) -> Option<Vec<(&'static str, Option<bool>)>> {
        None
    }

    /// Context keys it publishes for `when` clauses.
    fn publish(&self, _shared: &Shared, _ctx: &mut Context) {}

    /// The content of this frame.
    fn declare(&mut self, view: &PanelView<'_>) -> PanelDecl;

    /// What a drag inside it asks of the shell; nothing when none is on its way.
    fn dragging(&self) -> Dragging {
        Dragging::default()
    }

    /// An event of one of its nodes.
    fn on_event(&mut self, cx: &mut PanelCx<'_>, event: &PanelEvent<'_>);

    /// A command it contributed, or a project command it takes over while focused (rename
    /// in place on `F2`). `true` when it handled it.
    fn on_command(&mut self, _cx: &mut PanelCx<'_>, _id: &str, _args: &Value) -> bool {
        false
    }

    /// The arguments a command run from a shortcut or a menu needs from this panel (the
    /// selected entity), when it is focused.
    fn command_args(&self, _shared: &Shared, _id: &str) -> Option<Value> {
        None
    }
}

/// The name of the content root under every panel's dock node.
pub const CONTENT: &str = "content";

/// Panels the built-in layout leaves closed: they open when they have something to show (the
/// Game panel on Play).
pub const ON_DEMAND: [&str; 1] = [crate::panels::game::ID]; // fixed: the panels opened by an action

#[path = "panel_dock.rs"]
mod dock;
pub(crate) use dock::{cut, label_width, ELLIPSIS};
#[path = "panel_drag.rs"]
pub mod drag;
#[path = "panel_layout.rs"]
pub mod layout;
#[path = "panel_menus.rs"]
pub mod menus;
use dock::{fit_tabs, tabs_of};

/// The panels of one window and their dock layout.
pub struct PanelHost {
    panels: Vec<Box<dyn Panel>>,
    dock: DockTree,
    layout: DockLayout,
    dormant: Vec<String>,
    focused: Option<usize>,
    decls: Vec<Option<PanelDecl>>,
    /// The strip on top of each shown panel.
    headers: Vec<Option<Widget>>,
    /// Content node key -> panel index, from the last configure.
    content: BTreeMap<WidgetKey, usize>,
    /// Field node key -> (panel index, field id).
    fields: BTreeMap<WidgetKey, (usize, String)>,
    fault: Option<String>,
    declared: u64,
    /// The panels declared since the last configure (binding is due).
    fresh: bool,
    /// The panel the header menu is for and which menu, and whether it opens after the next
    /// configure.
    menu_for: Option<(usize, menus::HeaderMenu)>,
    menu_due: bool,
    /// The last tab clicked and when (the first click of a double click).
    last_tab: Option<(&'static str, u64)>,
    /// The panel being dragged.
    drag: Option<drag::PanelDrag>,
    /// The size of the dock in the last frame, logical pixels.
    extent: [f32; 2],
    /// The layout the project gives, the text of a dock.
    project_layout: Option<String>,
    /// The layouts the person saved under a name for this project.
    named: Vec<crate::layouts::Named>,
}

impl std::fmt::Debug for PanelHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PanelHost")
            .field("panels", &self.ids())
            .field("dormant", &self.dormant)
            .finish_non_exhaustive()
    }
}

impl PanelHost {
    /// A host with these panels in the built-in layout.
    #[must_use]
    pub fn new(panels: Vec<Box<dyn Panel>>) -> Self {
        let ids: Vec<&str> = panels.iter().map(|p| p.id()).collect();
        let dock = Self::builtin_layout(&ids);
        let n = panels.len();
        Self {
            panels,
            dock,
            layout: DockLayout {
                divider: crate::look::PANEL_GAP,
                inset: CARD_EDGE,
                min_pane: crate::look::PANE_MIN[0],
                min_height: crate::look::PANE_MIN[1],
            },
            dormant: Vec::new(),
            focused: None,
            decls: (0..n).map(|_| None).collect(),
            headers: (0..n).map(|_| None).collect(),
            content: BTreeMap::new(),
            fields: BTreeMap::new(),
            fault: None,
            declared: 0,
            fresh: false,
            menu_for: None,
            menu_due: false,
            last_tab: None,
            drag: None,
            extent: dock::REFERENCE,
            project_layout: None,
            named: Vec::new(),
        }
    }

    /// Panel declarations made since the host was created (an idle frame makes none).
    #[must_use]
    pub fn declared(&self) -> u64 {
        self.declared
    }

    /// The declaration nodes the host keeps after a frame (the tree went to the interface host;
    /// what stays is only what binding needs).
    #[cfg(test)]
    pub(crate) fn kept_decl_nodes(&self) -> usize {
        fn count(d: &Decl) -> usize {
            1 + d.children.iter().map(count).sum::<usize>()
        }
        let decls = self.decls.iter().flatten().map(|d| &d.widget.decl);
        let strips = self.headers.iter().flatten().map(|w| &w.decl);
        decls.chain(strips).map(|d| count(d) - 1).sum()
    }

    /// The slot ids of the panels, in host order.
    #[must_use]
    pub fn ids(&self) -> Vec<&'static str> {
        self.panels.iter().map(|p| p.id()).collect()
    }

    /// The panels (to collect their commands).
    pub fn panels(&self) -> impl Iterator<Item = &dyn Panel> {
        self.panels.iter().map(AsRef::as_ref)
    }

    /// The dock layout.
    #[must_use]
    pub fn dock(&self) -> &DockTree {
        &self.dock
    }

    /// Panel ids of a loaded layout that no panel of this host has (kept for later).
    #[must_use]
    pub fn dormant(&self) -> &[String] {
        &self.dormant
    }

    /// The last problem met while laying the panels out (a bug), if any.
    #[must_use]
    pub fn fault(&self) -> Option<&str> {
        self.fault.as_deref()
    }

    /// The focused panel's id.
    #[must_use]
    pub fn focused(&self) -> Option<&'static str> {
        self.focused.map(|i| self.panels[i].id())
    }

    /// Makes a panel the focused one.
    pub fn focus(&mut self, id: &str) {
        if let Some(i) = self.panels.iter().position(|p| p.id() == id) {
            self.focused = Some(i);
        }
    }

    /// Publishes `panel.focused` and every panel's own keys.
    pub fn publish(&self, shared: &Shared, ctx: &mut Context) {
        match self.focused() {
            Some(id) => ctx.set_str("panel.focused", id),
            None => ctx.remove("panel.focused"),
        }
        for p in &self.panels {
            p.publish(shared, ctx);
        }
    }

    fn panel_node(tree: &UiTree, dock_root: Option<UiNode>, id: &str) -> Option<UiNode> {
        let want = LocalKey::named(id);
        let mut stack: Vec<UiNode> = dock_root.into_iter().collect();
        while let Some(n) = stack.pop() {
            match tree.kind(n) {
                Some(NodeKind::Split | NodeKind::TabGroup) => stack.extend(tree.children(n)),
                Some(NodeKind::Panel) if tree.local_key(n) == Some(want) => return Some(n),
                _ => {}
            }
        }
        None
    }

    fn content_node(tree: &UiTree, dock_root: Option<UiNode>, id: &str) -> Option<UiNode> {
        let panel = Self::panel_node(tree, dock_root, id)?;
        tree.children(panel)
            .find(|c| tree.local_key(*c) == Some(LocalKey::named(CONTENT)))
    }

    /// The layout the project gives (reset goes back to it), if any.
    pub fn set_project_layout(&mut self, text: Option<String>) {
        self.project_layout = text;
    }

    /// The layouts the person saved under a name.
    #[must_use]
    pub fn named(&self) -> &[crate::layouts::Named] {
        &self.named
    }

    /// The layouts the person saved under a name, to change them.
    pub fn named_mut(&mut self) -> &mut Vec<crate::layouts::Named> {
        &mut self.named
    }

    /// The dock declaration with every shown panel's content, under a node named `name`;
    /// `None` when no panel is shown. `dock_root` is that node in the previous frame; `text`
    /// measures the tabs.
    pub fn declare(
        &mut self,
        shared: &Shared,
        tree: &UiTree,
        dock_root: Option<UiNode>,
        time_ms: u64,
        name: &str,
        text: &TextBridge,
    ) -> Option<Decl> {
        if let Some(r) = dock_root.and_then(|d| tree.layout_abs_rect(d)) {
            if r.w > 0.0 && r.h > 0.0 {
                self.extent = [r.w, r.h];
            }
        }
        let mut root = self.dock.decl(name)?;
        let theme = *tree.style_context().theme();
        dock_look(&mut root, &theme);
        let more = shared.text("panel.more", &[]);
        let overflow = shared.text("panel.tabs", &[]);
        let titles: BTreeMap<&'static str, &'static str> = self
            .panels
            .iter()
            .map(|p| (p.id(), p.title_key()))
            .collect();
        for (i, panel) in self.panels.iter_mut().enumerate() {
            let id = panel.id();
            if !self.dock.contains(id) {
                self.decls[i] = None;
                self.headers[i] = None;
                continue;
            }
            let view = PanelView {
                shared,
                tree,
                node: Self::content_node(tree, dock_root, id),
                time_ms,
                text,
            };
            let mut decl = panel.declare(&view);
            self.declared += 1;
            decl.widget.decl.local = LocalKey::named(CONTENT);
            // The card draws the panel's surface: its plain layout nodes draw none of their own.
            crate::look::plain_surfaces(&mut decl.widget.decl, &theme);
            // The tabs that fit the stack as the last frame laid it out (a frame that changes it
            // declares once more).
            let width = Self::panel_node(tree, dock_root, id)
                .and_then(|slot| tree.layout_abs_rect(tree.parent(slot)?))
                .map(|card| card.w - 2.0 * CARD_EDGE);
            let all = tabs_of(&self.dock, &titles, shared, id);
            let (tabs, folded) = fit_tabs(all, width, text, tree);
            let mut strip = header(&tabs, folded.then_some(overflow.as_str()), &more, &theme);
            if let Some(slot) = find_mut(&mut root, id) {
                // The declarations move into the dock; the widgets keep what binding needs.
                let placeholder = || Decl::named(CONTENT, NodeKind::Container);
                slot.children = vec![
                    std::mem::replace(&mut strip.decl, placeholder()),
                    rule(&theme),
                    std::mem::replace(&mut decl.widget.decl, placeholder()),
                ];
            }
            self.headers[i] = Some(strip);
            self.decls[i] = Some(decl);
        }
        self.fresh = true;
        Some(root)
    }

    /// After the reconcile: the dock styles, every panel's widgets bound at its content node,
    /// its fields declared, and the node maps for routing.
    #[expect(
        clippy::too_many_arguments,
        reason = "the surface's parts are passed as they are; a struct would only rename them"
    )]
    pub fn configure(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        widgets: &mut Widgets,
        bridge: &mut CommandBridge,
        fields: &mut TextFields,
        text: &TextBridge,
        dock_root: Option<UiNode>,
    ) {
        // Nothing was declared since the last binding: the tree still holds it.
        if !std::mem::take(&mut self.fresh) {
            return;
        }
        self.content.clear();
        let mut live = BTreeMap::new();
        if let Some(root) = dock_root {
            if let Err(e) = self.dock.apply_at(tree, root, &self.layout) {
                self.fault = Some(e.to_string());
            }
            shrinkable(tree, root);
            self.bind_dividers(tree, router, widgets, root);
        }
        for (i, panel) in self.panels.iter().enumerate() {
            let Some(decl) = &self.decls[i] else { continue };
            let Some(node) = Self::content_node(tree, dock_root, panel.id()) else {
                continue;
            };
            if let (Some(strip), Some(slot)) = (
                &self.headers[i],
                Self::panel_node(tree, dock_root, panel.id()),
            ) {
                if let Some(h) = path_from(tree, slot, &[HEADER.to_owned()]) {
                    if let Err(e) = widgets.bind(tree, router, h, strip, Some(&mut *bridge)) {
                        self.fault = Some(e.to_string());
                    }
                }
                if let Some(r) = path_from(tree, slot, &[RULE.to_owned()]) {
                    if tree.layout_style(r) != Some(&rule_style()) {
                        let _ = tree.set_layout_style(r, rule_style());
                    }
                }
            }
            if let Some(key) = tree.key(node) {
                self.content.insert(key, i);
            }
            if let Err(e) = widgets.bind(tree, router, node, &decl.widget, Some(bridge)) {
                self.fault = Some(e.to_string());
            }
            // The content fills its panel and may be smaller than what it holds (it scrolls).
            let mut style = tree
                .layout_style(node)
                .cloned()
                .unwrap_or_else(LayoutStyle::column);
            style.grow = 1.0;
            style.min_height = Len::Px(0.0);
            style.min_width = Len::Px(0.0);
            let _ = tree.set_layout_style(node, style);
            for f in &decl.fields {
                let Some(field) = path_from(tree, node, &f.path[1..]) else {
                    continue;
                };
                let Some(key) = tree.key(field) else { continue };
                fields.declare(text, key, f.spec, &f.value);
                live.insert(key, (i, f.id.clone()));
            }
        }
        for gone in self.fields.keys().filter(|k| !live.contains_key(k)) {
            fields.remove(*gone);
        }
        self.fields = live;
    }

    /// The fields declared invalid this frame (to show the error state after the field system
    /// wrote its own).
    #[must_use]
    pub fn invalid_fields(&self) -> Vec<WidgetKey> {
        let mut out = Vec::new();
        for (key, (i, id)) in &self.fields {
            let invalid = self.decls[*i]
                .as_ref()
                .and_then(|d| d.fields.iter().find(|f| f.id == *id))
                .is_some_and(|f| f.invalid);
            if invalid {
                out.push(*key);
            }
        }
        out
    }

    /// The field node key of a panel's field id.
    #[must_use]
    pub fn field_key(&self, panel: &str, id: &str) -> Option<WidgetKey> {
        let index = self.panels.iter().position(|p| p.id() == panel)?;
        self.fields
            .iter()
            .find(|(_, (i, f))| *i == index && f == id)
            .map(|(k, _)| *k)
    }

    /// The panel that holds the node with this key, if any.
    #[must_use]
    pub fn owner(&self, tree: &UiTree, key: WidgetKey) -> Option<usize> {
        let mut node = tree.find(key);
        while let Some(n) = node {
            if let Some(i) = tree.key(n).and_then(|k| self.content.get(&k)) {
                return Some(*i);
            }
            node = tree.parent(n);
        }
        None
    }

    fn cx<'a>(
        shared: &'a mut Shared,
        tree: &'a UiTree,
        node: Option<UiNode>,
        time_ms: u64,
    ) -> PanelCx<'a> {
        PanelCx {
            shared,
            tree,
            node,
            time_ms,
            open_menu: None,
            focus_field: None,
            set_field: None,
            copy: None,
        }
    }

    fn node_of(&self, tree: &UiTree, index: usize) -> Option<UiNode> {
        self.content
            .iter()
            .find(|(_, i)| **i == index)
            .and_then(|(k, _)| tree.find(*k))
    }

    /// Hands an event to panel `index`; what it asked the shell to do.
    pub fn deliver(
        &mut self,
        index: usize,
        shared: &mut Shared,
        tree: &UiTree,
        time_ms: u64,
        event: &PanelEvent<'_>,
    ) -> Requests {
        let node = self.node_of(tree, index);
        let Some(panel) = self.panels.get_mut(index) else {
            return Requests::default();
        };
        let mut cx = Self::cx(shared, tree, node, time_ms);
        panel.on_event(&mut cx, event);
        Requests {
            panel: index,
            open_menu: cx.open_menu,
            focus_field: cx.focus_field,
            set_field: cx.set_field,
            copy: cx.copy,
        }
    }

    /// Routes a field event to the panel that declared the field.
    pub fn field_event(
        &mut self,
        shared: &mut Shared,
        tree: &UiTree,
        time_ms: u64,
        event: &FieldEvent,
    ) -> Option<Requests> {
        let node = match event {
            FieldEvent::Changed { node, .. }
            | FieldEvent::Committed { node, .. }
            | FieldEvent::Reverted { node, .. } => *node,
        };
        let (index, id) = self.fields.get(&node).cloned()?;
        Some(self.deliver(
            index,
            shared,
            tree,
            time_ms,
            &PanelEvent::Field { id: &id, event },
        ))
    }

    /// Offers a command to the focused panel, then to every other panel; `true` when one took
    /// it.
    pub fn command(
        &mut self,
        shared: &mut Shared,
        tree: &UiTree,
        time_ms: u64,
        id: &str,
        args: &Value,
    ) -> Option<Requests> {
        let order: Vec<usize> = self
            .focused
            .into_iter()
            .chain((0..self.panels.len()).filter(|i| Some(*i) != self.focused))
            .collect();
        for i in order {
            let node = self.node_of(tree, i);
            let mut cx = Self::cx(shared, tree, node, time_ms);
            if self.panels[i].on_command(&mut cx, id, args) {
                return Some(Requests {
                    panel: i,
                    open_menu: cx.open_menu,
                    focus_field: cx.focus_field,
                    set_field: cx.set_field,
                    copy: cx.copy,
                });
            }
        }
        None
    }

    /// What the drags inside the shown panels ask of the shell.
    #[must_use]
    pub fn dragging(&self) -> Dragging {
        let mut all = Dragging::default();
        for (panel, decl) in self.panels.iter().zip(&self.decls) {
            let one = panel.dragging();
            all.waits |= one.waits && decl.is_some();
            all.refused |= one.refused && decl.is_some();
        }
        all
    }

    /// The arguments the focused panel gives a command that came with none.
    #[must_use]
    pub fn command_args(&self, shared: &Shared, id: &str) -> Option<Value> {
        let i = self.focused?;
        self.panels[i].command_args(shared, id)
    }
}

/// What a panel asked the shell for while it reacted.
#[derive(Debug, Default)]
pub struct Requests {
    /// The panel that asked.
    pub panel: usize,
    /// A menu to open: names under the panel's widget root and the point.
    pub open_menu: Option<(Vec<String>, [f32; 2])>,
    /// A field to focus.
    pub focus_field: Option<String>,
    /// A field and the text it is given.
    pub set_field: Option<(String, String)>,
    /// Text to put on the clipboard.
    pub copy: Option<String>,
}

/// Lets the stacks and panels of the dock be smaller than their content (a flex item's
/// automatic minimum is its content), so a long list scrolls inside its panel.
fn shrinkable(tree: &mut UiTree, root: UiNode) {
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        let kind = tree.kind(n);
        if matches!(
            kind,
            Some(NodeKind::Split | NodeKind::TabGroup | NodeKind::Panel)
        ) {
            if let Some(mut style) = tree.layout_style(n).cloned() {
                // The minimum of a pane along its split is the dock's and stays.
                let auto = style.min_height == Len::Auto || style.min_width == Len::Auto;
                if auto {
                    for min in [&mut style.min_height, &mut style.min_width] {
                        if *min == Len::Auto {
                            *min = Len::Px(0.0);
                        }
                    }
                    let _ = tree.set_layout_style(n, style);
                }
            }
        }
        if matches!(kind, Some(NodeKind::Split | NodeKind::TabGroup)) {
            stack.extend(tree.children(n));
        }
    }
}

fn find_mut<'a>(decl: &'a mut Decl, name: &str) -> Option<&'a mut Decl> {
    if decl.local == LocalKey::named(name) && decl.kind == NodeKind::Panel {
        return Some(decl);
    }
    decl.children.iter_mut().find_map(|c| find_mut(c, name))
}

/// The node at a path of names under `from`.
#[must_use]
pub fn path_from(tree: &UiTree, from: UiNode, path: &[String]) -> Option<UiNode> {
    let mut node = from;
    for name in path {
        let want = LocalKey::named(name);
        node = tree
            .children(node)
            .find(|c| tree.local_key(*c) == Some(want))?;
    }
    Some(node)
}
