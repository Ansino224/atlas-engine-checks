//! [`UiHost`]: one interface surface driven by platform events, painted by the software painter.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use atlas_platform::PlatformEvent;
use atlas_ui::input::InputRouter;
use atlas_ui::layout::SafeArea;
use atlas_ui::layout::{
    Direction, Edges, LayoutStats, LayoutSurface, Len, Measure, MeasureCall, PhysRect, Size,
};
use atlas_ui::paint::{
    ImageRef, ImageSource, PaintFrame, PaintHooks, PaintProfile, PaintState, PaintStats,
    SoftPainter, Surface, TextPlacement, UiPainter,
};
use atlas_ui::{Action, Decl, InputEvent, NodeKind, ReconcileStats, UiNode, UiTree, WidgetKey};
use atlas_ui_style::component::StyleValues;
use atlas_ui_style::Theme;
use atlas_ui_text::{NodeText, TextBridge, TextProfile};

use crate::events::{EventMapper, Mapped};
use crate::threads::PaintThreads;

/// Laps of the last frames, and the paint profile switch.
pub static SPLIT: std::sync::Mutex<Vec<(&'static str, u64)>> = std::sync::Mutex::new(Vec::new());
/// Whether hosts profile.
pub static PROFILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn lap(name: &'static str, at: &mut Instant) {
    let now = Instant::now();
    if let Ok(mut s) = SPLIT.lock() { s.push((name, (now - *at).as_nanos() as u64)); }
    *at = Instant::now();
}

/// Rounds of actions an action may cause before the host stops following them.
const MAX_ACTION_ROUNDS: usize = 8; // fixed: a bound against an app whose actions cause actions forever

/// What the host needs to start.
#[derive(Clone, Debug)]
pub struct HostConfig {
    /// Drawable size in physical pixels.
    pub size: (u32, u32),
    /// Physical pixels per logical pixel.
    pub scale: f64,
    /// The first theme.
    pub theme: Theme,
    /// Give every text node the padding its style resolves (the host owns the padding of text).
    pub pad_text: bool,
}

/// What an app sees while it declares.
#[derive(Debug)]
pub struct View<'a> {
    /// The retained tree of the previous frame (scroll offsets, sizes).
    pub tree: &'a UiTree,
    /// Surface size in logical pixels.
    pub size: [f32; 2],
    /// Physical pixels per logical pixel.
    pub scale: f32,
    /// The input clock in milliseconds.
    pub time_ms: u64,
}

/// What an app may change while it reacts: the tree, the router and the exit request.
#[derive(Debug)]
pub struct Ui<'a> {
    /// The tree.
    pub tree: &'a mut UiTree,
    /// The router.
    pub router: &'a mut InputRouter,
    /// Actions an app call produces (for example from a focus call); the host applies them next.
    pub out: &'a mut Vec<Action>,
    exit: &'a mut bool,
}

impl Ui<'_> {
    /// Asks the host to stop (the same as a close request).
    pub fn request_exit(&mut self) {
        *self.exit = true;
    }
}

/// The application side: what to show and what to do with what the user did. Widgets are data,
/// so the router returns actions and the app applies them here; nothing is stored in the tree.
pub trait UiApp {
    /// The declaration of this frame.
    fn declare(&mut self, view: &View<'_>) -> Decl;

    /// The declaration of this frame, or `None` when it would be the one the tree already
    /// holds: the host then skips the declaration and the reconcile (configure and the passes
    /// still run, and do nothing where nothing changed). The default declares every frame.
    fn declare_if_changed(&mut self, view: &View<'_>) -> Option<Decl> {
        Some(self.declare(view))
    }

    /// New declarations of nodes the tree already has, asked only when
    /// [`UiApp::declare_if_changed`] gave `None`: each replaces what is under its node and the
    /// rest of the tree is not visited (a list whose window of rows moved). The default has none.
    fn declare_parts(&mut self, _view: &View<'_>) -> Vec<(WidgetKey, Decl)> {
        Vec::new()
    }

    /// Layout styles, router properties and split weights, after the reconcile of the frame.
    fn configure(&mut self, _ui: &mut Ui<'_>) {}

    /// One action of the router, in order.
    fn on_action(&mut self, ui: &mut Ui<'_>, action: &Action);

    /// The actions of one input event (or one step of the frame) together, in order, so an app
    /// can see a click and the command it requested side by side. The default hands each to
    /// [`UiApp::on_action`].
    fn on_actions(&mut self, ui: &mut Ui<'_>, actions: &[Action]) {
        for action in actions {
            self.on_action(ui, action);
        }
    }

    /// Offers an input event before the router: return `true` when the app routed it itself
    /// (for example a key through a shortcut table), pushing what it caused to `ui.out`. The
    /// default leaves every event to the router.
    fn route(&mut self, _ui: &mut Ui<'_>, _input: &InputEvent) -> bool {
        false
    }

    /// Runs after the layout pass of the frame (place carets, attach scroll bars); return
    /// `true` when it changed what the layout depends on, and the host lays out once more.
    fn after_layout(&mut self, _ui: &mut Ui<'_>) -> bool {
        false
    }

    /// The glyph run of a text node the app draws itself (an edited field); `None` draws the
    /// node's own text.
    fn glyph_run(&self, _node: UiNode) -> Option<TextPlacement> {
        None
    }

    /// The image an image node shows (from the source given with [`UiHost::set_images`]);
    /// `None` draws nothing.
    fn image(&self, _node: UiNode) -> Option<ImageRef> {
        None
    }
}

/// What one frame did.
#[derive(Clone, Debug, Default)]
pub struct FrameReport {
    /// The rectangles that changed this frame: painted, or moved by a scroll.
    pub damage: Vec<PhysRect>,
    /// What the painter did (a scroll paints less than the damage).
    pub paint: PaintStats,
    /// What the reconcile did.
    pub reconcile: ReconcileStats,
    /// The nodes the app declared this frame (0: it had nothing new and the tree was kept).
    pub declared: u32,
    /// Nodes the host's own walk visited (text styles and text padding): the nodes whose style
    /// was resolved or whose layout style was set since the last frame.
    pub walked: u32,
    /// What the layout pass did.
    pub layout: LayoutStats,
    /// Actions the app received.
    pub actions: usize,
    /// The surface was recreated at a new size.
    pub resized: bool,
    /// The drawable has no area; nothing was done.
    pub minimised: bool,
    /// A close was requested by the window or the app.
    pub close_requested: bool,
    /// Time of events, declaration, reconcile, style and layout.
    pub ui_time: Duration,
    /// Time of the paint pass and the software painter.
    pub paint_time: Duration,
    /// The part of `paint_time` spent in the paint pass of the tree (the draw list and damage).
    pub pass_time: Duration,
    /// Where the software painter spent its time; all zero unless profiling is on.
    pub profile: PaintProfile,
    /// Where the text bridge spent its time this frame; all zero unless profiling is on.
    pub text: TextProfile,
    /// The frame could not be built (for example duplicate keys); the message.
    pub error: Option<String>,
}

/// Places the text of a node through the text bridge.
/// The measure hook with the text style of each node.
struct NodeMeasure<'a> {
    text: &'a mut TextBridge,
    styles: &'a BTreeMap<UiNode, NodeText>,
}

impl Measure for NodeMeasure<'_> {
    fn measure(&mut self, call: &MeasureCall<'_>) -> Size {
        match self.styles.get(&call.node) {
            Some(t) => self.text.measure_node(call, *t),
            None => self.text.measure(call),
        }
    }
}

struct TextHooks<'a> {
    text: &'a TextBridge,
    app: &'a dyn UiApp,
}

impl PaintHooks for TextHooks<'_> {
    fn glyph_run(
        &mut self,
        node: UiNode,
        text: &str,
        style: &StyleValues,
    ) -> Option<TextPlacement> {
        if let Some(placed) = self.app.glyph_run(node) {
            return Some(placed);
        }
        let t = Instant::now();
        let run = self.text.run_node(text, NodeText::of(style));
        atlas_ui::paint::pass::LAPS[2].fetch_add(t.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
        Some(TextPlacement {
            run,
            offset: [f32::from(style.pad_x), f32::from(style.pad_y)],
        })
    }

    fn image(&mut self, node: UiNode) -> Option<ImageRef> {
        self.app.image(node)
    }
}

/// One surface: tree, router, text, software painter and the pixel buffer.
pub struct UiHost {
    tree: UiTree,
    router: InputRouter,
    paint: PaintState,
    frame: PaintFrame,
    surface: Surface,
    painter: SoftPainter,
    text: TextBridge,
    node_text: BTreeMap<UiNode, NodeText>,
    /// The nodes the tree listed as touched this frame (kept to reuse its memory).
    touched: Vec<UiNode>,
    mapper: EventMapper,
    actions: Vec<Action>,
    clock_us: u64,
    size: (u32, u32),
    close: bool,
    pad_text: bool,
    frames: u64,
    profiling: bool,
    safe_area: SafeArea,
}

impl std::fmt::Debug for UiHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiHost")
            .field("size", &self.size)
            .field("scale", &self.mapper.scale())
            .finish_non_exhaustive()
    }
}

/// The nodes of a declaration.
fn decl_nodes(decl: &Decl) -> u32 {
    let mut count = 0_u32;
    let mut stack = vec![decl];
    while let Some(d) = stack.pop() {
        count = count.saturating_add(1);
        stack.extend(&d.children);
    }
    count
}

/// What the app declares this frame: the whole tree, or the nodes to declare on their own.
fn declarations(app: &mut dyn UiApp, view: &View<'_>) -> Vec<(Option<WidgetKey>, Decl)> {
    if let Some(decl) = app.declare_if_changed(view) {
        return vec![(None, decl)];
    }
    let parts = app.declare_parts(view).into_iter();
    parts.map(|(key, decl)| (Some(key), decl)).collect()
}

fn logical(physical: u32, scale: f64) -> f32 {
    (f64::from(physical) / scale) as f32
}

impl UiHost {
    /// A host with this text system and configuration.
    #[must_use]
    pub fn new(text: TextBridge, config: &HostConfig) -> Self {
        let mapper = EventMapper::new(config.scale);
        let scale = mapper.scale() as f32;
        let mut tree = UiTree::new();
        tree.set_theme(config.theme);
        tree.track_touched(true);
        let painter = SoftPainter::new()
            .with_glyphs(Box::new(text.clone()))
            .with_bands(Box::new(PaintThreads::of_machine()));
        Self {
            tree,
            router: InputRouter::new(),
            paint: PaintState::new(),
            frame: PaintFrame::default(),
            surface: Surface::new(config.size.0, config.size.1, scale),
            painter,
            text,
            node_text: BTreeMap::new(),
            touched: Vec::new(),
            mapper,
            actions: Vec::new(),
            clock_us: 0,
            size: config.size,
            close: false,
            pad_text: config.pad_text,
            frames: 0,
            profiling: false,
            safe_area: SafeArea::default(),
        }
    }

    /// Sets the physical pixels per logical pixel (a game interface scales with its window);
    /// the next frame lays out and repaints at that scale. A value that is not a positive number
    /// changes nothing.
    pub fn set_scale(&mut self, scale: f64) {
        self.mapper.set_scale(scale);
    }

    /// Sets the room of the surface the root keeps clear (logical pixels); the next frame lays
    /// out inside it.
    pub fn set_safe_area(&mut self, area: SafeArea) {
        self.safe_area = area;
    }

    /// Gives the painter the texels of image nodes ([`UiApp::image`] names the handles).
    pub fn set_images(&mut self, source: Box<dyn ImageSource>) {
        let painter = std::mem::take(&mut self.painter);
        self.painter = painter.with_images(source);
    }

    /// How many threads may paint one frame at the same time: by default half of the machine's,
    /// up to four; with 1 the calling thread paints alone. The pixels are the same with any
    /// number.
    pub fn set_paint_threads(&mut self, threads: usize) {
        let painter = std::mem::take(&mut self.painter);
        self.painter = painter.with_bands(Box::new(PaintThreads::new(threads)));
    }

    /// The pixels of the last frame.
    #[must_use]
    pub fn surface(&self) -> &Surface {
        &self.surface
    }

    /// The tree.
    #[must_use]
    pub fn tree(&self) -> &UiTree {
        &self.tree
    }

    /// The router.
    #[must_use]
    pub fn router(&self) -> &InputRouter {
        &self.router
    }

    /// The scale factor in use.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.mapper.scale()
    }

    /// Replaces the theme; the next frame restyles and repaints what changed.
    pub fn set_theme(&mut self, theme: Theme) {
        self.tree.set_theme(theme);
    }

    /// Measures where the paint and text time of each frame goes ([`FrameReport::profile`] and
    /// [`FrameReport::text`]). Off by default.
    pub fn set_profiling(&mut self, on: bool) {
        self.painter.set_profiling(on);
        self.text.set_profiling(on);
        self.profiling = on;
    }

    /// Whether a close was requested.
    #[must_use]
    pub fn close_requested(&self) -> bool {
        self.close
    }

    fn deliver(&mut self, app: &mut dyn UiApp) -> usize {
        let mut count = 0;
        for _ in 0..MAX_ACTION_ROUNDS {
            if self.actions.is_empty() {
                break;
            }
            let batch = std::mem::take(&mut self.actions);
            let mut ui = Ui {
                tree: &mut self.tree,
                router: &mut self.router,
                out: &mut self.actions,
                exit: &mut self.close,
            };
            app.on_actions(&mut ui, &batch);
            count += batch.len();
        }
        self.actions.clear();
        count
    }

    fn apply_size(&mut self, size: (u32, u32), report: &mut FrameReport) {
        if size.0 == 0 || size.1 == 0 {
            report.minimised = true;
            return;
        }
        if size != self.size {
            self.size = size;
            report.resized = true;
        }
    }

    fn fit_surface(&mut self) -> Option<String> {
        let scale = self.mapper.scale();
        let (w, h) = self.size;
        // The surface keeps the scale as a 32-bit float: compared as one, or a scale it cannot
        // hold (1.1) made a blank surface every frame while the paint cache saw nothing new
        // and repainted only what changed (fix-ui-redraw, 2026-12-11).
        if (self.surface.width, self.surface.height) != (w, h)
            || self.surface.scale.to_bits() != (scale as f32).to_bits()
        {
            // The paint pass sees the same new size or scale bits and paints all of it.
            self.surface = Surface::new(w, h, scale as f32);
        }
        self.tree
            .set_layout_surface(LayoutSurface {
                width: logical(w, scale),
                height: logical(h, scale),
                scale: scale as f32,
                direction: Direction::Ltr,
                safe_area: self.safe_area,
            })
            .err()
            .map(|e| e.to_string())
    }

    /// Brings the host's data of each touched node up to date (the nodes whose style was
    /// resolved or whose layout style was set since the last call, audit AP-03): a text node
    /// gets the padding its resolved style has (an app that sets whole layout styles must not
    /// lose it), and the text style the measure hook reads (it cannot see the tree during the
    /// layout pass). Returns the nodes visited; an idle frame visits none.
    fn refresh_touched(&mut self) -> u32 {
        let mut touched = std::mem::take(&mut self.touched);
        self.tree.take_touched(&mut touched);
        let mut walked = 0_u32;
        for &node in &touched {
            if !self.tree.contains(node) {
                self.node_text.remove(&node);
                continue;
            }
            walked += 1;
            if self.pad_text {
                self.pad_text_node(node);
            }
            match (self.tree.text(node), self.tree.style(node)) {
                (Some(_), Some(style)) => {
                    self.node_text.insert(node, NodeText::of(style));
                }
                _ => {
                    self.node_text.remove(&node);
                }
            }
        }
        // The padding just set touched those nodes again: they are up to date.
        self.tree.take_touched(&mut touched);
        self.touched = touched;
        walked
    }

    fn pad_text_node(&mut self, node: UiNode) {
        if !matches!(
            self.tree.kind(node),
            Some(NodeKind::Label | NodeKind::Button | NodeKind::TextInput)
        ) {
            return;
        }
        if let Some((x, y)) = self.tree.style(node).map(|s| (s.pad_x, s.pad_y)) {
            let padding = Edges::xy(Len::Px(f32::from(x)), Len::Px(f32::from(y)));
            if let Some(mut layout) = self.tree.layout_style(node).cloned() {
                if layout.padding != padding {
                    layout.padding = padding;
                    // A refused style keeps the old one: the padding is a refinement.
                    let _ = self.tree.set_layout_style(node, layout);
                }
            }
        }
    }

    /// Calls `after_layout`, styles what it changed and, when the app asks, lays the tree out
    /// once more.
    fn relayout_if_asked(&mut self, app: &mut dyn UiApp) -> Option<String> {
        let again = {
            let mut ui = Ui {
                tree: &mut self.tree,
                router: &mut self.router,
                out: &mut self.actions,
                exit: &mut self.close,
            };
            app.after_layout(&mut ui)
        };
        // Always: a flag set after the layout (a field's hint, its selection) is painted in this
        // frame; the paint pass clears the paint bit, so an unresolved style stayed (L-ui-44).
        // The pass walks only marked paths, so it costs nothing when nothing changed.
        self.tree.style_pass();
        if !again {
            return None;
        }
        self.refresh_touched();
        let mut measure = NodeMeasure {
            text: &mut self.text,
            styles: &self.node_text,
        };
        self.tree
            .layout_pass(&mut measure)
            .err()
            .map(|e| e.to_string())
    }

    /// The events of a frame in order: input through the app's route or the router, sizes, close.
    fn apply_events(
        &mut self,
        app: &mut dyn UiApp,
        events: &[PlatformEvent],
        report: &mut FrameReport,
    ) {
        for event in events {
            match self.mapper.map(event) {
                Mapped::Input(input) => {
                    let mut ui = Ui {
                        tree: &mut self.tree,
                        router: &mut self.router,
                        out: &mut self.actions,
                        exit: &mut self.close,
                    };
                    if !app.route(&mut ui, &input) {
                        self.router
                            .handle(&mut self.tree, &input, &mut self.actions);
                    }
                    report.actions += self.deliver(app);
                }
                Mapped::Resized { width, height } => {
                    self.apply_size((width, height), report);
                }
                Mapped::Close => self.close = true,
                Mapped::Scale(_) | Mapped::Ignored => {}
            }
        }
    }

    /// Reconciles the tree (or, with `part`, what is under that node) with a new declaration and
    /// hands the router's actions to the app.
    fn apply_declaration(
        &mut self,
        app: &mut dyn UiApp,
        part: Option<WidgetKey>,
        decl: &Decl,
        report: &mut FrameReport,
    ) -> Result<(), String> {
        report.declared += decl_nodes(decl);
        let done = atlas_profile::zone!(
            "ui.reconcile",
            match part {
                // A part whose node went in this frame has nothing to change.
                Some(key) => self
                    .tree
                    .reconcile_part(key, decl)
                    .map(Option::unwrap_or_default),
                None => self.tree.reconcile(decl),
            }
        )
        .map_err(|e| e.to_string())?;
        report.reconcile.created += done.created;
        report.reconcile.removed += done.removed;
        report.reconcile.moved += done.moved;
        report.reconcile.updated += done.updated;
        if done.removed > 0 {
            let tree = &self.tree;
            self.node_text.retain(|node, _| tree.contains(*node));
        }
        self.router
            .after_reconcile(&mut self.tree, &mut self.actions);
        report.actions += self.deliver(app);
        Ok(())
    }

    /// The nodes whose text style is kept.
    #[cfg(test)]
    pub(crate) fn styled_nodes(&self) -> impl Iterator<Item = UiNode> + '_ {
        self.node_text.keys().copied()
    }

    /// Runs one frame: the events in order, then declare, reconcile, style, layout, paint.
    pub fn frame(
        &mut self,
        app: &mut dyn UiApp,
        events: &[PlatformEvent],
        dt: Duration,
    ) -> FrameReport {
        atlas_profile::zone!("ui.frame");
        let started = Instant::now();
        let mut report = FrameReport::default();
        let mut at = Instant::now();
        self.set_profiling(PROFILED.load(std::sync::atomic::Ordering::Relaxed));
        self.clock_us = self
            .clock_us
            .saturating_add(u64::try_from(dt.as_micros()).unwrap_or(u64::MAX));
        self.mapper.set_time(self.clock_us / 1000);
        atlas_profile::zone!("ui.events", self.apply_events(app, events, &mut report));
        report.close_requested = self.close;
        if report.minimised {
            return report;
        }
        if let Some(message) = self.fit_surface() {
            report.error = Some(message);
            return report;
        }

        lap("events", &mut at);
        let view = View {
            tree: &self.tree,
            size: [
                logical(self.size.0, self.mapper.scale()),
                logical(self.size.1, self.mapper.scale()),
            ],
            scale: self.mapper.scale() as f32,
            time_ms: self.clock_us / 1000,
        };
        let declared = atlas_profile::zone!("ui.declare", declarations(app, &view));
        lap("declare", &mut at);
        for (part, decl) in &declared {
            if let Err(message) = self.apply_declaration(app, *part, decl, &mut report) {
                report.error = Some(message);
                return report;
            }
        }
        lap("reconcile", &mut at);
        {
            let mut ui = Ui {
                tree: &mut self.tree,
                router: &mut self.router,
                out: &mut self.actions,
                exit: &mut self.close,
            };
            atlas_profile::zone!("ui.configure", app.configure(&mut ui));
        }
        report.actions += self.deliver(app);
        report.close_requested = self.close;

        lap("configure", &mut at);
        atlas_profile::zone!("ui.style", self.tree.style_pass());
        report.walked = atlas_profile::zone!("ui.text_nodes", self.refresh_touched());
        lap("style", &mut at);
        let mut measure = NodeMeasure {
            text: &mut self.text,
            styles: &self.node_text,
        };
        match atlas_profile::zone!("ui.layout", self.tree.layout_pass(&mut measure)) {
            Ok(stats) => report.layout = stats,
            Err(e) => {
                report.error = Some(e.to_string());
                return report;
            }
        }
        lap("layout", &mut at);
        if let Some(message) = atlas_profile::zone!("ui.relayout", self.relayout_if_asked(app)) {
            report.error = Some(message);
            return report;
        }
        report.actions += self.deliver(app);
        report.ui_time = started.elapsed();

        lap("relayout", &mut at);
        let painting = Instant::now();
        let mut hooks = TextHooks {
            text: &self.text,
            app: &*app,
        };
        atlas_profile::zone!(
            "ui.paint_pass",
            self.tree
                .paint_pass(&mut self.paint, &mut hooks, &mut self.frame)
        );
        report.pass_time = painting.elapsed();
        lap("paint pass", &mut at);
        if let Ok(mut s) = SPLIT.lock() { for (n, l) in ["  damage", "  emit", "  run_node"].iter().zip(&atlas_ui::paint::pass::LAPS) { s.push((n, l.swap(0, std::sync::atomic::Ordering::Relaxed))); } }
        if !self.frame.damage.is_empty() {
            report.paint = atlas_profile::zone!("ui.software_paint", {
                // A scroll moves the pixels it can and paints the rest.
                if let Some(shift) = self.frame.shift {
                    self.surface.shift(shift.to, shift.by);
                }
                self.painter
                    .paint(&self.frame.list, &mut self.surface, &self.frame.repaint)
            });
            lap("software paint", &mut at);
            if self.profiling {
                report.profile = *self.painter.profile();
                if let Ok(mut s) = SPLIT.lock() {
                    for p in atlas_ui::paint::Phase::ALL { s.push((p.name(), report.profile.ns[p as usize])); s.push(("calls", report.profile.calls[p as usize])); s.push(("px", report.profile.pixels[p as usize])); }
                    for d in &self.frame.repaint { s.push(("damage w", d.w as u64)); s.push(("damage h", d.h as u64)); }
                }
            }
        }
        if self.profiling {
            report.text = self.text.take_profile();
        }
        report.damage.clone_from(&self.frame.damage);
        report.paint_time = painting.elapsed();
        self.frames += 1;
        report
    }
}
