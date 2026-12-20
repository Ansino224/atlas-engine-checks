//! The frame side of the game interface: [`GameUiView`] draws a [`UiState`] with the runtime the
//! Studio uses (`atlas-ui-host`: reconcile, style, layout, the software painter) and turns the
//! clicks of a frame into commands for the next tick. The window size decides the scale (the
//! smaller of the two ratios to the reference size), the document's safe area keeps the
//! corners clear, and a frame draws an image whose empty parts are transparent, to lay over the
//! 3D view.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use atlas_core::{AtlasError, Result};
use atlas_platform::{ButtonState, InputState, MouseButton, PlatformEvent};
use atlas_scene::view_name;
use atlas_text::test_font::TestFontSpec;
use atlas_text::{default_font, FontSystem, TextStyle, DEFAULT_FONT_FAMILY, DEFAULT_FONT_LICENCE};
use atlas_ui::layout::{Anchor, Container, Edges, LayoutStyle, Len, PhysRect, Position};
use atlas_ui::paint::{Filter, Fit, ImageRef, Surface};
use atlas_ui::{Action, Decl, LocalKey, NodeKind, NodeProps, StyleOverrides, UiNode, WidgetKey};
use atlas_ui_host::{HostConfig, Ui, UiApp, UiHost, View};
use atlas_ui_style::{ColorRole, Component, Rgba, Theme};
use atlas_ui_text::TextBridge;

use crate::document::{row_command, Element, ElementKind};
use crate::focus::{self, UiNav};
use crate::images::{Shown, UiImages};
use crate::list_view::{self, Ctx, ListSlot, RowRef};
use crate::model::{BoundValue, UiState};
use crate::theme::GameTheme;

#[path = "view_shown.rs"]
mod shown;
pub use shown::ShownView;

/// The family of the built-in placeholder font.
const PLACEHOLDER_FAMILY: &str = "Atlas Test"; // fixed: the family the test font builder writes
/// The base text size of the interface, in reference pixels.
const TEXT_SIZE: f32 = 10.0; // fixed: the size the bridge starts from; nodes take their style's
/// The far edge of a picture in the painter's 16.16 coordinates.
const UV_ONE: u32 = 1 << 16; // fixed: 1.0 in 16.16 fixed point
const CLEAR: Rgba = Rgba {
    r: 0,
    g: 0,
    b: 0,
    a: 0,
}; // fixed: a surface that shows the view under it

/// A text system with the built-in placeholder font (deterministic, the same on every machine;
/// its glyphs are boxes and triangles).
///
/// # Errors
/// The font does not load (a bug of `atlas-text`).
pub fn test_text() -> Result<TextBridge> {
    let mut fonts = FontSystem::new();
    fonts.add_font_bytes(TestFontSpec::default().build(), "CC0-1.0")?;
    Ok(TextBridge::new(
        fonts,
        TextStyle::new(&[PLACEHOLDER_FAMILY], TEXT_SIZE),
    ))
}

/// A text system with the bundled default font (Noto Sans, Latin and Latin-1): what a project
/// whose theme names no font draws with.
///
/// # Errors
/// The font does not load (a bug of `atlas-text`).
pub fn default_text() -> Result<TextBridge> {
    let mut fonts = FontSystem::new();
    fonts.add_font_bytes(default_font(), DEFAULT_FONT_LICENCE)?;
    Ok(TextBridge::new(
        fonts,
        TextStyle::new(&[DEFAULT_FONT_FAMILY], TEXT_SIZE),
    ))
}

/// The text system of a run: the project's font file `font` (its theme's) when there is one,
/// else the bundled default font.
///
/// # Errors
/// The project's font does not load (not a font, too large).
pub fn text_for(font: Option<Vec<u8>>) -> Result<TextBridge> {
    match font {
        Some(bytes) => text_with_font(bytes),
        None => default_text(),
    }
}

/// A text system with the font file `bytes` of the project.
///
/// # Errors
/// The font does not load (not a font, too large).
pub fn text_with_font(bytes: Vec<u8>) -> Result<TextBridge> {
    let mut fonts = FontSystem::new();
    fonts.add_font_bytes(bytes, "project")?;
    let family = fonts
        .manifest()
        .entries
        .first()
        .map(|e| e.family.clone())
        .ok_or_else(|| AtlasError::InvalidArgument("the font file has no face".to_owned()))?;
    Ok(TextBridge::new(
        fonts,
        TextStyle::new(&[&family], TEXT_SIZE),
    ))
}

/// The pointer events of a frame of the window's input: a move when the pointer moved, the
/// left button's press and release. `last` keeps the pointer position between frames.
#[must_use]
pub fn pointer_events(input: &InputState, last: &mut Option<(f64, f64)>) -> Vec<PlatformEvent> {
    let mut out = Vec::new();
    let at = input.mouse_position();
    if *last != Some(at) {
        out.push(PlatformEvent::MouseMove { x: at.0, y: at.1 });
        *last = Some(at);
    }
    for (pressed, state) in [
        (
            input.mouse_just_pressed(MouseButton::Left),
            ButtonState::Pressed,
        ),
        (
            input.mouse_just_released(MouseButton::Left),
            ButtonState::Released,
        ),
    ] {
        if pressed {
            out.push(PlatformEvent::MouseButton {
                button: MouseButton::Left,
                state,
            });
        }
    }
    out
}

/// What a frame did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiFrame {
    /// The commands of the buttons clicked in this frame, in order: an input action's name, or
    /// `ui:` and an event's name. The run takes them at its next tick.
    pub clicks: Vec<String>,
    /// The rectangles repainted, in physical pixels.
    pub damage: Vec<PhysRect>,
    /// The frame could not be built; the message.
    pub error: Option<String>,
    /// The screens (indices in path order) whose declaration was built again in this frame;
    /// the others were kept as they were.
    pub declared: Vec<usize>,
    /// The list rows whose declaration was built again in this frame (a row that did not
    /// change keeps its declaration).
    pub rows: usize,
}

pub(crate) fn root_key() -> WidgetKey {
    WidgetKey::root(LocalKey::named("root"), NodeKind::Panel)
}

pub(crate) fn node_kind(kind: ElementKind) -> NodeKind {
    match kind {
        ElementKind::Panel | ElementKind::Bar => NodeKind::Panel,
        ElementKind::Label => NodeKind::Label,
        ElementKind::Image => NodeKind::Image,
        ElementKind::Button => NodeKind::Button,
        ElementKind::List => NodeKind::List,
        ElementKind::Scroll => NodeKind::Scroll,
    }
}

/// `key` under the joined key path `prefix` (`""` for the top).
pub(crate) fn join_key(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_owned()
    } else {
        format!("{prefix}/{key}")
    }
}

fn px(v: Option<f32>) -> Len {
    v.map_or(Len::Auto, Len::Px)
}

/// The layout of an element.
fn layout_of(e: &Element) -> LayoutStyle {
    let l = &e.layout;
    let mut s = match e.kind {
        ElementKind::Panel | ElementKind::Scroll if l.row => LayoutStyle::row(),
        ElementKind::Panel | ElementKind::Scroll | ElementKind::List => LayoutStyle::column(),
        ElementKind::Bar => LayoutStyle::row(),
        k => LayoutStyle::for_kind(node_kind(k)),
    };
    s.width = px(l.width);
    s.height = px(l.height);
    s.grow = l.grow;
    if l.width.is_some() || l.height.is_some() {
        // A size the document gives is kept, never shrunk to fit.
        s.shrink = 0.0;
    }
    if let Container::Stack(stack) = &mut s.container {
        stack.gap = Len::Px(l.gap);
    }
    if matches!(e.kind, ElementKind::Panel | ElementKind::Scroll) {
        s.padding = Edges::all(Len::Px(l.padding));
    }
    if let Some(a) = l.anchor {
        s.position = Position::Anchor(Anchor {
            start: px(a.left),
            end: px(a.right),
            top: px(a.top),
            bottom: px(a.bottom),
            pivot: [0.0, 0.0],
        });
    }
    s
}

/// The declaration of one screen as last built, and the stamp of the state it was built from.
pub(crate) struct Declared {
    stamp: u64,
    pub(crate) decl: Decl,
}

/// The application of the host: declares the shown screens of the state, lays them out and
/// collects the commands of clicks. Each screen's declaration is kept and rebuilt only when its
/// stamp moved (one of its values changed) or that is shown again; only rebuilt screens are
/// configured. A list whose window of rows moved is declared again on its own.
pub(crate) struct GameApp {
    pub(crate) state: UiState,
    /// The state the tree holds; `None` forces a full declaration (a new theme or pictures).
    declared: Option<UiState>,
    /// Per screen, its last declaration.
    pub(crate) screens: Vec<Option<Declared>>,
    /// Screens declared again, to configure.
    rebuilt: Vec<usize>,
    /// Screens declared again in this frame, for [`UiFrame::declared`].
    reported: Vec<usize>,
    /// The root's own layout is set again (the first frame after a full declaration).
    configure_root: bool,
    theme: Theme,
    images: UiImages,
    /// What each image node shows, with the screen it belongs to.
    pub(crate) image_nodes: BTreeMap<UiNode, (usize, Shown)>,
    clicks: Vec<String>,
    /// The focus moves of the next frame, in order.
    nav: Vec<UiNav>,
    /// The screens whose focus scope is open, bottom first.
    modals: Vec<WidgetKey>,
    /// The declared lists by node.
    pub(crate) lists: BTreeMap<WidgetKey, ListSlot>,
    /// The declared list rows by node.
    pub(crate) rows: BTreeMap<WidgetKey, RowRef>,
    /// List rows declared again since the last frame report.
    pub(crate) rows_built: usize,
    /// Lists declared on their own, to configure, and the rows that are new in a list since its
    /// last declaration.
    pub(crate) parts: Vec<WidgetKey>,
    pub(crate) new_rows: BTreeSet<WidgetKey>,
    /// The row that holds focus, and the one under a drag.
    pub(crate) focus_row: Option<WidgetKey>,
    pub(crate) drag_row: Option<WidgetKey>,
    /// The node a drag scrolls and the pointer's last position.
    pub(crate) drag: Option<(WidgetKey, [f32; 2])>,
}

impl GameApp {
    /// The overrides of an element of the screen at `screen`: its colours, and the text size of
    /// a label or a button (its own, else its theme's).
    pub(crate) fn overrides(&self, screen: usize, e: &Element) -> StyleOverrides {
        let mut o = StyleOverrides::NONE;
        match e.kind {
            ElementKind::Label => {
                o.fg = Some(e.color.unwrap_or_else(|| self.theme.color(ColorRole::Text)));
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
            o.font_size = e.size.or_else(|| {
                let screen = self.state.screens().get(screen)?;
                screen.document.theme.size
            });
        }
        o
    }

    /// The declaration of the element `e` at the joined key path `path` (inside a row: relative
    /// to the row), node `key`.
    pub(crate) fn decl(
        &mut self,
        view: &View<'_>,
        ctx: Ctx<'_>,
        e: &Element,
        path: &str,
        key: WidgetKey,
    ) -> Decl {
        if e.kind == ElementKind::List {
            return self.list_decl(view, ctx.screen(), e, path, key);
        }
        let state = self.state.clone();
        let text = match (e.kind, list_view::value(&state, ctx, path)) {
            (ElementKind::Label, Some(BoundValue::Text(t))) => t.clone(),
            (ElementKind::Label | ElementKind::Button, _) => e.text.clone(),
            _ => String::new(),
        };
        let mut d = Decl::named(&e.key, node_kind(e.kind)).text(text);
        if e.kind == ElementKind::Bar {
            let fill = StyleOverrides {
                bg: Some(
                    e.color
                        .unwrap_or_else(|| self.theme.color(ColorRole::Accent)),
                ),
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
            let decl = self.decl(view, ctx, c, &join_key(path, &c.key), child);
            d.children.push(decl);
        }
        d
    }

    /// Lays out the elements `list` under the node `parent` (at the joined key path `path`).
    fn configure_list(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: Ctx<'_>,
        list: &[Element],
        parent: WidgetKey,
        path: &str,
        in_scroll: bool,
    ) {
        for e in list {
            let key = parent.child(LocalKey::named(&e.key), node_kind(e.kind));
            self.configure_element(ui, ctx, e, key, &join_key(path, &e.key), in_scroll);
        }
    }

    /// Lays out the element `e` (node `key`) and what it holds, and gives a button its command
    /// (in a list row, the command names the row).
    pub(crate) fn configure_element(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: Ctx<'_>,
        e: &Element,
        key: WidgetKey,
        path: &str,
        in_scroll: bool,
    ) {
        let Some(node) = ui.tree.find(key) else {
            return;
        };
        let state = self.state.clone();
        let mut style = layout_of(e);
        if in_scroll {
            // The content of a scroll keeps its size; the scroll shows a part of it.
            style.shrink = 0.0;
        }
        if matches!(e.kind, ElementKind::Label | ElementKind::Button) {
            // The host gives a text its padding; setting another would touch the node each time.
            if let Some(old) = ui.tree.layout_style(node) {
                style.padding = old.padding;
            }
        }
        // A refused style keeps the default: the document's lengths were checked at load.
        let _ = ui.tree.set_layout_style(node, style);
        if e.press.is_some() || e.focusable.is_some() {
            let mut props = NodeProps::new();
            if let Some(press) = &e.press {
                props = props.command(match ctx.row_key(&state) {
                    Some(row) => row_command(&press.command(), row),
                    None => press.command(),
                });
            }
            if let Some(focusable) = e.focusable {
                props = props.focusable(focusable);
            }
            ui.router.set_props(key, props);
        }
        if let Some(shown) = e.image.as_deref().and_then(|n| self.images.shown(n)) {
            self.image_nodes.insert(node, (ctx.screen(), shown));
        }
        if e.kind == ElementKind::Bar {
            let fraction = match list_view::value(&state, ctx, path) {
                Some(BoundValue::Fraction(f)) => *f,
                _ => 0.0,
            };
            let fill = key.child(LocalKey::named("fill"), NodeKind::Panel);
            if let Some(fill) = ui.tree.find(fill) {
                let style = LayoutStyle::column().sized(Len::Pct(fraction), Len::Pct(1.0));
                let _ = ui.tree.set_layout_style(fill, style);
            }
        }
        if e.kind == ElementKind::List {
            self.configure_rows(ui, ctx.screen(), e, key, path, false);
        } else {
            let scroll = e.kind == ElementKind::Scroll;
            self.configure_list(ui, ctx, &e.children, key, path, scroll);
        }
    }

    /// The declaration of the shown screens: a screen whose stamp did not move since its last
    /// declaration is copied from it, the others are built again (and configured this frame).
    fn build(&mut self, view: &View<'_>) -> Decl {
        let fresh = self
            .declared
            .as_ref()
            .is_none_or(|d| !d.same_screens(&self.state));
        if fresh {
            self.screens.clear();
            self.image_nodes.clear();
            self.forget_lists(None);
            self.configure_root = true;
        }
        let count = self.state.screens().len();
        self.screens.resize_with(count, || None);
        let mut children = Vec::new();
        for i in 0..count {
            if !self.state.visible_at(i) {
                // Its nodes go with the reconcile; showing it again declares it anew.
                self.screens[i] = None;
                self.image_nodes.retain(|_, (s, _)| *s != i);
                self.forget_lists(Some(i));
                continue;
            }
            let stamp = self.state.stamp(i);
            let kept = self.screens[i].take().filter(|d| d.stamp == stamp);
            let decl = if let Some(d) = kept {
                d.decl
            } else {
                self.rebuilt.push(i);
                self.reported.push(i);
                self.screen_decl(view, i)
            };
            children.push(decl.clone());
            self.screens[i] = Some(Declared { stamp, decl });
        }
        self.declared = Some(self.state.clone());
        let mut root = Decl::named("root", NodeKind::Panel).overrides(clear());
        root.children = children;
        root
    }

    /// The declaration of the screen at `index`.
    fn screen_decl(&mut self, view: &View<'_>, index: usize) -> Decl {
        let state = self.state.clone();
        let Some(s) = state.screens().get(index) else {
            return Decl::named("", NodeKind::Container);
        };
        let key = root_key().child(LocalKey::named(&s.document.name), NodeKind::Container);
        let mut d = Decl::named(&s.document.name, NodeKind::Container).overrides(clear());
        for e in &s.document.elements {
            let child = key.child(LocalKey::named(&e.key), node_kind(e.kind));
            let decl = self.decl(view, Ctx::Screen(index), e, &e.key, child);
            d.children.push(decl);
        }
        d
    }
}

/// Overrides that draw nothing (the root and the screen containers).
fn clear() -> StyleOverrides {
    StyleOverrides {
        bg: Some(CLEAR),
        border: Some(CLEAR),
        ..StyleOverrides::NONE
    }
}

impl UiApp for GameApp {
    fn declare(&mut self, view: &View<'_>) -> Decl {
        self.declared = None;
        self.build(view)
    }

    fn declare_if_changed(&mut self, view: &View<'_>) -> Option<Decl> {
        let same = self
            .declared
            .as_ref()
            .is_some_and(|d| d.shares(&self.state));
        if same {
            return None;
        }
        self.drop_moved(view);
        Some(self.build(view))
    }

    fn declare_parts(&mut self, view: &View<'_>) -> Vec<(WidgetKey, Decl)> {
        self.list_parts(view)
    }

    fn configure(&mut self, ui: &mut Ui<'_>) {
        let root = root_key();
        if std::mem::take(&mut self.configure_root) {
            if let Some(node) = ui.tree.find(root) {
                let style = LayoutStyle::column().sized(Len::Pct(1.0), Len::Pct(1.0));
                let _ = ui.tree.set_layout_style(node, style);
            }
        }
        focus::sync_modals(&mut self.modals, &self.state, ui);
        self.configure_parts(ui);
        if self.rebuilt.is_empty() {
            return;
        }
        let state = self.state.clone();
        for &i in &std::mem::take(&mut self.rebuilt) {
            let Some(s) = state.screens().get(i) else {
                continue;
            };
            let key = root.child(LocalKey::named(&s.document.name), NodeKind::Container);
            let Some(node) = ui.tree.find(key) else {
                continue;
            };
            self.image_nodes.retain(|_, (screen, _)| *screen != i);
            let mut style = LayoutStyle::column().sized(Len::Pct(1.0), Len::Pct(1.0));
            style.position = Position::Absolute(Edges::ZERO);
            let _ = ui.tree.set_layout_style(node, style);
            self.configure_list(ui, Ctx::Screen(i), &s.document.elements, key, "", false);
        }
        self.new_rows.clear();
    }

    fn on_action(&mut self, ui: &mut Ui<'_>, action: &Action) {
        if let Action::Command(id) = action {
            self.clicks.push(id.clone());
        }
        self.follow(ui, action);
    }

    fn after_layout(&mut self, ui: &mut Ui<'_>) -> bool {
        if self.nav.is_empty() {
            return false;
        }
        let nav = std::mem::take(&mut self.nav);
        let moved = focus::apply(&nav, &self.state, ui, &mut self.clicks);
        // A move past the edge of a list or a scroll scrolls it to show the focused element.
        if let Some(focused) = ui.router.focused().filter(|_| moved) {
            list_view::reveal(ui.tree, focused);
        }
        moved
    }

    fn image(&self, node: UiNode) -> Option<ImageRef> {
        let (_, Shown::Picture(image)) = self.image_nodes.get(&node)? else {
            return None;
        };
        Some(ImageRef {
            image: *image,
            uv: [0, 0, UV_ONE, UV_ONE],
            tint: Rgba {
                r: 255,
                g: 255,
                b: 255,
                a: 255,
            },
            fit: Fit::Stretch,
            filter: Filter::Nearest,
        })
    }
}

/// The game interface of one window: draws states, returns the clicks.
pub struct GameUiView {
    host: UiHost,
    app: GameApp,
    size: Option<(u32, u32)>,
}

impl std::fmt::Debug for GameUiView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GameUiView")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl GameUiView {
    /// A view that lays text out with `text`.
    #[must_use]
    pub fn new(text: TextBridge) -> Self {
        let theme = GameTheme::default().theme();
        let host = UiHost::new(
            text,
            &HostConfig {
                size: (1, 1),
                scale: 1.0,
                theme,
                pad_text: true,
            },
        );
        Self {
            host,
            app: GameApp {
                state: UiState::default(),
                declared: None,
                screens: Vec::new(),
                rebuilt: Vec::new(),
                reported: Vec::new(),
                configure_root: false,
                theme,
                images: UiImages::new(),
                image_nodes: BTreeMap::new(),
                clicks: Vec::new(),
                nav: Vec::new(),
                modals: Vec::new(),
                lists: BTreeMap::new(),
                rows: BTreeMap::new(),
                rows_built: 0,
                parts: Vec::new(),
                new_rows: BTreeSet::new(),
                focus_row: None,
                drag_row: None,
                drag: None,
            },
            size: None,
        }
    }

    /// The same view with the pictures of its image elements.
    #[must_use]
    pub fn with_images(mut self, images: UiImages) -> Self {
        self.host.set_images(Box::new(images.clone()));
        self.app.images = images;
        self.app.declared = None;
        self
    }

    /// Draws `state` on a window of `size` physical pixels after the pointer `events` of the
    /// frame (physical pixels); returns the commands of the buttons they clicked.
    pub fn frame(
        &mut self,
        state: &UiState,
        size: (u32, u32),
        events: &[PlatformEvent],
    ) -> UiFrame {
        let first = state.screens().first().map(|s| &s.document);
        let reference = first.map_or([size.0 as f32, size.1 as f32], |d| d.reference);
        let scale = (f64::from(size.0) / f64::from(reference[0]))
            .min(f64::from(size.1) / f64::from(reference[1]));
        self.host.set_scale(if scale > 0.0 { scale } else { 1.0 });
        self.host
            .set_safe_area(first.map(|d| d.safe_area).unwrap_or_default());
        // An unchanged state is told by identity, never by comparing its documents.
        let changed = !self.app.state.shares(state);
        if changed {
            let theme = first.map_or_else(|| GameTheme::default().theme(), |d| d.theme.theme());
            if theme != self.app.theme {
                self.host.set_theme(theme);
                self.app.theme = theme;
                self.app.declared = None;
            }
            self.app.state = state.clone();
        }
        self.app.reported.clear();
        let mut all = Vec::with_capacity(events.len() + 1);
        if self.size != Some(size) {
            all.push(PlatformEvent::Resized {
                width: size.0,
                height: size.1,
            });
            self.size = Some(size);
        }
        let mut damage = Vec::new();
        if changed && !events.is_empty() {
            // The pointer acts on the screens of this state: lay them out before the events.
            let report = self.host.frame(&mut self.app, &all, Duration::ZERO);
            if report.error.is_some() {
                return UiFrame {
                    clicks: Vec::new(),
                    damage: report.damage,
                    error: report.error,
                    declared: std::mem::take(&mut self.app.reported),
                    rows: std::mem::take(&mut self.app.rows_built),
                };
            }
            damage = report.damage;
            all.clear();
        }
        all.extend_from_slice(events);
        let report = self.host.frame(&mut self.app, &all, Duration::ZERO);
        damage.extend(report.damage);
        UiFrame {
            clicks: std::mem::take(&mut self.app.clicks),
            damage,
            error: report.error,
            declared: std::mem::take(&mut self.app.reported),
            rows: std::mem::take(&mut self.app.rows_built),
        }
    }

    /// Queues the focus moves `nav` (the run's, [`UiNav`]) for the next frame, which applies
    /// them in order after its layout; the commands of accepts join that frame's clicks.
    pub fn navigate(&mut self, nav: &[UiNav]) {
        self.app.nav.extend_from_slice(nav);
    }

    /// The focused element: its screen's name and its joined key path (`"card/start"`).
    #[must_use]
    pub fn focused(&self) -> Option<(String, String)> {
        let key = self.host.router().focused()?;
        focus::describe(&self.app.state, key).or_else(|| self.app.describe_row(key))
    }

    /// The picture of the last frame (premultiplied RGBA, transparent where nothing is drawn).
    #[must_use]
    pub fn surface(&self) -> &Surface {
        self.host.surface()
    }

    /// Physical pixels per reference pixel in the last frame.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.host.scale()
    }

    /// The theme in use.
    #[must_use]
    pub fn theme(&self) -> Theme {
        *self.host.tree().style_context().theme()
    }

    /// The widget key of the element at `path` of `screen` (after a list, a row key).
    fn key(&self, screen: &str, path: &[&str]) -> Option<WidgetKey> {
        let doc = &self
            .app
            .state
            .screens()
            .iter()
            .find(|s| s.document.name == screen)?
            .document;
        let key = root_key().child(LocalKey::named(screen), NodeKind::Container);
        Some(list_view::key_path(key, &doc.elements, path))
    }

    fn node(&self, screen: &str, path: &[&str]) -> Option<UiNode> {
        self.host.tree().find(self.key(screen, path)?)
    }

    /// The scroll offset of the list or scroll element at `path` of `screen`, in reference
    /// pixels.
    #[must_use]
    pub fn scroll_offset(&self, screen: &str, path: &[&str]) -> Option<[f32; 2]> {
        self.host.tree().scroll_offset(self.node(screen, path)?)
    }

    /// The rows the list at `path` of `screen` declared in the last frame: the first and one
    /// past the last (the rows kept for focus or a drag are apart).
    #[must_use]
    pub fn list_window(&self, screen: &str, path: &[&str]) -> Option<(usize, usize)> {
        self.app.window_of(self.key(screen, path)?)
    }

    /// Where the element at the key path `path` of the screen `screen` is laid out, before any
    /// scroll (a bar's filled part is its child `fill`; after a list, the next segment is a
    /// row key).
    #[must_use]
    pub fn rect(&self, screen: &str, path: &[&str]) -> Option<PhysRect> {
        self.host.tree().physical_rect(self.node(screen, path)?)
    }

    /// The text the element at `path` of `screen` shows.
    #[must_use]
    pub fn text(&self, screen: &str, path: &[&str]) -> Option<String> {
        self.host
            .tree()
            .text(self.node(screen, path)?)
            .map(str::to_owned)
    }
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
