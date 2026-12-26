//! Imported models in a scene: a glTF `ModelAsset` flattened through its scene document.
//! The nodes of the chosen glTF scene are walked parents first; each node's local transform is
//! composed with its parent's as an affine matrix in `Real` (`f64` by default), so shear from a
//! non-uniform parent scale is kept; each (node, primitive) becomes one part whose mesh is in
//! the model's frame (the matrix is applied to the positions and normals, and the winding is
//! turned under a mirroring matrix); a skinned mesh stays in bind space with its joints and
//! weights (AN-5: the renderer deforms it by its palette). A mesh no node uses is not drawn. Each part keeps the base
//! colour, the base-colour texture, the `doubleSided` flag and the `alphaMode` (with its
//! `alphaCutoff`) of its material, and a part with a material gets it as a standard PBR material
//! (metallic, roughness, normal, occlusion and emissive maps; tangents made from its normals and
//! texture coordinates when the file has none). The model stays one entity: its nodes are not entities of the
//! scene. Every picture has its fully transparent texels filled with the colour of the nearest
//! opaque one ([`fix_alpha_border`], audit AT-09), so filtering does not bleed a hidden colour
//! into the visible edge of a masked or blended surface.

use std::collections::VecDeque;

use std::collections::BTreeMap;

use atlas_import::{
    generate_tangents, AlphaMode as FileAlpha, ColourSpace, MaterialProduct, MeshProduct,
    ModelAsset, TextureAsset, TextureFilter, TextureSampler, TextureSource, TextureWrap,
};
use atlas_math::{Mat3, Mat4, Real, Transform, Vec3};
use atlas_reflect::Value;
use atlas_render::{
    AddressMode, AlphaMode, FilterMode, Material, MeshData, SamplerDesc, VertexSkin,
};

use crate::items::{local_transform, numbers, Shape, ViewItem};
use crate::meshes::{MaterialData, MeshLibrary, ModelPart, TextureData};

/// A converted model: its parts and the textures they name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Converted {
    /// One part per (node, primitive) of the model's scene, parents first, in file order.
    pub parts: Vec<ModelPart>,
    /// The textures, by the names the parts use (`<model>/<texture label>`).
    pub textures: Vec<(String, TextureData)>,
    /// The materials, by the names the parts use (`<model>/<material label>`).
    pub materials: Vec<(String, MaterialData)>,
}

impl Converted {
    /// This model, converted under the empty name, under `name`: the name is a hash of the files
    /// the conversion read, so it is known only after.
    #[must_use]
    pub(crate) fn named(mut self, name: &str) -> Self {
        let put = |key: &mut String| key.insert_str(0, name);
        for (key, _) in &mut self.textures {
            put(key);
        }
        for (key, data) in &mut self.materials {
            put(key);
            let slots = [
                &mut data.metallic_roughness_texture,
                &mut data.normal_texture,
                &mut data.occlusion_texture,
                &mut data.emissive_texture,
            ];
            slots.into_iter().flatten().for_each(put);
        }
        for part in &mut self.parts {
            let keys = [&mut part.texture, &mut part.material];
            keys.into_iter().flatten().for_each(put);
        }
        self
    }
}

/// Normals from the faces when the model has none: each vertex gets the normalised sum of the
/// normals of the triangles that use it.
#[expect(
    clippy::cast_possible_truncation,
    reason = "vertex data is f32 on the GPU"
)]
fn face_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let at = |i: u32| {
        let p = positions.get(i as usize).copied().unwrap_or_default();
        Vec3::new(Real::from(p[0]), Real::from(p[1]), Real::from(p[2]))
    };
    let mut sums = vec![Vec3::ZERO; positions.len()];
    for tri in indices.chunks_exact(3) {
        let n = (at(tri[1]) - at(tri[0])).cross(at(tri[2]) - at(tri[0]));
        for i in tri {
            if let Some(s) = sums.get_mut(*i as usize) {
                *s += n;
            }
        }
    }
    sums.into_iter()
        .map(|s| {
            let n = s.normalize_or(Vec3::Y);
            [n.x as f32, n.y as f32, n.z as f32]
        })
        .collect()
}

fn vec3(v: [f32; 3]) -> Vec3 {
    Vec3::new(Real::from(v[0]), Real::from(v[1]), Real::from(v[2]))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "vertex data is f32 on the GPU"
)]
fn floats(v: Vec3) -> [f32; 3] {
    [v.x as f32, v.y as f32, v.z as f32]
}

/// How a part uses alpha: its material's `alphaMode` and `alphaCutoff`; opaque without one.
fn alpha(material: Option<&MaterialProduct>) -> AlphaMode {
    match material.map(|m| (m.alpha_mode, m.alpha_cutoff)) {
        Some((FileAlpha::Mask, cutoff)) => AlphaMode::Mask {
            cutoff: cutoff.clamp(0.0, 1.0),
        },
        Some((FileAlpha::Blend, _)) => AlphaMode::Blend,
        Some((FileAlpha::Opaque, _)) | None => AlphaMode::Opaque,
    }
}

/// The joints and weights of a skinned `product` (one with a skeleton and an influence per
/// position), or `None`.
fn vertex_skin(product: &MeshProduct) -> Option<VertexSkin> {
    let count = product.positions.len();
    (product.skeleton.is_some() && product.joints.len() == count && product.weights.len() == count)
        .then(|| VertexSkin {
            joints: product.joints.clone(),
            weights: product.weights.clone(),
        })
}

/// The mesh of `product` placed by `matrix` in the model's frame. A skinned mesh is not placed
/// (glTF: its node's transform is ignored, the joints place it): its positions stay in bind
/// space and it keeps its joints and weights.
fn mesh(product: &MeshProduct, matrix: &Mat4, material: Option<&MaterialProduct>) -> MeshData {
    let skin = vertex_skin(product);
    let matrix = if skin.is_some() {
        &Mat4::IDENTITY
    } else {
        matrix
    };
    let positions: Vec<[f32; 3]> = product
        .positions
        .iter()
        .map(|p| floats(matrix.transform_point3(vec3(*p))))
        .collect();
    let linear = Mat3::from_mat4(*matrix);
    let mirrored = linear.determinant() < 0.0;
    let mut indices = product.indices.clone();
    if mirrored {
        for tri in indices.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
    }
    let normals = if product.normals.len() == product.positions.len() {
        // The cofactors: the inverse transpose without its division, so a mesh squashed flat
        // along an axis has the normals of the sheet it becomes.
        let (x, y, z) = (linear.x_axis, linear.y_axis, linear.z_axis);
        let side = if mirrored { -1.0 } else { 1.0 };
        let to_world = Mat3::from_cols(y.cross(z), z.cross(x), x.cross(y)) * side;
        product
            .normals
            .iter()
            .map(|n| floats((to_world * vec3(*n)).normalize_or(Vec3::Y)))
            .collect()
    } else {
        face_normals(&positions, &indices)
    };
    let uvs = if product.uv0.len() == product.positions.len() {
        product.uv0.clone()
    } else {
        Vec::new()
    };
    let tangents = if product.tangents.len() == product.positions.len() {
        // A tangent turns with the surface (not as a normal); a mirror flips the handedness.
        let sign = if mirrored { -1.0 } else { 1.0 };
        product
            .tangents
            .iter()
            .map(|t| {
                let v = floats((linear * vec3([t[0], t[1], t[2]])).normalize_or(Vec3::X));
                [v[0], v[1], v[2], t[3] * sign]
            })
            .collect()
    } else if material.is_some_and(|m| m.normal_texture.is_some()) && !uvs.is_empty() {
        generate_tangents(&positions, &normals, &uvs, &indices)
    } else {
        Vec::new()
    };
    MeshData {
        positions,
        normals,
        indices,
        uvs,
        tangents,
        double_sided: material.is_some_and(|m| m.double_sided),
        alpha: alpha(material),
        skin,
    }
}

/// Gives every fully transparent texel of an RGBA8 picture (`width * height * 4` bytes, rows
/// from the top) the colour of the nearest opaque-enough texel (alpha above 0), by steps of the
/// four neighbours; equally near ones are resolved in reading order. Alpha is kept. A picture
/// with no transparent or no visible texel is left as it is; data of the wrong length too.
pub fn fix_alpha_border(width: u32, height: u32, rgba: &mut [u8]) {
    let (w, h) = (width as usize, height as usize);
    if rgba.len() != w * h * 4 || w == 0 || h == 0 {
        return;
    }
    let mut done: Vec<bool> = rgba.chunks_exact(4).map(|p| p[3] > 0).collect();
    if done.iter().all(|d| *d) || !done.iter().any(|d| *d) {
        return;
    }
    let mut queue: VecDeque<usize> = (0..w * h).filter(|&i| done[i]).collect();
    while let Some(i) = queue.pop_front() {
        let (x, y) = (i % w, i / w);
        let neighbours = [
            (y > 0).then(|| i - w),
            (x > 0).then(|| i - 1),
            (x + 1 < w).then(|| i + 1),
            (y + 1 < h).then(|| i + w),
        ];
        for n in neighbours.into_iter().flatten() {
            if !done[n] {
                done[n] = true;
                rgba.copy_within(i * 4..i * 4 + 3, n * 4);
                queue.push_back(n);
            }
        }
    }
}

/// The renderer's sampler of an imported sampler.
#[must_use]
pub fn sampler_desc(sampler: TextureSampler) -> SamplerDesc {
    let filter = |f: TextureFilter| match f {
        TextureFilter::Nearest => FilterMode::Nearest,
        TextureFilter::Linear => FilterMode::Linear,
    };
    let wrap = |w: TextureWrap| match w {
        TextureWrap::Repeat => AddressMode::Repeat,
        TextureWrap::Clamp => AddressMode::Clamp,
        TextureWrap::Mirror => AddressMode::Mirror,
    };
    SamplerDesc {
        mag_filter: filter(sampler.mag),
        min_filter: filter(sampler.min),
        mip_filter: filter(sampler.mip),
        address_u: wrap(sampler.wrap_u),
        address_v: wrap(sampler.wrap_v),
        anisotropy: sampler.anisotropy,
    }
}

/// The PBR material of `m` with its textures by library name (from `texture`, which adds a
/// texture product to the model and gives its name).
fn material_data(
    m: &MaterialProduct,
    texture: &mut dyn FnMut(&atlas_import::TextureRef) -> Option<String>,
) -> MaterialData {
    MaterialData {
        material: Material {
            base_colour: [1.0; 4],
            metallic: m.metallic.clamp(0.0, 1.0),
            roughness: m.roughness.clamp(0.0, 1.0),
            normal_scale: m.normal_scale,
            occlusion_strength: m.occlusion_strength.clamp(0.0, 1.0),
            emissive: m.emissive.map(|c| c.max(0.0)),
            ..Material::default()
        },
        metallic_roughness_texture: m
            .metallic_roughness_texture
            .as_ref()
            .and_then(&mut *texture),
        normal_texture: m.normal_texture.as_ref().and_then(&mut *texture),
        occlusion_texture: m.occlusion_texture.as_ref().and_then(&mut *texture),
        emissive_texture: m.emissive_texture.as_ref().and_then(&mut *texture),
    }
}

/// The picture of a texture asset as library data, with the sampler of its import settings.
#[must_use]
pub fn texture_data(asset: &TextureAsset) -> TextureData {
    let mut rgba = asset.data.clone();
    fix_alpha_border(asset.width, asset.height, &mut rgba);
    TextureData {
        width: asset.width,
        height: asset.height,
        rgba,
        srgb: asset.colour_space == ColourSpace::Srgb,
        sampler: sampler_desc(asset.sampler),
    }
}

fn text(value: Option<&Value>) -> Option<&str> {
    match value {
        Some(Value::Str(s)) => Some(s),
        _ => None,
    }
}

fn list(value: Option<&Value>) -> &[Value] {
    match value {
        Some(Value::List(items)) => items,
        _ => &[],
    }
}

/// The local transform of a model's node. Unlike an entity's, its scale may be zero (glTF allows
/// it: a thing squashed flat, or hidden).
fn node_transform(value: Option<&Value>) -> Transform {
    let mut local = local_transform(value);
    if let Some(scale) = value.and_then(|v| numbers::<3>(v.field("scale"))) {
        local.scale = scale.into();
    }
    local
}

/// The (matrix, mesh label, material label) of every mesh use in the scene document, parents
/// first: entities are listed parents before children and `parent` relations name the parent.
fn placements(scene: &Value) -> Vec<(Mat4, &str, Option<&str>)> {
    let parents: BTreeMap<&str, &str> = list(scene.field("relations"))
        .iter()
        .filter(|r| text(r.field("kind")) == Some("parent"))
        .filter_map(|r| Some((text(r.field("from"))?, text(r.field("to"))?)))
        .collect();
    let mut worlds: BTreeMap<&str, Mat4> = BTreeMap::new();
    let mut out = Vec::new();
    for entity in list(scene.field("entities")) {
        let Some(id) = text(entity.field("id")) else {
            continue;
        };
        let local = node_transform(entity.field("transform"));
        let parent = parents
            .get(id)
            .and_then(|p| worlds.get(p))
            .copied()
            .unwrap_or(Mat4::IDENTITY);
        let world = parent * local.matrix();
        worlds.insert(id, world);
        for part in list(entity.field("meshes")) {
            if let Some(mesh) = text(part.field("mesh")) {
                out.push((world, mesh, text(part.field("material"))));
            }
        }
    }
    out
}

/// Converts `asset` (named `name` in the library); `file` reads a texture the model keeps in a
/// file of the project (by its path relative to the model), `None` when it cannot.
#[must_use]
pub fn convert(
    asset: &ModelAsset,
    name: &str,
    file: &mut dyn FnMut(&str) -> Option<TextureAsset>,
) -> Converted {
    let mut out = Converted::default();
    for (matrix, label, material) in placements(&asset.scene.value) {
        let Some(product) = asset.meshes.iter().find(|m| m.label == label) else {
            continue;
        };
        let material = material.and_then(|label| asset.materials.iter().find(|m| m.label == label));
        let color = material.map_or([1.0; 4], |m| m.base_colour);
        let textures = &mut out.textures;
        let mut add_texture = |r: &atlas_import::TextureRef| {
            let t = asset.textures.iter().find(|t| t.label == r.texture)?;
            let key = format!("{name}/{}", t.label);
            if !textures.iter().any(|(k, _)| *k == key) {
                let mut data = match &t.source {
                    TextureSource::Embedded(a) => Some(texture_data(a)),
                    TextureSource::File { path, .. } => file(path).map(|a| texture_data(&a)),
                }?;
                // The glTF texture's sampler and the colour space of its use, not the picture
                // file's settings.
                data.sampler = sampler_desc(t.sampler);
                data.srgb = t.colour_space == ColourSpace::Srgb;
                textures.push((key.clone(), data));
            }
            Some(key)
        };
        let texture = material
            .and_then(|m| m.base_colour_texture.as_ref())
            .and_then(&mut add_texture);
        let pbr = material.map(|m| {
            let key = format!("{name}/{}", m.label);
            if !out.materials.iter().any(|(k, _)| *k == key) {
                let data = material_data(m, &mut add_texture);
                out.materials.push((key.clone(), data));
            }
            key
        });
        out.parts.push(ModelPart {
            mesh: mesh(product, &matrix, material),
            matrix,
            color,
            texture,
            material: pbr,
        });
    }
    out
}

/// Adds a converted model, its textures and its materials to the library.
pub fn add(library: &mut MeshLibrary, name: &str, model: Converted) {
    for (texture, data) in model.textures {
        library.add_texture(&texture, data);
    }
    for (material, data) in model.materials {
        library.add_material(&material, data);
    }
    library.add_model(name, model.parts);
}

/// The items that draw model `name` of the library at `world` for `entity`.
#[must_use]
pub fn items(library: &MeshLibrary, entity: &str, name: &str, world: Mat4) -> Vec<ViewItem> {
    library
        .model(name)
        .enumerate()
        .map(|(part, p)| ViewItem {
            entity: entity.to_owned(),
            shape: Shape::Model {
                model: name.to_owned(),
                part,
            },
            matrix: world,
            color: p.color,
            texture: p.texture.clone(),
            material: p.material.clone(),
        })
        .collect()
}
