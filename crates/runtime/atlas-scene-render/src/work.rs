//! One load ([`crate::Loads`]): reading, importing and making the mips of a file, as a worker runs
//! it ([`Work`]), and putting what it made ([`Product`]) into the library.

use std::collections::BTreeSet;
use std::sync::Arc;

use atlas_assets::{EntryKind, ProjectPath};
use atlas_core::Result;
use atlas_history::Hash;
use atlas_render::{Mips, Surface};

use crate::background::Kind;
use crate::loader::{read_product, version_name, LoadCodes, Loaded, ModelLoader, Origin};
use crate::material::{read_material, Broken, ReadMaterial, Surfaces};
use crate::meshes::{bounded, Bounded, MaterialData, MeshLibrary, TextureData};
use crate::model::{self, Converted};
use crate::product;

/// What a load made on the worker, ready to join.
pub(crate) enum Product {
    Model {
        loaded: Loaded,
        parts: Vec<Bounded>,
        textures: Vec<(String, TextureData, Arc<Mips>)>,
        materials: Vec<(String, MaterialData)>,
    },
    Picture {
        name: String,
        data: TextureData,
        mips: Arc<Mips>,
    },
    /// The material, or why it is none with the files it read.
    Material(std::result::Result<ReadMaterial, Broken>),
}

impl Product {
    /// Whether it was read from `path` and one of the files `changed`.
    pub(crate) fn is_of(&self, path: &str, changed: &BTreeSet<String>) -> bool {
        let reads = match self {
            Self::Model { loaded, .. } => Some(&loaded.reads),
            Self::Picture { .. } => None,
            Self::Material(Ok(read)) => Some(&read.loaded.reads),
            Self::Material(Err(broken)) => Some(&broken.reads),
        };
        changed.contains(path) || reads.is_some_and(|r| !r.is_disjoint(changed))
    }
}

/// What a worker does, for the host that looks ([`crate::Loads::set_hook`]).
#[derive(Clone, Copy, Debug)]
pub enum Step<'a> {
    /// The reading of this file starts.
    Read(&'a str),
    /// A material was read; its surface is this one and its options are this word: its pipelines
    /// can be made ahead ([`Surface::prepare`]).
    Surface(&'a Arc<Surface>, u32),
    /// A load ended and can be joined.
    Done,
}

/// What a host does at each [`Step`], on the thread that loads.
pub type Hook = Arc<dyn Fn(Step<'_>) + Send + Sync>;

/// The mips of a picture, made here.
pub(crate) fn mips_of(data: &TextureData) -> Result<Arc<Mips>> {
    Ok(Arc::new(Mips::of(
        data.width,
        data.height,
        &data.rgba,
        data.srgb,
    )?))
}

/// A converted model with the mips of its pictures and the boxes of its parts.
fn model_product(loaded: Loaded, converted: Converted) -> Result<Product> {
    let textures = converted.textures.into_iter().map(|(name, data)| {
        let mips = mips_of(&data)?;
        Ok((name, data, mips))
    });
    Ok(Product::Model {
        loaded,
        textures: textures.collect::<Result<_>>()?,
        materials: converted.materials.into_iter().collect(),
        parts: bounded(converted.parts),
    })
}

/// One load, as the worker runs it.
pub(crate) struct Work {
    pub(crate) from: Origin,
    pub(crate) path: String,
    pub(crate) kind: Kind,
    pub(crate) codes: LoadCodes,
    pub(crate) surfaces: Surfaces,
    /// The files the last version of a model read: its new name says the bytes of each.
    pub(crate) reads: Option<BTreeSet<String>>,
    pub(crate) hook: Option<Hook>,
}

impl Work {
    pub(crate) fn run(&self) -> Result<Product> {
        let tell = |step: Step<'_>| {
            if let Some(hook) = &self.hook {
                hook(step);
            }
        };
        tell(Step::Read(&self.path));
        let done = self.load();
        if let Ok(Product::Material(Ok(read))) = &done {
            tell(Step::Surface(read.surface(), read.options()));
        }
        done
    }

    fn load(&self) -> Result<Product> {
        let source = ProjectPath::new(&self.path)?;
        let codes = &self.codes;
        match (&self.from, self.kind) {
            (from, Kind::Material) => {
                let read = read_material(from, &source, codes, &self.surfaces);
                Ok(Product::Material(read.and_then(ReadMaterial::with_mips)))
            }
            (Origin::Folder(folder), Kind::Model) => {
                let files = folder.files()?;
                let bytes = Hash::of(&files.read_bytes(&source)?);
                let name = match &self.reads {
                    Some(reads) => version_name(&files, bytes, reads),
                    None => format!("model/{bytes}"),
                };
                let (converted, reads) = (folder.model)(&files, &source, &name, codes)?;
                model_product(Loaded { bytes, name, reads }, converted)
            }
            (Origin::Products(read), Kind::Model) => {
                let (entry, data) = read_product(read, &source, EntryKind::Model)?;
                let bytes = Hash::of(&data);
                let name = format!("model/{bytes}");
                let converted = product::decode_model(&entry, &name, &data)?;
                let reads = BTreeSet::new();
                model_product(Loaded { bytes, name, reads }, converted)
            }
            (Origin::Folder(folder), Kind::Picture) => {
                let asset = (folder.picture)(&folder.files()?, &source, codes)?;
                let data = model::texture_data(&asset);
                let mips = mips_of(&data)?;
                let name = format!("texture/{}", asset.content_hash);
                Ok(Product::Picture { name, data, mips })
            }
            (Origin::Products(read), Kind::Picture) => {
                let (entry, bytes) = read_product(read, &source, EntryKind::Picture)?;
                let data = product::decode_picture(&entry, &bytes)?;
                let mips = mips_of(&data)?;
                let name = format!("texture/{}", Hash::of(&bytes));
                Ok(Product::Picture { name, data, mips })
            }
        }
    }
}

/// Puts a finished load into `library` (one already there under its name is kept) and records
/// it in `loader`; returns its name.
///
/// # Errors
/// The error of a material that could not be made.
pub(crate) fn accept(
    loader: &mut ModelLoader,
    library: &mut MeshLibrary,
    path: &str,
    done: Product,
) -> Result<String> {
    match done {
        Product::Model {
            loaded,
            parts,
            textures,
            materials,
        } => {
            let name = loaded.name.clone();
            if !library.has_model(&name) {
                loader.imports += 1;
                for (texture, data, mips) in textures {
                    library.add_texture_with_mips(&texture, data, mips);
                }
                for (material, data) in materials {
                    library.add_material(&material, data);
                }
                library.add_bounded(&name, parts);
            }
            loader.keep_model(path, loaded);
            Ok(name)
        }
        Product::Picture { name, data, mips } => {
            if library.texture(&name).is_none() {
                library.add_texture_with_mips(&name, data, mips);
            }
            loader.keep_picture(path, &name);
            Ok(name)
        }
        Product::Material(read) => {
            let material = loader.accept_material(path, read)?;
            Ok(material.add(library, false))
        }
    }
}
