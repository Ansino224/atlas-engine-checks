//! Imported products: a model or a picture as the bytes of a pack's entry (EXP-C1), made by the
//! cook ([`cook_product`]) and read by a run without an importer ([`decode_model`],
//! [`decode_picture`]). A model product is the converted model the folder's loader draws
//! ([`Converted`]): its parts with the node matrices applied, its materials, and its pictures with
//! their transparent texels filled.
//!
//! Little endian. A count is a `u64`; text is a count and UTF-8; a flag or an option is a byte of
//! 0 or 1 (an option is followed by its value when 1).
//!
//! ```text
//! model    `ATLMODEL`, version u32
//!          textures:  count, then label text and picture body
//!          materials: count, then label text, metallic, roughness, normal scale, occlusion
//!                     strength and emissive (7 f32), and the labels of the metallic-roughness,
//!                     normal, occlusion and emissive textures (4 optional texts)
//!          parts:     count, then matrix (16 f64, columns), colour (4 f32), texture and material
//!                     labels (2 optional texts), and the mesh
//! mesh     positions (count, 3 f32 each), normals (3 f32), indices (u32), texture coordinates
//!          (2 f32), tangents (4 f32), double sided (flag), alpha (0 opaque, 1 mask and its f32
//!          cutoff, 2 blend), skin (option: joints of 4 u16, weights of 4 f32)
//! picture  `ATLPICTR`, version u32, picture body
//! body     width u32, height u32, sRGB (flag), magnifying, minifying and mip filter (0 nearest,
//!          1 linear), wrap u and v (0 clamp, 1 repeat, 2 mirror), anisotropy u8, pixels (count,
//!          RGBA8 rows from the top)
//! ```
//!
//! The reader treats the bytes as untrusted: each count is checked against the bytes there are
//! before anything is allocated, every stream, index, number and label is checked, and the bytes
//! end with the product.

use std::collections::BTreeSet;

use atlas_assets::errors::PRODUCT_DAMAGED;
use atlas_assets::{EntryKind, Project as Files, ProjectPath};
use atlas_core::{err, AtlasError, Result};
use atlas_import::ImporterSet;
use atlas_math::{Mat4, Real};
use atlas_render::{
    AddressMode, AlphaMode, FilterMode, Material, MeshData, SamplerDesc, VertexSkin, MAX_ANISOTROPY,
};

use crate::loader::{import_model, import_picture, LoadCodes};
use crate::meshes::{MaterialData, ModelPart, TextureData};
use crate::model::{texture_data, Converted};

/// The version of the model product this build writes and the newest it reads.
pub const MODEL_PRODUCT_VERSION: u32 = 1; // fixed: raised with a fixture and a pack version
/// The version of the picture product this build writes and the newest it reads.
pub const PICTURE_PRODUCT_VERSION: u32 = 1; // fixed: raised with a fixture and a pack version
/// The first bytes of a model product.
const MODEL_MARK: [u8; 8] = *b"ATLMODEL"; // fixed: the layout above
/// The first bytes of a picture product.
const PICTURE_MARK: [u8; 8] = *b"ATLPICTR"; // fixed: the layout above

/// The product of kind `kind` of the file `source` of `files`: `None` for a kind that is not made
/// here. What a run could not read again is refused now, not in the exported game.
///
/// # Errors
/// The errors of reading and importing the source, `ATL-DRAW-0002` when it is a file of another
/// kind, `ATL-PACK-0013` when its product does not read back.
pub fn cook_product(
    files: &Files,
    set: &ImporterSet,
    source: &ProjectPath,
    kind: EntryKind,
) -> Result<Option<Vec<u8>>> {
    let codes = LoadCodes::default();
    let bytes = match kind {
        EntryKind::Model => {
            let (model, _) = import_model(files, set, source, "", &codes)?;
            let bytes = encode_model(&model);
            decode_model(source.as_str(), "", &bytes)?;
            bytes
        }
        EntryKind::Picture => {
            let picture = import_picture(files, set, source, &codes)?;
            let bytes = encode_picture(&texture_data(&picture));
            decode_picture(source.as_str(), &bytes)?;
            bytes
        }
        _ => return Ok(None),
    };
    Ok(Some(bytes))
}

/// The product of a model converted under the empty name (its keys are `/<label>`).
#[must_use]
pub fn encode_model(model: &Converted) -> Vec<u8> {
    let mut out = Writer(MODEL_MARK.to_vec());
    out.u32(MODEL_PRODUCT_VERSION);
    out.count(model.textures.len());
    for (label, texture) in &model.textures {
        out.text(label);
        out.picture(texture);
    }
    out.count(model.materials.len());
    for (label, material) in &model.materials {
        out.text(label);
        out.material(material);
    }
    out.count(model.parts.len());
    for part in &model.parts {
        for value in part.matrix.to_cols_array() {
            out.0.extend_from_slice(&value.to_le_bytes());
        }
        out.floats([&part.color]);
        out.label(part.texture.as_deref());
        out.label(part.material.as_deref());
        out.mesh(&part.mesh);
    }
    out.0
}

/// The model of a product, named `name` in a library (its keys are `<name>/<label>`); `file` names
/// the entry in the errors.
///
/// # Errors
/// `ATL-PACK-0013` for a product that is not whole, contradicts itself or is of another version.
pub fn decode_model(file: &str, name: &str, bytes: &[u8]) -> Result<Converted> {
    let mut reader = Reader::open(file, bytes, MODEL_MARK, MODEL_PRODUCT_VERSION)?;
    let mut model = Converted::default();
    let mut textures = BTreeSet::new();
    for _ in 0..reader.count(1)? {
        let key = reader.key(name)?;
        if !textures.insert(key.clone()) {
            return Err(reader.damaged("two textures have one label"));
        }
        model.textures.push((key, reader.picture()?));
    }
    let mut materials = BTreeSet::new();
    for _ in 0..reader.count(1)? {
        let key = reader.key(name)?;
        if !materials.insert(key.clone()) {
            return Err(reader.damaged("two materials have one label"));
        }
        let material = reader.material(name, &textures)?;
        model.materials.push((key, material));
    }
    for _ in 0..reader.count(1)? {
        model.parts.push(reader.part(name, &textures, &materials)?);
    }
    reader.end()?;
    Ok(model)
}

/// The product of a picture.
#[must_use]
pub fn encode_picture(picture: &TextureData) -> Vec<u8> {
    let mut out = Writer(PICTURE_MARK.to_vec());
    out.u32(PICTURE_PRODUCT_VERSION);
    out.picture(picture);
    out.0
}

/// The picture of a product; `file` names the entry in the errors.
///
/// # Errors
/// `ATL-PACK-0013` for a product that is not whole, contradicts itself or is of another version.
pub fn decode_picture(file: &str, bytes: &[u8]) -> Result<TextureData> {
    let mut reader = Reader::open(file, bytes, PICTURE_MARK, PICTURE_PRODUCT_VERSION)?;
    let picture = reader.picture()?;
    reader.end()?;
    Ok(picture)
}

/// The bytes of a product being written.
pub(crate) struct Writer(pub(crate) Vec<u8>);

impl Writer {
    pub(crate) fn u32(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub(crate) fn count(&mut self, count: usize) {
        self.0.extend_from_slice(&(count as u64).to_le_bytes());
    }

    pub(crate) fn flag(&mut self, value: bool) {
        self.0.push(u8::from(value));
    }

    pub(crate) fn text(&mut self, text: &str) {
        self.count(text.len());
        self.0.extend_from_slice(text.as_bytes());
    }

    fn label(&mut self, label: Option<&str>) {
        self.flag(label.is_some());
        if let Some(label) = label {
            self.text(label);
        }
    }

    pub(crate) fn floats<'a, const N: usize>(
        &mut self,
        rows: impl IntoIterator<Item = &'a [f32; N]>,
    ) {
        for value in rows.into_iter().flatten() {
            self.0.extend_from_slice(&value.to_le_bytes());
        }
    }

    fn rows<const N: usize>(&mut self, rows: &[[f32; N]]) {
        self.count(rows.len());
        self.floats(rows);
    }

    fn picture(&mut self, picture: &TextureData) {
        let filter = |filter| match filter {
            FilterMode::Nearest => 0,
            FilterMode::Linear => 1,
        };
        let wrap = |wrap| match wrap {
            AddressMode::Clamp => 0,
            AddressMode::Repeat => 1,
            AddressMode::Mirror => 2,
        };
        let sampler = &picture.sampler;
        self.u32(picture.width);
        self.u32(picture.height);
        self.flag(picture.srgb);
        self.0.extend_from_slice(&[
            filter(sampler.mag_filter),
            filter(sampler.min_filter),
            filter(sampler.mip_filter),
            wrap(sampler.address_u),
            wrap(sampler.address_v),
            sampler.anisotropy,
        ]);
        self.count(picture.rgba.len());
        self.0.extend_from_slice(&picture.rgba);
    }

    fn material(&mut self, data: &MaterialData) {
        let m = &data.material;
        self.floats([&[
            m.metallic,
            m.roughness,
            m.normal_scale,
            m.occlusion_strength,
        ]]);
        self.floats([&m.emissive]);
        for texture in [
            &data.metallic_roughness_texture,
            &data.normal_texture,
            &data.occlusion_texture,
            &data.emissive_texture,
        ] {
            self.label(texture.as_deref());
        }
    }

    fn mesh(&mut self, mesh: &MeshData) {
        self.rows(&mesh.positions);
        self.rows(&mesh.normals);
        self.count(mesh.indices.len());
        for index in &mesh.indices {
            self.u32(*index);
        }
        self.rows(&mesh.uvs);
        self.rows(&mesh.tangents);
        self.flag(mesh.double_sided);
        match mesh.alpha {
            AlphaMode::Opaque => self.0.push(0),
            AlphaMode::Mask { cutoff } => {
                self.0.push(1);
                self.floats([&[cutoff]]);
            }
            AlphaMode::Blend => self.0.push(2),
        }
        self.flag(mesh.skin.is_some());
        if let Some(skin) = &mesh.skin {
            self.count(skin.joints.len());
            for joint in skin.joints.iter().flatten() {
                self.0.extend_from_slice(&joint.to_le_bytes());
            }
            self.rows(&skin.weights);
        }
    }
}

/// The bytes of a product still to read.
pub(crate) struct Reader<'a> {
    file: &'a str,
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    /// A reader of the product `bytes`, the entry `file` in the errors, after its mark and its
    /// version.
    pub(crate) fn open(
        file: &'a str,
        bytes: &'a [u8],
        mark: [u8; 8],
        supported: u32,
    ) -> Result<Self> {
        let mut reader = Self { file, bytes };
        reader.header(mark, supported)?;
        Ok(reader)
    }

    pub(crate) fn damaged(&self, reason: impl std::fmt::Display) -> AtlasError {
        err!(PRODUCT_DAMAGED, path = self.file, reason = reason)
    }

    fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        match self.bytes.split_at_checked(size) {
            Some((taken, rest)) => {
                self.bytes = rest;
                Ok(taken)
            }
            None => Err(self.damaged("it ends early")),
        }
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn header(&mut self, mark: [u8; 8], supported: u32) -> Result<()> {
        if self.array()? != mark {
            return Err(self.damaged("it does not start with the mark of its kind"));
        }
        match self.u32()? {
            version if version == supported => Ok(()),
            version => Err(self.damaged(format!(
                "it has version {version}, and this engine reads {supported}"
            ))),
        }
    }

    pub(crate) fn end(&self) -> Result<()> {
        if self.bytes.is_empty() {
            return Ok(());
        }
        Err(self.damaged("it has bytes after its end"))
    }

    pub(crate) fn u8(&mut self) -> Result<u8> {
        let [byte] = self.array()?;
        Ok(byte)
    }

    pub(crate) fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    /// A count of elements of at least `size` bytes each, which the bytes left can hold.
    pub(crate) fn count(&mut self, size: usize) -> Result<usize> {
        let count = u64::from_le_bytes(self.array()?);
        usize::try_from(count)
            .ok()
            .filter(|count| {
                count
                    .checked_mul(size)
                    .is_some_and(|all| all <= self.bytes.len())
            })
            .ok_or_else(|| self.damaged(format!("it ends before its {count} elements")))
    }

    pub(crate) fn flag(&mut self) -> Result<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(self.damaged(format!("{other} is not a flag"))),
        }
    }

    /// The key of a label in the library.
    pub(crate) fn key(&mut self, name: &str) -> Result<String> {
        let size = self.count(1)?;
        match std::str::from_utf8(self.take(size)?) {
            Ok(label) => Ok(format!("{name}{label}")),
            Err(_) => Err(self.damaged("a label is not text")),
        }
    }

    /// The key of an optional label, one of `known`.
    fn label(&mut self, name: &str, known: &BTreeSet<String>) -> Result<Option<String>> {
        if !self.flag()? {
            return Ok(None);
        }
        let key = self.key(name)?;
        if !known.contains(&key) {
            return Err(self.damaged("it names a texture or material it does not have"));
        }
        Ok(Some(key))
    }

    pub(crate) fn float(&mut self) -> Result<f32> {
        let value = f32::from_le_bytes(self.array()?);
        if !value.is_finite() {
            return Err(self.damaged("a number is not finite"));
        }
        Ok(value)
    }

    pub(crate) fn floats<const N: usize>(&mut self) -> Result<[f32; N]> {
        let mut out = [0.0; N];
        for slot in &mut out {
            *slot = self.float()?;
        }
        Ok(out)
    }

    /// A stream of rows of numbers, one per vertex; `empty` allows none.
    fn rows<const N: usize>(&mut self, vertices: usize, empty: bool) -> Result<Vec<[f32; N]>> {
        let count = self.count(N * size_of::<f32>())?;
        if count != vertices && !(empty && count == 0) {
            return Err(self.damaged(format!("a stream has {count} of {vertices} vertices")));
        }
        (0..count).map(|_| self.floats()).collect()
    }

    fn picture(&mut self) -> Result<TextureData> {
        let (width, height) = (self.u32()?, self.u32()?);
        let srgb = self.flag()?;
        let sampler = SamplerDesc {
            mag_filter: self.filter()?,
            min_filter: self.filter()?,
            mip_filter: self.filter()?,
            address_u: self.wrap()?,
            address_v: self.wrap()?,
            anisotropy: self.u8()?,
        };
        if !(1..=MAX_ANISOTROPY).contains(&sampler.anisotropy) {
            return Err(self.damaged(format!("the anisotropy is {}", sampler.anisotropy)));
        }
        let size = self.count(1)?;
        let pixels = u64::from(width) * u64::from(height);
        if pixels == 0 || pixels.checked_mul(4) != Some(size as u64) {
            return Err(self.damaged(format!("{size} bytes are not {width}x{height} pixels")));
        }
        Ok(TextureData {
            width,
            height,
            rgba: self.take(size)?.to_vec(),
            srgb,
            sampler,
        })
    }

    fn filter(&mut self) -> Result<FilterMode> {
        match self.u8()? {
            0 => Ok(FilterMode::Nearest),
            1 => Ok(FilterMode::Linear),
            other => Err(self.damaged(format!("{other} is not a filter"))),
        }
    }

    fn wrap(&mut self) -> Result<AddressMode> {
        match self.u8()? {
            0 => Ok(AddressMode::Clamp),
            1 => Ok(AddressMode::Repeat),
            2 => Ok(AddressMode::Mirror),
            other => Err(self.damaged(format!("{other} is not a wrap mode"))),
        }
    }

    fn material(&mut self, name: &str, textures: &BTreeSet<String>) -> Result<MaterialData> {
        let [metallic, roughness, normal_scale, occlusion_strength] = self.floats()?;
        Ok(MaterialData {
            material: Material {
                metallic,
                roughness,
                normal_scale,
                occlusion_strength,
                emissive: self.floats()?,
                ..Material::default()
            },
            metallic_roughness_texture: self.label(name, textures)?,
            normal_texture: self.label(name, textures)?,
            occlusion_texture: self.label(name, textures)?,
            emissive_texture: self.label(name, textures)?,
        })
    }

    fn part(
        &mut self,
        name: &str,
        textures: &BTreeSet<String>,
        materials: &BTreeSet<String>,
    ) -> Result<ModelPart> {
        let mut matrix = [0.0; 16];
        for slot in &mut matrix {
            let value = f64::from_le_bytes(self.array()?);
            if !value.is_finite() {
                return Err(self.damaged("a number is not finite"));
            }
            *slot = value;
        }
        Ok(ModelPart {
            matrix: Mat4::from_cols_array(&matrix.map(|v| v as Real)),
            color: self.floats()?,
            texture: self.label(name, textures)?,
            material: self.label(name, materials)?,
            mesh: self.mesh()?,
        })
    }

    fn mesh(&mut self) -> Result<MeshData> {
        let vertices = self.count(3 * size_of::<f32>())?;
        let positions = (0..vertices)
            .map(|_| self.floats())
            .collect::<Result<Vec<_>>>()?;
        let normals = self.rows(vertices, false)?;
        let corners = self.count(size_of::<u32>())?;
        if !corners.is_multiple_of(3) {
            return Err(self.damaged(format!("{corners} corners are not triangles")));
        }
        let mut indices = Vec::with_capacity(corners);
        for _ in 0..corners {
            let index = self.u32()?;
            if index as usize >= vertices {
                return Err(self.damaged(format!("the corner {index} is of {vertices} vertices")));
            }
            indices.push(index);
        }
        Ok(MeshData {
            positions,
            normals,
            indices,
            uvs: self.rows(vertices, true)?,
            tangents: self.rows(vertices, true)?,
            double_sided: self.flag()?,
            alpha: self.alpha()?,
            skin: self.skin(vertices)?,
        })
    }

    fn alpha(&mut self) -> Result<AlphaMode> {
        match self.u8()? {
            0 => Ok(AlphaMode::Opaque),
            1 => {
                let cutoff = self.float()?;
                if !(0.0..=1.0).contains(&cutoff) {
                    return Err(self.damaged(format!("the alpha cutoff is {cutoff}")));
                }
                Ok(AlphaMode::Mask { cutoff })
            }
            2 => Ok(AlphaMode::Blend),
            other => Err(self.damaged(format!("{other} is not an alpha mode"))),
        }
    }

    fn skin(&mut self, vertices: usize) -> Result<Option<VertexSkin>> {
        if !self.flag()? {
            return Ok(None);
        }
        let count = self.count(4 * size_of::<u16>())?;
        if count != vertices {
            return Err(self.damaged(format!("{count} of {vertices} vertices have joints")));
        }
        let mut joints = Vec::with_capacity(count);
        for _ in 0..count {
            let mut row = [0_u16; 4];
            for slot in &mut row {
                *slot = u16::from_le_bytes(self.array()?);
            }
            joints.push(row);
        }
        Ok(Some(VertexSkin {
            joints,
            weights: self.rows(vertices, false)?,
        }))
    }
}
