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
use atlas_import::sidecar_path;
use atlas_render::{Mips, Surface};
use atlas_shader::{
    bad_material_reference, imports_of, project_module_file, ShaderCache, ShaderRules,
};

use crate::loader::{LoadCodes, Loaded, ModelLoader, Origin};
use crate::meshes::{MeshLibrary, SurfaceData, TextureData};
use crate::work::mips_of;

/// The surfaces in use by the hash of what they were made from, so the materials of one type
/// compose its shader once, and the rules of the project they are made with. Clones share the
/// table.
#[derive(Clone, Debug, Default)]
pub(crate) struct Surfaces {
    used: Arc<Mutex<BTreeMap<String, Weak<Surface>>>>,
    pub(crate) rules: Arc<ShaderRules>,
    /// Where their composed shaders are kept between runs.
    cache: Option<Arc<dyn ShaderCache>>,
}

impl Surfaces {
    /// The surface of `key`, made by `make` when no material uses one.
    fn get(
        &self,
        key: String,
        make: impl FnOnce() -> Result<Arc<Surface>>,
    ) -> Result<Arc<Surface>> {
        let table = || self.used.lock().unwrap_or_else(PoisonError::into_inner);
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
    /// Its surface.
    pub(crate) fn surface(&self) -> &Arc<Surface> {
        &self.data.surface
    }

    /// The word of its options.
    pub(crate) fn options(&self) -> u32 {
        self.data.options
    }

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

/// The reading of one material or type, to run on any thread ([`crate::ModelLoader::material_job`]
/// and [`crate::ModelLoader::type_job`]).
pub struct MaterialJob {
    pub(crate) from: Origin,
    pub(crate) source: ProjectPath,
    pub(crate) codes: LoadCodes,
    pub(crate) surfaces: Surfaces,
    /// The file is a type, shown with its own defaults.
    pub(crate) bare: bool,
}

impl std::fmt::Debug for MaterialJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MaterialJob")
            .field("source", &self.source)
            .field("bare", &self.bare)
            .finish_non_exhaustive()
    }
}

impl MaterialJob {
    /// The files it reads, without composing the surface or decoding a picture.
    #[must_use]
    pub fn reads(&self) -> BTreeSet<String> {
        let mut reader = Reader::of(&self.from);
        let file = self.source.as_str();
        let name = if self.bare {
            Some(file.to_owned())
        } else {
            let text = reader.text(&self.source).ok();
            let document = text.and_then(|text| material_of(file, &text).ok());
            document.map(|d| d.type_name().to_owned())
        };
        let path = name.and_then(|name| ProjectPath::new(&name).ok());
        if let Some(path) = path.filter(|p| p.as_str() != STANDARD) {
            let text = reader.text(&path).ok();
            if let Some(ty) = text.and_then(|t| material_type_of(path.as_str(), &t).ok()) {
                let _ = reader.modules(ty.template());
            }
        }
        reader.reads
    }

    /// Reads it whole: the documents, the surface composed and checked, the pictures with their
    /// mips. A fault is in the result.
    #[must_use]
    pub fn run(self) -> MaterialRead {
        let read = if self.bare {
            read_type(&self.from, &self.source, &self.surfaces)
        } else {
            read_material(&self.from, &self.source, &self.codes, &self.surfaces)
        };
        MaterialRead {
            path: self.source.as_str().to_owned(),
            read: read.and_then(ReadMaterial::with_mips),
        }
    }
}

/// What a [`MaterialJob`] read, for [`crate::ModelLoader::take_material`].
pub struct MaterialRead {
    pub(crate) path: String,
    pub(crate) read: std::result::Result<ReadMaterial, Broken>,
}

impl std::fmt::Debug for MaterialRead {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MaterialRead")
            .field("path", &self.path)
            .field("error", &self.error())
            .finish_non_exhaustive()
    }
}

impl MaterialRead {
    /// The file of the job.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Its surface for the choices `options` ([`atlas_shader::MaterialType::describe_options`])
    /// with their shader composed, and their word; `None` when one of them is not there.
    pub(crate) fn variant(&self, options: &str) -> Option<(Arc<Surface>, u32)> {
        let surface = self.surface()?;
        let word = surface.material_type().read_options(options)?;
        surface.compose(word).ok()?;
        Some((Arc::clone(surface), word))
    }

    /// The surface, when it could be made.
    #[must_use]
    pub fn surface(&self) -> Option<&Arc<Surface>> {
        self.read.as_ref().ok().map(|r| &r.data.surface)
    }

    /// The word of its options, for [`Surface::prepare`]; 0 when it could not be made.
    #[must_use]
    pub fn options(&self) -> u32 {
        self.read.as_ref().map_or(0, ReadMaterial::options)
    }

    /// Why it could not be made.
    #[must_use]
    pub fn error(&self) -> Option<&AtlasError> {
        self.read.as_ref().err().map(|b| &b.error)
    }

    /// Why it could not be made, to keep.
    #[must_use]
    pub fn into_error(self) -> Option<AtlasError> {
        self.read.err().map(|b| b.error)
    }

    /// The project file of its surface function; none for a surface of the engine's own.
    #[must_use]
    pub fn shader(&self) -> Option<String> {
        project_module_file(self.surface()?.material_type().template())
    }

    /// The files it read, also those that were not there.
    #[must_use]
    pub fn reads(&self) -> &BTreeSet<String> {
        match &self.read {
            Ok(read) => &read.loaded.reads,
            Err(broken) => &broken.reads,
        }
    }
}

impl ModelLoader {
    /// The features and the budgets of the project's shaders, for the surfaces made from now on
    /// (`render.shader.*`); every feature and the default budgets without a call.
    pub fn set_shader_rules(&mut self, rules: ShaderRules) {
        self.surfaces.rules = Arc::new(rules);
    }

    /// Where the composed shaders of the surfaces made from now on are kept between runs; nowhere
    /// without a call.
    pub fn set_shader_cache(&mut self, cache: Arc<dyn ShaderCache>) {
        self.surfaces.cache = Some(cache);
    }

    /// The reading of the material at `path`, to run on another thread while this loader is used;
    /// [`ModelLoader::take_material`] takes what it read.
    ///
    /// # Errors
    /// `ATL-ASSET-0003` for a path that is not inside the project.
    pub fn material_job(&self, path: &str) -> Result<MaterialJob> {
        Ok(MaterialJob {
            from: self.origin()?,
            source: ProjectPath::new(path)?,
            codes: self.codes,
            surfaces: self.surfaces.clone(),
            bare: false,
        })
    }

    /// As [`ModelLoader::material_job`] for the `material_type` document at `path`: a material
    /// of that type with none of its values said.
    ///
    /// # Errors
    /// As [`ModelLoader::material_job`].
    pub fn type_job(&self, path: &str) -> Result<MaterialJob> {
        let job = self.material_job(path)?;
        Ok(MaterialJob { bare: true, ..job })
    }

    /// Brings what a job read into `library` and returns its name there. On a fault the library
    /// is as before, and a change to any file the job read makes it again
    /// ([`ModelLoader::dependents`]).
    ///
    /// # Errors
    /// The fault of the reading, as [`ModelLoader::material`].
    pub fn take_material(
        &mut self,
        library: &mut MeshLibrary,
        read: MaterialRead,
    ) -> Result<String> {
        let material = self.accept_material(&read.path, read.read)?;
        Ok(material.add(library, false))
    }
}

/// What one material reads: the paths, and the text its name is the hash of.
struct Reader<'a> {
    from: &'a Origin,
    reads: BTreeSet<String>,
    key: String,
}

impl<'a> Reader<'a> {
    fn of(from: &'a Origin) -> Self {
        Self {
            from,
            reads: BTreeSet::new(),
            key: String::new(),
        }
    }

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
        let rules = &*surfaces.rules;
        if *rules != ShaderRules::default() {
            let _ = writeln!(self.key, "{rules:?}");
        }
        let key = self.key[before..].to_owned();
        let cache = surfaces.cache.clone();
        surfaces.get(key, || Surface::compile_kept(ty, &modules, rules, cache))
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
    let mut reader = Reader::of(from);
    read_whole(&mut reader, source, codes, surfaces).map_err(|error| Broken {
        reads: reader.reads,
        error,
    })
}

/// Reads the type at `source` as a material that says none of its values.
fn read_type(
    from: &Origin,
    source: &ProjectPath,
    surfaces: &Surfaces,
) -> std::result::Result<ReadMaterial, Broken> {
    let mut reader = Reader::of(from);
    let file = source.as_str();
    match reader.surface(file, file, surfaces) {
        Ok(surface) => {
            let ty = surface.material_type();
            let bytes = Hash::of(reader.key.as_bytes());
            Ok(ReadMaterial {
                data: SurfaceData {
                    params: ty.params().iter().map(|p| p.default).collect(),
                    textures: vec![None; ty.textures().len()],
                    options: ty.option_bits(&[]),
                    surface,
                },
                textures: Vec::new(),
                loaded: Loaded {
                    name: format!("material/{bytes}"),
                    bytes,
                    reads: reader.reads,
                },
            })
        }
        Err(error) => Err(Broken {
            reads: reader.reads,
            error,
        }),
    }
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
    // Here and not on the frame that draws the first material of the variant.
    surface.compose(values.options)?;
    let mut pictures = Vec::new();
    for (slot, path) in ty.textures().iter().zip(&values.textures) {
        let Some(path) = path else {
            pictures.push(None);
            continue;
        };
        reader.reads.insert(path.clone());
        let settings = ProjectPath::new(path).and_then(|path| sidecar_path(&path));
        // Its settings document, there or not.
        reader.reads.extend(settings.ok().map(|p| p.to_string()));
        let picture = ProjectPath::new(path).and_then(|path| reader.from.picture(&path, codes));
        let mut data = picture.map_err(|e| {
            bad_material_reference(file, &format!("textures.{}", slot.id), &e.to_string())
        })?;
        data.srgb = slot.role.is_colour();
        let (pixels, size) = (Hash::of(&data.rgba), (data.width, data.height));
        let _ = writeln!(reader.key, "{path}\n{pixels}\n{size:?} {:?}", data.sampler);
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
            options: values.options,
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
