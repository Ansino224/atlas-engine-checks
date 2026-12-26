//! What a frame uploads of the files that were loaded (BL-1, content-delivery design 19): within
//! a byte budget ([`Budget`]), the pictures of a model one by one and its meshes with the last, so
//! a model is drawn whole in one frame. [`stage`] gives them ids of a [`DrawTable`];
//! [`FrameModels`] says it by name, for a host whose renderer keeps the table.

use std::collections::BTreeSet;

use atlas_core::Result;
use atlas_math::Mat4;
use atlas_reflect::Value;

use crate::background::{mesh_files, Loads, ReadyModels};
use crate::items::{ModelSource, Shape, ViewItem};
use crate::loader::ModelLoader;
use crate::meshes::MeshLibrary;
use crate::table::{mesh_bytes, DrawTable, Part};

/// The bytes a picture uploads with its mips (a third more when they are made on the frame).
fn picture_bytes(library: &MeshLibrary, name: &str) -> usize {
    let Some(t) = library.texture(name) else {
        return 0;
    };
    let mips = library.mips(name).map_or(t.rgba.len() / 3, |m| m.bytes());
    t.rgba.len() + mips
}

/// The bytes the uploads of a frame may take, spent as the table is given new objects. The
/// first object of a frame always fits, so a large one still arrives.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    bytes: usize,
    spent: usize,
    /// An object did not fit: nothing more is staged this frame.
    full: bool,
}

impl Budget {
    /// A budget of `bytes`.
    #[must_use]
    pub fn new(bytes: usize) -> Self {
        Self {
            bytes,
            spent: 0,
            full: false,
        }
    }

    /// No limit: what a run that waits for its loads stages.
    #[must_use]
    pub fn unlimited() -> Self {
        Self::new(usize::MAX)
    }

    /// The bytes spent.
    #[must_use]
    pub fn spent(&self) -> usize {
        self.spent
    }

    /// Whether an object did not fit.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// Spends `bytes` if they fit (always for the first object); else the budget is full.
    fn take(&mut self, bytes: usize) -> bool {
        if bytes == 0 {
            return true;
        }
        let fits =
            !self.full && (self.spent == 0 || self.bytes - self.spent.min(self.bytes) >= bytes);
        if fits {
            self.spent = self.spent.saturating_add(bytes);
        } else {
            self.full = true;
        }
        fits
    }
}

/// The pictures `items` use (their own and their materials'), in first-use order.
fn pictures_of<'a>(library: &'a MeshLibrary, items: &'a [ViewItem]) -> Vec<&'a str> {
    let mut names: Vec<&str> = Vec::new();
    for item in items {
        let material = item.material.as_deref();
        let textures = material.and_then(|m| library.material_textures(m));
        let textures = textures.into_iter().flatten();
        for name in item.texture.as_deref().into_iter().chain(textures) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// Stages the uploads of `items` in `table` within `budget`: each picture the table does not
/// hold is given an id on its own, then the meshes; `staged` collects the pictures staged for
/// them. Returns the parts once everything is in the table, so they are drawn whole in one
/// frame; `None` while the budget runs out first (call again next frame).
pub fn stage(
    table: &mut DrawTable,
    library: &MeshLibrary,
    items: &[ViewItem],
    budget: &mut Budget,
    staged: &mut Vec<String>,
) -> Option<Vec<Part>> {
    for name in pictures_of(library, items) {
        if table.texture_id_of(name).is_some() || library.texture(name).is_none() {
            continue;
        }
        if !budget.take(picture_bytes(library, name)) {
            return None;
        }
        table.stage_texture(library, name);
        staged.push(name.to_owned());
    }
    let mut new_meshes = Vec::new();
    for item in items {
        let fresh = !table.has_shape(library, &item.shape, &item.entity);
        if fresh && !new_meshes.contains(&&item.shape) {
            new_meshes.push(&item.shape);
        }
    }
    let bytes = new_meshes
        .iter()
        .filter(|s| matches!(s, Shape::Model { .. }))
        .filter_map(|s| library.mesh(s))
        .map(mesh_bytes)
        .sum();
    if !budget.take(bytes) {
        return None;
    }
    let parts = table.resolve(library, items);
    table.unhold(staged.iter().map(String::as_str));
    staged.clear();
    Some(parts)
}

/// What the uploads of one frame may take: a 4 MiB picture and what is small beside it.
pub const FRAME_UPLOADS: usize = 8 * 1024 * 1024; // fixed: bytes, the budget of BL-1
/// The files nothing draws stay loaded up to this much: an undo or another scene has them at once.
pub const UNUSED_BYTES: usize = 256 * 1024 * 1024; // fixed: bytes, the pictures and meshes of a few rooms

/// The names a renderer was given so far ([`FrameModels`]).
#[derive(Clone, Debug, Default)]
pub struct Given {
    names: BTreeSet<String>,
    /// The pictures given for something that is not drawn yet.
    ahead: BTreeSet<String>,
}

impl Given {
    /// The pictures to upload before anything draws them.
    #[must_use]
    pub fn ahead(&self) -> &BTreeSet<String> {
        &self.ahead
    }

    /// Everything given is drawn: nothing is kept ahead.
    pub fn settle(&mut self) {
        self.ahead.clear();
    }

    /// Forgets what `library` no longer holds.
    pub fn forget_missing(&mut self, library: &MeshLibrary) {
        let held = |name: &String| library.holds(name);
        self.names.retain(held);
        self.ahead.retain(held);
    }

    /// Takes `bytes` of `budget` for `name` unless it was given; `false` when they do not fit.
    fn give(&mut self, name: &str, bytes: usize, budget: &mut Budget) -> bool {
        if self.names.contains(name) {
            return true;
        }
        let fits = budget.take(bytes);
        if fits {
            self.names.insert(name.to_owned());
        }
        fits
    }
}

/// The models of [`Loads`] for the entities of one frame: a file not asked for yet is, and an
/// entity is ready once its files are loaded and what they upload fitted in the frame's budget
/// (this one or one before).
pub struct FrameModels<'a> {
    loads: &'a mut Loads,
    loader: &'a mut ModelLoader,
    library: &'a mut MeshLibrary,
    given: &'a mut Given,
    budget: Budget,
}

impl<'a> FrameModels<'a> {
    /// The files of `loads`, read by `loader` into `library`, within `budget`.
    pub fn new(
        loads: &'a mut Loads,
        loader: &'a mut ModelLoader,
        library: &'a mut MeshLibrary,
        given: &'a mut Given,
        budget: Budget,
    ) -> Self {
        Self {
            loads,
            loader,
            library,
            given,
            budget,
        }
    }

    /// Whether the budget of the frame is spent: who still waits asks again next frame.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.budget.is_full()
    }

    /// Whether what the model, the material or the picture `name` uploads was given.
    fn give(&mut self, name: &str) -> bool {
        let Self {
            library,
            given,
            budget,
            ..
        } = self;
        let materials = library.model(name).filter_map(|p| p.material.as_deref());
        let textures = library.model(name).filter_map(|p| p.texture.as_deref());
        let sampled = std::iter::once(name)
            .chain(materials)
            .filter_map(|m| library.material_textures(m))
            .flatten();
        let own = std::iter::once(name).chain(textures).chain(sampled);
        for picture in own.filter(|t| library.texture(t).is_some()) {
            let new = !given.names.contains(picture);
            if !given.give(picture, picture_bytes(library, picture), budget) {
                return false;
            }
            if new {
                given.ahead.insert(picture.to_owned());
            }
        }
        let bytes = library.model(name).map(|p| mesh_bytes(&p.mesh)).sum();
        library.texture(name).is_some() || given.give(name, bytes, budget)
    }
}

impl ModelSource for FrameModels<'_> {
    fn ready(&mut self, mesh: &Value) -> bool {
        let files = mesh_files(mesh);
        let mut settled = true;
        for (path, kind) in &files {
            settled &= self.loads.request(self.loader, self.library, path, *kind);
        }
        if !settled {
            return false;
        }
        let names = files.iter().filter_map(|(path, _)| self.loads.name(path));
        let names: Vec<String> = names.map(str::to_owned).collect();
        names.iter().all(|name| self.give(name))
    }

    fn items(&mut self, entity: &str, mesh: &Value, world: Mat4) -> Result<Vec<ViewItem>> {
        // Each entity that cannot show its files says so, every time it is built.
        for (path, _) in mesh_files(mesh) {
            self.loads.tell_again(path);
        }
        let codes = *self.loader.codes();
        ReadyModels::new(self.loads, self.library, codes).items(entity, mesh, world)
    }
}
