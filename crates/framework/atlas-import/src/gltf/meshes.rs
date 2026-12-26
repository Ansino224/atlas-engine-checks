//! Mesh products: one per triangle primitive of the model, read through checked accessors.

use atlas_core::{err, Result};
use atlas_history::Hash;

use super::accessors::Accessors;
use super::doc::{GltfDoc, PrimitiveDef, Shape};
use super::report::{token, Cause, ElementKind, Notes, GAP};
use super::skins::{influences, Influences};
use super::tangents::generate_tangents;
use super::{damaged, scaled, within, Digest, GltfLimits};
use crate::errors::MODEL_NOT_FINITE;

const HASH_TAG: &str = "atlas.mesh.v1"; // fixed: versions the content hash; change it when the layout changes
const TRIANGLES: usize = 4; // fixed: the glTF primitive mode of a triangle list

/// One primitive of the model: vertex streams of equal length and a triangle list.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshProduct {
    /// The label inside the model, such as `mesh/Rock`.
    pub label: String,
    /// Positions, in the model's length unit times the unit factor of the settings.
    pub positions: Vec<[f32; 3]>,
    /// Unit normals, or empty when the model has none.
    pub normals: Vec<[f32; 3]>,
    /// Tangents with the handedness in `w`, or empty. When the file has none and the
    /// primitive's material has a normal map, they are made from the normals and the first
    /// texture coordinates ([`super::generate_tangents`]).
    pub tangents: Vec<[f32; 4]>,
    /// The first texture coordinate set, or empty.
    pub uv0: Vec<[f32; 2]>,
    /// The second texture coordinate set, or empty.
    pub uv1: Vec<[f32; 2]>,
    /// Vertex colours (alpha 1 when the file has three channels), or empty.
    pub colours: Vec<[f32; 4]>,
    /// Three indices per triangle, each below the vertex count.
    pub indices: Vec<u32>,
    /// The label of the material, if the primitive has one.
    pub material: Option<String>,
    /// The skeleton the influences refer to (a skinned mesh), or none.
    pub skeleton: Option<String>,
    /// Four joints per vertex (indices into the skeleton's joints), or empty.
    pub joints: Vec<[u16; 4]>,
    /// The weights of `joints`, largest first, summing to one, or empty.
    pub weights: Vec<[f32; 4]>,
    /// Hash of everything above.
    pub content_hash: Hash,
}

fn groups<const N: usize>(flat: &[f32]) -> Vec<[f32; N]> {
    flat.chunks_exact(N)
        .map(|chunk| {
            let mut group = [0.0; N];
            group.copy_from_slice(chunk);
            group
        })
        .collect()
}

impl MeshProduct {
    /// Makes the tangents a normal map needs when the file has none (from the normals and the
    /// first texture coordinates), then the content hash.
    fn finish(&mut self, normal_map: bool) {
        let streams = !self.normals.is_empty() && !self.uv0.is_empty();
        if normal_map && streams && self.tangents.is_empty() {
            self.tangents =
                generate_tangents(&self.positions, &self.normals, &self.uv0, &self.indices);
        }
        self.content_hash = self.digest();
    }

    fn digest(&self) -> Hash {
        let mut digest = Digest::new(HASH_TAG);
        digest.text(&self.label).optional(self.material.as_deref());
        digest.floats(self.positions.iter().flatten());
        digest.floats(self.normals.iter().flatten());
        digest.floats(self.tangents.iter().flatten());
        digest.floats(self.uv0.iter().flatten());
        digest.floats(self.uv1.iter().flatten());
        digest.floats(self.colours.iter().flatten());
        digest.u64(self.indices.len() as u64);
        for index in &self.indices {
            digest.u64(u64::from(*index));
        }
        // Only a skinned mesh feeds its influences, so the hash of any other mesh is unchanged.
        if !self.joints.is_empty() {
            digest.optional(self.skeleton.as_deref());
            digest.u64(self.joints.len() as u64);
            for joint in self.joints.iter().flatten() {
                digest.u64(u64::from(*joint));
            }
            digest.floats(self.weights.iter().flatten());
        }
        digest.finish()
    }
}

/// The place of attribute `name` of the primitive at `at`.
fn attribute_at(at: &str, name: &str) -> String {
    format!("{at}/attributes/{}", token(name))
}

/// Notes the attributes the importer does not read: extra sets and custom data (the skin
/// attributes are read by [`influences`]). `at` is the primitive's place in the file.
fn note_ignored(def: &PrimitiveDef, at: &str, notes: &mut Notes) {
    const KNOWN: [&str; 6] = [
        "POSITION",
        "NORMAL",
        "TANGENT",
        "TEXCOORD_0",
        "TEXCOORD_1",
        "COLOR_0",
    ]; // fixed: the attributes of a product
    for (name, _) in &def.attributes {
        let skin = name.starts_with("JOINTS_") || name.starts_with("WEIGHTS_");
        if !KNOWN.contains(&name.as_str()) && !skin {
            notes.add(
                (attribute_at(at, name), ElementKind::Attribute),
                Cause::Gap(GAP),
                format!("the attribute {name}"),
                "it is not imported",
            );
        }
    }
}

/// What the stages of one import share while meshes are built.
pub(super) struct MeshJob<'a> {
    pub(super) doc: &'a GltfDoc,
    pub(super) accessors: &'a Accessors<'a>,
    pub(super) limits: &'a GltfLimits,
    pub(super) unit: f64,
    pub(super) vertices: usize,
    /// The skin of each mesh (the first node that shows the mesh with a skin decides).
    pub(super) bindings: &'a [Option<usize>],
    /// The skeleton label of each skin.
    pub(super) skeletons: &'a [String],
}

impl MeshJob<'_> {
    /// Builds the product of primitive `primitive` of mesh `mesh`, or none (with a note) when
    /// the primitive is not a triangle list. With `normal_map`, missing tangents are made.
    ///
    /// # Errors
    /// `ATL-IMPORT-0007` for a primitive with no positions, with positions that have no data or with streams of different
    /// lengths, and the errors of the accessors.
    pub(super) fn build(
        &mut self,
        (mesh, primitive): (usize, usize),
        label: String,
        (material, normal_map): (Option<String>, bool),
        notes: &mut Notes,
    ) -> Result<Option<MeshProduct>> {
        let def = &self.doc.meshes[mesh].primitives[primitive];
        let at = format!("/meshes/{mesh}/primitives/{primitive}");
        if def.mode != TRIANGLES {
            notes.add(
                (at, ElementKind::Primitive),
                Cause::Gap(GAP),
                format!("{label} (primitive mode {})", def.mode),
                "only triangle lists are imported, so points, lines, strips and fans are left out",
            );
            return Ok(None);
        }
        let find = |name: &str| {
            def.attributes
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, i)| *i)
        };
        let position = find("POSITION")
            .ok_or_else(|| damaged(format!("{label} has no POSITION attribute")))?;
        if self.doc.accessors[position].view.is_none() {
            return Err(damaged(format!(
                "the POSITION accessor of {label} has no buffer view, so its vertices are nowhere"
            )));
        }
        let limits = self.limits;
        let what = |name: &str| format!("{name} of {label}");
        let mut positions = self.accessors.floats(
            position,
            Shape::Vec3,
            false,
            &what("POSITION"),
            ("vertex_count", limits.vertex_count),
        )?;
        for value in &mut positions {
            *value = scaled(*value, self.unit);
            if !value.is_finite() {
                return Err(err!(MODEL_NOT_FINITE, what = what("POSITION")));
            }
        }
        let count = positions.len() / 3;
        self.vertices += count;
        within("total_vertices", self.vertices, limits.total_vertices)?;
        let stream = |name: &str, shape: Shape, normalized: bool| -> Result<Option<Vec<f32>>> {
            let Some(index) = find(name) else {
                return Ok(None);
            };
            if self.doc.accessors[index].count != count {
                return Err(damaged(format!(
                    "{} has a different number of elements than POSITION",
                    what(name)
                )));
            }
            self.accessors
                .floats(
                    index,
                    shape,
                    normalized,
                    &what(name),
                    ("vertex_count", limits.vertex_count),
                )
                .map(Some)
        };
        let normals = stream("NORMAL", Shape::Vec3, false)?;
        let tangents = stream("TANGENT", Shape::Vec4, false)?;
        let uv0 = stream("TEXCOORD_0", Shape::Vec2, true)?;
        let uv1 = stream("TEXCOORD_1", Shape::Vec2, true)?;
        let colours = match find("COLOR_0").map(|i| self.doc.accessors[i].shape) {
            Some(Shape::Vec3) => stream("COLOR_0", Shape::Vec3, true)?.map(|rgb| {
                rgb.chunks_exact(3)
                    .flat_map(|c| [c[0], c[1], c[2], 1.0])
                    .collect()
            }),
            Some(_) => stream("COLOR_0", Shape::Vec4, true)?,
            None => None,
        };
        note_ignored(def, &at, notes);
        let skin = self.skin(mesh, def, (&label, count, &at), notes)?;
        let indices = self.triangles(def, count, &label)?;
        let mut product = MeshProduct {
            label,
            positions: groups(&positions),
            normals: normals.map_or_else(Vec::new, |v| groups(&v)),
            tangents: tangents.map_or_else(Vec::new, |v| groups(&v)),
            uv0: uv0.map_or_else(Vec::new, |v| groups(&v)),
            uv1: uv1.map_or_else(Vec::new, |v| groups(&v)),
            colours: colours.map_or_else(Vec::new, |v| groups(&v)),
            indices,
            material,
            skeleton: None,
            joints: Vec::new(),
            weights: Vec::new(),
            content_hash: Hash::from_bytes([0; 32]),
        };
        if let Some((skeleton, influences)) = skin {
            product.skeleton = Some(skeleton);
            product.joints = influences.joints;
            product.weights = influences.weights;
        }
        product.finish(normal_map);
        Ok(Some(product))
    }

    /// The triangle list of a primitive of `count` vertices: its indices, or every vertex in
    /// order when it has none.
    fn triangles(&self, def: &PrimitiveDef, count: usize, label: &str) -> Result<Vec<u32>> {
        let limits = self.limits;
        let indices = if let Some(index) = def.indices {
            self.accessors.indices(index, count, limits.index_count)?
        } else {
            within("index_count", count, limits.index_count)?;
            (0..u32::try_from(count).map_err(|_| damaged("too many vertices"))?).collect()
        };
        if !indices.len().is_multiple_of(3) {
            return Err(damaged(format!(
                "{label} has {} indices, which is not a multiple of 3",
                indices.len()
            )));
        }
        Ok(indices)
    }

    /// The skeleton label and the influences of a primitive of mesh `mesh`, or none (with a
    /// note when it has skin attributes but no node shows the mesh with a skin).
    fn skin(
        &self,
        mesh: usize,
        def: &PrimitiveDef,
        (label, count, at): (&str, usize, &str),
        notes: &mut Notes,
    ) -> Result<Option<(String, Influences)>> {
        let Some(skin) = self.bindings.get(mesh).copied().flatten() else {
            if def.attributes.iter().any(|(name, _)| name == "JOINTS_0") {
                for (name, _) in &def.attributes {
                    if name.starts_with("JOINTS_") || name.starts_with("WEIGHTS_") {
                        notes.add(
                            (attribute_at(at, name), ElementKind::JointSet),
                            Cause::Gap(GAP),
                            format!("the skin attributes of {label}"),
                            "no node shows the mesh with a skin, so they are left out",
                        );
                    }
                }
            }
            return Ok(None);
        };
        let joint_count = self.doc.skins[skin].joints.len();
        let found = influences(
            self.accessors,
            def,
            (label, count, at),
            joint_count,
            self.limits,
            notes,
        )?;
        Ok(found.and_then(|found| Some((self.skeletons.get(skin)?.clone(), found))))
    }
}
