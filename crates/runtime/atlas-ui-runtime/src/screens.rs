//! The screens of the game interface as declaration roots ([`Root`], UIA-1): a frame declares the
//! shown screens something they read changed in, and the lists whose window of rows moved, each on
//! its own; the rest of the tree is not visited. The whole is put together only when the screens
//! that are shown change or the documents do, from the declarations each screen keeps.

use atlas_scene::view_name;
use atlas_ui::{Decl, LocalKey, NodeKind, StyleOverrides, WidgetKey};
use atlas_ui_host::{Root, View};
use atlas_ui_style::{ColorRole, Component};

use crate::cells::Cells;
use crate::document::{Element, ElementKind};
use crate::list_view::{Ctx, Lists};
use crate::model::BoundValue;
use crate::view::{join_key, node_kind, root_key, GameApp, CLEAR};

/// A screen: its root and, while it is shown, its declaration as last made, with the windows of
/// its lists as they are in the tree.
#[derive(Debug, Default)]
pub(crate) struct ScreenRoot {
    pub(crate) root: Root,
    pub(crate) decl: Option<Decl>,
}

/// Overrides that draw nothing (the root and the screen containers).
fn clear() -> StyleOverrides {
    StyleOverrides {
        bg: Some(CLEAR),
        border: Some(CLEAR),
        ..StyleOverrides::NONE
    }
}

/// The node of the screen called `name`.
pub(crate) fn screen_key(name: &str) -> WidgetKey {
    root_key().child(LocalKey::named(name), NodeKind::Container)
}

/// What a declaration is made with.
pub(crate) struct Declare<'a> {
    pub(crate) cells: &'a Cells,
    pub(crate) lists: &'a mut Lists,
    pub(crate) view: &'a View<'a>,
}

impl Declare<'_> {
    /// The overrides of an element of the screen at `screen`: its colours, and the text size of
    /// a label or a button (its own, else its theme's).
    pub(crate) fn overrides(&self, screen: usize, e: &Element) -> StyleOverrides {
        let mut o = StyleOverrides::NONE;
        match e.kind {
            ElementKind::Label => {
                let text = || self.cells.theme.color(ColorRole::Text);
                o.fg = Some(e.color.unwrap_or_else(text));
            }
            ElementKind::Image => {
                o.bg = Some(CLEAR);
                o.border = Some(CLEAR);
            }
            ElementKind::Panel
            | ElementKind::Button
            | ElementKind::Bar
            | ElementKind::List
            | ElementKind::Scroll => o.bg = e.color,
        }
        if matches!(e.kind, ElementKind::Label | ElementKind::Button) {
            let size = || self.cells.document(screen)?.theme.size;
            o.font_size = e.size.or_else(size);
        }
        o
    }

    /// The declaration of the element `e` at the joined key path `path` (inside a row: relative
    /// to the row), node `key`.
    pub(crate) fn decl(&mut self, ctx: Ctx<'_>, e: &Element, path: &str, key: WidgetKey) -> Decl {
        if e.kind == ElementKind::List {
            return self.list_decl(ctx.screen(), e, path, key);
        }
        let text = match (e.kind, ctx.value(self.cells, path)) {
            (ElementKind::Label | ElementKind::Button, Some(BoundValue::Text(t))) => t.clone(),
            (ElementKind::Label | ElementKind::Button, _) => e.text.clone(),
            _ => String::new(),
        };
        let mut d = Decl::named(&e.key, node_kind(e.kind)).text(text);
        if e.kind == ElementKind::Bar {
            let accent = || self.cells.theme.color(ColorRole::Accent);
            let fill = StyleOverrides {
                bg: Some(e.color.unwrap_or_else(accent)),
                ..StyleOverrides::NONE
            };
            d = d
                .component(Component::ProgressBar)
                .child(Decl::named("fill", NodeKind::Panel).overrides(fill));
        } else {
            d = d.overrides(self.overrides(ctx.screen(), e));
        }
        if e.image.as_deref().is_some_and(|n| view_name(n).is_some()) {
            d = d.see_through();
        }
        for c in &e.children {
            let child = key.child(LocalKey::named(&c.key), node_kind(c.kind));
            let decl = self.decl(ctx, c, &join_key(path, &c.key), child);
            d.children.push(decl);
        }
        d
    }

    /// The declaration of the screen at `index`.
    fn screen(&mut self, index: usize) -> Decl {
        let cells = self.cells;
        let Some(doc) = cells.document(index) else {
            return Decl::named("", NodeKind::Container);
        };
        let key = screen_key(&doc.name);
        let mut d = Decl::named(&doc.name, NodeKind::Container).overrides(clear());
        for e in &doc.elements {
            let child = key.child(LocalKey::named(&e.key), node_kind(e.kind));
            let decl = self.decl(Ctx::Screen(index), e, &e.key, child);
            d.children.push(decl);
        }
        d
    }
}

impl GameApp {
    /// The parts of this frame: the shown screens something changed in, then the lists of the
    /// others whose window of rows moved.
    pub(crate) fn parts(&mut self, view: &View<'_>) -> Vec<(WidgetKey, Decl)> {
        let mut parts = Vec::new();
        for (i, screen) in self.screens.iter_mut().enumerate() {
            let cells = &self.cells;
            if !cells.shown(i) || !screen.root.stale(cells, view.tree) {
                continue;
            }
            let lists = &mut self.lists;
            let decl = screen.root.declare(cells, view.tree, view.time_ms, |_| {
                Declare { cells, lists, view }.screen(i)
            });
            // What it reads of the layout, the windows of its lists, is compared by itself.
            screen.root.settle();
            screen.decl = Some(decl.clone());
            self.rebuilt.push(i);
            self.reported.push(i);
            parts.extend(cells.document(i).map(|d| (screen_key(&d.name), decl)));
        }
        self.list_parts(view, &mut parts);
        parts
    }

    /// The declaration of the whole: the screens that are shown, in path order. Only those that
    /// are new or changed are declared; a hidden one keeps nothing.
    pub(crate) fn whole(&mut self, view: &View<'_>) -> Decl {
        let cells = &self.cells;
        let hidden: Vec<usize> = self.root.declare(cells, view.tree, view.time_ms, |_| {
            (0..cells.count()).filter(|i| !cells.shown(*i)).collect()
        });
        self.root.settle();
        for i in hidden {
            // Its nodes go with the reconcile; showing it again declares it anew.
            self.forget(i);
        }
        // Each part ends in what its screen keeps.
        self.parts(view);
        let mut root = Decl::named("root", NodeKind::Panel).overrides(clear());
        root.children = self.screens.iter().filter_map(|s| s.decl.clone()).collect();
        root
    }

    /// Forgets what is kept of the screen at `index`.
    fn forget(&mut self, index: usize) {
        if let Some(screen) = self.screens.get_mut(index) {
            *screen = ScreenRoot::default();
        }
        self.image_nodes.retain(|_, (s, _)| *s != index);
        self.lists.forget(Some(index));
    }

    /// Forgets what is kept of every screen: the documents or the pictures are others, or a
    /// declaration was refused and the tree is not what the roots say. The next frame declares
    /// the whole.
    pub(crate) fn forget_all(&mut self) {
        self.screens.clear();
        self.screens
            .resize_with(self.cells.count(), ScreenRoot::default);
        self.rebuilt.clear();
        self.image_nodes.clear();
        self.lists.forget(None);
        self.root.mark();
        self.configure_root = true;
    }
}
