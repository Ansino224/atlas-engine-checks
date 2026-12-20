//! The Files panel (studio-ux-v2 section 6, row 3; the canvas's left column under the scene):
//! the files of the open project as a tree, folders first, each level indented, an icon per kind
//! of file. It lists the folder when a project opens and again when the live watcher sees a file
//! change, appear or go ([`list`]); links and hidden folders (`.atlas`, `.git`) stay out, as in
//! every listing of `atlas-assets`.
//!
//! A press on a folder folds it (kept in the person's layer of the project), a double click on a
//! scene opens it; click, `Ctrl`+click, `Shift`+click and `Ctrl+A` select rows as in the
//! Hierarchy (FB-2, `Shared::files`); the row's menu and the keys of [`FILES_KEYS_WHEN`] open a
//! scene, rename, copy, copy the path of a file, make a folder and delete the selection to the
//! Recycle Bin after one confirmation ([`edit`]); a model dragged into the view or the hierarchy
//! is placed there, and a file dragged onto an inspector field that takes its kind is set
//! ([`super::inspector`]).

use std::collections::BTreeSet;
use std::path::PathBuf;

use atlas_command::CommandSpec;
use atlas_reflect::Value;
use atlas_ui::commands::Context;
use atlas_ui::input::{Button, EventKind, HitMode, Modifiers, NodeProps, PointerKind};
use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len, Rect};
use atlas_ui::widgets::{
    menu, text_field, Access, FieldKind, MenuEntry, MenuItemSpec, Metrics, Role, Widget,
};
use atlas_ui::{Action, Decl, LocalKey, NodeKind, StyleOverrides, UiNode, UiTree};
use atlas_ui_style::{ColorRole, Component, Rgba, StudioIcon, Theme};
use atlas_ui_text::{FieldEvent, FieldSpec};

use crate::commands::{spec, SCENE_OPEN};
use crate::look::{icon, icon_in, ICON_LIST, ROW_H, ROW_INDENT};
use crate::panel::{
    arg_text, Diagnostic, FieldDecl, Panel, PanelCx, PanelDecl, PanelEvent, PanelView, Shared,
    CONTENT,
};
use crate::project::{obj, text};
use crate::selection::Pick;

#[path = "files_edit.rs"]
pub mod edit;
#[path = "files_list.rs"]
pub mod list;

pub use list::Listing;
use list::{extension, load_folded, rows_of, save_folded, Row};

/// The slot id.
pub const ID: &str = "atlas.files";
/// The name of the list of rows.
pub const LIST: &str = "list";
/// The name of the row menu.
pub const MENU: &str = "menu";
/// The name of the rename field in a row.
pub const RENAME_FIELD: &str = "rename";
/// Opens a scene (`{path}`, none takes the pressed row), asked first over unsaved work.
pub const OPEN: &str = "files.open";
/// Renames a file in place (`{path}`, none takes the pressed row; with `name`, at once).
pub const RENAME: &str = "files.rename";
/// Makes a folder in a folder or beside a file (`{path}`) and names it in place.
pub const NEW_FOLDER: &str = "files.new_folder";
/// Puts the path of a file on the clipboard (`{path}`).
pub const COPY_PATH: &str = "files.copy_path";
/// Shows the pressed file in the system's file manager.
pub const SHOW_IN_FOLDER: &str = "files.show_in_folder";
/// Moves the selected files and folders to the Recycle Bin after one confirmation (`{path}`
/// alone when it is not selected).
pub const DELETE: &str = "files.delete";
/// Copies the pressed file beside it (`{path}`).
pub const DUPLICATE: &str = "files.duplicate";
/// Selects every row of the panel.
pub const SELECT_ALL: &str = "files.select_all";
/// When the keys of Files act: while it has the focus, so the scene's `Delete` or `Ctrl+D` are
/// not the panel's.
pub const FILES_KEYS_WHEN: &str = "panel.focused == 'atlas.files'"; // fixed: the slot id above
/// The keys of the Files commands (studio-ux 9.1, FB-4), each remappable.
const KEYS: [(&str, &str); 7] = [
    (RENAME, "F2"),
    (NEW_FOLDER, "Ctrl+Shift+N"),
    (COPY_PATH, "Ctrl+Shift+C"),
    (SHOW_IN_FOLDER, "Ctrl+Alt+R"),
    (DELETE, "Delete"),
    (DUPLICATE, "Ctrl+D"),
    (SELECT_ALL, "Ctrl+A"),
]; // fixed: the keys of studio-ux 9.1, as Godot's FileSystem dock

/// Whether `id` is a command of Files whose key acts only while Files has the focus.
#[must_use]
pub fn is_files_key(id: &str) -> bool {
    KEYS.iter().any(|(k, _)| *k == id)
}
/// When [`SHOW_IN_FOLDER`] is offered.
const SHOWABLE: &str = "files.row && dialogs.any"; // fixed: [`PRESSED`] with the system's dialogs
/// The context key that is set while a row is the pressed one.
const PRESSED: &str = "files.row"; // fixed: a context key of the `when` clauses
/// The context key that is set while a scene is the pressed row.
const PRESSED_SCENE: &str = "files.scene"; // fixed: a context key of the `when` clauses
/// The most rows the panel shows (it is not a virtual list yet, L-studio-53).
const SHOWN: usize = 2000; // fixed: a bound on the nodes of one panel, far above a small project
/// The alpha of the pressed row's accent fill, as a secondary row of the hierarchy.
const PRESSED_FILL: u8 = 0x21; // fixed: 13 percent (studio-ux-v2 5.1)
/// The padding of the list inside the panel.
const PAD: f32 = 6.0; // fixed: studio-visual-language 5.6, the canvas list padding

/// Whether a project path is a model file the engine imports.
#[must_use]
pub fn is_model(path: &str) -> bool {
    matches!(extension(path), "gltf" | "glb")
}

/// Whether the file at `path` is a scene, by its header line.
fn is_scene(shared: &Shared, path: &str) -> bool {
    let listing = shared.live.as_ref().map(crate::live::LiveFiles::listing);
    listing.and_then(|l| l.document_type(path)) == Some("scene")
}

/// The icon of a row and its colour role (`None` for the icon's own colour).
fn kind_of(row: &Row) -> (StudioIcon, Option<ColorRole>) {
    if row.folder {
        return (StudioIcon::Folder, None);
    }
    let icon = match extension(&row.name).to_ascii_lowercase().as_str() {
        "atl" if row.path.starts_with("scenes/") => {
            return (StudioIcon::Scene, Some(ColorRole::FocusRing));
        }
        "atl" if row.path.starts_with("materials/") => StudioIcon::Material,
        "as" => StudioIcon::ScriptAs,
        "lua" => StudioIcon::ScriptLua,
        "rs" => StudioIcon::ScriptRust,
        "wav" | "ogg" | "qoa" | "mp3" | "flac" => StudioIcon::Audio,
        "gltf" | "glb" => StudioIcon::Mesh,
        "png" | "jpg" | "jpeg" => StudioIcon::Image,
        "wgsl" => StudioIcon::Shader,
        "ttf" | "otf" => StudioIcon::Font,
        _ => StudioIcon::File,
    };
    (icon, None)
}

/// The content node of the panel `id` in the window's tree, when it is shown.
fn content_of(tree: &UiTree, id: &str) -> Option<UiNode> {
    let (slot, content) = (LocalKey::named(id), LocalKey::named(CONTENT));
    let mut stack = vec![tree.root()?];
    while let Some(n) = stack.pop() {
        if tree.local_key(n) == Some(slot) && tree.kind(n) == Some(NodeKind::Panel) {
            let found = tree
                .children(n)
                .find(|c| tree.local_key(*c) == Some(content));
            if found.is_some() {
                return found;
            }
        }
        stack.extend(tree.children(n));
    }
    None
}

fn holds(r: Rect, [x, y]: [f32; 2]) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

/// The command a file dropped at `at` (window pixels) runs: placed in the view or under a row of
/// the hierarchy, or set on an inspector field.
fn drop_command(tree: &UiTree, path: &str, at: [f32; 2]) -> Option<(&'static str, Value)> {
    let over = |id: &str| {
        let node = content_of(tree, id)?;
        tree.layout_abs_rect(node).filter(|r| holds(*r, at))?;
        Some(node)
    };
    let args = |at: [f32; 2]| {
        let point = at.map(|v| Value::Float(f64::from(v))).to_vec();
        obj(&[("path", text(path)), ("at", Value::List(point))])
    };
    if let Some(content) = over(crate::viewport::panel::ID) {
        let view = crate::viewport::panel::view_node(tree, content)?;
        let r = tree.layout_abs_rect(view).filter(|r| holds(*r, at))?;
        let local = args([at[0] - r.x, at[1] - r.y]);
        return is_model(path).then_some((crate::viewport::place::PLACE, local));
    }
    if over(super::hierarchy::ID).is_some() {
        return is_model(path).then(|| (super::hierarchy::several::DROP_MODEL, args(at)));
    }
    over(super::inspector::ID).map(|_| (super::inspector_asset::DROP, args(at)))
}

/// Asks the shell to open the scene at `path`; another file opens nothing.
fn open_scene(shared: &mut Shared, path: &str) {
    if is_scene(shared, path) {
        let _ = shared.run(SCENE_OPEN, obj(&[("path", text(path))]));
    }
}

/// Asks the shell to show the file or folder at the project path `path`.
fn show_in_folder(shared: &mut Shared, path: &str) {
    let root = shared.project.as_ref().and_then(|p| p.root());
    if let Some(full) = root.map(|r| r.join(path)) {
        let args = obj(&[("path", text(&full.to_string_lossy()))]);
        let _ = shared.run(crate::commands::SHOW_IN_FOLDER, args);
    }
}

/// The Files panel.
#[derive(Debug, Default)]
pub struct Files {
    /// The folder and the listing's revision the rows were made from.
    seen: Option<(PathBuf, Option<u64>)>,
    rows: Vec<Row>,
    rebuild: bool,
    /// The folders folded, by project path.
    folded: BTreeSet<String>,
    /// The row pressed last: what the commands act on.
    pressed: Option<Row>,
    /// The row being renamed.
    renaming: Option<String>,
    rename_refused: bool,
    /// The folders made here since the last listing: the watcher sees files only, so an empty
    /// folder comes with the next listing.
    made: BTreeSet<String>,
    /// The file being dragged.
    drag: Option<String>,
    /// The count of the last [`Shared::reveal_file`] request carried out.
    revealed: u64,
    /// The modifiers of the last press: a click selects by them.
    modifiers: Modifiers,
    /// The paths the last delete asked about: only the confirmation of those deletes them.
    asked: Option<Vec<String>>,
}

impl Files {
    /// Makes the rows again when the project, the live watcher's listing (it is made, and its
    /// errors reported, by `crate::live`) or a fold changed.
    fn refresh(&mut self, shared: &Shared) {
        let root = shared
            .project
            .as_ref()
            .and_then(crate::project::Project::root);
        let listing = shared.live.as_ref().map(crate::live::LiveFiles::listing);
        let key = root.map(|r| (r.to_path_buf(), listing.and_then(Listing::revision)));
        if key == self.seen && !self.rebuild {
            return;
        }
        if key.as_ref().map(|k| &k.0) != self.seen.as_ref().map(|k| &k.0) {
            self.folded = root.map(load_folded).unwrap_or_default();
            self.renaming = None;
            self.made.clear();
        }
        self.rows = match (root, listing) {
            (Some(root), Some(l)) => {
                let made = self.made.iter().filter(|p| root.join(p).is_dir());
                let folders: Vec<String> = l.folders().iter().chain(made).cloned().collect();
                rows_of(l.paths(), &folders, &self.folded)
            }
            _ => Vec::new(),
        };
        self.seen = key;
        self.rebuild = false;
        let rows = &self.rows;
        self.pressed = self
            .pressed
            .take()
            .filter(|p| rows.iter().any(|r| r.path == p.path));
    }

    /// Presses the row of a file asked for ([`Shared::reveal_file`]), its folders unfolded, and
    /// scrolls to it.
    fn reveal(&mut self, shared: &Shared) -> Option<(Vec<String>, f32)> {
        let (n, path) = shared.reveal_file.as_ref()?;
        if *n == self.revealed {
            return None;
        }
        // A project that just opened is not listed yet: asked again when it is.
        self.seen.as_ref()?.1?;
        self.revealed = *n;
        let parts: Vec<&str> = path.split('/').collect();
        for n in 1..parts.len() {
            self.folded.remove(&parts[..n].join("/"));
        }
        self.rebuild = true;
        self.refresh(shared);
        let at = self.rows.iter().position(|r| r.path == *path)?;
        self.pressed = self.rows.get(at).cloned();
        let top = ROW_H * (at as f32 - 1.0).max(0.0);
        Some((vec![CONTENT.to_owned(), LIST.to_owned()], top))
    }

    fn row_widget(&self, row: &Row, m: &Metrics, theme: &Theme, selected: bool) -> Widget {
        let mut style = LayoutStyle::row();
        style.height = Len::Px(ROW_H);
        style.min_height = Len::Px(ROW_H);
        style.shrink = 0.0;
        let indent = ROW_INDENT[1] + ROW_INDENT[0] * row.depth as f32;
        style.padding = Edges {
            start: Len::Px(indent),
            end: Len::Px(ROW_INDENT[1]),
            top: Len::Px(0.0),
            bottom: Len::Px(0.0),
        };
        if let Container::Stack(s) = &mut style.container {
            s.align = Align::Center;
            s.gap = Len::Px(crate::look::BAR_BUTTON_GAP);
        }
        let (kind, tint) = kind_of(row);
        let mark = match tint {
            Some(role) => icon_in("icon", kind, ICON_LIST, theme.color(role)),
            None => icon("icon", kind, ICON_LIST, theme),
        };
        let mut decl = Decl::named(&row.path, NodeKind::Panel).component(Component::TreeRow);
        if selected {
            let fill = Rgba {
                a: PRESSED_FILL,
                ..theme.color(ColorRole::Accent)
            }
            .over(theme.color(ColorRole::BgPanel));
            decl = decl.overrides(StyleOverrides {
                bg: Some(fill),
                border: Some(fill),
                ..StyleOverrides::NONE
            });
        }
        let folded = self.folded.contains(&row.path);
        let w = Widget::new(decl)
            .with_layout(style)
            .with_props(NodeProps::new().reacts().capture_on_press())
            .with_access(Access {
                expanded: row.folder.then_some(!folded),
                ..Access::new(Role::Label, &row.name)
            })
            .child(mark);
        if self.renaming.as_deref() == Some(row.path.as_str()) {
            let name = &row.name;
            let f = text_field(RENAME_FIELD, m, name, "", FieldKind::Text, false, false);
            return w.child(f);
        }
        let mut name = LayoutStyle::for_kind(NodeKind::Label);
        name.shrink = 1.0;
        name.min_width = Len::Px(0.0);
        let w = w.child(
            Widget::new(
                Decl::named("name", NodeKind::Label)
                    .component(Component::Text)
                    .text(row.name.as_str()),
            )
            .with_layout(name)
            .with_props(NodeProps::new().hit(HitMode::Pass)),
        );
        if !row.folder {
            return w;
        }
        // The fold mark stands at the right edge, so the names stay in line.
        let mut gap = LayoutStyle::row();
        gap.grow = 1.0;
        let chevron = if folded {
            StudioIcon::ChevronRight
        } else {
            StudioIcon::ChevronDown
        };
        let tone = theme.color(ColorRole::TextTertiary);
        w.child(Widget::new(Decl::named("gap", NodeKind::Container)).with_layout(gap))
            .child(
                icon_in("fold", chevron, ICON_LIST, tone)
                    .with_props(NodeProps::new().hit(HitMode::Pass)),
            )
    }

    /// The menu of the pressed row: what the Studio can do with it.
    fn menu(&self, m: &Metrics, shared: &Shared) -> Widget {
        let mut entries = Vec::new();
        if let Some(row) = &self.pressed {
            for (id, command, offered) in [
                ("open", OPEN, is_scene(shared, &row.path)),
                ("rename", RENAME, edit::is_renamable(&row.path)),
                ("duplicate", DUPLICATE, !row.folder),
                ("new_folder", NEW_FOLDER, true),
                ("copy_path", COPY_PATH, true),
                ("show_in_folder", SHOW_IN_FOLDER, *shared.dialogs),
                ("delete", DELETE, Self::deletes(shared, Some(&row.path))),
            ] {
                if offered {
                    let title = shared.text(&format!("cmd.{command}"), &[]);
                    let mut spec = MenuItemSpec::new(id, &title);
                    spec.command = Some((command.to_owned(), obj(&[("path", text(&row.path))])));
                    entries.push(MenuEntry::Item(spec));
                }
            }
        }
        menu(MENU, m, &entries)
    }

    /// The project paths of the rows, top to bottom (the order a `Shift` range follows).
    fn order(&self) -> Vec<&str> {
        self.rows.iter().map(|r| r.path.as_str()).collect()
    }

    /// What a delete of `path` (none: the selection) takes: the selection when `path` is in it.
    fn delete_list(shared: &Shared, path: Option<&str>) -> Vec<String> {
        let selected = shared.files.ids();
        let list = match path {
            Some(p) if !selected.iter().any(|s| s == p) => vec![p.to_owned()],
            _ => selected.to_vec(),
        };
        edit::to_delete(shared, &list)
    }

    /// Whether a delete of `path` (none: the selection) has something to take and a bin.
    fn deletes(shared: &Shared, path: Option<&str>) -> bool {
        shared.bin.is_some() && !Self::delete_list(shared, path).is_empty()
    }

    /// Delete: asks once (the names and the documents that name them), then the confirmation
    /// runs [`DELETE`] again with the paths it asked about, and those go to the Recycle Bin.
    fn delete(&mut self, shared: &mut Shared, args: &Value) {
        let confirmed = args.field("confirmed") == Some(&Value::Bool(true));
        let asked: Option<Vec<String>> = match args.field("paths") {
            Some(Value::List(items)) => Some(
                items
                    .iter()
                    .filter_map(|v| match v {
                        Value::Str(s) => Some(s.clone()),
                        _ => None,
                    })
                    .collect(),
            ),
            _ => None,
        };
        if confirmed {
            // Only the paths the person was asked about go: no other caller skips the question.
            if asked.is_none() || self.asked.take() != asked {
                return;
            }
            let paths = asked.unwrap_or_default();
            match edit::delete(shared, &paths) {
                Ok(()) => {
                    shared.files.clear();
                    self.pressed = None;
                    self.made.retain(|m| !paths.contains(m));
                    self.rebuild = true;
                }
                Err(e) => shared.report(Diagnostic::of(&e, None)),
            }
            return;
        }
        if shared.bin.is_none() {
            return;
        }
        let paths = Self::delete_list(shared, arg_text(args, "path").as_deref());
        if paths.is_empty() {
            return;
        }
        let referrers = edit::referrers_of(shared, &paths);
        let list = |l: &[String]| Value::List(l.iter().map(|p| text(p)).collect());
        let with = obj(&[("paths", list(&paths)), ("confirmed", Value::Bool(true))]);
        let ask = obj(&[
            ("action", text("delete")),
            ("names", list(&paths)),
            ("referrers", list(&referrers)),
            ("then", text(DELETE)),
            ("with", with),
        ]);
        self.asked = Some(paths);
        let _ = shared.run(crate::commands::CONFIRM, ask);
    }

    /// The row a node is in.
    fn row_at(&self, cx: &PanelCx<'_>, node: Option<UiNode>) -> Option<Row> {
        let list = LocalKey::named(LIST);
        let mut n = node?;
        loop {
            let parent = cx.tree.parent(n)?;
            if cx.tree.local_key(parent) == Some(list) {
                let key = cx.tree.local_key(n)?;
                let mut rows = self.rows.iter();
                return rows.find(|r| LocalKey::named(&r.path) == key).cloned();
            }
            n = parent;
        }
    }

    fn toggle(&mut self, shared: &mut Shared, path: &str) {
        if !self.folded.remove(path) {
            self.folded.insert(path.to_owned());
        }
        self.rebuild = true;
        let root = shared
            .project
            .as_ref()
            .and_then(crate::project::Project::root);
        if let Some(Err(e)) = root.map(|r| save_folded(r, &self.folded)) {
            shared.report(Diagnostic::of(&e, None));
        }
    }

    fn start_rename(&mut self, cx: &mut PanelCx<'_>, path: &str) {
        self.renaming = Some(path.to_owned());
        self.rename_refused = false;
        cx.focus_field = Some(RENAME_FIELD.to_owned());
    }

    /// Renames `path` to `name`; a refusal is reported and the field stays.
    fn rename(&mut self, shared: &mut Shared, path: &str, name: &str) {
        match edit::rename(shared, path, name) {
            Ok(to) => {
                self.renaming = None;
                crate::shaders::renamed(shared, path, &to);
                if self.made.remove(path) {
                    self.made.insert(to);
                }
                self.rebuild = true;
            }
            Err(e) => {
                self.rename_refused = true;
                shared.report(Diagnostic::of(&e, None));
            }
        }
    }

    fn on_action(&mut self, cx: &mut PanelCx<'_>, action: &Action) {
        let Action::Event(d) = action else { return };
        let row = self.row_at(cx, cx.tree.find(d.target));
        match &d.event {
            EventKind::Pointer(p) if p.kind == PointerKind::Down => {
                let Some(row) = row else { return };
                if self.renaming.as_ref().is_some_and(|r| *r != row.path) {
                    self.renaming = None;
                }
                self.modifiers = p.modifiers;
                let files = &mut cx.shared.files;
                if p.button == Some(Button::Right) {
                    if !files.contains(&row.path) {
                        files.set(&row.path);
                    }
                    cx.open_menu = Some((vec![MENU.to_owned()], p.position));
                } else if p.button == Some(Button::Left) {
                    let pick = if p.modifiers.contains(Modifiers::SHIFT) {
                        Pick::Range
                    } else if p.modifiers.contains(Modifiers::CTRL) {
                        Pick::Toggle
                    } else {
                        Pick::Replace
                    };
                    let order = self.order();
                    files.click(&row.path, pick, &order);
                    if pick == Pick::Replace {
                        crate::shaders::inspect(cx.shared, Some(&row.path));
                    }
                }
                self.pressed = Some(row);
            }
            EventKind::Click {
                button: Button::Left,
            } => {
                let m = self.modifiers;
                let plain = !m.contains(Modifiers::SHIFT) && !m.contains(Modifiers::CTRL);
                if let Some(row) = row.filter(|r| r.folder && plain && self.renaming.is_none()) {
                    self.toggle(cx.shared, &row.path);
                }
            }
            EventKind::DoubleClick {
                button: Button::Left,
            } => {
                if let Some(row) = row.filter(|_| self.renaming.is_none()) {
                    open_scene(cx.shared, &row.path);
                }
            }
            EventKind::DragStart { .. } => {
                let file = row.filter(|r| !r.folder && self.renaming.is_none());
                self.drag = file.map(|r| r.path);
            }
            EventKind::DragEnd {
                position,
                cancelled,
            } => {
                let dropped = self.drag.take().filter(|_| !*cancelled);
                let command = dropped.and_then(|path| drop_command(cx.tree, &path, *position));
                if let Some((id, args)) = command {
                    let _ = cx.shared.run(id, args);
                }
            }
            _ => {}
        }
    }
}

impl Panel for Files {
    fn id(&self) -> &'static str {
        ID
    }

    fn title_key(&self) -> &'static str {
        "panel.files"
    }

    fn commands(&self) -> Vec<CommandSpec> {
        [
            (OPEN, "Open the pressed scene (path)"),
            (RENAME, "Rename the pressed file or folder (path, name)"),
            (NEW_FOLDER, "Make a folder in the pressed one (path)"),
            (COPY_PATH, "Copy the path of the pressed file (path)"),
            (SHOW_IN_FOLDER, "Show the pressed file in its folder (path)"),
            (
                DELETE,
                "Move the selected files to the Recycle Bin, asked once (path)",
            ),
            (DUPLICATE, "Copy the pressed file beside it (path)"),
            (
                SELECT_ALL,
                "Select every file and folder of the Files panel",
            ),
        ]
        .into_iter()
        .map(|(id, summary)| {
            let when = match id {
                OPEN => PRESSED_SCENE,
                SHOW_IN_FOLDER => SHOWABLE,
                SELECT_ALL => crate::commands::PROJECT_OPEN,
                _ => PRESSED,
            };
            let mut s = spec(id, summary)
                .title(&format!("cmd.{id}"))
                .category("file")
                .when(when);
            if let Some((_, key)) = KEYS.iter().find(|(k, _)| *k == id) {
                s = s.shortcut(key);
            }
            s
        })
        .collect()
    }

    fn publish(&self, shared: &Shared, ctx: &mut Context) {
        let any = self.pressed.is_some() || !shared.files.ids().is_empty();
        ctx.set_bool(PRESSED, any);
        let scene = self.pressed.as_ref();
        ctx.set_bool(
            PRESSED_SCENE,
            scene.is_some_and(|r| is_scene(shared, &r.path)),
        );
    }

    fn declare(&mut self, view: &PanelView<'_>) -> PanelDecl {
        self.refresh(view.shared);
        let scroll = self.reveal(view.shared);
        let m = Metrics::default();
        let theme = view.tree.style_context().theme();
        let mut list_style = LayoutStyle::column();
        list_style.grow = 1.0;
        list_style.basis = Len::Px(0.0);
        list_style.min_height = Len::Px(0.0);
        list_style.padding = Edges::xy(Len::Px(PAD), Len::Px(PAD));
        let mut list = Widget::new(Decl::named(LIST, NodeKind::Scroll))
            .with_layout(list_style)
            .with_props(NodeProps::new().focusable(true));
        let mut fields = Vec::new();
        let files = &view.shared.files;
        for row in self.rows.iter().take(SHOWN) {
            let selected = files.contains(&row.path)
                || (files.ids().is_empty() && self.pressed.as_ref() == Some(row));
            list = list.child(self.row_widget(row, &m, theme, selected));
            if self.renaming.as_deref() == Some(row.path.as_str()) {
                fields.push(FieldDecl {
                    id: RENAME_FIELD.to_owned(),
                    path: [CONTENT, LIST, &row.path, RENAME_FIELD]
                        .map(str::to_owned)
                        .to_vec(),
                    spec: FieldSpec::default(),
                    value: row.name.clone(),
                    invalid: self.rename_refused,
                });
            }
        }
        let mut content = LayoutStyle::column();
        content.grow = 1.0;
        let widget = Widget::new(Decl::named(CONTENT, NodeKind::Container))
            .with_layout(content)
            .child(list)
            .child(self.menu(&m, view.shared));
        PanelDecl {
            widget,
            fields,
            scroll,
        }
    }

    fn on_event(&mut self, cx: &mut PanelCx<'_>, event: &PanelEvent<'_>) {
        match event {
            PanelEvent::Action(a) => self.on_action(cx, a),
            PanelEvent::Field { event, .. } => {
                let Some(path) = self.renaming.clone() else {
                    return;
                };
                match event {
                    FieldEvent::Committed { text, .. } => self.rename(cx.shared, &path, text),
                    FieldEvent::Reverted { .. } => self.renaming = None,
                    FieldEvent::Changed { .. } => self.rename_refused = false,
                }
            }
            PanelEvent::Widget(_) => {}
        }
    }

    fn on_command(&mut self, cx: &mut PanelCx<'_>, id: &str, args: &Value) -> bool {
        match id {
            DELETE => {
                self.delete(cx.shared, args);
                return true;
            }
            SELECT_ALL => {
                cx.shared.files.clear();
                for row in &self.rows {
                    cx.shared.files.add(&row.path);
                }
                return true;
            }
            OPEN | RENAME | NEW_FOLDER | COPY_PATH | SHOW_IN_FOLDER | DUPLICATE => {}
            _ => return false,
        }
        // Without a path: the row of the selection's latest click, else the pressed one.
        let primary = cx.shared.files.primary().map(str::to_owned);
        let row = match arg_text(args, "path").or(primary) {
            None => self.pressed.clone(),
            Some(path) => self.rows.iter().find(|r| r.path == path).cloned(),
        };
        let Some(row) = row else { return false };
        match (id, arg_text(args, "name")) {
            (OPEN, _) => open_scene(cx.shared, &row.path),
            (DUPLICATE, _) => match edit::duplicate(cx.shared, &row.path) {
                Ok(made) => {
                    cx.shared.files.set(&made);
                    self.rebuild = true;
                }
                Err(e) => cx.shared.report(Diagnostic::of(&e, None)),
            },
            (COPY_PATH, _) => cx.copy = Some(row.path),
            (SHOW_IN_FOLDER, _) => show_in_folder(cx.shared, &row.path),
            (RENAME, Some(name)) => self.rename(cx.shared, &row.path, &name),
            (RENAME, None) if edit::is_renamable(&row.path) => self.start_rename(cx, &row.path),
            (NEW_FOLDER, _) => match edit::new_folder(cx.shared, &row.path, row.folder) {
                Ok(made) => {
                    let parents: Vec<&str> = made.split('/').collect();
                    for n in 1..parents.len() {
                        self.folded.remove(&parents[..n].join("/"));
                    }
                    self.rebuild = true;
                    self.made.insert(made.clone());
                    self.start_rename(cx, &made);
                }
                Err(e) => cx.shared.report(Diagnostic::of(&e, None)),
            },
            _ => {}
        }
        true
    }
}

#[cfg(test)]
#[path = "files_rows_tests.rs"]
mod tests;
