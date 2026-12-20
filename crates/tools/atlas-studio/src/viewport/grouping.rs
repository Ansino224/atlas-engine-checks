//! Folders and groups as the viewport sees them (GR-4, scene-grouping 3.2), as pure data: which
//! entity a click on a part selects, the group a selection is in, and the parts a group draws.
//!
//! *The entered group is not a mode of its own*: it is the nearest group above the primary
//! selected entity, so a pick in the view and a row of the hierarchy always agree. Only with
//! nothing selected is the last one kept, while it is still a group of the scene.

use std::collections::{BTreeMap, BTreeSet};

use atlas_math::Vec3;
use atlas_project::SceneDoc;

use super::overlay::{LineKind, OverlayLine};
use super::state::ViewState;

/// The engine component of a folder: it organises, has no place and draws nothing.
const FOLDER: &str = "Folder"; // fixed: scene-grouping 2.1
/// The engine component of a group: one object made of its parts.
const GROUP: &str = "Group"; // fixed: scene-grouping 2.1

/// The folders and groups of a scene and what is under what; empty for a scene with neither.
#[derive(Clone, Debug, Default)]
pub struct Groups {
    groups: BTreeSet<String>,
    folders: BTreeSet<String>,
    above: BTreeMap<String, String>,
    under: BTreeMap<String, Vec<String>>,
}

impl Groups {
    /// Those of `scene`.
    #[must_use]
    pub fn of(scene: &SceneDoc) -> Self {
        let mut out = Self::default();
        let rows = scene.entities();
        for row in rows {
            let has = |name: &str| row.fields.iter().any(|(n, _)| n == name);
            if has(GROUP) {
                out.groups.insert(row.id.clone());
            } else if has(FOLDER) {
                out.folders.insert(row.id.clone());
            }
        }
        if out.groups.is_empty() && out.folders.is_empty() {
            return out;
        }
        for row in rows {
            if let Some(parent) = &row.parent {
                out.above.insert(row.id.clone(), parent.clone());
                let siblings = out.under.entry(parent.clone()).or_default();
                siblings.push(row.id.clone());
            }
        }
        out
    }

    /// Whether `id` is a group.
    #[must_use]
    pub fn is_group(&self, id: &str) -> bool {
        self.groups.contains(id)
    }

    /// Whether `id` is a folder.
    #[must_use]
    pub fn is_folder(&self, id: &str) -> bool {
        self.folders.contains(id)
    }

    /// `id` and what is above it, the nearest first (a scene has no cycle of parents).
    fn up<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a str> {
        std::iter::successors(Some(id), |at| self.above.get(*at).map(String::as_str))
    }

    /// The nearest group above `id`.
    #[must_use]
    pub fn group_above(&self, id: &str) -> Option<&str> {
        self.up(self.above.get(id)?).find(|up| self.is_group(up))
    }

    /// The group that is entered with `primary` selected; with nothing selected the one `kept`
    /// from before, while it is still a group.
    #[must_use]
    pub fn entered(&self, primary: Option<&str>, kept: Option<&str>) -> Option<String> {
        let found = match primary {
            Some(id) => self.group_above(id),
            None => kept.filter(|id| self.is_group(id)),
        };
        found.map(str::to_owned)
    }

    /// What a click on `hit` selects: the outermost group above it (or itself), a group in the
    /// `entered` one or in a group round that; folders are transparent.
    #[must_use]
    pub fn outermost<'a>(&'a self, hit: &'a str, entered: Option<&str>) -> &'a str {
        let open: BTreeSet<&str> = entered
            .into_iter()
            .flat_map(|id| self.up(id))
            .filter(|id| self.is_group(id))
            .collect();
        let mut top = hit;
        for id in self.up(hit) {
            if id != hit && open.contains(id) {
                break;
            }
            if self.is_group(id) {
                top = id;
            }
        }
        top
    }

    /// Whether `id` is one of `tops`, or a part of a group that is.
    #[must_use]
    pub fn belongs(&self, id: &str, tops: &[String]) -> bool {
        let is_top = |at: &str| tops.iter().any(|t| t == at);
        is_top(id)
            || self
                .up(id)
                .skip(1)
                .any(|at| self.is_group(at) && is_top(at))
    }

    /// `id`, and everything under it when it is a group or a folder, depth first.
    #[must_use]
    pub fn parts<'a>(&'a self, id: &'a str) -> Vec<&'a str> {
        let mut out = vec![id];
        if !self.is_group(id) && !self.is_folder(id) {
            return out;
        }
        let below = |id: &str| self.under.get(id).into_iter().flatten().rev();
        let mut stack: Vec<&str> = below(id).map(String::as_str).collect();
        while let Some(at) = stack.pop() {
            out.push(at);
            stack.extend(below(at).map(String::as_str));
        }
        out
    }
}

/// The twelve edges of the box round the parts of the entered group (scene-grouping 3.2); none
/// outside a group.
#[must_use]
pub fn entered_box(view: &ViewState) -> Vec<OverlayLine> {
    let Some(b) = view.entered().and_then(|id| view.bounds_under([id])) else {
        return Vec::new();
    };
    let corner = |i: usize| {
        let pick = |bit: usize, lo: f64, hi: f64| if i & bit == 0 { lo } else { hi };
        Vec3::new(
            pick(1, b.min.x, b.max.x),
            pick(2, b.min.y, b.max.y),
            pick(4, b.min.z, b.max.z),
        )
    };
    // From each corner along every axis it is at the low end of.
    (0..8)
        .flat_map(|i| [1, 2, 4].map(|bit| (i, bit)))
        .filter(|(i, bit)| i & bit == 0)
        .map(|(i, bit)| OverlayLine {
            kind: LineKind::Entered,
            from: corner(i),
            to: corner(i | bit),
            color: view.edge(),
        })
        .collect()
}
