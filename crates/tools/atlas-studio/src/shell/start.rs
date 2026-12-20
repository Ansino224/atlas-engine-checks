//! The start screen in the shell: the recent list of the person (kept in memory when there is
//! no state folder, so the start screen always exists), the selection and its keys, the more
//! menu, remove with Undo, the New project view through `project.create`, the project pictures
//! (asked for on save, on close and once after an open without one; written and read on workers,
//! `hub.md` section 11.2) the host paints, and the console's `project.check` after each save.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use atlas_command::{Actor, Dispatcher, Grants, HostKind, Registry, Request};
use atlas_core::Result;
use atlas_reflect::Value;
use atlas_ui::input::{EventKind, Key, Modifiers};
use atlas_ui::paint::{Filter, Fit, ImageHandle, ImageRef};
use atlas_ui::{Action, LocalKey, UiNode, UiTree};
use atlas_ui_host::{Seen, Ui};
use atlas_ui_style::tokens::CanvasSize;
use atlas_ui_style::Rgba;

use super::{key_of, Studio};
use crate::chrome::BODY;
use crate::commands::{
    PROJECT_CREATE, PROJECT_NEW, RECENT_LOCATE, RECENT_OPEN, RECENT_PIN, RECENT_REMOVE, START_BACK,
    START_COPY_PATH, START_MORE, START_SCENE, START_SELECT, START_UNDO,
};
use crate::panel::{arg_text, Diagnostic};
use crate::project::{obj, text};
use crate::start::recent::RecentProjects;
use crate::start::thumbnail::{self, Loader, Picture, Thumbnails, Writer};
use crate::start::view::{
    self, row_name, Look, DETAIL, LIST, MORE_AT, MORE_MENU, NEW_PATH, NEW_PATH_AT, PICTURE,
};
use crate::start::{Exists, Start, Step, Thumb};

mod asset;
mod pictures;

/// What the shell keeps for the start screen.
#[derive(Debug)]
pub(crate) struct StartShell {
    pub(crate) screen: Option<Start>,
    /// The image handle of each recent row, in the order shown.
    pub(crate) handles: Vec<Option<u32>>,
    /// The image handle of the selected project's picture in the right panel.
    panel: Option<u32>,
    /// Pictures read again before the start screen shows next.
    pub(crate) stale: bool,
    /// Pictures the host has not been given yet.
    images: Option<Thumbnails>,
    /// The pictures the host was last given, by handle.
    given: BTreeMap<u32, Arc<Picture>>,
    /// The handle of the next picture read: a new picture never reuses a handle, so the nodes
    /// that show it are painted again.
    next_handle: u32,
    /// The picture nodes of the last frame and their handles.
    nodes: Vec<(UiNode, u32)>,
    /// The row pictures by folder, and the large ones (the selection and its neighbours).
    rows: BTreeMap<String, pictures::Cached>,
    large: BTreeMap<String, pictures::Cached>,
    /// Reads the pictures; made at the first need.
    loader: Option<Loader>,
    /// Pictures are read when asked for (a test's probe, a run that only looks).
    inline: bool,
    /// Writes the pictures the window made; started at the first.
    writer: Option<Writer>,
    /// The project folder whose picture the window is to make next (a save, a close).
    picture: Option<PathBuf>,
    /// The project folder opened without a picture: one is made after its first drawn frame.
    after_open: Option<PathBuf>,
    /// The probes a test set, kept for a list set after them.
    probe: Option<(Exists, Thumb)>,
    /// The list was on screen last frame (the focus goes to it when it comes).
    shown: bool,
    /// The system temporary folder: a project under it is a scratch copy the list does not
    /// record (`hub.md` section 11.3); `None` leaves only the engine repository's `target/`.
    scratch: Option<PathBuf>,
    /// The picture of the inspected asset, which the host draws with the same means.
    asset: asset::Shown,
}

impl Default for StartShell {
    /// A start screen over a list kept in memory, as on a first run: the Studio started without
    /// a state folder still shows it (`hub.md` section 5).
    fn default() -> Self {
        Self {
            screen: Some(Start::new(None, RecentProjects::default(), true)),
            handles: Vec::new(),
            panel: None,
            stale: true,
            images: None,
            given: BTreeMap::new(),
            next_handle: 0,
            nodes: Vec::new(),
            rows: BTreeMap::new(),
            large: BTreeMap::new(),
            loader: None,
            inline: false,
            writer: None,
            picture: None,
            after_open: None,
            probe: None,
            shown: false,
            scratch: None,
            asset: asset::Shown::default(),
        }
    }
}

/// The origin of the diagnostics of `project.check`.
pub(crate) const CHECK_ORIGIN: &str = "check"; // fixed: the console's source word for checks

impl Studio {
    /// Shows the start screen when no project is open, over the recent list in `file` (the
    /// person's state folder; a missing file is an empty list and the first run, a damaged one
    /// an empty list and a console line, and the file is never overwritten).
    pub fn set_recent_file(&mut self, file: PathBuf) {
        let first_run = !file.exists();
        let (recent, problem) = RecentProjects::load(&file);
        if let Some(e) = problem {
            self.shared.report(Diagnostic::of(&e, None));
        }
        // The list as read is the base of the next write, so the scratch rows dropped here
        // leave the file then (hub.md 11.3) while other instances' rows stay.
        let mut screen = Start::new(Some(file), recent, first_run);
        screen.recent.drop_scratch(self.start.scratch.as_deref());
        screen.keep_selection();
        if let Some((exists, thumb)) = self.start.probe {
            screen.exists = exists;
            screen.thumb = thumb;
        }
        self.start.screen = Some(screen);
        self.start.rows.clear();
        self.start.large.clear();
        self.start.stale = true;
        self.redeclare.dirty = true;
    }

    /// Sets the system temporary folder: projects under it are scratch copies, never recorded in
    /// the recent list unless pinned, and dropped from it when it is read next.
    pub fn set_scratch_folder(&mut self, temp: PathBuf) {
        self.start.scratch = Some(temp);
    }

    /// Keeps the recent list in memory from now on: a run that only looks (`--screenshot`)
    /// never writes the person's list.
    /// Its pictures are read at once, so the picture it takes shows them.
    pub fn keep_recent_in_memory(&mut self) {
        if let Some(s) = self.start.screen.as_mut() {
            s.file = None;
        }
        self.start.inline = true;
        self.start.loader = None;
    }

    /// Sets how the start screen asks whether a folder holds a project and for its thumbnail
    /// (a test makes every folder present).
    /// The pictures are then read when asked for.
    pub fn set_recent_probe(&mut self, exists: Exists, thumb: Thumb) {
        self.start.probe = Some((exists, thumb));
        if let Some(s) = self.start.screen.as_mut() {
            s.exists = exists;
            s.thumb = thumb;
        }
        self.start.inline = true;
        self.start.loader = None;
        self.start.rows.clear();
        self.start.large.clear();
        self.start.stale = true;
        self.redeclare.dirty = true;
    }

    /// The start screen, when the Studio has one.
    #[must_use]
    pub fn start(&self) -> Option<&Start> {
        self.start.screen.as_ref()
    }

    /// Why the last project did not open, for the body: the open field shows it while it is open.
    pub(super) fn body_reason(&self) -> Option<&str> {
        let reason = self.leaving.refused.as_deref();
        reason.filter(|_| !self.open_popup)
    }

    /// The start screen widget, when the Studio has one, at the window's size in `tree`.
    pub(super) fn start_widget(
        &self,
        tree: &Seen<'_>,
        m: &atlas_ui::widgets::Metrics,
    ) -> Option<atlas_ui::widgets::Widget> {
        let s = self.start.screen.as_ref()?;
        let size = tree
            .root()
            .and_then(|r| tree.layout_abs_rect(r))
            .filter(|r| r.w > 0.0)
            .map(|r| [r.w, r.h]);
        let look = Look {
            theme: &self.look,
            size,
            thumbs: &self.start.handles,
            panel: self.start.panel,
            refused: self.body_reason(),
        };
        Some(view::start_screen(&self.shared, s, &look, m))
    }

    /// Finds the picture nodes after the reconcile (the painter asks for them by node) and
    /// marks the ones whose picture changed to be painted again, and gives the list the focus
    /// when it comes on screen.
    pub(super) fn start_configure(&mut self, tree: &mut UiTree) {
        self.asset_configure(tree);
        let before = std::mem::take(&mut self.start.nodes);
        let list = Self::node(tree, &[BODY, LIST]);
        let shown = self.shared.project.is_none() && list.is_some();
        if shown && !self.start.shown && self.focus_after.is_none() {
            self.focus_after = Some((None, LIST.to_owned()));
        }
        self.start.shown = shown;
        let Some(s) = self.start.screen.as_ref().filter(|_| shown) else {
            return;
        };
        let entries = s.recent.entries();
        let mut nodes = Vec::new();
        for (i, handle) in self.start.handles.iter().enumerate() {
            let Some(h) = handle else { continue };
            let row = row_name(entries, i);
            if let Some(node) = Self::node(tree, &[BODY, LIST, &row, PICTURE]) {
                nodes.push((node, *h));
            }
        }
        if let Some(h) = self.start.panel.filter(|_| s.selected_index().is_some()) {
            if let Some(node) = Self::node(tree, &[BODY, DETAIL, PICTURE]) {
                nodes.push((node, h));
            }
        }
        // A node keeps its painted commands until it is marked: a new picture marks it.
        for (node, h) in &nodes {
            if !before.contains(&(*node, *h)) {
                let _ = tree.mark_paint(*node);
            }
        }
        self.start.nodes = nodes;
    }

    /// The picture of a picture node.
    pub(super) fn start_image(&self, node: UiNode) -> Option<ImageRef> {
        let mut shown = self.start.nodes.iter().chain(&self.start.asset.node);
        let (_, h) = shown.find(|(n, _)| *n == node)?;
        Some(ImageRef {
            image: ImageHandle(*h),
            uv: [0, 0, 1 << 16, 1 << 16],
            tint: Rgba::rgb(255, 255, 255),
            fit: Fit::Cover,
            filter: Filter::Bilinear,
        })
    }

    /// Records the open of the project in `dir` in the recent list; it is the selected one when
    /// the start screen comes back.
    fn remember(&mut self, dir: &Path) {
        let name = self
            .shared
            .project
            .as_ref()
            .map(|p| p.name().to_owned())
            .unwrap_or_default();
        let now = *self.shared.clock_s;
        let temp = self.start.scratch.as_deref();
        let Some(s) = self.start.screen.as_mut() else {
            return;
        };
        let dir = crate::start::recent::full_path(dir);
        let path = dir.to_string_lossy().into_owned();
        let recorded = s.recent.record(&path, &name, now, temp);
        // A project opened without a picture gets one after its first drawn frame.
        let root = self.shared.project.as_ref().and_then(|p| p.root());
        self.start.after_open = root
            .filter(|r| !thumbnail::has_picture(r))
            .map(Path::to_path_buf);
        s.selected = s.recent.newest().map(|e| e.path.clone());
        s.form = false;
        s.first_run = false;
        s.removed = None;
        // A scratch copy leaves the person's list file as it was.
        if recorded {
            if let Err(e) = s.save() {
                self.shared.report(Diagnostic::of(&e, None));
            }
        }
        self.start.stale = true;
    }

    /// After a successful open: the recent list.
    pub(super) fn opened(&mut self, dir: &Path) {
        self.remember(dir);
    }

    /// After a save: the picture request, and the check of the files it wrote, whose problems the
    /// console lists when it ends.
    pub(super) fn saved(&mut self) {
        let Some(root) = self.shared.project.as_ref().and_then(|p| p.root()) else {
            return;
        };
        self.start.picture = Some(root.to_path_buf());
        self.start.after_open = None;
        self.shared.check.saved();
        self.checked();
    }

    /// The problems of the check after a save in the console (what the command `project.check`,
    /// `atlas check` and the MCP server give), in place of the ones before, so a fixed problem
    /// leaves it.
    pub(super) fn checked(&mut self) {
        let Some(checked) = self.shared.check.take_report() else {
            return;
        };
        self.shared.diagnostics.retain(|d| d.origin != CHECK_ORIGIN);
        match checked {
            Ok(problems) => {
                for p in problems {
                    self.shared.report(check_line(p));
                }
            }
            Err(e) => self.shared.report(Diagnostic::of(&e, None)),
        }
    }

    /// `Enter` in the open field: the folder of the entry Locate asked for, then the project.
    pub(super) fn open_field(&mut self, ui: &mut Ui<'_>, dir: &Path) {
        let locating = self.start.screen.as_mut().and_then(|s| s.locating.take());
        if let (Some(old), Some(s)) = (locating, self.start.screen.as_mut()) {
            match s.recent.locate(&old, dir) {
                Ok(_) => {
                    if let Err(e) = s.save() {
                        self.shared.report(Diagnostic::of(&e, None));
                    }
                    self.start.stale = true;
                }
                Err(e) => {
                    // The field stays open on the same entry: the person corrects the path.
                    s.locating = Some(old);
                    self.refuse(&e);
                    return;
                }
            }
        }
        self.ask_project(ui, dir);
    }

    /// The text of the New project folder field.
    fn new_path_text(&self, tree: &UiTree) -> Option<String> {
        let key = key_of(tree, Self::node(tree, &NEW_PATH_AT))?;
        self.fields.text(key).map(str::to_owned)
    }

    /// Whether `node` is the New project folder field.
    pub(super) fn is_new_path(tree: &UiTree, node: atlas_ui::WidgetKey) -> bool {
        key_of(tree, Self::node(tree, &NEW_PATH_AT)) == Some(node)
    }

    /// Creates a project from the chosen template in `path` through `project.create` (the
    /// command the CLI and the MCP server run) and opens it.
    pub(super) fn create_from_start(&mut self, ui: &mut Ui<'_>, path: &str) {
        // A project has no code kind (`hub.md` section 11.6): the default template.
        match create(path.trim(), atlas_cli::TEMPLATES[0]) {
            Ok(dir) => {
                self.ask_project(ui, &dir);
                if self.shared.project.is_some() {
                    self.dialogs.new_path.clear();
                }
            }
            Err(e) => self.refuse(&e),
        }
    }

    /// The folder a start command acts on: its `{path}`, else the selected project's.
    fn target(&self, args: &Value) -> Option<String> {
        arg_text(args, "path").or_else(|| {
            let s = self.start.screen.as_ref()?;
            s.selected_entry().map(|e| e.path.clone())
        })
    }

    /// Writes the list after a change and reads its pictures again; a failed write is a console
    /// line.
    fn start_changed(&mut self) {
        if let Some(Err(e)) = self.start.screen.as_mut().map(Start::save) {
            self.shared.report(Diagnostic::of(&e, None));
        }
        self.start.stale = true;
        self.focus_after = Some((None, LIST.to_owned()));
    }

    /// The selected project's primary action: Open, or Locate when its folder is gone.
    fn start_primary(&mut self, ui: &mut Ui<'_>) {
        let Some(s) = self.start.screen.as_ref() else {
            return;
        };
        let Some(e) = s.selected_entry() else { return };
        let id = if s.present(e) {
            RECENT_OPEN
        } else {
            RECENT_LOCATE
        };
        let args = obj(&[("path", text(&e.path))]);
        self.start_intent(ui, id, &args);
    }

    /// The keys of the list (`hub.md` section 7) and a double click on a row; `false` when the
    /// action is not the start screen's.
    pub(super) fn start_action(&mut self, ui: &mut Ui<'_>, action: &Action) -> bool {
        let Action::Event(d) = action else {
            return false;
        };
        if self.shared.project.is_some() || self.start.screen.is_none() {
            return false;
        }
        let list = Self::node(ui.tree, &[BODY, LIST]);
        // The list keeps the keys, also while a key has put the focus on its selected row.
        let on_list =
            key_of(ui.tree, list) == Some(d.target) || self.row_under(ui.tree, d.target).is_some();
        match &d.event {
            EventKind::Key(k) if k.pressed && k.modifiers == Modifiers::NONE => {
                let form = self.start.screen.as_ref().is_some_and(|s| s.form);
                if k.key == Key::Escape && form {
                    self.start_intent(ui, START_BACK, &obj(&[]));
                    return true;
                }
                if !on_list {
                    return false;
                }
                let page = list
                    .and_then(|l| ui.tree.layout_abs_rect(l))
                    .map_or(1.0, |r| r.h / f32::from(CanvasSize::HubRow.px()));
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "a page is a few dozen rows; the float is the list's height in rows"
                )]
                let page = page.max(1.0) as isize;
                let step = match k.key {
                    Key::Up => Step::By(-1),
                    Key::Down => Step::By(1),
                    Key::PageUp => Step::By(-page),
                    Key::PageDown => Step::By(page),
                    Key::Home => Step::First,
                    Key::End => Step::Last,
                    Key::Enter => {
                        self.start_primary(ui);
                        return true;
                    }
                    Key::Delete => {
                        self.start_intent(ui, RECENT_REMOVE, &obj(&[]));
                        return true;
                    }
                    _ => return false,
                };
                if let Some(s) = self.start.screen.as_mut() {
                    s.step(step);
                }
                self.ring_selected(ui);
                true
            }
            EventKind::DoubleClick { .. } => {
                let Some(path) = self.row_under(ui.tree, d.target) else {
                    return false;
                };
                let args = obj(&[("path", text(&path))]);
                self.start_intent(ui, START_SELECT, &args);
                self.start_primary(ui);
                true
            }
            _ => false,
        }
    }

    /// Puts the keyboard focus on the selected row, so its ring shows (hub.md 11.8).
    fn ring_selected(&self, ui: &mut Ui<'_>) {
        let Some(s) = self.start.screen.as_ref() else {
            return;
        };
        let Some(i) = s.selected_index() else { return };
        let row = row_name(s.recent.entries(), i);
        if let Some(key) = key_of(ui.tree, Self::node(ui.tree, &[BODY, LIST, &row])) {
            let _ = ui.router.move_focus(ui.tree, key, ui.out);
        }
    }

    /// The folder of the project whose row holds the node `target`.
    fn row_under(&self, tree: &UiTree, target: atlas_ui::WidgetKey) -> Option<String> {
        let s = self.start.screen.as_ref()?;
        let list = Self::node(tree, &[BODY, LIST])?;
        let mut node = tree.find(target)?;
        loop {
            let parent = tree.parent(node)?;
            if parent == list {
                break;
            }
            node = parent;
        }
        let key = tree.local_key(node)?;
        let entries = s.recent.entries();
        (0..entries.len())
            .find(|i| LocalKey::named(&row_name(entries, *i)) == key)
            .and_then(|i| entries.get(i))
            .map(|e| e.path.clone())
    }

    /// Carries out a start screen command; `false` when `id` is not one.
    pub(super) fn start_intent(&mut self, ui: &mut Ui<'_>, id: &str, args: &Value) -> bool {
        let path = self.target(args);
        match id {
            PROJECT_NEW => {
                self.leaving.refused = None;
                if let Some(s) = self.start.screen.as_mut() {
                    s.form = true;
                }
                self.focus_after = Some((None, NEW_PATH.to_owned()));
            }
            PROJECT_CREATE => {
                if let Some(p) = self.new_path_text(ui.tree) {
                    self.create_from_start(ui, &p);
                }
            }
            RECENT_OPEN => {
                if let Some(p) = path {
                    self.ask_project(ui, Path::new(&p));
                }
            }
            START_SCENE => {
                if let Some(p) = path {
                    if let Some(s) = self.start.screen.as_mut() {
                        s.without_scene = true;
                    }
                    self.ask_project(ui, Path::new(&p));
                    if let Some(s) = self.start.screen.as_mut() {
                        s.without_scene = false;
                    }
                }
            }
            RECENT_PIN | RECENT_REMOVE => {
                self.leaving.refused = None;
                if let (Some(p), Some(s)) = (path, self.start.screen.as_mut()) {
                    if id == RECENT_PIN {
                        s.recent.toggle_pin(&p);
                    } else if let Some(e) = s.recent.get(&p).cloned() {
                        s.recent.remove(&p);
                        s.removed = Some(e);
                        s.keep_selection();
                    }
                    self.start_changed();
                }
            }
            START_UNDO => {
                if let Some(s) = self.start.screen.as_mut() {
                    if let Some(e) = s.removed.take() {
                        s.recent.restore(e);
                        s.keep_selection();
                    }
                }
                self.start_changed();
            }
            RECENT_LOCATE => {
                if let Some(s) = self.start.screen.as_mut() {
                    s.locating = path;
                }
                self.intent(ui, crate::commands::OPEN, &obj(&[]));
            }
            START_SELECT => {
                if let (Some(p), Some(s)) = (path, self.start.screen.as_mut()) {
                    if s.recent.get(&p).is_some() {
                        s.selected = Some(p);
                    }
                }
                // Enter on a focused row also activates it after it opened the project.
                if self.shared.project.is_none() {
                    self.focus_after = Some((None, LIST.to_owned()));
                }
            }
            START_MORE => {
                let button = Self::node(ui.tree, &MORE_AT);
                if let Some(anchor) = button.and_then(|b| ui.tree.layout_abs_rect(b)) {
                    self.open_popup_at(ui, &[BODY, MORE_MENU], anchor);
                }
            }
            START_COPY_PATH => {
                if let Some(p) = path {
                    self.copy(&p);
                }
            }
            START_BACK => {
                if let Some(s) = self.start.screen.as_mut() {
                    s.form = s.recent.entries().is_empty();
                }
                self.leaving.refused = None;
                self.focus_after = Some((None, LIST.to_owned()));
            }
            _ => return false,
        }
        true
    }
}

/// Runs `project.create` with `template` in `path` and returns the new project's folder.
fn create(path: &str, template: &str) -> Result<PathBuf> {
    let mut registry = Registry::new();
    atlas_project::register(&mut registry)?;
    atlas_cli::register_project_commands(&mut registry)?;
    let mut dispatcher = Dispatcher::new(registry, HostKind::Editor);
    let actor = Actor::person(crate::project::STUDIO_ACTOR)?;
    dispatcher.set_grants(&actor, Grants::read_only().with(atlas_command::Tier::Edit));
    let mut host = atlas_project::ProjectHost::default();
    let args = obj(&[("path", text(path)), ("template", text(template))]);
    dispatcher.run(&mut host, &actor, &Request::new("project.create", args))?;
    Ok(PathBuf::from(path))
}

/// A problem of `project.check` as a console line of origin `check`: the message names the
/// document and the code is shown once.
fn check_line(p: atlas_cli::Problem) -> Diagnostic {
    let message = p
        .message
        .strip_prefix(&format!("{}: ", p.code))
        .unwrap_or(&p.message)
        .to_owned();
    Diagnostic {
        message: format!("{}: {message}", p.path),
        fix: (!p.hint.is_empty()).then_some(p.hint),
        entity: None,
        level: atlas_core::Severity::Error,
        origin: CHECK_ORIGIN,
        time_s: 0,
        count: 1,
        id: 0,
        category: atlas_core::ErrorCode::parse(&p.code)
            .map(|c| c.category())
            .unwrap_or_default(),
        code: p.code,
    }
}
