//! Skins: the joints of a glTF skin become a skeleton product (names, parents, rest pose and
//! inverse bind matrices), and the `JOINTS_n` and `WEIGHTS_n` attributes of a primitive become
//! four normalised influences per vertex.

use std::collections::BTreeMap;

use atlas_core::{err, Result};
use atlas_history::Hash;

use super::accessors::Accessors;
use super::doc::{array, index_in, opt_text, Component, GltfDoc, PrimitiveDef, Shape};
use super::json::Json;
use super::nodes::{parents, under, Local, Node};
use super::report::{Cause, ElementKind, Notes, GAP, SHEAR_GAP};
use super::{damaged, scaled, within, Digest, GltfLimits};
use crate::errors::{SKIN_ATTRIBUTE, SKIN_JOINT};

const HASH_TAG: &str = "atlas.skeleton.v1"; // fixed: versions the content hash; change it when the layout changes
const INFLUENCES: usize = 4; // fixed: the influences per vertex of a skinned mesh product
const UNWEIGHTED: &str = "atlas-import 3b"; // fixed: the module page's rule for a vertex with no weight
const UNEVEN: f64 = 1e-6; // fixed: scales of the axes of a node nearer than this (of the largest) are the same
const STILL: Local = ([0.0; 3], [0.0, 0.0, 0.0, 1.0], [1.0; 3]); // fixed: the identity transform
const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
]; // fixed: the identity matrix

/// A translation, a rotation (x, y, z, w) and a scale.
pub type JointFrame = ([f32; 3], [f32; 4], [f32; 3]);

/// One joint of a skeleton, in the order of the skin (the order `JOINTS_n` indices refer to).
#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    /// The name of the joint's node, or `node<index>` when it has none.
    pub name: String,
    /// The index of the joint's node in the file.
    pub node: usize,
    /// The joint of the nearest ancestor node that is also a joint of this skin.
    pub parent: Option<usize>,
    /// Rest translation, relative to the parent node, times the unit factor.
    pub translation: [f32; 3],
    /// Rest rotation as x, y, z, w, of length one.
    pub rotation: [f32; 4],
    /// Rest scale.
    pub scale: [f32; 3],
    /// The inverse bind matrix, column-major, its translation times the unit factor (the
    /// identity when the skin has none).
    pub inverse_bind: [f32; 16],
    /// The nodes between the joint and its `parent` (or, for a root joint, the top of the scene)
    /// as one translation, rotation (x, y, z, w) and scale, the unit factor applied; `None` when
    /// they change nothing. The pose and the tracks of the joint are inside it.
    pub above: Option<JointFrame>,
}

/// A skeleton: the joints of one glTF skin.
#[derive(Clone, Debug, PartialEq)]
pub struct SkeletonProduct {
    /// The label inside the model, such as `skeleton/Armature`.
    pub label: String,
    /// The joints, in the order of the skin.
    pub joints: Vec<Joint>,
    /// Hash of everything above.
    pub content_hash: Hash,
}

/// A skin of the file: its joints (node indices, each a node) and its inverse bind matrices.
pub(super) struct SkinDef {
    pub(super) name: Option<String>,
    pub(super) joints: Vec<usize>,
    pub(super) inverse_binds: Option<usize>,
}

/// A JSON value named in a message: its number, or what it is instead.
pub(super) fn number(value: &Json) -> String {
    value
        .as_f64()
        .map_or_else(|| "that is not a number".to_owned(), |n| n.to_string())
}

/// Reads the skins of the document.
///
/// # Errors
/// `ATL-IMPORT-0018` for a joint that is not a node, `0007` for a skin that is not valid and
/// `0008` for a skin over `joint_count`.
pub(super) fn parse_skins(
    root: &Json,
    nodes: usize,
    accessors: usize,
    limits: &GltfLimits,
) -> Result<Vec<SkinDef>> {
    let mut skins = Vec::new();
    for (at, item) in array(root, "skins")?.iter().enumerate() {
        let what = format!("skin {at}");
        let items = array(item, "joints")?;
        if items.is_empty() {
            return Err(damaged(format!("{what} has no joints")));
        }
        within("joint_count", items.len(), limits.joint_count)?;
        let mut joints = Vec::with_capacity(items.len());
        for joint in items {
            let node = joint
                .as_usize()
                .filter(|node| *node < nodes)
                .ok_or_else(|| err!(SKIN_JOINT, skin = at, joint = number(joint)))?;
            if joints.contains(&node) {
                return Err(damaged(format!("{what} lists node {node} twice")));
            }
            joints.push(node);
        }
        skins.push(SkinDef {
            name: opt_text(item, "name", &what)?,
            joints,
            inverse_binds: index_in(item, "inverseBindMatrices", &what, accessors)?,
        });
    }
    Ok(skins)
}

/// Whether a scale stretches its axes by different factors.
fn is_uneven([x, y, z]: &[f64; 3]) -> bool {
    let largest = x.abs().max(y.abs()).max(z.abs());
    (x - y).abs().max((x - z).abs()) > UNEVEN * largest
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the product holds f32; node transforms are checked to be finite"
)]
pub(super) fn single<const N: usize>(values: [f64; N]) -> [f32; N] {
    values.map(|v| v as f32)
}

/// The skeleton product of skin `at`.
///
/// # Errors
/// `ATL-IMPORT-0007` for inverse bind matrices of the wrong type or too few of them, and the
/// errors of the accessors.
pub(super) fn skeleton(
    (doc, accessors): (&GltfDoc, &Accessors<'_>),
    at: usize,
    label: String,
    nodes: &[Node],
    (unit, limits): (f64, &GltfLimits),
    said: &mut Notes,
) -> Result<SkeletonProduct> {
    let skin = &doc.skins[at];
    let what = format!("the inverse bind matrices of skin {at}");
    let binds = match skin.inverse_binds {
        None => Vec::new(),
        Some(index) => {
            if doc.accessors[index].count < skin.joints.len() {
                return Err(damaged(format!("{what} are fewer than its joints")));
            }
            let mut values = accessors.floats(
                index,
                Shape::Mat4,
                false,
                &what,
                ("joint_count", limits.joint_count),
            )?;
            for matrix in values.chunks_exact_mut(16) {
                for value in &mut matrix[12..15] {
                    *value = scaled(*value, unit);
                }
            }
            values
        }
    };
    let parent = parents(nodes);
    let joint_of: BTreeMap<usize, usize> = skin
        .joints
        .iter()
        .enumerate()
        .map(|(joint, node)| (*node, joint))
        .collect();
    let mut uneven = false;
    let mut joints = Vec::with_capacity(skin.joints.len());
    for (joint, &node) in skin.joints.iter().enumerate() {
        // The nearest ancestor that is a joint; the walk is bounded, so a cycle cannot hang it.
        let mut up = parent[node];
        let mut found = None;
        let mut above = STILL;
        for _ in 0..nodes.len() {
            let Some(ancestor) = up else { break };
            if let Some(joint) = joint_of.get(&ancestor) {
                found = Some(*joint);
                break;
            }
            above = under(&nodes[ancestor].local, &above);
            up = parent[ancestor];
        }
        let mut inverse_bind = IDENTITY;
        if let Some(matrix) = binds.get(joint * 16..joint * 16 + 16) {
            inverse_bind.copy_from_slice(matrix);
        }
        if inverse_bind.iter().any(|v| !v.is_finite()) {
            return Err(damaged(format!(
                "{what} are not finite after the unit factor"
            )));
        }
        let (translation, rotation, scale) = nodes[node].local;
        uneven |= is_uneven(&above.2);
        joints.push(Joint {
            name: nodes[node].label(node),
            node,
            parent: found.filter(|p| *p != joint),
            translation: single(translation),
            rotation: single(rotation),
            scale: single(scale),
            inverse_bind,
            above: (above != STILL).then(|| (single(above.0), single(above.1), single(above.2))),
        });
    }
    if uneven {
        said.add(
            (format!("/skins/{at}"), ElementKind::Skin),
            Cause::Gap(SHEAR_GAP),
            format!("the skeleton of {label}"),
            "a node above a joint scales its axes unevenly, and the slant this gives a turned joint is left out",
        );
    }
    let content_hash = digest(&label, &joints);
    Ok(SkeletonProduct {
        label,
        joints,
        content_hash,
    })
}

fn digest(label: &str, joints: &[Joint]) -> Hash {
    let mut digest = Digest::new(HASH_TAG);
    digest.text(label).u64(joints.len() as u64);
    for joint in joints {
        digest
            .text(&joint.name)
            .u64(joint.node as u64)
            .u64(joint.parent.map_or(0, |p| p as u64 + 1));
        digest.floats(
            joint
                .translation
                .iter()
                .chain(&joint.rotation)
                .chain(&joint.scale)
                .chain(&joint.inverse_bind),
        );
        // Only a joint with nodes above it feeds them, so any other skeleton keeps its hash.
        if let Some((translation, rotation, scale)) = &joint.above {
            digest.floats(translation.iter().chain(rotation).chain(scale));
        }
    }
    digest.finish()
}

/// The four largest influences of each vertex, normalised to sum to one.
pub(super) struct Influences {
    pub(super) joints: Vec<[u16; 4]>,
    pub(super) weights: Vec<[f32; 4]>,
}

fn attribute(def: &PrimitiveDef, name: &str) -> Option<usize> {
    def.attributes
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, i)| *i)
}

/// Reads the `JOINTS_n` and `WEIGHTS_n` sets of a primitive of `count` vertices whose skin has
/// `joint_count` joints; none when it has no `JOINTS_0`.
///
/// # Errors
/// `ATL-IMPORT-0019` for an accessor of the wrong type, `0007` for a set without its partner,
/// a set of another length, a negative weight or a joint index past the skin's joints and `0008` for more sets than
/// `joint_sets`.
pub(super) fn influences(
    accessors: &Accessors<'_>,
    def: &PrimitiveDef,
    (label, count, at): (&str, usize, &str),
    joint_count: usize,
    limits: &GltfLimits,
    notes: &mut Notes,
) -> Result<Option<Influences>> {
    let mut pairs: Vec<Vec<(u16, f32)>> = vec![Vec::new(); count];
    let mut set = 0;
    while let Some(joints_at) = attribute(def, &format!("JOINTS_{set}")) {
        within("joint_sets", set + 1, limits.joint_sets)?;
        let names = (
            format!("JOINTS_{set} of {label}"),
            format!("WEIGHTS_{set} of {label}"),
        );
        let weights_at = attribute(def, &format!("WEIGHTS_{set}"))
            .ok_or_else(|| damaged(format!("{} has no {}", names.0, names.1)))?;
        check_set(accessors.doc, (joints_at, weights_at), &names, count)?;
        let limit = ("vertex_count", limits.vertex_count);
        let joints = accessors.uints(joints_at, &names.0, limit)?;
        let weights = accessors.floats(weights_at, Shape::Vec4, true, &names.1, limit)?;
        for (vertex, slots) in pairs.iter_mut().enumerate() {
            for slot in vertex * INFLUENCES..vertex * INFLUENCES + INFLUENCES {
                let (joint, weight) = (joints[slot], weights[slot]);
                if weight < 0.0 {
                    return Err(damaged(format!("{} holds a negative weight", names.1)));
                }
                if set == 0 && slot % INFLUENCES == 0 && weight == 0.0 {
                    // Kept at weight zero: the joint a vertex with no weight is bound to.
                    slots.push((u16::try_from(joint).unwrap_or(u16::MAX), 0.0));
                    continue;
                }
                if weight > 0.0 {
                    let joint = u16::try_from(joint)
                        .ok()
                        .filter(|j| usize::from(*j) < joint_count)
                        .ok_or_else(|| {
                            damaged(format!(
                                "{} names joint {joint}, but the skin has {joint_count}",
                                names.0
                            ))
                        })?;
                    slots.push((joint, weight));
                }
            }
        }
        set += 1;
    }
    if set == 0 {
        return Ok(None);
    }
    let (out, over, empty) = reduce(pairs, joint_count);
    if over {
        notes.add(
            (format!("{at}/attributes/JOINTS_0"), ElementKind::JointSet),
            Cause::Gap(GAP),
            format!("influences of {label}"),
            "vertices with more than four keep the four largest, normalised",
        );
    }
    if empty {
        notes.add(
            (format!("{at}/attributes/WEIGHTS_0"), ElementKind::JointSet),
            Cause::Decision(UNWEIGHTED),
            format!("weights of {label}"),
            "vertices with no weight are bound fully to their first joint",
        );
    }
    Ok(Some(out))
}

/// Checks the accessor types and lengths of one `JOINTS_n` and `WEIGHTS_n` pair.
fn check_set(
    doc: &GltfDoc,
    (joints_at, weights_at): (usize, usize),
    names: &(String, String),
    count: usize,
) -> Result<()> {
    let (joint_def, weight_def) = (&doc.accessors[joints_at], &doc.accessors[weights_at]);
    let joints_ok = joint_def.shape == Shape::Vec4
        && !joint_def.normalized
        && matches!(joint_def.component, Component::U8 | Component::U16);
    if !joints_ok {
        return Err(err!(
            SKIN_ATTRIBUTE,
            what = names.0,
            reason = "joint indices must be four unsigned bytes or shorts, not normalised"
        ));
    }
    let weights_ok = weight_def.shape == Shape::Vec4
        && match weight_def.component {
            Component::F32 => !weight_def.normalized,
            Component::U8 | Component::U16 => weight_def.normalized,
            _ => false,
        };
    if !weights_ok {
        return Err(err!(
            SKIN_ATTRIBUTE,
            what = names.1,
            reason = "weights must be four floats or normalised unsigned bytes or shorts"
        ));
    }
    if joint_def.count != count || weight_def.count != count {
        return Err(damaged(format!(
            "{} or {} has a different number of elements than POSITION",
            names.0, names.1
        )));
    }
    Ok(())
}

/// Keeps the four largest influences of each vertex and normalises them; also says whether a
/// vertex had more than four and whether one had no weight.
fn reduce(pairs: Vec<Vec<(u16, f32)>>, joint_count: usize) -> (Influences, bool, bool) {
    let mut out = Influences {
        joints: Vec::with_capacity(pairs.len()),
        weights: Vec::with_capacity(pairs.len()),
    };
    let (mut over, mut empty) = (false, false);
    for mut slots in pairs {
        let first = slots.first().map_or(0, |s| s.0);
        slots.retain(|s| s.1 > 0.0);
        // Largest first; the sort is stable, so a tie keeps the order of the sets.
        slots.sort_by(|a, b| b.1.total_cmp(&a.1));
        over |= slots.len() > INFLUENCES;
        slots.truncate(INFLUENCES);
        let sum: f32 = slots.iter().map(|s| s.1).sum();
        let (mut joints, mut weights) = ([0_u16; 4], [0.0_f32; 4]);
        if slots.is_empty() || !sum.is_normal() {
            empty = true;
            joints[0] = if usize::from(first) < joint_count {
                first
            } else {
                0
            };
            weights[0] = 1.0;
        } else {
            for (at, (joint, weight)) in slots.into_iter().enumerate() {
                joints[at] = joint;
                weights[at] = weight / sum;
            }
        }
        out.joints.push(joints);
        out.weights.push(weights);
    }
    (out, over, empty)
}
