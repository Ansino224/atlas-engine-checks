//! CPU-side triangle meshes and built-in shapes.

use std::f32::consts::PI;

use atlas_core::{err, Result};
use atlas_math::{Real, Vec3};

use crate::errors::INVALID_MESH;

/// Indexed triangle mesh with one normal per vertex. Triangles are counter-clockwise seen from
/// outside.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshData {
    /// Vertex positions.
    pub positions: Vec<[f32; 3]>,
    /// Unit vertex normals, one per position.
    pub normals: Vec<[f32; 3]>,
    /// Triangle corner indices into the vertex arrays.
    pub indices: Vec<u32>,
    /// Texture coordinates, one per position, in the glTF convention: `(0, 0)` is the top left
    /// of the picture, `u` grows to the right and `v` downwards, `0..=1` covers the texture.
    /// Empty for a mesh without any (it then samples the texel at `(0, 0)`).
    pub uvs: Vec<[f32; 2]>,
    /// Unit tangents, one per position, pointing where `u` grows, with the handedness in `w`
    /// (the bitangent is `w * cross(normal, tangent)` and points up the picture, where `v`
    /// shrinks: the glTF convention). Empty for a mesh without any: a material's normal map
    /// then leaves its normals as they are.
    pub tangents: Vec<[f32; 4]>,
    /// Drawn from both sides (glTF `doubleSided`): nothing is culled and a face seen from behind
    /// is lit with its normal flipped. Single-sided meshes cull the faces seen from behind.
    pub double_sided: bool,
    /// How the alpha of the colour and texture is used (glTF `alphaMode`).
    pub alpha: AlphaMode,
    /// The joints and weights of a skinned mesh (its positions are in bind space), or `None`.
    /// Each skinned mesh added to a renderer is one deformable copy: its palette is set with
    /// [`crate::Renderer::set_skin_palette`] and it draws at its bind pose until then.
    pub skin: Option<VertexSkin>,
}

/// The influences of a skinned mesh, one entry per vertex (glTF `JOINTS_0` and `WEIGHTS_0`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VertexSkin {
    /// Four palette indices per vertex.
    pub joints: Vec<[u16; 4]>,
    /// The weights of `joints`, zero or more (a zero weight ignores its joint), summing to one.
    pub weights: Vec<[f32; 4]>,
}

impl VertexSkin {
    /// The number of palette matrices the mesh needs: its largest joint plus one.
    #[must_use]
    pub fn joint_count(&self) -> usize {
        self.joints
            .iter()
            .flatten()
            .map(|j| usize::from(*j) + 1)
            .max()
            .unwrap_or(0)
    }
}

/// How a mesh uses the alpha of its colour times its texture (materials-and-shaders section
/// 4.4, glTF `alphaMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AlphaMode {
    /// Alpha is ignored: the surface hides what is behind it.
    #[default]
    Opaque,
    /// A pixel whose alpha is below `cutoff` is not drawn at all; the rest is opaque
    /// (foliage, fences).
    Mask {
        /// The alpha below which a pixel is cut, `0..=1` (glTF `alphaCutoff`, 0.5 by default).
        cutoff: f32,
    },
    /// The surface is mixed over what is behind it by its alpha (glass): drawn after the opaque
    /// ones, farthest first, tested against the depth and never writing it.
    Blend,
}

impl MeshData {
    /// Box centred on the origin with the given half extents (24 vertices, flat normals). Each
    /// face shows the whole texture the right way round from outside: upright on the four
    /// sides, with its top towards `-Z` on the top face and towards `+Z` on the bottom face.
    #[must_use]
    pub fn cuboid(half: [f32; 3]) -> Self {
        // (normal, right, down): the directions in which u and v grow seen from outside, so
        // down x right = normal and the corners below (in right, down order) wind clockwise in
        // that frame: the indices reverse them.
        const FACES: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
            ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, -1.0, 0.0]),
            ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
            ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
            ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
            ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        ];
        const CORNERS: [(f32, f32); 4] = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        let mut mesh = Self {
            positions: Vec::with_capacity(24),
            normals: Vec::with_capacity(24),
            indices: Vec::with_capacity(36),
            uvs: Vec::with_capacity(24),
            tangents: Vec::with_capacity(24),
            double_sided: false,
            alpha: AlphaMode::Opaque,
            skin: None,
        };
        for (normal, right, down) in FACES {
            let first = u32::try_from(mesh.positions.len()).unwrap_or(0);
            for (cu, cv) in CORNERS {
                mesh.positions.push(std::array::from_fn(|axis| {
                    half[axis] * (normal[axis] + cu * right[axis] + cv * down[axis])
                }));
                mesh.normals.push(normal);
                mesh.tangents.push([right[0], right[1], right[2], 1.0]);
                mesh.uvs
                    .push([f32::midpoint(cu, 1.0), f32::midpoint(cv, 1.0)]);
            }
            mesh.indices
                .extend([0, 2, 1, 0, 3, 2].map(|corner| first + corner));
        }
        mesh
    }

    /// Sphere centred on the origin with smooth normals. `segments` (at least 3) is the number of
    /// rings; there are twice as many slices around the vertical axis. The texture wraps once
    /// around it: the north pole (`+Y`) is the top row, `u` grows eastwards (to the right seen
    /// from outside with north up).
    #[must_use]
    #[expect(clippy::cast_precision_loss, reason = "parameter integers are small")]
    pub fn uv_sphere(radius: f32, segments: u32) -> Self {
        let rings = segments.max(3);
        let slices = rings * 2;
        let mut mesh = Self {
            positions: Vec::new(),
            normals: Vec::new(),
            indices: Vec::new(),
            uvs: Vec::new(),
            tangents: Vec::new(),
            double_sided: false,
            alpha: AlphaMode::Opaque,
            skin: None,
        };
        for ring in 0..=rings {
            let theta = PI * ring as f32 / rings as f32;
            for slice in 0..=slices {
                let phi = 2.0 * PI * slice as f32 / slices as f32;
                let normal = [
                    theta.sin() * phi.cos(),
                    theta.cos(),
                    theta.sin() * phi.sin(),
                ];
                mesh.positions.push(normal.map(|c| c * radius));
                mesh.normals.push(normal);
                // `u` grows eastwards, against the turn of `phi`.
                mesh.tangents.push([phi.sin(), 0.0, -phi.cos(), 1.0]);
                mesh.uvs.push([
                    1.0 - slice as f32 / slices as f32,
                    ring as f32 / rings as f32,
                ]);
            }
        }
        for ring in 0..rings {
            for slice in 0..slices {
                let a = ring * (slices + 1) + slice;
                let b = a + slices + 1;
                mesh.indices.extend([a, a + 1, b, a + 1, b + 1, b]);
            }
        }
        mesh
    }

    /// Cone centred on the origin with its apex at `+Z` (`length / 2`) and a flat circular base
    /// at `-Z`. Side normals are smooth; the base has its own flat normals. `segments` (at least
    /// 3) is the number of sides. On the sides the top of the texture is at the apex.
    #[must_use]
    #[expect(clippy::cast_precision_loss, reason = "parameter integers are small")]
    pub fn cone(radius: f32, length: f32, segments: u32) -> Self {
        let sides = segments.max(3);
        let half = length / 2.0;
        let slope = radius / length;
        let side_normal = |angle: f32| {
            let n = [angle.cos(), angle.sin(), slope];
            let inv = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().recip();
            n.map(|c| c * inv)
        };
        let ring = |side: u32| 2.0 * PI * side as f32 / sides as f32;
        let mut mesh = Self {
            positions: Vec::new(),
            normals: Vec::new(),
            indices: Vec::new(),
            uvs: Vec::new(),
            tangents: Vec::new(),
            double_sided: false,
            alpha: AlphaMode::Opaque,
            skin: None,
        };
        // Sides: one triangle per segment (base corner, next base corner, apex), counter-clockwise
        // seen from outside.
        for side in 0..sides {
            let (a0, a1) = (ring(side), ring(side + 1));
            let first = u32::try_from(mesh.positions.len()).unwrap_or(0);
            mesh.positions
                .push([radius * a0.cos(), radius * a0.sin(), -half]);
            mesh.normals.push(side_normal(a0));
            mesh.positions
                .push([radius * a1.cos(), radius * a1.sin(), -half]);
            mesh.normals.push(side_normal(a1));
            mesh.positions.push([0.0, 0.0, half]);
            mesh.normals.push(side_normal(f32::midpoint(a0, a1)));
            let (left, right) = (side as f32 / sides as f32, (side + 1) as f32 / sides as f32);
            mesh.uvs
                .extend([[left, 1.0], [right, 1.0], [f32::midpoint(left, right), 0.0]]);
            mesh.indices.extend([first, first + 1, first + 2]);
        }
        // Base: a fan around the centre, facing -Z.
        let centre = u32::try_from(mesh.positions.len()).unwrap_or(0);
        mesh.positions.push([0.0, 0.0, -half]);
        mesh.normals.push([0.0, 0.0, -1.0]);
        mesh.uvs.push([0.5, 0.5]);
        for side in 0..sides {
            let angle = ring(side);
            mesh.positions
                .push([radius * angle.cos(), radius * angle.sin(), -half]);
            mesh.normals.push([0.0, 0.0, -1.0]);
            // Seen from below (-Z) with +Y up, right is -X.
            mesh.uvs
                .push([0.5 - 0.5 * angle.cos(), 0.5 - 0.5 * angle.sin()]);
        }
        for side in 0..sides {
            let (current, next) = (centre + 1 + side, centre + 1 + (side + 1) % sides);
            mesh.indices.extend([centre, next, current]);
        }
        mesh
    }

    /// Checks the arrays are consistent and finite.
    ///
    /// # Errors
    /// `ATL-RENDER-0001` if positions and normals (or, when there are any, texture coordinates or tangents) differ in length, the indices are not whole
    /// triangles or point outside the vertices, or a value is not finite.
    pub fn validate(&self) -> Result<()> {
        let invalid = |reason: &str| err!(INVALID_MESH, reason = reason);
        if self.positions.len() != self.normals.len() {
            return Err(invalid("positions and normals differ in length"));
        }
        if !self.indices.len().is_multiple_of(3) {
            return Err(invalid("indices do not form whole triangles"));
        }
        if !self.uvs.is_empty() && self.uvs.len() != self.positions.len() {
            return Err(invalid(
                "texture coordinates and positions differ in length",
            ));
        }
        if !self.tangents.is_empty() && self.tangents.len() != self.positions.len() {
            return Err(invalid("tangents and positions differ in length"));
        }
        let count = self.positions.len();
        if self.indices.iter().any(|&i| i as usize >= count) {
            return Err(invalid("an index points outside the vertices"));
        }
        let finite = |values: &[[f32; 3]]| values.iter().flatten().all(|c| c.is_finite());
        if !finite(&self.positions)
            || !finite(&self.normals)
            || !self.uvs.iter().flatten().all(|c| c.is_finite())
            || !self.tangents.iter().flatten().all(|c| c.is_finite())
        {
            return Err(invalid("a vertex value is not finite"));
        }
        if let AlphaMode::Mask { cutoff } = self.alpha {
            if !(0.0..=1.0).contains(&cutoff) {
                return Err(invalid("the alpha cutoff is not between 0 and 1"));
            }
        }
        if let Some(skin) = &self.skin {
            if skin.joints.len() != count || skin.weights.len() != count {
                return Err(invalid("joints, weights and positions differ in length"));
            }
            if !skin
                .weights
                .iter()
                .flatten()
                .all(|w| w.is_finite() && *w >= 0.0)
            {
                return Err(invalid("a skin weight is negative or not finite"));
            }
        }
        Ok(())
    }
}

/// The centre of the bounds of `mesh`'s positions (the origin for a mesh without any).
pub(crate) fn mesh_centre(mesh: &MeshData) -> Vec3 {
    let mut points = mesh
        .positions
        .iter()
        .map(|p| Vec3::new(Real::from(p[0]), Real::from(p[1]), Real::from(p[2])));
    let Some(first) = points.next() else {
        return Vec3::ZERO;
    };
    let (lo, hi) = points.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)));
    (lo + hi) * 0.5
}

/// The distance from [`mesh_centre`] to the farthest position (0 for a mesh without any).
pub(crate) fn mesh_radius(mesh: &MeshData) -> Real {
    let centre = mesh_centre(mesh);
    mesh.positions
        .iter()
        .map(|p| {
            (Vec3::new(Real::from(p[0]), Real::from(p[1]), Real::from(p[2])) - centre).length()
        })
        .fold(0.0, Real::max)
}
