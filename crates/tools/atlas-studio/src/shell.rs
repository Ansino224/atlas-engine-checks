//! The Studio shell as a `UiApp`: the menu bar, the dock of panels (or the empty state), the
//! status bar, the command palette and the open-project popup on one surface. It wires the widget
//! driver, the command bridge, the shortcut table and the text fields into the host in the order
//! their pages give, and routes every event to the panel that owns its node.

use std::path::Path;

use atlas_command::{Actor, Dispatcher};
use atlas_project::ComponentTypes;
use atlas_ui::commands::{CommandBridge, CommandCatalog, Context, Shortcuts};
use atlas_ui::layout::Rect;
use atlas_ui::widgets::{tooltip_host, Metrics, Output, Side, Widget, Widgets};
use atlas_ui::{Decl, NodeKind, UiNode, UiTree, WidgetKey};
use atlas_ui_host::Ui;
use atlas_ui_text::{Clipboard, FieldSpec, TextBridge, TextFields};

use crate::chrome::{self, BODY, OPEN_POPUP, PALETTE_POPUP, PATH, QUERY, TIPS};
use crate::commands::{self, Catalog, Intents, PROJECT_OPEN};
use crate::panel::{path_from, Diagnostic, PanelHost, Shared};
use crate::project::Project;
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::viewport::camera::ViewportCamera;

mod cursor;
pub(crate) mod dialogs;
mod events;
mod fly;
mod frame;
mod history;
mod layout;
pub mod leaving;
mod marks;
#[cfg(feature = "window")]
pub use marks::mark_window;
pub use marks::{app_id, relaunch_args, relaunch_name, Mode, RELEASE};
mod play;
mod scenes;
mod start;
pub(crate) use start::CHECK_ORIGIN;
mod ui_app;

/// The file of the layout document in a project (the person's layer, never committed by default).
pub const LAYOUT_FILE: &str = ".atlas/studio-layout.atl"; // fixed: the user layer of the project folder
/// The file of the viewport camera in a project (the person's layer, like the layout).
pub const CAMERA_FILE: &str = ".atlas/studio-camera.atl"; // fixed: the user layer of the project folder

/// The platform clipboard as the text fields take it; a refused write is kept for the console.
struct FieldClipboard<'a> {
    inner: &'a mut dyn atlas_platform::Clipboard,
    failed: Option<atlas_core::AtlasError>,
}

impl Clipboard for FieldClipboard<'_> {
    fn read(&mut self) -> Option<String> {
        self.inner.read()
    }
    fn write(&mut self, text: &str) {
        if let Err(e) = self.inner.write(text) {
            self.failed = Some(e);
        }
    }
}

/// The command palette's state.
#[derive(Debug, Default)]
struct Palette {
    open: bool,
    /// The Keyboard Shortcuts list (Help > Keyboard Shortcuts) instead of the palette.
    keys: bool,
    query: String,
    results: Vec<String>,
    index: usize,
}

/// The Studio.
pub struct Studio {
    shared: Shared,
    panels: PanelHost,
    own: Dispatcher<Intents>,
    queue: Intents,
    person: Option<Actor>,
    built: Option<Widget>,
    catalog: Catalog,
    ctx: Context,
    widgets: Widgets,
    bridge: CommandBridge,
    fields: TextFields,
    text: TextBridge,
    shortcuts: Shortcuts,
    clipboard: Box<dyn atlas_platform::Clipboard>,
    /// The person's theme, accent and interface scale (CU-2), their file when the state folder
    /// is known, the theme they show, and whether the tree has not been given it yet.
    prefs: crate::prefs::Prefs,
    prefs_file: Option<std::path::PathBuf>,
    look: atlas_ui_style::Theme,
    look_pending: bool,
    palette: Palette,
    open_popup: bool,
    components: ComponentTypes,
    focus_after: Option<(Option<String>, String)>,
    menu_after: Option<(usize, Vec<String>, [f32; 2])>,
    /// Input of this frame that waits for the place of a popup opened in it.
    held: Vec<atlas_ui::InputEvent>,
    time_ms: u64,
    fault: Option<String>,
    redeclare: frame::Redeclare,
    marks: marks::SaveMarks,
    start: start::StartShell,
    play: play::PlayShell,
    leaving: leaving::Leaving,
    dialogs: dialogs::DialogShell,
    /// A drag moved a divider of the dock and has not ended.
    layout_moved: bool,
    /// The pointer's shape over the interface ([`Studio::cursor`]).
    cursor: atlas_platform::CursorShape,
    /// A Hub window's starter of a project's Studio process ([`Mode::Hub`]); none in a project's.
    hub: Option<Box<dyn crate::child::ProjectStarter>>,
}

impl std::fmt::Debug for Studio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Studio")
            .field("shared", &self.shared)
            .field("panels", &self.panels)
            .finish_non_exhaustive()
    }
}

fn key_of(tree: &UiTree, node: Option<UiNode>) -> Option<WidgetKey> {
    node.and_then(|n| tree.key(n))
}

impl Studio {
    /// A Studio with the built-in panels and no project.
    #[must_use]
    pub fn new(text: TextBridge, lang: Lang, theme: ThemeChoice) -> Self {
        Self::with_panels(text, lang, theme, crate::panels::builtin())
    }

    /// A Studio with these panels (a test removes one).
    #[must_use]
    pub fn with_panels(
        text: TextBridge,
        lang: Lang,
        theme: ThemeChoice,
        panels: Vec<Box<dyn crate::panel::Panel>>,
    ) -> Self {
        let panels = PanelHost::new(panels);
        let mut fault = None;
        let studio = match commands::studio_dispatcher(&panels) {
            Ok(d) => d,
            Err(e) => {
                fault = Some(e.to_string());
                Dispatcher::new(
                    atlas_command::Registry::new(),
                    atlas_command::HostKind::Editor,
                )
            }
        };
        let person = Actor::person(crate::project::STUDIO_ACTOR).ok();
        if person.is_none() {
            fault = Some("the Studio actor id is not valid".to_owned());
        }
        let shared = Shared::new(lang);
        let prefs = crate::prefs::Prefs {
            theme,
            ..crate::prefs::Prefs::default()
        };
        let mut s = Self {
            catalog: Catalog::default(),
            shared,
            panels,
            own: studio,
            queue: Vec::new(),
            person,
            built: None,
            ctx: Context::new(),
            widgets: Widgets::new(),
            bridge: CommandBridge::new(),
            fields: TextFields::new(),
            text,
            shortcuts: Shortcuts::new(),
            clipboard: Box::new(atlas_platform::MemoryClipboard::default()),
            prefs,
            prefs_file: None,
            look: prefs.look(),
            look_pending: false,
            palette: Palette::default(),
            open_popup: false,
            components: crate::project::engine_components(ComponentTypes::default()),
            focus_after: None,
            menu_after: None,
            held: Vec::new(),
            time_ms: 0,
            fault,
            redeclare: frame::Redeclare::default(),
            marks: marks::SaveMarks::default(),
            start: start::StartShell::default(),
            play: play::PlayShell::default(),
            leaving: leaving::Leaving::default(),
            dialogs: dialogs::DialogShell::default(),
            layout_moved: false,
            cursor: atlas_platform::CursorShape::default(),
            hub: None,
        };
        s.refresh_commands();
        s
    }

    /// Sets the clipboard (the window gives the system's; the default holds text in memory).
    pub fn set_clipboard(&mut self, clipboard: Box<dyn atlas_platform::Clipboard>) {
        self.clipboard = clipboard;
    }

    /// Puts text on the clipboard; a refusal is a console line.
    pub(crate) fn copy(&mut self, text: &str) {
        if let Err(e) = self.clipboard.write(text) {
            self.shared.report(crate::panel::Diagnostic::of(&e, None));
        }
    }

    /// The text on the clipboard.
    #[cfg(test)]
    pub(crate) fn clipboard_for_tests(&mut self) -> Option<String> {
        self.clipboard.read()
    }

    /// The component types the inspector knows (set before opening a project).
    pub fn set_components(&mut self, components: ComponentTypes) {
        self.components = crate::project::engine_components(components);
    }

    /// The document model.
    #[must_use]
    pub fn shared(&self) -> &Shared {
        &self.shared
    }

    /// The document model, to drive it from a test or a tool (an agent's edit); the next frame
    /// declares again.
    pub fn shared_mut(&mut self) -> &mut Shared {
        self.redeclare.dirty = true;
        &mut self.shared
    }

    /// Sets the wall clock in seconds (the time of a saved version); nothing shown depends on
    /// it, so the next frame does not declare again for it.
    pub fn set_clock(&mut self, seconds: u64) {
        self.shared.clock_s = seconds;
    }

    /// Drops the decoded pixels of the textures a 3D pass uploaded (the GPU keeps them);
    /// nothing shown changes.
    pub fn release_pixels(&mut self, names: &[String]) {
        self.shared.view.release_pixels(names);
    }

    /// Reads the textures of the open scene again for a new renderer (a lost device) after
    /// [`Studio::release_pixels`]; a problem is reported with its entity.
    pub fn restore_pixels(&mut self) {
        let Some(scene) = self.shared.project.as_ref().and_then(|p| p.scene()) else {
            return;
        };
        let problems = self.shared.view.restore_pixels(scene);
        for (entity, error) in problems {
            self.shared.report(Diagnostic::of(&error, Some(&entity)));
            self.redeclare.dirty = true;
        }
    }

    /// The rectangle of the viewport's picture in physical pixels of `tree` (the host's tree
    /// after a frame), when a project is open and the viewport is shown.
    #[must_use]
    pub fn viewport_rect(&self, tree: &UiTree) -> Option<atlas_ui::layout::PhysRect> {
        self.shared.project.as_ref()?;
        let content = Self::panels_content(tree, crate::viewport::panel::ID)?;
        let node = crate::viewport::panel::view_node(tree, content)?;
        play::shown_rect(tree, node)
    }

    /// The panels.
    #[must_use]
    pub fn panels(&self) -> &PanelHost {
        &self.panels
    }

    /// The theme.
    #[must_use]
    pub fn theme(&self) -> ThemeChoice {
        self.prefs.theme
    }

    /// The person's preferences.
    #[must_use]
    pub fn prefs(&self) -> &crate::prefs::Prefs {
        &self.prefs
    }

    /// The interface scale on top of the screen's, as a factor (the window multiplies the
    /// screen's scale by it every frame, so a zoom key shows at once).
    #[must_use]
    pub fn ui_scale(&self) -> f64 {
        self.prefs.factor()
    }

    /// Reads the person's preferences from `file` (their state folder) and shows them from the
    /// next frame; later changes are written there. A missing file keeps what the Studio started
    /// with (the command line's theme), a damaged one gives the defaults and a console line.
    pub fn set_prefs_file(&mut self, file: std::path::PathBuf) {
        if !file.exists() {
            self.prefs_file = Some(file);
            return;
        }
        let (prefs, problem) = crate::prefs::Prefs::load(&file);
        if let Some(e) = problem {
            self.shared.report(Diagnostic::of(&e, None));
        }
        self.prefs_file = Some(file);
        self.set_prefs(prefs, false);
    }

    /// Uses `percent` as the interface scale for this run without saving it (`--ui-scale`).
    pub fn set_ui_scale(&mut self, percent: u32) {
        let prefs = crate::prefs::Prefs {
            ui_scale: percent.clamp(crate::prefs::SCALE_MIN, crate::prefs::SCALE_MAX),
            ..self.prefs
        };
        self.set_prefs(prefs, false);
    }

    /// Takes `prefs`, restyles from the next frame when the theme or the accent changed, and
    /// writes them when `save` (a failed write is a console line).
    fn set_prefs(&mut self, prefs: crate::prefs::Prefs, save: bool) {
        let look = prefs.look();
        if look != self.look {
            self.look = look;
            self.look_pending = true;
            self.redeclare.dirty = true;
        }
        self.prefs = prefs;
        if !save {
            return;
        }
        if let Some(file) = &self.prefs_file {
            if let Err(e) = prefs.save(file) {
                self.shared.report(Diagnostic::of(&e, None));
            }
        }
    }

    /// Gives the tree the theme of the preferences when it changed.
    fn apply_look(&mut self, ui: &mut Ui<'_>) {
        if std::mem::take(&mut self.look_pending) {
            ui.tree.set_theme(self.look);
        }
    }

    /// Whether the palette is open.
    #[must_use]
    pub fn palette_open(&self) -> bool {
        self.palette.open
    }

    /// The palette's results.
    #[must_use]
    pub fn palette_results(&self) -> &[String] {
        &self.palette.results
    }

    /// The command catalog of the last refresh (the tests ask it about availability).
    #[cfg(test)]
    pub(crate) fn catalog_for_tests(&self) -> &Catalog {
        &self.catalog
    }

    /// The context of the last refresh (the tests ask the catalog with it).
    #[cfg(test)]
    pub(crate) fn context_for_tests(&self) -> &Context {
        &self.ctx
    }

    /// The focused panel's id.
    #[cfg(test)]
    pub(crate) fn panels_focused_for_tests(&self) -> Option<&'static str> {
        self.panels.focused()
    }

    /// The text a field node shows.
    #[cfg(test)]
    pub(crate) fn fields_text_for_tests(&self, tree: &UiTree, node: UiNode) -> Option<String> {
        tree.key(node)
            .and_then(|k| self.fields.text(k))
            .map(str::to_owned)
    }

    /// Where the run of a field's text node starts in it.
    #[cfg(test)]
    pub(crate) fn placed_for_tests(&self, text: UiNode) -> Option<[f32; 2]> {
        self.fields.glyph_run(text).map(|p| p.offset)
    }

    /// Recover, as the File menu item runs it.
    #[cfg(test)]
    pub(crate) fn recover_for_tests(&mut self) {
        self.redeclare.dirty = true;
        self.recover();
    }

    /// Discard, as the File menu item runs it.
    #[cfg(test)]
    pub(crate) fn discard_for_tests(&mut self) {
        self.redeclare.dirty = true;
        self.discard_recovery();
    }

    /// Restore `{version}`, as a File > Versions item runs it.
    #[cfg(test)]
    pub(crate) fn restore_for_tests(&mut self, args: &atlas_reflect::Value) {
        self.redeclare.dirty = true;
        self.restore_version(args);
    }

    /// The shortcut table.
    #[must_use]
    pub fn shortcuts(&self) -> &Shortcuts {
        &self.shortcuts
    }

    /// The last internal problem (a bug), if any.
    #[must_use]
    pub fn fault(&self) -> Option<&str> {
        self.fault.as_deref().or_else(|| self.panels.fault())
    }

    fn refresh_commands(&mut self) {
        let Some(person) = &self.person else { return };
        self.catalog = Catalog::new(&self.own, person, &self.shared);
        let project_specs: Vec<atlas_command::CommandSpec> = self
            .shared
            .project
            .as_ref()
            .map(|p| p.dispatcher().specs().cloned().collect())
            .unwrap_or_default();
        let (table, bad) = commands::bindings(self.own.specs().chain(project_specs.iter()));
        self.shortcuts.table = table;
        if let Some(id) = bad.first() {
            self.fault = Some(format!("the shortcut of {id} does not read"));
        }
    }

    /// Opens a project folder: its session, its entry scene and its layout document. Another
    /// project that is open closes once this one is open.
    ///
    /// # Errors
    /// The coded error of `project.open` or `scene.open` (the open project stays, unless it is
    /// this folder's own, which is closed first: a folder has one session); a layout document
    /// that does not read is reported as a diagnostic and the built-in layout is kept.
    pub fn open(&mut self, dir: &Path) -> atlas_core::Result<()> {
        self.open_with(dir, true)
    }

    /// [`Studio::open`], with its entry scene only when `scene` (the start screen's open
    /// without the last scene leaves the view empty); the open goes in the recent list.
    ///
    /// # Errors
    /// As [`Studio::open`].
    pub fn open_with(&mut self, dir: &Path, scene: bool) -> atlas_core::Result<()> {
        self.open_replacing(dir, scene, false)
    }

    /// [`Studio::open_with`]; `discard` drops for good what the project that closes has unsaved.
    fn open_replacing(&mut self, dir: &Path, scene: bool, discard: bool) -> atlas_core::Result<()> {
        self.redeclare.dirty = true;
        let own = self.shared.project.as_ref().and_then(Project::root);
        if own.is_some_and(|root| crate::start::recent::same_folder(root, dir)) {
            self.close(discard);
        }
        let project = self.open_project(dir, scene)?;
        self.close(discard);
        self.leaving.refused = None;
        let render = project.render_settings();
        self.shared.check.set_project(project.root());
        self.shared.project = Some(project);
        self.start_history(dir);
        self.shared.selection.clear();
        self.shared.changed = true;
        self.shared.view.reset_scene();
        let render = render.unwrap_or_else(|e| {
            self.shared.report(Diagnostic::of(&e, None));
            atlas_project::ProjectRender::default()
        });
        self.shared.view.set_project_render(render);
        self.shared.load_hidden(dir);
        self.shared.view.loader.set_root(dir);
        self.shared
            .view
            .set_snap(crate::history::settings::load_snap(dir));
        let size =
            crate::history::settings::GizmoSize(crate::history::settings::load_gizmo_size(dir));
        self.shared.view.gizmo_op(|g| g.scale = size.factor());
        self.shared.play.set_mode(crate::play::load_mode(dir));
        self.shared
            .play
            .set_maximise(crate::play::load_maximise(dir));
        self.shared
            .play
            .set_pause_on_error(crate::play::load_pause_on_error(dir));
        let camera = std::fs::read_to_string(dir.join(CAMERA_FILE)).ok();
        if let Some(c) = camera.as_deref().and_then(ViewportCamera::from_text) {
            self.shared.view.restore_camera(c);
        }
        self.load_layouts(dir);
        self.refresh_commands();
        self.opened(dir);
        Ok(())
    }

    /// Saves the project (the save plan) and the layout document; a refusal is a console line.
    pub(crate) fn save(&mut self) {
        if let Err(e) = self.try_save() {
            self.shared.report(Diagnostic::of(&e, None));
        }
    }

    /// [`Studio::save`], with its refusal.
    ///
    /// # Errors
    /// The coded error of `project.save` (nothing half written).
    fn try_save(&mut self) -> atlas_core::Result<()> {
        self.redeclare.dirty = true;
        let Some(project) = self.shared.project.as_mut() else {
            return Ok(());
        };
        project.save()?;
        self.shared.changed = true;
        if let Some(root) = project.root().map(Path::to_path_buf) {
            self.keep_layout();
            let _ = std::fs::write(root.join(CAMERA_FILE), self.shared.view.camera().to_text());
        }
        self.marks.saved(self.time_ms, self.shared.clock_s);
        self.history_saved();
        self.saved();
        Ok(())
    }

    /// After a drag of a divider: the layout is the person's, so it is kept at once.
    fn save_moved_layout(&mut self) {
        if std::mem::take(&mut self.layout_moved) {
            self.keep_layout();
        }
    }

    /// Ends the session of the open project: autosave ends cleanly when nothing is unsaved
    /// (unsaved work stays recoverable for the next open), the run is stopped.
    pub fn close_project(&mut self) {
        self.close(false);
    }

    /// [`Studio::close_project`]; `discard` drops for good what is unsaved.
    fn close(&mut self, discard: bool) {
        self.redeclare.dirty = true;
        let state = self.shared.play.state();
        if state.is_live() && state != crate::play::PlayState::Stopping {
            self.play_control(crate::play::PlayEvent::Stop);
        }
        self.end_history(discard);
        self.shared.play.leave_project();
        self.shared.check.set_project(None);
        self.picture_on_close();
        self.shared.project = None;
        self.start.stale = true;
    }

    /// Sets the launcher of the runs (the binary gives the `atlas` executable next to it; the
    /// tests give a fake).
    pub fn set_launcher(&mut self, launcher: Box<dyn crate::play::Launcher>) {
        self.shared.play.set_launcher(launcher);
    }

    /// Carries out a run control: Play writes the copy of the edit state first.
    pub(crate) fn play_control(&mut self, event: crate::play::PlayEvent) {
        self.play_with(|play, prepare| play.request(event, prepare));
    }

    /// Carries out `act` on the play controller, with the edit state as what a launch copies, and reports what it gave out.
    pub(crate) fn play_with(
        &mut self,
        act: impl FnOnce(
            &mut crate::play::Play,
            crate::play::Prepare<'_>,
        ) -> Vec<crate::play::PlayOutput>,
    ) {
        self.redeclare.dirty = true;
        let shared = &mut self.shared;
        let project = shared.project.as_ref();
        let mut prepare = || match project {
            Some(p) => p.run_copy().map(crate::play::Prepared::Copy),
            None => Err(atlas_core::err!(
                atlas_cli::errors::RUN_START,
                reason = "no project is open"
            )),
        };
        let out = act(&mut shared.play, &mut prepare);
        shared.report_play(out);
        self.after_play_request();
    }

    fn publish(&mut self) {
        let mut ctx = Context::new();
        ctx.set_bool(PROJECT_OPEN, self.shared.project.is_some());
        ctx.set_str(commands::PLAY_STATE, self.shared.play.state().key());
        ctx.set_bool(commands::DIALOGS, self.shared.dialogs);
        ctx.set_bool(commands::LEAVE_PENDING, self.leaving.asks());
        ctx.set_bool(commands::RECOVERY_PENDING, self.shared.recovery.is_some());
        ctx.set_bool(
            crate::live::DISK_CHANGED,
            self.shared.disk_changed.is_some(),
        );
        // An entity of the scene, not an id left over from one a step removed.
        let some = self.shared.selection.primary().is_some()
            && !crate::panels::hierarchy::several::selected(&self.shared).is_empty();
        ctx.set_bool(commands::SELECTION_ANY, some);
        let undo = self
            .shared
            .project
            .as_ref()
            .is_some_and(crate::project::Project::has_undo);
        ctx.set_bool(commands::UNDO_ANY, undo);
        self.panels.publish(&self.shared, &mut ctx);
        self.ctx = ctx;
    }

    fn run_palette_query(&mut self) {
        if self.palette.keys {
            let title = |id: &str| {
                self.catalog
                    .info(id)
                    .map_or_else(|| id.to_owned(), |i| self.shared.text(&i.title_key, &[]))
            };
            let rows = commands::shortcut_rows(&self.shortcuts.table, &title, &self.palette.query);
            self.palette.results = rows.into_iter().map(|r| r.command).collect();
            self.palette.index = 0;
            return;
        }
        self.palette.results = commands::find(
            &self.own,
            &self.shared,
            &self.catalog,
            &self.ctx,
            &self.palette.query,
            chrome::PALETTE_ROWS,
        );
        self.palette.index = 0;
    }

    /// The text of the tooltip `key`; a command's title (`cmd.<id>`) gets the key that runs it,
    /// the live one or, when it acts only in a panel with the focus, the registered one: `Move
    /// Tool (W)`.
    pub(crate) fn tip_text(&self, key: &str) -> String {
        let title = self.shared.text(key, &[]);
        let Some(id) = key.strip_prefix("cmd.") else {
            return title;
        };
        let chord = self
            .shortcuts
            .table
            .chord_for(id, &self.ctx)
            .map(|s| s.to_string())
            .or_else(|| {
                let spec = self.own.spec(id)?;
                spec.presentation.default_shortcut.clone()
            });
        match chord {
            Some(c) => format!("{title} ({c})"),
            None => title,
        }
    }

    fn shell_widget(&self, tree: &UiTree, width: f32, body: Decl) -> Widget {
        let m = Metrics::default();
        let tip = self
            .widgets
            .tooltip()
            .map_or_else(String::new, |(_, t)| self.tip_text(t));
        let mut tips = tooltip_host(TIPS, &m);
        if let Some(t) = tips.decl.children.first_mut() {
            t.text = tip;
        }
        let open = self.shared.project.is_some();
        let refused = self.leaving.refused.as_deref();
        let mut root = Widget::new(Decl::named("studio", NodeKind::Panel))
            .with_layout(chrome::root_style(open));
        root = if open {
            let mut body = Widget::new(body).with_layout(chrome::body_style());
            if body.decl.children.is_empty() {
                body = body.child(chrome::reopen(&self.shared, &m));
            }
            root.child(body)
        } else {
            root.child(self.start_widget(tree, &m).unwrap_or_else(|| {
                chrome::empty_state(&self.shared, self.body_reason(), &self.look, &m)
            }))
        };
        let save = self.save_view();
        let theme = self.look;
        let ruler = chrome::Ruler {
            text: &self.text,
            tree,
            width,
        };
        root = root
            .children(chrome::status(&self.shared, &save, &ruler, &self.look))
            .child(chrome::palette(
                &self.shared,
                &self.catalog,
                &self.shortcuts.table,
                &self.ctx,
                chrome::PaletteView {
                    results: &self.palette.results,
                    highlighted: self.palette.index,
                    all_keys: self.palette.keys,
                },
                &m,
            ))
            .child(chrome::open_popup(&self.shared, refused, &theme, &m))
            .child(self.panels.menu(&self.shared))
            .child(chrome::name_popup(&self.shared, &m));
        let layouts = chrome::Menus {
            shared: &self.shared,
            panels: &self.panels,
            catalog: &self.catalog,
            table: &self.shortcuts.table,
            ctx: &self.ctx,
            recent: self.start.screen.as_ref(),
        };
        // The bars after the body: the menus they hold, which overflow them, are hit first.
        if open {
            root = root
                .child(chrome::toolbar(&layouts, &ruler, &theme, &m))
                .child(layouts.layout_popup())
                .child(layouts.target_popup());
        }
        root = root.child(chrome::header(&layouts, &ruler, &theme, &m));
        if let Some(dialog) = self.leave_widget() {
            root = root.child(dialog);
        }
        // The preview of a panel's drop over everything.
        root.children(self.panels.drag_preview(&self.shared, &theme))
            .child(tips)
    }

    fn node(tree: &UiTree, path: &[&str]) -> Option<UiNode> {
        let root = tree.root()?;
        let path: Vec<String> = path.iter().map(|s| (*s).to_owned()).collect();
        path_from(tree, root, &path)
    }

    fn shell_fields(&mut self, tree: &UiTree) {
        let text = self.text.clone();
        let declare = |fields: &mut TextFields, node: Option<UiNode>, value: &str| {
            if let Some(key) = key_of(tree, node) {
                fields.declare(&text, key, FieldSpec::default(), value);
            }
        };
        declare(
            &mut self.fields,
            Self::node(tree, &[PALETTE_POPUP, "box", QUERY]),
            &self.palette.query,
        );
        declare(
            &mut self.fields,
            Self::node(tree, &[OPEN_POPUP, "box", PATH]),
            "",
        );
        let name = [chrome::NAME_POPUP, "box", chrome::LAYOUT_NAME];
        declare(&mut self.fields, Self::node(tree, &name), "");
        if self.shared.project.is_none() {
            declare(&mut self.fields, Self::node(tree, &[BODY, PATH]), "");
            let new_path = &crate::start::view::NEW_PATH_AT;
            let path = &self.dialogs.new_path;
            declare(&mut self.fields, Self::node(tree, new_path), path);
        }
    }

    fn open_popup_at(&mut self, ui: &mut Ui<'_>, path: &[&str], anchor: Rect) {
        let Some(key) = key_of(ui.tree, Self::node(ui.tree, path)) else {
            return;
        };
        let mut out = Output::default();
        self.widgets
            .open_popup(ui.tree, ui.router, key, anchor, Side::Below, None, &mut out);
        ui.out.extend(out.actions);
    }

    fn center_anchor(tree: &UiTree, width: f32) -> Rect {
        let w = tree
            .root()
            .and_then(|r| tree.layout_abs_rect(r))
            .map_or(800.0, |r| r.w);
        Rect {
            x: ((w - width) / 2.0).max(0.0),
            y: crate::look::TITLE_BAR_H,
            w: 0.0,
            h: 0.0,
        }
    }
}
