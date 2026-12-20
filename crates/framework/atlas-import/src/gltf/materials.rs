//! Material and texture products: the metallic-roughness model of glTF with its texture
//! references. Textures are products of their own, read through the picture importers; a
//! texture whose image cannot be decoded is missing (no reference) and the import notes it.

use atlas_core::Result;
use atlas_history::Hash;

use super::doc::{array, index_in, opt_usize, GltfDoc};
use super::json::Json;
use super::{damaged, Digest};
use crate::{ColourSpace, TextureAsset, TextureSampler};

const HASH_TAG: &str = "atlas.material.v1"; // fixed: versions the content hash; change it when the layout changes
const DEFAULT_CUTOFF: f32 = 0.5; // fixed: the glTF default alphaCutoff

/// How the alpha of the base colour is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlphaMode {
    /// Alpha is ignored.
    Opaque,
    /// Alpha below the cutoff discards the pixel.
    Mask,
    /// Alpha blends with what is behind.
    Blend,
}

/// `KHR_texture_transform`: the texture coordinates are scaled, then rotated, then offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureTransform {
    /// Offset in texture coordinates.
    pub offset: [f32; 2],
    /// Rotation in radians, counter-clockwise.
    pub rotation: f32,
    /// Scale.
    pub scale: [f32; 2],
}

/// A use of a texture by a material.
#[derive(Clone, Debug, PartialEq)]
pub struct TextureRef {
    /// The label of the texture product.
    pub texture: String,
    /// The texture coordinate set (0 or 1 are imported).
    pub tex_coord: u32,
    /// The transform, when the file has one.
    pub transform: Option<TextureTransform>,
}

/// A PBR metallic-roughness material.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialProduct {
    /// The label inside the model, such as `material/Moss`.
    pub label: String,
    /// Base colour factor, linear RGBA.
    pub base_colour: [f32; 4],
    /// Base colour texture (sRGB).
    pub base_colour_texture: Option<TextureRef>,
    /// Metallic factor.
    pub metallic: f32,
    /// Roughness factor.
    pub roughness: f32,
    /// The packed texture: roughness in green, metallic in blue (linear).
    pub metallic_roughness_texture: Option<TextureRef>,
    /// Normal texture (linear).
    pub normal_texture: Option<TextureRef>,
    /// Scale of the normal texture's x and y.
    pub normal_scale: f32,
    /// Occlusion texture, in red (linear).
    pub occlusion_texture: Option<TextureRef>,
    /// How much the occlusion texture applies.
    pub occlusion_strength: f32,
    /// Emissive colour, with `KHR_materials_emissive_strength` already applied.
    pub emissive: [f32; 3],
    /// Emissive texture (sRGB).
    pub emissive_texture: Option<TextureRef>,
    /// Alpha mode.
    pub alpha_mode: AlphaMode,
    /// Cutoff of the `Mask` mode.
    pub alpha_cutoff: f32,
    /// Whether back faces are drawn.
    pub double_sided: bool,
    /// Hash of everything above.
    pub content_hash: Hash,
}

/// Where the pixels of a texture are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextureSource {
    /// A picture file of the project (PNG or JPEG), a dependency of the import; the hash is that
    /// of the decoded texture, so a changed file changes the model's hash.
    File {
        /// The path relative to the folder of the model.
        path: String,
        /// Content hash of the texture the picture importer produced.
        content_hash: Hash,
    },
    /// An image stored inside the model, decoded.
    Embedded(TextureAsset),
}

/// A texture of the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureProduct {
    /// The label inside the model, such as `texture/rock`.
    pub label: String,
    /// How the colour channels are read, from the use the materials make of it.
    pub colour_space: ColourSpace,
    /// How it is sampled: the glTF texture's sampler, else the model's import settings.
    pub sampler: TextureSampler,
    /// Where the pixels are.
    pub source: TextureSource,
}

/// Asks for the label of the texture product of a glTF texture read in a colour space; `None`
/// when its image could not be decoded.
pub(super) type Resolve<'a> = &'a mut dyn FnMut(usize, ColourSpace) -> Result<Option<String>>;

#[expect(
    clippy::cast_possible_truncation,
    reason = "material factors are f32; the value is finite"
)]
fn single(value: f64) -> f32 {
    value as f32
}

fn number(object: &Json, key: &str, what: &str, default: f32) -> Result<f32> {
    match object.get(key) {
        None => Ok(default),
        Some(value) => value
            .as_f64()
            .map(single)
            .filter(|v| v.is_finite())
            .ok_or_else(|| damaged(format!("`{key}` of {what} is not a number"))),
    }
}

fn numbers<const N: usize>(
    object: &Json,
    key: &str,
    what: &str,
    default: [f32; N],
) -> Result<[f32; N]> {
    let Some(value) = object.get(key) else {
        return Ok(default);
    };
    let items = value.as_arr().filter(|items| items.len() == N);
    let mut out = [0.0; N];
    for (slot, item) in out.iter_mut().zip(items.unwrap_or(&[])) {
        *slot = item
            .as_f64()
            .map(single)
            .filter(|v| v.is_finite())
            .ok_or_else(|| {
                damaged(format!(
                    "`{key}` of {what} has a value that is not a number"
                ))
            })?;
    }
    if items.is_none() {
        return Err(damaged(format!(
            "`{key}` of {what} is not a list of {N} numbers"
        )));
    }
    Ok(out)
}

fn texture_ref(
    doc: &GltfDoc,
    info: Option<&Json>,
    what: &str,
    space: ColourSpace,
    resolve: &mut Resolve<'_>,
) -> Result<Option<TextureRef>> {
    let Some(info) = info else {
        return Ok(None);
    };
    let what = format!("a texture of {what}");
    let index = index_in(info, "index", &what, doc.textures.len())?
        .ok_or_else(|| damaged(format!("{what} has no `index`")))?;
    let mut tex_coord = opt_usize(info, "texCoord", &what)?.unwrap_or(0);
    let mut transform = None;
    if let Some(ext) = info
        .get("extensions")
        .and_then(|e| e.get("KHR_texture_transform"))
    {
        if let Some(over) = opt_usize(ext, "texCoord", &what)? {
            tex_coord = over;
        }
        transform = Some(TextureTransform {
            offset: numbers(ext, "offset", &what, [0.0, 0.0])?,
            rotation: number(ext, "rotation", &what, 0.0)?,
            scale: numbers(ext, "scale", &what, [1.0, 1.0])?,
        });
    }
    let tex_coord = u32::try_from(tex_coord)
        .map_err(|_| damaged(format!("{what} has a texCoord that is too large")))?;
    Ok((**resolve)(index, space)?.map(|texture| TextureRef {
        texture,
        tex_coord,
        transform,
    }))
}

fn digest_ref(digest: &mut Digest, reference: Option<&TextureRef>) {
    digest.optional(reference.map(|r| r.texture.as_str()));
    if let Some(r) = reference {
        digest.u64(u64::from(r.tex_coord));
        let t = r.transform;
        let parts = t.map_or_else(Vec::new, |t| {
            vec![t.offset[0], t.offset[1], t.rotation, t.scale[0], t.scale[1]]
        });
        digest.floats(&parts);
    }
}

impl MaterialProduct {
    fn digest(&self) -> Hash {
        let mut digest = Digest::new(HASH_TAG);
        digest.text(&self.label);
        digest.floats(self.base_colour.iter().chain(&self.emissive));
        digest.floats(&[
            self.metallic,
            self.roughness,
            self.normal_scale,
            self.occlusion_strength,
            self.alpha_cutoff,
        ]);
        digest
            .u64(self.alpha_mode as u64)
            .u64(u64::from(self.double_sided));
        for reference in [
            &self.base_colour_texture,
            &self.metallic_roughness_texture,
            &self.normal_texture,
            &self.occlusion_texture,
            &self.emissive_texture,
        ] {
            digest_ref(&mut digest, reference.as_ref());
        }
        digest.finish()
    }
}

/// Reads material `index` of the document.
///
/// # Errors
/// `ATL-IMPORT-0007` for a value of the wrong kind or an index outside its array.
pub(super) fn read(
    doc: &GltfDoc,
    index: usize,
    label: String,
    resolve: &mut Resolve<'_>,
) -> Result<MaterialProduct> {
    let json = &array(&doc.root, "materials")?[index];
    let what = format!("material {index}");
    let empty = Json::Obj(Vec::new());
    let pbr = json.get("pbrMetallicRoughness").unwrap_or(&empty);
    let strength = match json
        .get("extensions")
        .and_then(|e| e.get("KHR_materials_emissive_strength"))
    {
        Some(ext) => number(ext, "emissiveStrength", &what, 1.0)?,
        None => 1.0,
    };
    let mut emissive = numbers(json, "emissiveFactor", &what, [0.0; 3])?;
    for v in &mut emissive {
        *v *= strength;
    }
    let alpha_mode = match json.get("alphaMode").map(Json::as_str) {
        None | Some(Some("OPAQUE")) => AlphaMode::Opaque,
        Some(Some("MASK")) => AlphaMode::Mask,
        Some(Some("BLEND")) => AlphaMode::Blend,
        Some(_) => {
            return Err(damaged(format!(
                "{what} has an alphaMode that is not OPAQUE, MASK or BLEND"
            )))
        }
    };
    let normal = json.get("normalTexture");
    let occlusion = json.get("occlusionTexture");
    let mut material = MaterialProduct {
        label,
        base_colour: numbers(pbr, "baseColorFactor", &what, [1.0; 4])?,
        base_colour_texture: texture_ref(
            doc,
            pbr.get("baseColorTexture"),
            &what,
            ColourSpace::Srgb,
            resolve,
        )?,
        metallic: number(pbr, "metallicFactor", &what, 1.0)?,
        roughness: number(pbr, "roughnessFactor", &what, 1.0)?,
        metallic_roughness_texture: texture_ref(
            doc,
            pbr.get("metallicRoughnessTexture"),
            &what,
            ColourSpace::Linear,
            resolve,
        )?,
        normal_texture: texture_ref(doc, normal, &what, ColourSpace::Linear, resolve)?,
        normal_scale: normal.map_or(Ok(1.0), |n| number(n, "scale", &what, 1.0))?,
        occlusion_texture: texture_ref(doc, occlusion, &what, ColourSpace::Linear, resolve)?,
        occlusion_strength: occlusion.map_or(Ok(1.0), |o| number(o, "strength", &what, 1.0))?,
        emissive,
        emissive_texture: texture_ref(
            doc,
            json.get("emissiveTexture"),
            &what,
            ColourSpace::Srgb,
            resolve,
        )?,
        alpha_mode,
        alpha_cutoff: number(json, "alphaCutoff", &what, DEFAULT_CUTOFF)?,
        double_sided: json
            .get("doubleSided")
            .and_then(Json::as_bool)
            .unwrap_or(false),
        content_hash: Hash::from_bytes([0; 32]),
    };
    material.content_hash = material.digest();
    Ok(material)
}
