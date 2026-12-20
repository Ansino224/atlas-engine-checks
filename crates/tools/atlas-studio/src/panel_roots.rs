//! The declaration roots of the panels (UIA-1): each shown panel is two, the strip on its top and
//! its content, declared again only when something they read changed (`atlas_ui_host::roots`).
//! The dock around them belongs to the shell's own root: which panels are shown, and where, is
//! the whole declaration's.

use std::collections::BTreeMap;

use atlas_ui::commands::CommandBridge;
use atlas_ui::containers::DockTree;
use atlas_ui::layout::{LayoutStyle, Len};
use atlas_ui::paint::Stamp;
use atlas_ui::widgets::{Widget, Widgets};
use atlas_ui::{Decl, InputRouter, LocalKey, NodeKind, UiNode, UiTree, WidgetKey};
use atlas_ui_host::{Input, Model, Root, Watched};
use atlas_ui_style::Theme;
use atlas_ui_text::{TextBridge, TextFields};

use super::dock::{fit_tabs, tabs_of};
use super::{path_from, shrinkable, Panel, PanelDecl, PanelHost, PanelView, Shared, CONTENT};
use crate::look::{dock_look, header, plain_surfaces, rule, rule_style, CARD_EDGE, HEADER, RULE};

/// The key of the dock node of a panel, wherever the dock has it.
fn slot_key(id: &str) -> WidgetKey {
    WidgetKey::anchored(LocalKey::named(id), NodeKind::Panel)
}

/// What a declaration reads besides the model.
#[derive(Clone, Copy)]
pub(crate) struct Around<'a> {
    /// The tree of the last frame.
    pub tree: &'a UiTree,
    /// The input clock.
    pub time_ms: u64,
    /// The text of the interface.
    pub text: &'a TextBridge,
}

/// A panel and its roots. A panel taken to be changed is declared again: what it keeps to itself
/// is in no cell.
pub(super) struct Held {
    id: &'static str,
    pub(super) title_key: &'static str,
    panel: Watched<Box<dyn Panel>>,
    content: Root,
    header: Root,
    /// What its marks read, and the marks ([`Panel::marks`]) with the canvas they are drawn in.
    layer: Root,
    marks: (Option<UiNode>, Vec<Stamp>),
}

impl Held {
    pub(super) fn new(panel: Box<dyn Panel>) -> Self {
        Self {
            id: panel.id(),
            title_key: panel.title_key(),
            panel: Watched::new(panel),
            content: Root::default(),
            header: Root::default(),
            layer: Root::default(),
            marks: (None, Vec::new()),
        }
    }

    pub(super) fn panel(&self) -> &dyn Panel {
        &**self.panel
    }

    pub(super) fn id(&self) -> &'static str {
        self.id
    }

    /// Has the panel react to something: it is declared again unless its face says that nothing
    /// of its own shows otherwise.
    pub(super) fn react<R>(&mut self, work: impl FnOnce(&mut dyn Panel) -> R) -> R {
        let before = self.panel.face();
        let (result, same) = self.panel.change_if(
            |p| {
                let result = work(&mut **p);
                (result, before.is_some() && p.face() == before)
            },
            |(_, same)| !same,
        );
        if !same {
            self.content.mark();
        }
        self.layer.mark();
        result
    }

    /// Draws its marks again: over the layout of this frame.
    fn draw_marks(&mut self, shared: &Shared, tree: &mut UiTree, at: (u64, &TextBridge)) {
        let (panel, slot, path) = (&self.panel, slot_key(self.id), self.panel.layer());
        let (time_ms, text) = at;
        let marks = self.layer.declare(shared, tree, time_ms, |seen| {
            let slot = seen.find(slot);
            let node = slot.and_then(|s| seen.at(s, &[CONTENT]));
            let canvas = node.and_then(|n| seen.at(n, path));
            let view = PanelView {
                shared,
                tree: seen,
                node,
                text,
            };
            (canvas, panel.marks(&view))
        });
        if marks != self.marks {
            self.marks = marks;
            if let Some(canvas) = self.marks.0 {
                // The canvas was found in this tree.
                let _ = tree.mark_paint(canvas);
            }
        }
    }

    fn declare_content(&mut self, shared: &Shared, at: Around<'_>) -> PanelDecl {
        let (panel, slot) = (&mut self.panel, slot_key(self.id));
        self.content.declare(shared, at.tree, at.time_ms, |seen| {
            let slot = seen.find(slot);
            let view = PanelView {
                shared,
                tree: seen,
                node: slot.and_then(|s| seen.at(s, &[CONTENT])),
                text: at.text,
            };
            // What it remembers of its own declaration is no change of it.
            let mut decl = panel.change_if(|p| p.declare(&view), |_| false);
            decl.widget.decl.local = LocalKey::named(CONTENT);
            // The card draws the panel's surface: its plain layout nodes draw none of their own.
            plain_surfaces(&mut decl.widget.decl, seen.style_context().theme());
            decl
        })
    }

    fn declare_header(
        &mut self,
        dock: &DockTree,
        titles: &BTreeMap<&str, &str>,
        shared: &Shared,
        at: Around<'_>,
    ) -> Widget {
        let id = self.id;
        self.header.declare(shared, at.tree, at.time_ms, |seen| {
            // The tabs that fit the stack as the last frame laid it out.
            let card = seen.find(slot_key(id)).and_then(|slot| seen.parent(slot));
            let width = card
                .and_then(|card| seen.size(card))
                .map(|[w, _]| w - 2.0 * CARD_EDGE);
            let all = tabs_of(dock, titles, shared, id);
            let (tabs, folded) = fit_tabs(all, width, at.text, seen);
            let overflow = shared.text("panel.tabs", &[]);
            let more = shared.text("panel.more", &[]);
            let theme = seen.style_context().theme();
            header(&tabs, folded.then_some(overflow.as_str()), &more, theme)
        })
    }
}

/// What the next configure binds.
#[derive(Debug, Default)]
pub(super) struct Due {
    /// The whole dock was declared.
    whole: bool,
    /// A divider moved: the dock's styles follow it.
    pub(super) sizes: bool,
    /// The panels whose strip, or content, was declared.
    headers: Vec<usize>,
    contents: Vec<usize>,
}

/// What the declarations outside the panels read of them: every panel (its menu), the layout.
impl Model for PanelHost {
    fn inputs(&self, each: &mut dyn FnMut(&dyn Input)) {
        let Self {
            panels,
            dock,
            dormant,
            focused,
            menu_for,
            drag,
            project_layout,
            named,
            // What the panels gave, and the maps of it: the interface is made of it.
            decls: _,
            headers: _,
            content: _,
            fields: _,
            fault: _,
            declared: _,
            due: _,
            // Read when something happens, never by a declaration.
            layout: _,
            menu_due: _,
            last_tab: _,
            extent: _,
        } = self;
        for held in panels {
            each(&held.panel);
        }
        each(dock);
        each(dormant);
        each(focused);
        each(menu_for);
        each(drag);
        each(project_layout);
        each(named);
    }
}

impl PanelHost {
    /// The dock with its slots empty, under a node named `name`; `None` when no panel is shown.
    #[must_use]
    pub(crate) fn frame(&self, name: &str, theme: &Theme) -> Option<Decl> {
        let mut root = self.dock.decl(name)?;
        dock_look(&mut root, theme);
        Some(root)
    }

    /// The id and the localisation key of the title of every panel, in host order. They never
    /// change: whoever shows them is not declared again with the panel.
    pub fn titles(&self) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
        self.panels.iter().map(|p| (p.id, p.title_key))
    }

    /// Declares every shown panel in its slot of `dock` ([`PanelHost::frame`]).
    pub(crate) fn declare(&mut self, shared: &Shared, dock: Option<&mut Decl>, at: Around<'_>) {
        let titles = self.titles().collect();
        self.due = Due {
            whole: true,
            ..Due::default()
        };
        let mut dock = dock;
        for (i, held) in self.panels.iter_mut().enumerate() {
            let id = held.id;
            let slot = dock
                .as_mut()
                .filter(|_| self.dock.contains(id))
                .and_then(|d| find_mut(d, id));
            let Some(slot) = slot else {
                self.decls[i] = None;
                self.headers[i] = None;
                continue;
            };
            let mut strip = held.declare_header(&self.dock, &titles, shared, at);
            let mut decl = held.declare_content(shared, at);
            self.declared += 1;
            slot.children = vec![
                take_decl(&mut strip),
                rule(at.tree.style_context().theme()),
                take_decl(&mut decl.widget),
            ];
            self.headers[i] = Some(strip);
            self.decls[i] = Some(decl);
            self.due.headers.push(i);
            self.due.contents.push(i);
        }
    }

    /// Adds to `parts` the strips and contents of the shown panels that are stale; `false` when
    /// one is not in the tree yet (the whole is declared then).
    pub(crate) fn declare_stale(
        &mut self,
        shared: &Shared,
        at: Around<'_>,
        parts: &mut Vec<(WidgetKey, Decl)>,
    ) -> bool {
        let titles = self.titles().collect();
        for (i, held) in self.panels.iter_mut().enumerate() {
            if self.decls[i].is_none() {
                continue;
            }
            let slot = slot_key(held.id);
            let key = |decl: &Decl| slot.child(decl.local, decl.kind);
            if held.header.stale(shared, at.tree) {
                let mut strip = held.declare_header(&self.dock, &titles, shared, at);
                parts.push((key(&strip.decl), take_decl(&mut strip)));
                self.headers[i] = Some(strip);
                self.due.headers.push(i);
            }
            if held.content.stale(shared, at.tree) {
                let mut decl = held.declare_content(shared, at);
                self.declared += 1;
                parts.push((key(&decl.widget.decl), take_decl(&mut decl.widget)));
                self.decls[i] = Some(decl);
                self.due.contents.push(i);
            }
        }
        parts.iter().all(|(key, _)| at.tree.find(*key).is_some())
    }

    /// Whether a shown panel waits for a frame ([`Root::stale`]; with `clock` false
    /// [`Root::unsettled`], of its marks too).
    #[must_use]
    pub(crate) fn stale(&self, shared: &Shared, tree: &UiTree, clock: bool) -> bool {
        let shown = self.panels.iter().zip(&self.decls);
        shown.filter(|(_, d)| d.is_some()).any(|(held, _)| {
            let mut roots = [&held.header, &held.content].into_iter();
            let marks = !clock && !held.panel.layer().is_empty();
            (marks && held.layer.unsettled(shared, tree))
                || roots.any(|r| {
                    if clock {
                        r.stale(shared, tree)
                    } else {
                        r.unsettled(shared, tree)
                    }
                })
        })
    }

    /// Before the layout: the nodes of the shown panels that move by themselves.
    pub(crate) fn turn(&self, shared: &Shared, tree: &mut UiTree) {
        for (held, decl) in self.panels.iter().zip(&self.decls) {
            let slot = tree.find(slot_key(held.id)).filter(|_| decl.is_some());
            if let Some(node) = slot.and_then(|s| path_from(tree, s, &[CONTENT.to_owned()])) {
                held.panel.turn(shared, tree, node);
            }
        }
    }

    /// After the layout: the marks of the shown panels that are stale, or with `all` every one.
    pub(crate) fn draw_marks(
        &mut self,
        shared: &Shared,
        tree: &mut UiTree,
        at: (u64, &TextBridge),
        all: bool,
    ) {
        for (held, decl) in self.panels.iter_mut().zip(&self.decls) {
            let has = decl.is_some() && !held.panel.layer().is_empty();
            if has && (all || held.layer.stale(shared, tree)) {
                held.draw_marks(shared, tree, at);
            }
        }
    }

    /// The mark `name` of any panel.
    #[cfg(test)]
    pub(crate) fn mark(&self, name: &str) -> Option<&Stamp> {
        let name = LocalKey::named(name);
        let mut all = self.panels.iter().flat_map(|p| &p.marks.1);
        all.find(|m| m.name == name)
    }

    /// The marks drawn in a canvas.
    #[must_use]
    pub fn stamps(&self, canvas: UiNode) -> &[Stamp] {
        let held = self.panels.iter().find(|p| p.marks.0 == Some(canvas));
        held.map_or(&[], |p| &p.marks.1)
    }

    /// The panel and the part of it (`header` or `content`) that a part of a frame report is.
    #[must_use]
    pub fn part_of(&self, key: WidgetKey) -> Option<(&'static str, &'static str)> {
        let held = self.panels.iter().enumerate();
        held.flat_map(|(i, p)| {
            let strip = self.headers[i].as_ref().map(|w| (HEADER, w.decl.kind));
            let content = (self.decls[i].as_ref()).map(|d| (CONTENT, d.widget.decl.kind));
            let parts = [strip, content].into_iter().flatten();
            parts.map(|(name, kind)| (p.id, name, kind))
        })
        .find(|(id, name, kind)| slot_key(id).child(LocalKey::named(name), *kind) == key)
        .map(|(id, name, _)| (id, name))
    }

    /// After the reconcile: the dock styles, the widgets of what was declared bound at their
    /// nodes, their fields declared, and the node maps for routing.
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
        if let Some(r) = dock_root.and_then(|d| tree.layout_abs_rect(d)) {
            if r.w > 0.0 && r.h > 0.0 {
                self.extent = [r.w, r.h];
            }
        }
        let due = std::mem::take(&mut self.due);
        if let Some(root) = dock_root.filter(|_| due.whole || due.sizes) {
            if let Err(e) = self.dock.apply_at(tree, root, &self.layout) {
                self.fault = Some(e.to_string());
            }
            shrinkable(tree, root);
            self.bind_dividers(tree, router, widgets, root);
        }
        for &i in &due.headers {
            let slot = self.panels.get(i).and_then(|p| tree.find(slot_key(p.id())));
            let (Some(strip), Some(slot)) = (&self.headers[i], slot) else {
                continue;
            };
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
        if due.whole {
            self.content.clear();
        }
        // The fields of the panels that were not declared stay as they are.
        let kept = |i: usize| !due.whole && !due.contents.contains(&i);
        let mut live: BTreeMap<_, _> = self.fields.clone();
        live.retain(|_, (i, _)| kept(*i));
        for &i in &due.contents {
            let slot = self.panels.get(i).and_then(|p| tree.find(slot_key(p.id())));
            let node = slot.and_then(|s| path_from(tree, s, &[CONTENT.to_owned()]));
            let (Some(decl), Some(node)) = (&self.decls[i], node) else {
                continue;
            };
            if let Some(key) = tree.key(node) {
                self.content.insert(key, i);
            }
            if let Err(e) = widgets.bind(tree, router, node, &decl.widget, Some(&mut *bridge)) {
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
}

/// Takes the declaration of a widget for the dock; the widget keeps what binding needs.
pub(crate) fn take_decl(widget: &mut Widget) -> Decl {
    let kept = Decl::named(CONTENT, widget.decl.kind);
    std::mem::replace(&mut widget.decl, kept)
}

fn find_mut<'a>(decl: &'a mut Decl, name: &str) -> Option<&'a mut Decl> {
    if decl.local == LocalKey::named(name) && decl.kind == NodeKind::Panel {
        return Some(decl);
    }
    decl.children.iter_mut().find_map(|c| find_mut(c, name))
}
