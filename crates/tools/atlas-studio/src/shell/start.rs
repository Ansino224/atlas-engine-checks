//! The start screen in the shell: the recent list of the person, the New project form through
//! `project.create`, the open options, the thumbnails the host paints, and the console's
//! `project.check` after each save.

use std::path::{Path, PathBuf};

use atlas_command::{Actor, Dispatcher, Grants, HostKind, Registry, Request};
use atlas_core::Result;
use atlas_reflect::Value;
use atlas_ui::paint::{Filter, Fit, ImageHandle, ImageRef};
use atlas_ui::{UiNode, UiTree};
use atlas_ui_host::Ui;
use atlas_ui_style::Rgba;

use super::{key_of, Studio};
use crate::chrome::BODY;
use crate::commands::{
    PROJECT_CREATE, PROJECT_NEW, RECENT_LOCATE, RECENT_OPEN, RECENT_PIN, RECENT_REMOVE, START_SCENE,
};
use crate::panel::{arg_text, Diagnostic};
use crate::project::{obj, text};
use crate::start::recent::RecentProjects;
use crate::start::thumbnail::Thumbnails;
use crate::start::view::{FORM, LIST, NEW_PATH, THUMB};
use crate::start::{Exists, Start, Thumb};

/// What the shell keeps for the start screen.
#[derive(Debug, Default)]
pub(crate) struct StartShell {
    pub(crate) screen: Option<Start>,
    /// The image handle of each recent row, in the order shown.
    pub(crate) handles: Vec<Option<u32>>,
    /// Thumbnails read again before the start screen shows next.
    pub(crate) stale: bool,
    /// Pictures the host has not been given yet.
    images: Option<Thumbnails>,
    /// The thumbnail nodes of the last frame and their handles.
    nodes: Vec<(UiNode, u32)>,
    /// The project folder saved since the window last wrote its thumbnail.
    saved: Option<PathBuf>,
    /// The probes a test set, kept for a list set after them.
    probe: Option<(Exists, Thumb)>,
}

/// The origin of the diagnostics of `project.check`.
pub(crate) const CHECK_ORIGIN: &str = "check"; // fixed: the console's source word for checks

impl Studio {
    /// Shows the start screen when no project is open, over the recent list in `file` (the
    /// person's state folder; a missing file is an empty list, a damaged one an empty list and a
    /// console line).
    pub fn set_recent_file(&mut self, file: PathBuf) {
        let (recent, problem) = RecentProjects::load(&file);
        if let Some(e) = problem {
            self.shared.report(Diagnostic::of(&e, None));
        }
        let mut screen = Start::new(file, recent);
        if let Some((exists, thumb)) = self.start.probe {
            screen.exists = exists;
            screen.thumb = thumb;
        }
        self.start.screen = Some(screen);
        self.start.stale = true;
        self.redeclare.dirty = true;
    }

    /// Sets how the start screen asks whether a folder holds a project and for its thumbnail
    /// (a test makes every folder present).
    pub fn set_recent_probe(&mut self, exists: Exists, thumb: Thumb) {
        self.start.probe = Some((exists, thumb));
        if let Some(s) = self.start.screen.as_mut() {
            s.exists = exists;
            s.thumb = thumb;
        }
        self.start.stale = true;
        self.redeclare.dirty = true;
    }

    /// The start screen, when the Studio has one.
    #[must_use]
    pub fn start(&self) -> Option<&Start> {
        self.start.screen.as_ref()
    }

    /// The thumbnails the host's painter needs, when they changed since the last call.
    pub fn take_images(&mut self) -> Option<Thumbnails> {
        if self.start.stale && self.shared.project.is_none() {
            self.refresh_thumbnails();
        }
        self.start.images.take()
    }

    /// The project folder saved since the last call: the window then writes its thumbnail
    /// from the viewport's picture.
    pub fn take_saved(&mut self) -> Option<PathBuf> {
        self.start.saved.take()
    }

    fn refresh_thumbnails(&mut self) {
        self.start.stale = false;
        let Some(s) = self.start.screen.as_ref() else {
            return;
        };
        let mut pictures = Vec::new();
        self.start.handles = s
            .recent
            .entries()
            .iter()
            .map(|e| {
                let picture = (s.thumb)(Path::new(&e.path))?;
                pictures.push(picture);
                u32::try_from(pictures.len() - 1).ok()
            })
            .collect();
        self.start.images = Some(Thumbnails(pictures));
        self.redeclare.dirty = true;
    }

    /// Why the last project did not open, for the body: the open field shows it while it is open.
    pub(super) fn body_reason(&self) -> Option<&str> {
        let reason = self.leaving.refused.as_deref();
        reason.filter(|_| !self.open_popup)
    }

    /// The start screen widget, when the Studio has one.
    pub(super) fn start_widget(
        &self,
        m: &atlas_ui::widgets::Metrics,
    ) -> Option<atlas_ui::widgets::Widget> {
        let s = self.start.screen.as_ref()?;
        Some(crate::start::view::start_screen(
            &self.shared,
            s,
            &self.start.handles,
            self.body_reason().map(|r| (r, &self.look)),
            m,
        ))
    }

    /// Finds the thumbnail nodes after the reconcile (the painter asks for them by node).
    pub(super) fn start_configure(&mut self, tree: &UiTree) {
        self.start.nodes.clear();
        if self.shared.project.is_some() {
            return;
        }
        for (i, handle) in self.start.handles.iter().enumerate() {
            let Some(h) = handle else { continue };
            let row = format!("r{i}");
            if let Some(node) = Self::node(tree, &[BODY, LIST, &row, THUMB]) {
                self.start.nodes.push((node, *h));
            }
        }
    }

    /// The picture of a thumbnail node.
    pub(super) fn start_image(&self, node: UiNode) -> Option<ImageRef> {
        let (_, h) = self.start.nodes.iter().find(|(n, _)| *n == node)?;
        Some(ImageRef {
            image: ImageHandle(*h),
            uv: [0, 0, 1 << 16, 1 << 16],
            tint: Rgba::rgb(255, 255, 255),
            fit: Fit::Cover,
            filter: Filter::Bilinear,
        })
    }

    /// Records the open of the project in `dir` in the recent list.
    fn remember(&mut self, dir: &Path) {
        let name = self
            .shared
            .project
            .as_ref()
            .map(|p| p.name().to_owned())
            .unwrap_or_default();
        let now = self.shared.clock_s;
        let Some(s) = self.start.screen.as_mut() else {
            return;
        };
        let dir = crate::start::recent::full_path(dir);
        s.recent.touch(&dir.to_string_lossy(), &name, now);
        if let Err(e) = s.recent.save(&s.file) {
            self.shared.report(Diagnostic::of(&e, None));
        }
        self.start.stale = true;
    }

    /// After a successful open: the recent list.
    pub(super) fn opened(&mut self, dir: &Path) {
        self.remember(dir);
    }

    /// After a save: the thumbnail request and the checks of `project.check` in the console,
    /// through its library entry (`atlas_cli::check_folder` and `problems`, what the command,
    /// `atlas check` and the MCP server run). The previous checks are replaced, so a fixed
    /// problem leaves the console.
    pub(super) fn saved(&mut self) {
        let Some(root) = self.shared.project.as_ref().and_then(|p| p.root()) else {
            return;
        };
        let root = root.to_path_buf();
        let result = atlas_cli::check_folder(&root, atlas_cli::Mode::Check);
        self.start.saved = Some(root);
        self.shared.diagnostics.retain(|d| d.origin != CHECK_ORIGIN);
        match result {
            Ok(summary) => {
                for p in atlas_cli::problems(&summary) {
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
                    if let Err(e) = s.recent.save(&s.file) {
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
        let key = key_of(tree, Self::node(tree, &[BODY, FORM, NEW_PATH]))?;
        self.fields.text(key).map(str::to_owned)
    }

    /// Whether `node` is the New project folder field.
    pub(super) fn is_new_path(tree: &UiTree, node: atlas_ui::WidgetKey) -> bool {
        key_of(tree, Self::node(tree, &[BODY, FORM, NEW_PATH])) == Some(node)
    }

    /// Creates a project from the chosen template in `path` through `project.create` (the
    /// command the CLI and the MCP server run) and opens it.
    pub(super) fn create_from_start(&mut self, ui: &mut Ui<'_>, path: &str) {
        let template = self
            .start
            .screen
            .as_ref()
            .and_then(|s| atlas_cli::TEMPLATES.get(s.template))
            .copied()
            .unwrap_or(atlas_cli::TEMPLATES[0]);
        match create(path.trim(), template) {
            Ok(dir) => {
                self.ask_project(ui, &dir);
                if self.shared.project.is_some() {
                    if let Some(s) = self.start.screen.as_mut() {
                        s.form = false;
                        self.dialogs.new_path.clear();
                    }
                }
            }
            Err(e) => self.refuse(&e),
        }
    }

    /// Carries out a start screen command; `false` when `id` is not one.
    pub(super) fn start_intent(&mut self, ui: &mut Ui<'_>, id: &str, args: &Value) -> bool {
        let path = arg_text(args, "path");
        match id {
            PROJECT_NEW => {
                self.leaving.refused = None;
                if let Some(s) = self.start.screen.as_mut() {
                    s.form = true;
                    if let Some(t) = arg_text(args, "template") {
                        if let Some(i) = atlas_cli::TEMPLATES.iter().position(|x| *x == t) {
                            s.template = i;
                        }
                    }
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
            RECENT_PIN | RECENT_REMOVE => {
                self.leaving.refused = None;
                if let (Some(p), Some(s)) = (path, self.start.screen.as_mut()) {
                    if id == RECENT_PIN {
                        s.recent.toggle_pin(&p);
                    } else {
                        s.recent.remove(&p);
                    }
                    if let Err(e) = s.recent.save(&s.file) {
                        self.shared.report(Diagnostic::of(&e, None));
                    }
                    self.start.stale = true;
                }
            }
            RECENT_LOCATE => {
                if let Some(s) = self.start.screen.as_mut() {
                    s.locating = path;
                }
                self.intent(ui, crate::commands::OPEN, &obj(&[]));
            }
            START_SCENE => {
                if let Some(s) = self.start.screen.as_mut() {
                    s.without_scene = !s.without_scene;
                }
            }
            _ => return false,
        }
        true
    }
}

/// Runs `project.create` with `template` in `path` and returns the folder.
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
        code: p.code,
    }
}
