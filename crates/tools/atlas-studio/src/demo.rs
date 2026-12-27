//! The demo panel: three docked panes (a virtual list, a title with a counter button, two
//! buttons), a draggable divider, Tab navigation and two keys (theme, language). Plain node
//! kinds and style states only: `Split`, `TabGroup`, `Panel`, `List`, `Label`, `Button` and
//! `Container` (the dividers).

use atlas_ui::containers::{
    DockLayout, DockSide, DockTarget, DockTree, ListSource, SplitSpec, VirtualList, Window,
};
use atlas_ui::input::{Dispatch, EventKind, HitMode, Key, Modifiers};
use atlas_ui::layout::{Align, Axis, Container, Edges, LayoutStyle, Len};
use atlas_ui::{Action, Decl, LocalKey, NodeKind, NodeProps, UiNode, UiTree, WidgetKey};
use atlas_ui_host::{Ui, UiApp, View};
use atlas_ui_style::Component;

use crate::session::ThemeChoice;
use crate::strings::{Lang, Strings};

/// The key of the list panel.
pub const LIST: &str = "list";
/// The key of the list node.
pub const ROWS: &str = "rows";
/// The key of the counter button.
pub const ADD: &str = "add";
/// The key of the theme button.
pub const THEME: &str = "theme";
/// The key of the language button.
pub const LANG: &str = "lang";
/// The key of the first divider.
pub const DIVIDER_0: &str = "d0";
/// The key of the second divider.
pub const DIVIDER_1: &str = "d1";

const ROW_COUNT: usize = 500; // fixed: the size of the demo list
const ROW_HEIGHT: f32 = 24.0; // fixed: the height of a demo row in logical pixels
const OVERSCAN: usize = 4; // fixed: rows declared beyond the viewport on each side
const PAD: f32 = 12.0; // fixed: the padding and gap of the demo panels

const CMD_ADD: &str = "demo.add"; // fixed: command ids of the demo buttons
const CMD_THEME: &str = "demo.theme"; // fixed: command ids of the demo buttons
const CMD_LANG: &str = "demo.lang"; // fixed: command ids of the demo buttons

struct Rows;

impl ListSource for Rows {
    fn item_count(&self) -> usize {
        ROW_COUNT
    }
    fn key(&self, index: usize) -> LocalKey {
        LocalKey::from_id(index as u64)
    }
    fn item_extent(&self, _index: usize) -> f32 {
        ROW_HEIGHT
    }
    fn fixed_extent(&self) -> Option<f32> {
        Some(ROW_HEIGHT)
    }
}

/// The node at a path of local key names from the root of the tree.
#[must_use]
pub fn node_at(tree: &UiTree, path: &[&str]) -> Option<UiNode> {
    let mut node = tree.root()?;
    if tree.local_key(node)? != LocalKey::named(path.first()?) {
        return None;
    }
    for name in &path[1..] {
        node = tree
            .children(node)
            .find(|c| tree.local_key(*c) == Some(LocalKey::named(name)))?;
    }
    Some(node)
}

fn find_mut<'a>(decl: &'a mut Decl, name: &str) -> Option<&'a mut Decl> {
    if decl.local == LocalKey::named(name) {
        return Some(decl);
    }
    decl.children.iter_mut().find_map(|c| find_mut(c, name))
}

fn edit(tree: &mut UiTree, node: Option<UiNode>, f: impl FnOnce(&mut LayoutStyle)) -> Option<()> {
    let node = node?;
    let mut style = tree.layout_style(node).cloned()?;
    f(&mut style);
    tree.set_layout_style(node, style).ok()
}

fn panel_style(style: &mut LayoutStyle, pad: f32) {
    style.padding = Edges::all(Len::Px(pad));
    style.min_height = Len::Px(0.0);
    if let Container::Stack(s) = &mut style.container {
        s.gap = Len::Px(pad);
        s.align = if pad > 0.0 {
            Align::Start
        } else {
            Align::Stretch
        };
    }
}

/// The demo app.
pub struct DemoApp {
    lang: Lang,
    theme: ThemeChoice,
    strings: Option<Strings>,
    counter: u32,
    dock: DockTree,
    layout: DockLayout,
    list: VirtualList,
    window: Window,
    dividers: [Option<WidgetKey>; 2],
    drag_last: f32,
    fault: Option<String>,
}

impl DemoApp {
    /// The demo in this language and theme.
    #[must_use]
    pub fn new(lang: Lang, theme: ThemeChoice) -> Self {
        let mut dock = DockTree::new();
        let mut fault = None;
        let mut build = |panel, target, side| {
            if let Err(e) = dock.dock(panel, target, side) {
                fault = Some(e.to_string());
            }
        };
        build("list", DockTarget::Root, DockSide::Center);
        build("main", DockTarget::Panel("list"), DockSide::Right);
        build("side", DockTarget::Panel("main"), DockSide::Right);
        if let Err(e) = dock.set_weights(&[], &[1.0, 2.0, 1.0]) {
            fault = Some(e.to_string());
        }
        let mut list = VirtualList::new(OVERSCAN);
        list.reset(&Rows);
        Self {
            lang,
            theme,
            strings: Strings::new().ok(),
            counter: 0,
            dock,
            layout: DockLayout::default(),
            list,
            window: Window::default(),
            dividers: [None; 2],
            drag_last: 0.0,
            fault,
        }
    }

    /// The language.
    #[must_use]
    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// The theme.
    #[must_use]
    pub fn theme(&self) -> ThemeChoice {
        self.theme
    }

    /// The counter.
    #[must_use]
    pub fn counter(&self) -> u32 {
        self.counter
    }

    /// The last problem the demo met while building its layout (a bug), if any.
    #[must_use]
    pub fn fault(&self) -> Option<&str> {
        self.fault.as_deref()
    }

    fn text(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.strings
            .as_ref()
            .map_or_else(|| key.to_owned(), |s| s.get(self.lang, key, args))
    }

    fn spec(&self) -> SplitSpec {
        SplitSpec {
            axis: Axis::Row,
            divider: self.layout.divider,
            min: vec![self.layout.min_pane; 3],
        }
    }

    fn toggle_theme(&mut self, ui: &mut Ui<'_>) {
        self.theme = self.theme.other();
        ui.tree.set_theme(self.theme.theme());
    }

    fn drag(&mut self, ui: &mut Ui<'_>, d: &Dispatch) {
        let Some(index) = self.dividers.iter().position(|k| *k == Some(d.target)) else {
            return;
        };
        match &d.event {
            EventKind::DragStart { origin } => self.drag_last = origin[0],
            EventKind::DragMove { position, .. } => {
                let delta = position[0] - self.drag_last;
                self.drag_last = position[0];
                if let Some(root) = ui.tree.root() {
                    match ui.tree.resize_divider(root, &self.spec(), index, delta) {
                        Ok(weights) => {
                            if let Err(e) = self.dock.set_weights(&[], &weights) {
                                self.fault = Some(e.to_string());
                            }
                        }
                        Err(e) => self.fault = Some(e.to_string()),
                    }
                }
            }
            _ => {}
        }
    }
}

impl UiApp for DemoApp {
    fn declare(&mut self, view: &View<'_>) -> Decl {
        let offset = node_at(view.tree, &["dock", "p0", LIST, ROWS])
            .and_then(|n| view.tree.scroll_offset(n))
            .map_or(0.0, |o| o[1]);
        self.window = self.list.window(offset, view.size[1], &[]);
        let mut root = self
            .dock
            .decl("dock")
            .unwrap_or_else(|| Decl::named("dock", NodeKind::Split));
        for pane in ["p0", "p1", "p2"] {
            if let Some(d) = find_mut(&mut root, pane) {
                d.component = Some(Component::Panel);
            }
        }
        for divider in [DIVIDER_0, DIVIDER_1] {
            if let Some(d) = find_mut(&mut root, divider) {
                d.component = Some(Component::Splitter);
            }
        }
        if let Some(list) = find_mut(&mut root, LIST) {
            let rows = self.list.decl(
                Decl::named(ROWS, NodeKind::List),
                &Rows,
                &self.window,
                |i| {
                    let n = (i + 1).to_string();
                    Decl::named("row", NodeKind::Label).text(self.text("row", &[("n", &n)]))
                },
            );
            list.children.push(rows);
        }
        if let Some(main) = find_mut(&mut root, "main") {
            let count = self.counter.to_string();
            main.children.extend([
                Decl::named("title", NodeKind::Label).text(self.text("title", &[])),
                Decl::named(ADD, NodeKind::Button).text(self.text("add", &[])),
                Decl::named("count", NodeKind::Label)
                    .text(self.text("count", &[("count", &count)])),
            ]);
        }
        if let Some(side) = find_mut(&mut root, "side") {
            let theme = match self.theme {
                ThemeChoice::Dark => "theme.dark",
                ThemeChoice::Light => "theme.light",
            };
            side.children.extend([
                Decl::named(THEME, NodeKind::Button).text(self.text(theme, &[])),
                Decl::named(LANG, NodeKind::Button).text(self.text("lang", &[])),
            ]);
        }
        root
    }

    fn configure(&mut self, ui: &mut Ui<'_>) {
        if let Err(e) = self.dock.apply(ui.tree, &self.layout) {
            self.fault = Some(e.to_string());
        }
        let at = |tree: &UiTree, path: &[&str]| node_at(tree, path);
        for (path, pad) in [
            (["dock", "p0", LIST], 0.0),
            (["dock", "p1", "main"], PAD),
            (["dock", "p2", "side"], PAD),
        ] {
            let node = at(ui.tree, &path);
            edit(ui.tree, node, |s| panel_style(s, pad));
        }
        for pane in ["p0", "p1", "p2"] {
            let node = at(ui.tree, &["dock", pane]);
            edit(ui.tree, node, |s| s.min_height = Len::Px(0.0));
        }
        let rows = at(ui.tree, &["dock", "p0", LIST, ROWS]);
        edit(ui.tree, rows, |s| {
            s.grow = 1.0;
            s.basis = Len::Px(0.0);
            s.min_height = Len::Px(0.0);
        });
        for path in [
            ["dock", "p1", "main", "title"],
            ["dock", "p1", "main", "count"],
        ] {
            let node = at(ui.tree, &path);
            edit(ui.tree, node, |s| {
                *s = LayoutStyle::for_kind(NodeKind::Label);
                s.align_self = Some(Align::Start);
            });
        }
        for (path, command) in [
            (["dock", "p1", "main", ADD], CMD_ADD),
            (["dock", "p2", "side", THEME], CMD_THEME),
            (["dock", "p2", "side", LANG], CMD_LANG),
        ] {
            let node = at(ui.tree, &path);
            edit(ui.tree, node, |s| {
                *s = LayoutStyle::for_kind(NodeKind::Button);
                s.align_self = Some(Align::Start);
            });
            if let Some(key) = node.and_then(|n| ui.tree.key(n)) {
                ui.router.set_props(key, NodeProps::new().command(command));
            }
        }
        for (i, name) in [DIVIDER_0, DIVIDER_1].into_iter().enumerate() {
            self.dividers[i] = at(ui.tree, &["dock", name]).and_then(|n| ui.tree.key(n));
            if let Some(key) = self.dividers[i] {
                ui.router
                    .set_props(key, NodeProps::new().hit(HitMode::Solid).capture_on_press());
            }
        }
        if let Some(list) = rows {
            let kids: Vec<UiNode> = ui.tree.children(list).collect();
            for kid in kids {
                edit(ui.tree, Some(kid), |s| {
                    let height = s.height;
                    *s = LayoutStyle::for_kind(NodeKind::Label);
                    s.height = height;
                });
            }
            if let Err(e) = self.list.style_children(ui.tree, list, &self.window) {
                self.fault = Some(e.to_string());
            }
        }
    }

    fn on_action(&mut self, ui: &mut Ui<'_>, action: &Action) {
        match action {
            Action::Command(id) => match id.as_str() {
                CMD_ADD => self.counter += 1,
                CMD_THEME => self.toggle_theme(ui),
                CMD_LANG => self.lang = self.lang.other(),
                _ => {}
            },
            Action::Event(d) => match &d.event {
                EventKind::Key(k)
                    if k.pressed && !k.repeat && k.modifiers.contains(Modifiers::CTRL) =>
                {
                    match k.key {
                        Key::Char('t') => self.toggle_theme(ui),
                        Key::Char('l') => self.lang = self.lang.other(),
                        _ => {}
                    }
                }
                _ => self.drag(ui, d),
            },
            _ => {}
        }
    }
}
