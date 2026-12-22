//! A material type: the parameters and texture slots a surface declares, checked, with the block
//! and the bindings they get and the bytes of one material's values.

use std::collections::BTreeSet;

use atlas_core::{AtlasError, Diagnostic, ErrorInfo, Location, Result};

use crate::errors::{BAD_REFERENCE, BAD_VALUE, INVALID_MATERIAL, STRIPPED_FEATURE};
use crate::layout::{ParamKind, ParamLayout};
use crate::options::ShaderOption;
use crate::reflect::{Binding, BindingKind};

/// The most parameters of a type: a block of 64 `vec4`, far under the smallest uniform limit.
pub const MAX_PARAMS: usize = 64; // fixed: 1 KiB of the 16 KiB every device has
/// The most texture slots of a type; with the engine's own, inside the 16 sampled textures every
/// device has.
pub const MAX_TEXTURES: usize = 8; // fixed: 8 and the engine's 3 of 16
/// Where the parameter block of a material is bound.
pub const MATERIAL_BLOCK: Binding = Binding::new(0, 5); // fixed: the lit pass layout
/// Where the base-colour picture of a draw is bound, its sampler after it.
const BASE_TEXTURE: u32 = 1; // fixed: the lit pass layout
/// The first pair of the other slots, and how many fit before the contact shadows' depth at 14.
const FIRST_TEXTURE: u32 = 6; // fixed: the lit pass layout
const PAIRS_BEFORE_DEPTH: u32 = 4; // fixed: 6 to 13
const AFTER_DEPTH: u32 = 15; // fixed: the lit pass layout
/// The member after the parameters: a bit per slot the material gives a texture.
pub(crate) const BOUND: &str = "bound_textures"; // fixed: not a parameter's member, those start with `p_`
/// The member after it, for a type with options: the choices of the material.
pub(crate) const OPTION_BITS: &str = "option_bits"; // fixed: not a parameter's member either

/// One parameter of a material type.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    /// The stable id, what a material says.
    pub id: String,
    /// The name, what the surface calls: `params_<name>()`.
    pub name: String,
    /// The type in the shader.
    pub kind: ParamKind,
    /// A colour: written as sRGB in a document, linear here and in the shader.
    pub colour: bool,
    /// The value of a material that does not say one; a kind of fewer numbers uses the first.
    pub default: [f64; 4],
    /// The least and the most each number may be.
    pub range: Option<[f64; 2]>,
}

/// What the picture of a slot is, which says how its texels are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureRole {
    /// The surface's colour. The first slot of this role is where the texture of a draw goes.
    BaseColor,
    /// A tangent-space normal map.
    Normal,
    /// Occlusion, roughness and metallic in red, green and blue.
    Orm,
    /// The colour of the light the surface gives off.
    Emissive,
    /// Any other data.
    Mask,
}

impl TextureRole {
    /// Every role with its name in a document.
    pub const NAMES: [(&'static str, Self); 5] = [
        ("base_color", Self::BaseColor),
        ("normal", Self::Normal),
        ("orm", Self::Orm),
        ("emissive", Self::Emissive),
        ("mask", Self::Mask),
    ]; // fixed: the document format

    /// Whether the picture holds colour (its texels are decoded from sRGB), not data.
    #[must_use]
    pub const fn is_colour(self) -> bool {
        matches!(self, Self::BaseColor | Self::Emissive)
    }
}

/// One texture slot of a material type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureSlot {
    /// The stable id, what a material says.
    pub id: String,
    /// The name, what the surface calls: `sample_<name>(uv)` and `has_<name>()`.
    pub name: String,
    /// What the picture is.
    pub role: TextureRole,
}

/// A material type: the module with its `surface` function and what that function may read.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialType {
    file: String,
    template: String,
    params: Vec<Param>,
    textures: Vec<TextureSlot>,
    pub(crate) options: Vec<ShaderOption>,
    /// The options whose feature the project leaves out.
    pub(crate) left_out: Vec<ShaderOption>,
}

/// The error `def` of the material document `path`, which is its place (a field has no line).
fn document_error(def: &ErrorInfo, path: &str, field: &str, reason: &str) -> AtlasError {
    let params = [("path", path), ("field", field), ("reason", reason)];
    let params = params.map(|(name, value)| (name, value.to_owned()));
    AtlasError::coded(Diagnostic::new(def, &params).at(Location::new(path, 1, 1)))
}

/// `ATL-MATERIAL-0001`: the material document `path` is not valid, at `field`, for `reason`.
#[must_use]
pub fn invalid_material(path: &str, field: &str, reason: &str) -> AtlasError {
    document_error(&INVALID_MATERIAL, path, field, reason)
}

/// `ATL-MATERIAL-0002`: what `field` of the material document `path` names cannot be used.
#[must_use]
pub fn bad_material_reference(path: &str, field: &str, reason: &str) -> AtlasError {
    document_error(&BAD_REFERENCE, path, field, reason)
}

/// `ATL-MATERIAL-0003`: the value at `field` of the material document `path` does not fit.
#[must_use]
pub fn bad_material_value(path: &str, field: &str, reason: &str) -> AtlasError {
    document_error(&BAD_VALUE, path, field, reason)
}

/// `ATL-SHADER-0012`: the material document `path` turns on `option`, whose `feature` the project
/// leaves out.
#[must_use]
pub fn stripped_option(path: &str, option: &str, feature: &str) -> AtlasError {
    let params = [("path", path), ("option", option), ("feature", feature)];
    let params = params.map(|(name, value)| (name, value.to_owned()));
    AtlasError::coded(Diagnostic::new(&STRIPPED_FEATURE, &params).at(Location::new(path, 1, 1)))
}

/// Whether a shader can hold `name` as a part of a longer one.
pub(crate) fn is_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Checks the ids and names of one list: names a shader can hold, nothing twice.
pub(crate) fn check_names<'a>(
    file: &str,
    list: &str,
    items: impl Iterator<Item = (&'a str, &'a str)>,
) -> Result<()> {
    let (mut ids, mut names) = (BTreeSet::new(), BTreeSet::new());
    for (index, (id, name)) in items.enumerate() {
        let refuse = |key: &str, reason: &str| {
            invalid_material(file, &format!("{list}[{index}].{key}"), reason)
        };
        if id.is_empty() {
            return Err(refuse("id", "it is empty"));
        }
        if !is_name(name) {
            let reason = "a name is a small letter, then small letters, digits and `_`";
            return Err(refuse("name", reason));
        }
        if !ids.insert(id) {
            return Err(refuse("id", &format!("`{id}` is there twice")));
        }
        if !names.insert(name) {
            return Err(refuse("name", &format!("`{name}` is there twice")));
        }
    }
    Ok(())
}

impl MaterialType {
    /// The type that `file` declares: `template` is the module with its `surface` function
    /// (`project::rock`).
    ///
    /// # Errors
    /// `ATL-MATERIAL-0001` for more than [`MAX_PARAMS`] parameters or [`MAX_TEXTURES`] slots, an
    /// id or a name that is there twice, or a name that is not a small letter followed by small
    /// letters, digits and `_`.
    pub fn new(
        file: &str,
        template: &str,
        params: Vec<Param>,
        textures: Vec<TextureSlot>,
    ) -> Result<Self> {
        for (list, count, most) in [
            ("params", params.len(), MAX_PARAMS),
            ("textures", textures.len(), MAX_TEXTURES),
        ] {
            if count > most {
                let reason = format!("there are {count}, and the most is {most}");
                return Err(invalid_material(file, list, &reason));
            }
        }
        check_names(
            file,
            "params",
            params.iter().map(|p| (p.id.as_str(), p.name.as_str())),
        )?;
        check_names(
            file,
            "textures",
            textures.iter().map(|t| (t.id.as_str(), t.name.as_str())),
        )?;
        Ok(Self {
            file: file.to_owned(),
            template: template.to_owned(),
            params,
            textures,
            options: Vec::new(),
            left_out: Vec::new(),
        })
    }

    /// The engine's own type, the glTF metallic-roughness model, named `standard` by a material.
    #[must_use]
    pub fn standard() -> Self {
        let param = |name: &str, kind, default, range| Param {
            id: format!("p_{name}"),
            name: name.to_owned(),
            kind,
            colour: kind == ParamKind::Vec4,
            default,
            range: Some(range),
        };
        let slot = |name: &str, role| TextureSlot {
            id: format!("t_{name}"),
            name: name.to_owned(),
            role,
        };
        let one = [1.0; 4];
        Self {
            file: "standard".to_owned(),
            template: "atlas::standard".to_owned(),
            params: vec![
                param("base_color", ParamKind::Vec4, one, [0.0, 1.0]),
                param(
                    "emissive",
                    ParamKind::Vec4,
                    [0.0, 0.0, 0.0, 1.0],
                    [0.0, 16.0],
                ),
                param("metallic", ParamKind::F32, [0.0; 4], [0.0, 1.0]),
                param("roughness", ParamKind::F32, [0.5; 4], [0.0, 1.0]),
                param("normal_scale", ParamKind::F32, one, [-16.0, 16.0]),
                param("occlusion_strength", ParamKind::F32, one, [0.0, 1.0]),
            ],
            textures: vec![
                slot("base_color", TextureRole::BaseColor),
                slot("metallic_roughness", TextureRole::Orm),
                slot("normal", TextureRole::Normal),
                slot("occlusion", TextureRole::Orm),
                slot("emissive", TextureRole::Emissive),
            ],
            options: Vec::new(),
            left_out: Vec::new(),
        }
    }

    /// The document that declares it, the place of an error that is of the whole type.
    #[must_use]
    pub fn file(&self) -> &str {
        &self.file
    }

    /// The module with its `surface` function.
    #[must_use]
    pub fn template(&self) -> &str {
        &self.template
    }

    /// The parameters, in the order of the block.
    #[must_use]
    pub fn params(&self) -> &[Param] {
        &self.params
    }

    /// The texture slots.
    #[must_use]
    pub fn textures(&self) -> &[TextureSlot] {
        &self.textures
    }

    /// The slot whose texture the texture of a draw replaces: the first of the base colour.
    #[must_use]
    pub fn base_slot(&self) -> Option<usize> {
        self.textures
            .iter()
            .position(|t| t.role == TextureRole::BaseColor)
    }

    /// Where the texture of slot `index` is bound; its sampler is the binding after it.
    #[must_use]
    pub fn texture_binding(&self, index: usize) -> Binding {
        let base = self.base_slot();
        if base == Some(index) {
            return Binding::new(0, BASE_TEXTURE);
        }
        let before = usize::from(base.is_some_and(|b| b < index));
        let pair = u32::try_from(index - before).unwrap_or(u32::MAX / 4);
        Binding::new(
            0,
            match pair.checked_sub(PAIRS_BEFORE_DEPTH) {
                None => FIRST_TEXTURE + 2 * pair,
                Some(after) => AFTER_DEPTH + 2 * after,
            },
        )
    }

    /// Whether the type has a block: it declares a parameter, a slot or an option.
    #[must_use]
    pub fn has_block(&self) -> bool {
        !self.params.is_empty() || !self.textures.is_empty() || !self.options.is_empty()
    }

    /// The block: each parameter as the member `p_<name>`, then which textures are bound, then,
    /// for a type with options, the choices. Nothing for a type that declares nothing.
    #[must_use]
    pub fn layout(&self) -> ParamLayout {
        let mut members: Vec<(String, ParamKind)> = self
            .params
            .iter()
            .map(|p| (format!("p_{}", p.name), p.kind))
            .collect();
        if self.has_block() {
            members.push((BOUND.to_owned(), ParamKind::U32));
        }
        if !self.options.is_empty() {
            members.push((OPTION_BITS.to_owned(), ParamKind::U32));
        }
        ParamLayout::new(&members)
    }

    /// The bindings the pass sets for this type beyond the engine's own.
    #[must_use]
    pub fn bindings(&self) -> Vec<(Binding, BindingKind)> {
        let mut all = Vec::new();
        if self.has_block() {
            all.push((MATERIAL_BLOCK, BindingKind::Uniform));
        }
        for index in (0..self.textures.len()).filter(|i| Some(*i) != self.base_slot()) {
            let at = self.texture_binding(index);
            all.push((at, BindingKind::Texture));
            all.push((Binding::new(at.group, at.binding + 1), BindingKind::Sampler));
        }
        all
    }

    /// The bytes of the block of a material with `values` (one per parameter; a missing one is
    /// the default), a texture in the slots `bound` says and the choices `options`
    /// ([`MaterialType::option_bits`]). Every variant of the type reads the same block.
    #[must_use]
    pub fn block(&self, values: &[[f64; 4]], bound: &[bool], options: u32) -> Vec<u8> {
        let layout = self.layout();
        let mut bytes = vec![0; layout.size() as usize];
        let mut put = |offset: u32, word: [u8; 4]| {
            let at = offset as usize;
            if let Some(place) = bytes.get_mut(at..at + 4) {
                place.copy_from_slice(&word);
            }
        };
        for (index, (param, field)) in self.params.iter().zip(layout.fields()).enumerate() {
            let value = values.get(index).unwrap_or(&param.default);
            match param.kind {
                ParamKind::I32 => put(field.offset, (value[0] as i32).to_ne_bytes()),
                ParamKind::U32 => put(field.offset, (value[0] as u32).to_ne_bytes()),
                ParamKind::Bool => put(field.offset, u32::from(value[0] != 0.0).to_ne_bytes()),
                _ => {
                    for (i, v) in (0_u32..).zip(value.iter().take(param.kind.numbers())) {
                        put(field.offset + 4 * i, (*v as f32).to_ne_bytes());
                    }
                }
            }
        }
        if let Some(field) = layout.fields().get(self.params.len()) {
            let bits = bound
                .iter()
                .take(self.textures.len())
                .enumerate()
                .fold(0_u32, |bits, (i, on)| bits | (u32::from(*on) << i));
            put(field.offset, bits.to_ne_bytes());
        }
        if let Some(field) = layout.fields().get(self.params.len() + 1) {
            put(field.offset, options.to_ne_bytes());
        }
        bytes
    }
}
