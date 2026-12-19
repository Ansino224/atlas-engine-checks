//! A `material` document made ready to draw (SH-4): the document, its type, the shader modules
//! the type's surface imports and its pictures, read from the project folder or from a pack, and
//! the surface composed and checked. It runs on the worker as a model does; nothing here needs a
//! graphics card.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use atlas_assets::{material_of, material_type_of, ProjectPath, STANDARD};
use atlas_core::{AtlasError, Result};
use atlas_history::Hash;
use atlas_render::{Mips, Surface};
use atlas_shader::{bad_material_reference, imports_of, project_module_file};

use crate::background::mips_of;
use crate::loader::{LoadCodes, Loaded, Origin};
use crate::meshes::{MeshLibrary, SurfaceData, TextureData};

/// The surfaces in use by the hash of what they were made from, so the materials of one type
/// compose its shader once. Clones share the table.
#[derive(Clone, Debug, Default)]
pub(crate) struct Surfaces(Arc<Mutex<BTreeMap<String, Weak<Surface>>>>);

impl Surfaces {
    /// The surface of `key`, made by `make` when no material uses one.
    fn get(
        &self,
        key: String,
        make: impl FnOnce() -> Result<Arc<Surface>>,
    ) -> Result<Arc<Surface>> {
        let table = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let known = table().get(&key).and_then(Weak::upgrade);
        if let Some(surface) = known {
            return Ok(surface);
        }
        let surface = make()?;
        let mut table = table();
        table.retain(|_, used| used.strong_count() > 0);
        table.insert(key, Arc::downgrade(&surface));
        Ok(surface)
    }
}

/// A material read whole, not yet in a library.
pub(crate) struct ReadMaterial {
    pub(crate) loaded: Loaded,
    data: SurfaceData,
    textures: Vec<(String, TextureData, Option<Arc<Mips>>)>,
}

/// Why a material could not be made, and the files it read until then.
pub(crate) struct Broken {
    pub(crate) reads: BTreeSet<String>,
    pub(crate) error: AtlasError,
}

impl ReadMaterial {
    /// The same with the mips of its pictures made here.
    pub(crate) fn with_mips(mut self) -> std::result::Result<Self, Broken> {
        for (_, data, mips) in &mut self.textures {
            match mips_of(data) {
                Ok(made) => *mips = Some(made),
                Err(error) => {
                    let reads = self.loaded.reads;
                    return Err(Broken { reads, error });
                }
            }
        }
        Ok(self)
    }

    /// The same under the name `name`, its textures too.
    pub(crate) fn renamed(mut self, name: &str) -> Self {
        let old = self.loaded.name.len();
        let own = self.data.textures.iter_mut().flatten();
        for texture in own.chain(self.textures.iter_mut().map(|t| &mut t.0)) {
            texture.replace_range(..old, name);
        }
        name.clone_into(&mut self.loaded.name);
        self
    }

    /// Puts it into `library` (what is there under its name is kept, except the pictures with
    /// `again`) and returns its name.
    pub(crate) fn add(self, library: &mut MeshLibrary, again: bool) -> String {
        for (name, data, mips) in self.textures {
            if again || library.texture(&name).is_none() {
                match mips {
                    Some(mips) => library.add_texture_with_mips(&name, data, mips),
                    None => library.add_texture(&name, data),
                }
            }
        }
        let name = self.loaded.name;
        if library.surface(&name).is_none() {
            library.add_surface(&name, self.data);
        }
        name
    }
}

/// What one material reads: the paths, and the text its name is the hash of.
struct Reader<'a> {
    from: &'a Origin,
    reads: BTreeSet<String>,
    key: String,
}

impl Reader<'_> {
    /// The text at `path`, recorded also when it is not there: a file added later makes the
    /// material again.
    fn text(&mut self, path: &ProjectPath) -> Result<String> {
        self.reads.insert(path.as_str().to_owned());
        let text = self.from.text(path);
        let hash = text.as_ref().map_or_else(
            |_| "absent".to_owned(),
            |t| Hash::of(t.as_bytes()).to_string(),
        );
        let _ = writeln!(self.key, "{path}\n{hash}");
        text
    }

    /// The modules of the project that `template` is made of: itself and what it imports. One
    /// that cannot be read is left out, and composing the surface names it.
    fn modules(&mut self, template: &str) -> Vec<(String, String, String)> {
        let (mut modules, mut seen) = (Vec::new(), BTreeSet::new());
        let mut waiting = vec![template.to_owned()];
        while let Some(name) = waiting.pop() {
            let file = project_module_file(&name).filter(|_| seen.insert(name.clone()));
            let Some(path) = file.and_then(|f| ProjectPath::new(&f).ok()) else {
                continue;
            };
            if let Ok(text) = self.text(&path) {
                waiting.extend(imports_of(&text));
                modules.push((name, path.as_str().to_owned(), text));
            }
        }
        modules
    }

    /// The type that the material at `file` names by `name`.
    fn surface(&mut self, file: &str, name: &str, surfaces: &Surfaces) -> Result<Arc<Surface>> {
        if name == STANDARD {
            return Surface::standard();
        }
        let refuse = |e: AtlasError| bad_material_reference(file, "type", &e.to_string());
        let path = ProjectPath::new(name).map_err(refuse)?;
        let before = self.key.len();
        let text = self.text(&path).map_err(refuse)?;
        let ty = material_type_of(name, &text)?;
        let modules = self.modules(ty.template());
        let key = self.key[before..].to_owned();
        surfaces.get(key, || Surface::compile(ty, &modules))
    }
}

/// Reads the material at `source` with everything it names.
///
/// # Errors
/// As [`crate::ModelLoader::material`], with the files read.
pub(crate) fn read_material(
    from: &Origin,
    source: &ProjectPath,
    codes: &LoadCodes,
    surfaces: &Surfaces,
) -> std::result::Result<ReadMaterial, Broken> {
    let mut reader = Reader {
        from,
        reads: BTreeSet::new(),
        key: String::new(),
    };
    read_whole(&mut reader, source, codes, surfaces).map_err(|error| Broken {
        reads: reader.reads,
        error,
    })
}

fn read_whole(
    reader: &mut Reader<'_>,
    source: &ProjectPath,
    codes: &LoadCodes,
    surfaces: &Surfaces,
) -> Result<ReadMaterial> {
    let file = source.as_str();
    let text = reader.text(source)?;
    let document = material_of(file, &text)?;
    let surface = reader.surface(file, document.type_name(), surfaces)?;
    let ty = surface.material_type();
    let values = document.resolve(ty)?;
    let mut pictures = Vec::new();
    for (slot, path) in ty.textures().iter().zip(&values.textures) {
        let Some(path) = path else {
            pictures.push(None);
            continue;
        };
        reader.reads.insert(path.clone());
        let picture = ProjectPath::new(path).and_then(|path| reader.from.picture(&path, codes));
        let mut data = picture.map_err(|e| {
            bad_material_reference(file, &format!("textures.{}", slot.id), &e.to_string())
        })?;
        data.srgb = slot.role.is_colour();
        let _ = writeln!(reader.key, "{path}\n{}", Hash::of(&data.rgba));
        pictures.push(Some((&slot.id, data)));
    }
    let name = format!("material/{}", Hash::of(reader.key.as_bytes()));
    let (mut slots, mut textures) = (Vec::new(), Vec::new());
    for picture in pictures {
        slots.push(picture.map(|(id, data)| {
            let texture = format!("{name}/{id}");
            textures.push((texture.clone(), data, None));
            texture
        }));
    }
    Ok(ReadMaterial {
        data: SurfaceData {
            params: values.params,
            textures: slots,
            surface,
        },
        textures,
        loaded: Loaded {
            bytes: Hash::of(text.as_bytes()),
            name,
            reads: std::mem::take(&mut reader.reads),
        },
    })
}
