//! The person's view of the hierarchy (HO-6, hierarchy-organisation section 6): the order of
//! siblings (the mode is saved with the layout) and which rows are folded (saved in the
//! person's file of the project). Neither is in the scene: no command runs, so its text,
//! revision and undo history never change.

#[cfg(test)]
#[path = "hierarchy_view_tests.rs"]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use atlas_command::CommandSpec;
use atlas_core::AtlasError;
use atlas_ui_style::StudioIcon;

use super::index::{problems, Node, TreeIndex};
use super::{Hierarchy, ROW_H};
use crate::commands::{spec, PROJECT_OPEN};
use crate::panel::{Diagnostic, Shared};

/// The file of the rows the person folded or unfolded, like the hidden and locked ones.
pub const FOLDS_FILE: &str = ".atlas/studio-folds.atl"; // fixed: the person's layer of the project folder
/// The version of the folds file.
pub const FOLDS_VERSION: u32 = 1; // fixed: a change is a format upgrade

/// A row with more entities than this under it is folded at first.
const FOLD_OVER: usize = 200; // fixed: hierarchy-organisation 6.2, what still reads as a list

/// The order of siblings in the hierarchy; the tree never changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    /// The order of the scene's text.
    #[default]
    Scene,
    /// By name, numbers as numbers and any case.
    Name,
    /// By kind ([`atlas_scene::Kind`]).
    Kind,
}

impl Sort {
    /// Every mode, in the order of the menu.
    pub const ALL: [Self; 3] = [Self::Scene, Self::Name, Self::Kind]; // fixed: the modes of the design

    /// Its word in the layout file.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Scene => "scene",
            Self::Name => "name",
            Self::Kind => "kind",
        }
    }

    /// The command that sets it.
    #[must_use]
    pub fn command(self) -> &'static str {
        match self {
            Self::Scene => "studio.hierarchy.sort_scene",
            Self::Name => "studio.hierarchy.sort_name",
            Self::Kind => "studio.hierarchy.sort_kind",
        }
    }
}

/// The commands of the sort modes.
pub(super) fn specs() -> Vec<CommandSpec> {
    let one = |mode: Sort| {
        let summary = format!("Sort the hierarchy by {}", mode.word());
        spec(mode.command(), &summary)
            .title(&format!("cmd.{}", mode.command()))
            .category("view")
            .when(PROJECT_OPEN)
    };
    Sort::ALL.map(one).to_vec()
}

/// What the person unfolded (`true`) or folded, by entity id.
type SceneFolds = BTreeMap<String, bool>;

fn header() -> String {
    format!("atlas-folds {FOLDS_VERSION}")
}

/// The folds file: the header, then `<entity id> <scene path> open|shut` a line (an id has no
/// space; the path is what is between).
fn folds_text(scenes: &BTreeMap<String, SceneFolds>) -> String {
    let mut text = format!("{}\n", header());
    for (scene, folds) in scenes {
        for (id, open) in folds {
            let state = if *open { "open" } else { "shut" };
            let _ = writeln!(text, "{id} {scene} {state}");
        }
    }
    text
}

/// What a folds file holds; nothing for one of another version, and no damaged line.
fn parse_folds(text: &str) -> BTreeMap<String, SceneFolds> {
    let mut scenes: BTreeMap<String, SceneFolds> = BTreeMap::new();
    let mut lines = text.lines();
    if lines.next() != Some(header().as_str()) {
        return scenes;
    }
    for line in lines {
        let Some((id, (scene, state))) = line
            .split_once(' ')
            .and_then(|(id, rest)| Some((id, rest.rsplit_once(' ')?)))
        else {
            continue;
        };
        let open = match state {
            "open" => true,
            "shut" => false,
            _ => continue,
        };
        if !id.is_empty() && !scene.is_empty() {
            let folds = scenes.entry(scene.to_owned()).or_default();
            folds.insert(id.to_owned(), open);
        }
    }
    scenes
}

/// Whether a row shows its children when the person never said: a root folder does, a group
/// does not, nor does a row with more than [`FOLD_OVER`] entities under it.
fn opens_first(node: &Node) -> bool {
    match node.icon {
        StudioIcon::Folder if node.parent().is_none() => true,
        StudioIcon::Group => false,
        _ => node.descendants() <= FOLD_OVER,
    }
}

/// The nodes that can fold.
fn holders(index: &TreeIndex) -> impl Iterator<Item = &Node> {
    index.nodes().iter().filter(|n| n.has_children())
}

/// What the panel knows of the saved folds.
#[derive(Debug, Default)]
pub(super) struct FoldMemory {
    /// The opening of a project ([`Shared::opens`]) and the scene the folds are of.
    at: Option<(u64, String)>,
    /// What the file holds.
    saved: BTreeMap<String, SceneFolds>,
    /// The folded rows when they were last kept.
    kept: BTreeSet<String>,
    /// The scene had unsaved edits at the last look.
    dirty: bool,
    /// A write that failed, for the next event to report.
    failed: Option<AtlasError>,
}

impl Hierarchy {
    /// The tree index of the open scene, built when the scene changed.
    pub(super) fn read_index(&mut self, shared: &Shared) {
        if let Some(s) = shared.project.as_ref().and_then(|p| p.scene()) {
            let problems = problems(&shared.diagnostics);
            let _ = (self.index).index(s.entities(), s.revision(), s.content_hash(), &problems);
        }
    }

    /// Takes the saved folds of a scene shown for the first time since its project opened, the
    /// defaults where nothing is saved; once its edits are saved, forgets the entities that left.
    pub(super) fn recall_folds(&mut self, shared: &Shared) {
        let Some(project) = shared.project.as_ref() else {
            self.folds.at = None;
            return;
        };
        let Some(scene) = project.scene() else { return };
        let dirty = scene.is_dirty();
        let was_dirty = std::mem::replace(&mut self.folds.dirty, dirty);
        let at = (shared.opens(), scene.path().to_owned());
        if self.folds.at.as_ref() == Some(&at) {
            if was_dirty && !dirty {
                self.read_index(shared);
                self.keep_folds(shared, true);
            }
            return;
        }
        if self.folds.at.as_ref().map(|(n, _)| *n) != Some(at.0) {
            let file = project.root().map(|r| r.join(FOLDS_FILE));
            let text = file.and_then(|f| std::fs::read_to_string(f).ok());
            self.folds.saved = parse_folds(&text.unwrap_or_default());
        }
        // Save Scene As gives the same scene another file: it stays folded as it was seen, and the
        // new file says so.
        let same_project = self.folds.at.as_ref().is_some_and(|(n, _)| *n == at.0);
        let ids = |index: &TreeIndex| -> Vec<String> {
            (index.nodes().iter())
                .map(|n| index.id(n).to_owned())
                .collect()
        };
        let before = (same_project && !self.folds.saved.contains_key(&at.1))
            .then(|| ids(self.index.current()));
        self.read_index(shared);
        if before.is_some_and(|b| !b.is_empty() && b == ids(self.index.current())) {
            self.folds.at = Some(at);
            self.keep_folds(shared, true);
            return;
        }
        let saved = self.folds.saved.get(&at.1);
        let index = self.index.current();
        self.collapsed = holders(index)
            .filter(|n| {
                let said = saved.and_then(|s| s.get(index.id(n))).copied();
                !said.unwrap_or_else(|| opens_first(n))
            })
            .map(|n| index.id(n).to_owned())
            .collect();
        self.folds.kept.clone_from(&self.collapsed);
        self.folds.at = Some(at);
        self.rebuild = true;
    }

    /// Saves the folds when they changed: the rows that differ from their default. Entities that
    /// are not in the scene now stay in the file (an undo may bring them back) until `forget`,
    /// when the scene is saved without them.
    pub(super) fn keep_folds(&mut self, shared: &Shared, forget: bool) {
        if !forget && self.collapsed == self.folds.kept {
            return;
        }
        self.folds.kept.clone_from(&self.collapsed);
        let Some((_, path)) = &self.folds.at else {
            return;
        };
        let mut next = SceneFolds::new();
        let before = self.folds.saved.get(path);
        if let Some(before) = before.filter(|_| !forget) {
            next.clone_from(before);
        }
        let index = self.index.current();
        for node in holders(index) {
            let id = index.id(node);
            let open = !self.collapsed.contains(id);
            if open == opens_first(node) {
                next.remove(id);
            } else {
                next.insert(id.to_owned(), open);
            }
        }
        if before.map_or(next.is_empty(), |b| *b == next) {
            return;
        }
        self.folds.saved.insert(path.clone(), next);
        let root = shared.project.as_ref().and_then(|p| p.root());
        if let Some(root) = root {
            self.folds.failed = write_folds(root, &self.folds.saved).err();
        }
    }

    /// Reports a failed write of the folds.
    pub(super) fn report_folds(&mut self, shared: &mut Shared) {
        if let Some(e) = self.folds.failed.take() {
            shared.report(Diagnostic::of(&e, None));
        }
    }

    /// A command of this file: `true` when it took the call.
    pub(super) fn sort_by(&mut self, shared: &mut Shared, id: &str) -> bool {
        let Some(mode) = Sort::ALL.into_iter().find(|m| m.command() == id) else {
            return false;
        };
        shared.set_sort(mode);
        self.rebuild = true;
        true
    }

    /// The entity of a new viewport pick, if one came since the last declaration: its parents
    /// are unfolded so its row is in the list.
    pub(super) fn take_reveal(&mut self, shared: &Shared) -> Option<String> {
        let (count, id) = shared
            .reveal
            .as_ref()
            .filter(|(n, _)| *n != self.revealed)?;
        self.revealed = *count;
        let scene = shared.project.as_ref().and_then(|p| p.scene())?;
        let mut up = scene.entity(id).and_then(|e| e.parent.clone());
        while let Some(parent) = up {
            self.expand(&parent);
            up = scene.entity(&parent).and_then(|e| e.parent.clone());
        }
        Some(id.clone())
    }

    /// The offset that brings the row of `id` to the middle of a list `viewport` high, when it
    /// is not wholly shown at `offset`.
    pub(super) fn reveal_offset(&self, id: &str, offset: f32, viewport: f32) -> Option<f32> {
        let top = ROW_H * self.rows.position(id)? as f32;
        let shown = top >= offset && top + ROW_H <= offset + viewport;
        let most = (ROW_H * self.rows.len() as f32 - viewport).max(0.0);
        (!shown).then(|| (top - (viewport - ROW_H) / 2.0).clamp(0.0, most))
    }
}

fn write_folds(root: &Path, saved: &BTreeMap<String, SceneFolds>) -> atlas_core::Result<()> {
    let header = header();
    let reads = crate::kept::first_line(&header);
    crate::kept::write_kept(&root.join(FOLDS_FILE), &folds_text(saved), reads)
}
