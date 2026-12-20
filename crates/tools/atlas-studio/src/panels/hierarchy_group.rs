//! Folders and groups in the hierarchy (package GR-3): the commands that group the topmost
//! selected entities, take a group apart, make a folder and select the children, and those that
//! expand and collapse every row or a whole branch. Each scene edit is one command, one undo
//! step, and keeps every entity where it is in the world ([design]).
//!
//! [design]: ../../../../../docs/design/studio/scene-grouping.md

#[cfg(test)]
#[path = "hierarchy_group_tests.rs"]
mod tests;

use std::collections::BTreeSet;

use atlas_command::CommandSpec;
use atlas_project::SceneDoc;
use atlas_reflect::Value;
use atlas_ui::widgets::MenuEntry;

use super::{entry, several, Hierarchy};
use crate::commands::{spec, PROJECT_OPEN};
use crate::history::settings;
use crate::panel::{arg_text, Diagnostic, Shared};
use crate::panels::add;
use crate::project::{obj, text};
use crate::viewport::pivot;

/// Puts the topmost selected entities in a new Group.
pub const GROUP: &str = "studio.scene.group";
/// Puts them in a new Folder.
pub const GROUP_FOLDER: &str = "studio.scene.group_folder";
/// Takes the selected groups and folders apart; their children stay selected.
pub const UNGROUP: &str = "studio.scene.ungroup";
/// Makes an empty folder beside the selected entity (a root without one).
pub const NEW_FOLDER: &str = "studio.scene.new_folder";
/// Selects the direct children of the selected entities.
pub const SELECT_CHILDREN: &str = "studio.scene.select_children";
/// Moves the root entities into the section of their kind (the project command, with the sections
/// named in the person's language).
pub const ORGANISE: &str = "scene.organise"; // fixed: a command id
/// Shows every row.
pub const EXPAND_ALL: &str = "studio.hierarchy.expand_all";
/// Folds every row that has children.
pub const COLLAPSE_ALL: &str = "studio.hierarchy.collapse_all";

/// The commands of this file that do nothing without a selection.
pub const OVER_SELECTION: [&str; 4] = [GROUP, GROUP_FOLDER, UNGROUP, SELECT_CHILDREN]; // fixed: what groups, ungroups or steps into the selection

/// The commands of this file.
pub(super) fn specs() -> Vec<CommandSpec> {
    let keyed = [
        (
            GROUP,
            "Put the selected entities in a new group",
            Some("Ctrl+G"),
        ),
        (
            GROUP_FOLDER,
            "Put the selected entities in a new folder",
            Some("Ctrl+Alt+G"),
        ),
        (
            UNGROUP,
            "Take the selected groups and folders apart",
            Some("Ctrl+Shift+G"),
        ),
        (NEW_FOLDER, "Create an empty folder", None),
        (
            SELECT_CHILDREN,
            "Select the children of the selected entities",
            None,
        ),
        (EXPAND_ALL, "Show every row of the hierarchy", None),
        (COLLAPSE_ALL, "Fold every row of the hierarchy", None),
    ];
    keyed
        .into_iter()
        .map(|(id, summary, key)| {
            let s = spec(id, summary)
                .title(&format!("cmd.{id}"))
                .category("scene")
                .when(PROJECT_OPEN);
            match key {
                Some(key) => s.shortcut(key),
                None => s,
            }
        })
        .collect()
}

/// The items over the selection, in the context menus of the hierarchy and of the viewport; those
/// of the pivot are there for one group.
pub(super) fn entries(shared: &Shared) -> Vec<MenuEntry> {
    let item = |id: &str, command: &str| entry(shared, id, command, obj(&[]));
    let mut entries = vec![
        item("group", GROUP),
        item("group_folder", GROUP_FOLDER),
        item("ungroup", UNGROUP),
        item("select_children", SELECT_CHILDREN),
        MenuEntry::Separator,
    ];
    if pivot::offered(shared, pivot::EDIT) {
        let mut edit = item("edit_pivot", pivot::EDIT);
        if let MenuEntry::Item(spec) = &mut edit {
            spec.checked = Some(shared.view.pivot_edit().is_some());
        }
        entries.extend([edit, item("pivot_centre", pivot::CENTRE)]);
        if pivot::offered(shared, pivot::PRIMARY) {
            entries.push(item("pivot_primary", pivot::PRIMARY));
        }
        entries.push(MenuEntry::Separator);
    }
    entries
}

/// The items of the hierarchy alone.
pub(super) fn list_entries(shared: &Shared) -> [MenuEntry; 4] {
    let item = |id: &str, command: &str| entry(shared, id, command, obj(&[]));
    [
        item("new_folder", NEW_FOLDER),
        MenuEntry::Separator,
        item("expand_all", EXPAND_ALL),
        item("collapse_all", COLLAPSE_ALL),
    ]
}

/// The ids of the entities of `scene` that have children.
fn parents(scene: &SceneDoc) -> BTreeSet<String> {
    let of = scene.entities().iter().filter_map(|e| e.parent.clone());
    of.collect()
}

fn scene(shared: &Shared) -> Option<&SceneDoc> {
    shared.project.as_ref()?.scene()
}

/// Runs `scene.group.create` with `args`; what it made is selected and its row shown.
fn create(shared: &mut Shared, args: &[(&str, Value)]) {
    let made = shared.run("scene.group.create", obj(args)).ok();
    if let Some(id) = made.and_then(|v| arg_text(&v, "id")) {
        several::select(shared, &[id]);
    }
}

/// Groups the topmost selected entities as `kind` (`group` or `folder`).
fn group(shared: &mut Shared, kind: &str) {
    let ids: Vec<Value> = several::selected(shared).iter().map(|i| text(i)).collect();
    if !ids.is_empty() {
        create(shared, &[("ids", Value::List(ids)), ("kind", text(kind))]);
    }
}

fn ungroup(shared: &mut Shared) {
    let ids = several::selected(shared);
    if ids.is_empty() {
        return;
    }
    let done = several::run_each(shared, "scene.group.ungroup", &ids, &[]);
    if let Some(done) = done {
        let children: Vec<String> = done
            .iter()
            .flat_map(|v| several::texts(v, "children"))
            .collect();
        several::select(shared, &children);
    }
}

fn new_folder(shared: &mut Shared) {
    let beside = shared.selection.primary();
    let parent = beside.and_then(|id| scene(shared)?.entity(id)?.parent.clone());
    let mut args = vec![("ids", Value::List(Vec::new())), ("kind", text("folder"))];
    args.extend(parent.map(|p| ("parent", text(&p))));
    create(shared, &args);
}

/// Organises the scene by kind (one undo step), the sections named in the person's language;
/// from then on the project places what is added by kind too (hierarchy-organisation 3.3).
pub(super) fn organise(shared: &mut Shared, args: &Value) {
    let args = match args.field("names") {
        Some(_) => args.clone(),
        None => obj(&[("names", add::section_names(shared))]),
    };
    if shared.run(ORGANISE, args).is_err() || add::sections(shared) {
        return;
    }
    let root = shared.project.as_ref().and_then(|p| p.root());
    let saved = root.map(|root| settings::save_sections(root, true));
    if let Some(Err(e)) = saved {
        shared.report(Diagnostic::of(&e, None));
    }
}

fn select_children(shared: &mut Shared) {
    let of: BTreeSet<&str> = shared.selection.ids().iter().map(String::as_str).collect();
    let Some(scene) = scene(shared) else { return };
    let children: Vec<String> = scene
        .entities()
        .iter()
        .filter(|e| e.parent.as_deref().is_some_and(|p| of.contains(p)))
        .map(|e| e.id.clone())
        .collect();
    if !children.is_empty() {
        several::select(shared, &children);
    }
}

impl Hierarchy {
    /// The commands of this file: `true` when it took the call.
    pub(super) fn grouping(&mut self, shared: &mut Shared, id: &str) -> bool {
        match id {
            GROUP => group(shared, "group"),
            GROUP_FOLDER => group(shared, "folder"),
            UNGROUP => ungroup(shared),
            NEW_FOLDER => new_folder(shared),
            SELECT_CHILDREN => select_children(shared),
            EXPAND_ALL => self.fold(BTreeSet::new()),
            COLLAPSE_ALL => self.fold(scene(shared).map(parents).unwrap_or_default()),
            _ => return false,
        }
        true
    }

    /// Shows or folds `id` and every row under it, as the row itself now is not.
    pub(super) fn toggle_branch(&mut self, shared: &Shared, id: &str) {
        let Some(scene) = scene(shared) else { return };
        let mut folded = self.folds_shown().clone();
        let open = folded.contains(id);
        let holders = parents(scene);
        for e in scene.subtree(id) {
            if open {
                folded.remove(e);
            } else if holders.contains(e) {
                folded.insert(e.to_owned());
            }
        }
        self.fold(folded);
    }

    fn fold(&mut self, collapsed: BTreeSet<String>) {
        *self.folds_shown() = collapsed;
        self.rebuild = true;
    }
}
