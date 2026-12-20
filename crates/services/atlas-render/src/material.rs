//! The standard PBR material (render-core V1-7, materials-and-shaders MS-0 and the core of
//! MS-1): the glTF metallic-roughness model with a normal map, occlusion and emission, as data
//! the renderer turns into a uniform block and a bind group ([`crate::Renderer::add_material`]).
//! The functions here are the CPU reference of `pbr.wgsl`, so the tests can hold the shader to
//! the formulas.
//!
//! The model: Lambert diffuse and a GGX specular lobe with the height-correlated Smith
//! visibility and Schlick's Fresnel (the model of the glTF specification, appendix B), written
//! from the published formulas. Specular anti-aliasing limits the roughness where the normal
//! changes fast across a pixel (Tokuyoshi and Kaplanyan, "Improved Geometric Specular
//! Antialiasing", I3D 2019; quality plan 2026-11-28 moved it into MS-1).

use atlas_core::{err, Result};

use crate::errors::INVALID_MATERIAL;

/// The smallest perceptual roughness the shader uses: below it the GGX lobe of a point light is
/// thinner than a pixel and flickers (the value Filament documents).
pub const MIN_ROUGHNESS: f32 = 0.045; // fixed: the GGX floor, same constant in pbr.wgsl
/// The screen-space variance scale of the specular anti-aliasing (sigma squared of the paper).
pub(crate) const SPECULAR_AA_VARIANCE: f32 = 0.25; // fixed: the paper's default, same in pbr.wgsl
/// The most roughness squared the specular anti-aliasing adds (kappa of the paper).
pub(crate) const SPECULAR_AA_LIMIT: f32 = 0.18; // fixed: the paper's default, same in pbr.wgsl
/// Floats of one material's uniform block.
pub(crate) const MATERIAL_FLOATS: usize = 16; // fixed: GPU uniform layout (four vec4)

/// A standard PBR material: the parameters of a glTF metallic-roughness material with the
/// textures it samples (ids from [`crate::Renderer::add_texture`]). Base-colour and emissive
/// textures hold colour and are added with `srgb`; the others hold data and are added
/// without it. A draw item's `color` multiplies the base colour, and its `texture`, when set,
/// replaces the base-colour texture. How alpha is used and whether back faces are drawn stay
/// with the mesh ([`crate::MeshData`]), as glTF ties them to one primitive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// Linear RGBA base colour.
    pub base_colour: [f32; 4],
    /// The base-colour texture, multiplied with `base_colour`.
    pub base_colour_texture: Option<usize>,
    /// How metallic the surface is, `0..=1`.
    pub metallic: f32,
    /// Perceptual roughness, `0..=1` (0 is a mirror).
    pub roughness: f32,
    /// Roughness in green and metallic in blue, multiplied with the two factors.
    pub metallic_roughness_texture: Option<usize>,
    /// The tangent-space normal map (+X right, +Y up the picture, +Z out of the surface).
    pub normal_texture: Option<usize>,
    /// Scale of the normal map's x and y.
    pub normal_scale: f32,
    /// Ambient occlusion in red.
    pub occlusion_texture: Option<usize>,
    /// How much the occlusion texture darkens the ambient light, `0..=1`.
    pub occlusion_strength: f32,
    /// Light the surface gives off, linear RGB (0 or more), multiplied with its texture.
    pub emissive: [f32; 3],
    /// The emissive texture.
    pub emissive_texture: Option<usize>,
}

impl Default for Material {
    /// White, a dielectric of medium roughness, no maps and no emission.
    fn default() -> Self {
        Self {
            base_colour: [1.0; 4],
            base_colour_texture: None,
            metallic: 0.0,
            roughness: 0.5,
            metallic_roughness_texture: None,
            normal_texture: None,
            normal_scale: 1.0,
            occlusion_texture: None,
            occlusion_strength: 1.0,
            emissive: [0.0; 3],
            emissive_texture: None,
        }
    }
}

impl Material {
    /// The texture ids it samples, in slot order: base colour, metallic-roughness, normal,
    /// occlusion, emissive.
    #[must_use]
    pub fn textures(&self) -> [Option<usize>; 5] {
        [
            self.base_colour_texture,
            self.metallic_roughness_texture,
            self.normal_texture,
            self.occlusion_texture,
            self.emissive_texture,
        ]
    }

    /// Checks the values and that every texture is one of the `textures` added.
    ///
    /// # Errors
    /// `ATL-RENDER-0014` for a value that is not finite or outside its range, or an unknown
    /// texture id.
    pub fn validate(&self, textures: usize) -> Result<()> {
        let invalid = |reason: String| err!(INVALID_MATERIAL, reason = reason);
        let unit = [
            ("metallic", self.metallic),
            ("roughness", self.roughness),
            ("occlusion_strength", self.occlusion_strength),
        ];
        for (name, v) in unit {
            if !(0.0..=1.0).contains(&v) {
                return Err(invalid(format!("{name} is {v}, not between 0 and 1")));
            }
        }
        if !self.base_colour.iter().all(|c| (0.0..=1.0).contains(c)) {
            return Err(invalid(
                "a base colour channel is not between 0 and 1".into(),
            ));
        }
        if !self.emissive.iter().all(|c| c.is_finite() && *c >= 0.0) {
            return Err(invalid(
                "an emissive channel is negative or not finite".into(),
            ));
        }
        if !self.normal_scale.is_finite() {
            return Err(invalid("the normal scale is not finite".into()));
        }
        if let Some(t) = self
            .textures()
            .into_iter()
            .flatten()
            .find(|t| *t >= textures)
        {
            return Err(invalid(format!(
                "it names texture {t}, but only {textures} texture(s) were added"
            )));
        }
        Ok(())
    }

    /// The uniform block of `pbr.wgsl`: base colour; emissive and normal scale; metallic,
    /// roughness, occlusion strength and whether a normal map is bound; padding.
    pub(crate) fn floats(&self) -> [f32; MATERIAL_FLOATS] {
        let b = self.base_colour;
        let e = self.emissive;
        let normal_map = if self.normal_texture.is_some() {
            1.0
        } else {
            0.0
        };
        [
            b[0],
            b[1],
            b[2],
            b[3],
            e[0],
            e[1],
            e[2],
            self.normal_scale,
            self.metallic,
            self.roughness,
            self.occlusion_strength,
            normal_map,
            0.0,
            0.0,
            0.0,
            0.0,
        ]
    }
}

/// The perceptual roughness specular anti-aliasing gives a surface of `roughness` whose unit
/// normal changes by `across` and `down` to the next pixel across and down: the normal's
/// screen-space variance widens the GGX lobe (`alpha^2 + min(2 sigma^2 |dn|^2, kappa)`), so a
/// curved, glossy surface far away does not sparkle. A flat surface keeps its roughness.
#[must_use]
pub fn specular_aa_roughness(roughness: f32, across: [f32; 3], down: [f32; 3]) -> f32 {
    let dot = |v: [f32; 3]| v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    let variance = SPECULAR_AA_VARIANCE * (dot(across) + dot(down));
    let kernel = (2.0 * variance).min(SPECULAR_AA_LIMIT);
    let r = roughness.clamp(MIN_ROUGHNESS, 1.0);
    let a2 = r * r * r * r;
    (a2 + kernel).clamp(0.0, 1.0).sqrt().sqrt()
}
