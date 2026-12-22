//! The node hierarchy as a scene document: one entity per node of the chosen glTF scene, parents
//! before children, local transforms (translation, rotation as a quaternion, scale) with the unit
//! factor applied to lengths, and a `parent` relation per child.

use std::collections::BTreeSet;

use atlas_core::Result;
use atlas_format::StableId;
use atlas_reflect::Value;

use super::doc::{array, index_in, GltfDoc};
use super::json::Json;
use super::{damaged, within, GltfLimits};

const EPSILON: f64 = 1e-12; // fixed: below this a transform part counts as the identity
const ID_TRIES: u32 = 16; // fixed: attempts to derive an entity id that no other node has
const SHEAR: f64 = 1e-6; // fixed: a cosine between two axes of a matrix above this is shear, not rounding

/// What a node adds to the scene: the mesh product and material labels of its mesh.
#[derive(Clone, Debug)]
pub(super) struct MeshPart {
    pub(super) mesh: String,
    pub(super) material: Option<String>,
}

/// Translation (already times the unit factor), rotation as x, y, z, w, and scale.
pub(super) type Local = ([f64; 3], [f64; 4], [f64; 3]);

/// A node of the file with its local transform checked.
pub(super) struct Node {
    pub(super) name: Option<String>,
    pub(super) children: Vec<usize>,
    pub(super) mesh: Option<usize>,
    pub(super) skin: Option<usize>,
    pub(super) local: Local,
    /// Whether the node's matrix had shear, which `local` leaves out.
    pub(super) sheared: bool,
}

impl Node {
    /// The name of node `at` for a joint or a track: its own, or `node<at>`.
    pub(super) fn label(&self, at: usize) -> String {
        self.name.clone().unwrap_or_else(|| format!("node{at}"))
    }
}

/// `local` as seen from outside a frame with the transform `above`. Exact when `above` scales every
/// axis alike; else the shear of a turned `local` is lost (three parts cannot hold it).
pub(super) fn under(above: &Local, local: &Local) -> Local {
    let ((at, turn, size), (position, rotation, scale)) = (above, local);
    let moved = rotated(turn, scaled_by(size, position));
    (
        [0, 1, 2].map(|i| at[i] + moved[i]),
        turned(turn, rotation),
        scaled_by(size, scale),
    )
}

/// `v` times `size`, part by part.
pub(super) fn scaled_by(size: &[f64; 3], v: &[f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| size[i] * v[i])
}

/// `v` turned by the unit quaternion `q` (x, y, z, w).
pub(super) fn rotated(q: &[f64; 4], v: [f64; 3]) -> [f64; 3] {
    let axis = [q[0], q[1], q[2]];
    let t = cross(axis, v).map(|x| 2.0 * x);
    let u = cross(axis, t);
    [0, 1, 2].map(|i| v[i] + q[3] * t[i] + u[i])
}

/// The product `a b` of two quaternions (x, y, z, w): `b`, then `a`.
pub(super) fn turned(a: &[f64; 4], b: &[f64; 4]) -> [f64; 4] {
    let ([ax, ay, az, aw], [bx, by, bz, bw]) = (*a, *b);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn doubles<const N: usize>(node: &Json, key: &str, at: usize) -> Result<Option<[f64; N]>> {
    let Some(value) = node.get(key) else {
        return Ok(None);
    };
    let mut out = [0.0; N];
    let items = value.as_arr().filter(|items| items.len() == N);
    for (slot, item) in out.iter_mut().zip(items.unwrap_or(&[])) {
        *slot = item.as_f64().ok_or_else(|| {
            damaged(format!(
                "`{key}` of node {at} has a value that is not a number"
            ))
        })?;
    }
    if items.is_none() {
        return Err(damaged(format!(
            "`{key}` of node {at} is not a list of {N} numbers"
        )));
    }
    Ok(Some(out))
}

fn length(v: &[f64]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Translation, rotation and scale of a column-major matrix, and whether it had shear (which
/// they leave out; the import report says so).
fn decompose(m: &[f64; 16], at: usize) -> Result<(Local, bool)> {
    let columns = [[m[0], m[1], m[2]], [m[4], m[5], m[6]], [m[8], m[9], m[10]]];
    let mut scale = [
        length(&columns[0]),
        length(&columns[1]),
        length(&columns[2]),
    ];
    if scale.iter().any(|s| *s < EPSILON) {
        return Err(damaged(format!("the matrix of node {at} has a zero scale")));
    }
    let dot = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    let sheared = [(0, 1), (0, 2), (1, 2)]
        .iter()
        .any(|(a, b)| (dot(columns[*a], columns[*b]) / (scale[*a] * scale[*b])).abs() > SHEAR);
    let c = cross(columns[1], columns[2]);
    if columns[0].iter().zip(c).map(|(a, b)| a * b).sum::<f64>() < 0.0 {
        scale[0] = -scale[0];
    }
    let r = |col: usize, row: usize| columns[col][row] / scale[col];
    let trace = r(0, 0) + r(1, 1) + r(2, 2);
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [
            (r(1, 2) - r(2, 1)) / s,
            (r(2, 0) - r(0, 2)) / s,
            (r(0, 1) - r(1, 0)) / s,
            0.25 * s,
        ]
    } else if r(0, 0) > r(1, 1) && r(0, 0) > r(2, 2) {
        let s = (1.0 + r(0, 0) - r(1, 1) - r(2, 2)).sqrt() * 2.0;
        [
            0.25 * s,
            (r(1, 0) + r(0, 1)) / s,
            (r(2, 0) + r(0, 2)) / s,
            (r(1, 2) - r(2, 1)) / s,
        ]
    } else if r(1, 1) > r(2, 2) {
        let s = (1.0 + r(1, 1) - r(0, 0) - r(2, 2)).sqrt() * 2.0;
        [
            (r(1, 0) + r(0, 1)) / s,
            0.25 * s,
            (r(2, 1) + r(1, 2)) / s,
            (r(2, 0) - r(0, 2)) / s,
        ]
    } else {
        let s = (1.0 + r(2, 2) - r(0, 0) - r(1, 1)).sqrt() * 2.0;
        [
            (r(2, 0) + r(0, 2)) / s,
            (r(2, 1) + r(1, 2)) / s,
            0.25 * s,
            (r(0, 1) - r(1, 0)) / s,
        ]
    };
    Ok((([m[12], m[13], m[14]], q, scale), sheared))
}

fn read_node(doc: &GltfDoc, item: &Json, at: usize, count: usize, unit: f64) -> Result<Node> {
    let what = format!("node {at}");
    let mut children = Vec::new();
    for child in array(item, "children")? {
        let index = child.as_usize().filter(|i| *i < count && *i != at);
        children.push(
            index.ok_or_else(|| damaged(format!("{what} has a child that is not another node")))?,
        );
    }
    let matrix = doubles::<16>(item, "matrix", at)?;
    let parts = (
        doubles::<3>(item, "translation", at)?,
        doubles::<4>(item, "rotation", at)?,
        doubles::<3>(item, "scale", at)?,
    );
    let ((mut position, mut rotation, scale), sheared) = match matrix {
        Some(_) if parts.0.is_some() || parts.1.is_some() || parts.2.is_some() => {
            return Err(damaged(format!(
                "{what} has a matrix and also translation, rotation or scale"
            )));
        }
        Some(matrix) => decompose(&matrix, at)?,
        None => (
            (
                parts.0.unwrap_or([0.0; 3]),
                parts.1.unwrap_or([0.0, 0.0, 0.0, 1.0]),
                parts.2.unwrap_or([1.0; 3]),
            ),
            false,
        ),
    };
    let norm = length(&rotation);
    if norm < EPSILON {
        return Err(damaged(format!("{what} has a rotation of length zero")));
    }
    for v in &mut rotation {
        *v /= norm;
    }
    for v in &mut position {
        *v *= unit;
    }
    if position
        .iter()
        .chain(&rotation)
        .chain(&scale)
        .any(|v| !v.is_finite())
    {
        return Err(damaged(format!(
            "the transform of {what} is not finite after the unit factor"
        )));
    }
    Ok(Node {
        name: item.get("name").and_then(Json::as_str).map(str::to_owned),
        children,
        mesh: index_in(item, "mesh", &what, doc.meshes.len())?,
        skin: index_in(item, "skin", &what, doc.skins.len())?,
        local: (position, rotation, scale),
        sheared,
    })
}

/// The nodes to import, parents before children, each with its parent.
fn visit_order(
    doc: &GltfDoc,
    nodes: &[Node],
    limits: &GltfLimits,
) -> Result<Vec<(usize, Option<usize>)>> {
    let mut parent: Vec<Option<usize>> = vec![None; nodes.len()];
    for (at, node) in nodes.iter().enumerate() {
        for child in &node.children {
            if parent[*child].replace(at).is_some() {
                return Err(damaged(format!("node {child} is the child of two nodes")));
            }
        }
    }
    let scenes = array(&doc.root, "scenes")?;
    let roots: Vec<usize> = if scenes.is_empty() {
        (0..nodes.len()).filter(|i| parent[*i].is_none()).collect()
    } else {
        let chosen = index_in(&doc.root, "scene", "the model", scenes.len())?.unwrap_or(0);
        let mut roots = Vec::new();
        for root in array(&scenes[chosen], "nodes")? {
            let index = root
                .as_usize()
                .filter(|i| *i < nodes.len() && parent[*i].is_none());
            roots
                .push(index.ok_or_else(|| {
                    damaged("a node of the scene does not exist or has a parent")
                })?);
        }
        roots
    };
    let mut seen = vec![false; nodes.len()];
    let mut order = Vec::new();
    let mut stack: Vec<(usize, usize)> = roots.iter().rev().map(|r| (*r, 1)).collect();
    while let Some((at, depth)) = stack.pop() {
        within("node_depth", depth, limits.node_depth)?;
        if std::mem::replace(&mut seen[at], true) {
            return Err(damaged(format!("node {at} is in the scene twice")));
        }
        order.push((at, parent[at]));
        stack.extend(nodes[at].children.iter().rev().map(|c| (*c, depth + 1)));
    }
    Ok(order)
}

fn text(value: &str) -> Value {
    Value::Str(value.to_owned())
}

fn list(values: &[f64]) -> Value {
    Value::List(values.iter().map(|v| Value::Float(*v)).collect())
}

fn entity_value(id: &str, node: &Node, parts: &[MeshPart]) -> Value {
    let mut fields = vec![("id".to_owned(), text(id))];
    if let Some(name) = &node.name {
        fields.push(("name".to_owned(), text(name)));
    }
    let (position, rotation, scale) = &node.local;
    let near =
        |values: &[f64], to: &[f64]| values.iter().zip(to).all(|(a, b)| (a - b).abs() < EPSILON);
    let mut transform = Vec::new();
    if !near(position, &[0.0; 3]) {
        transform.push(("position".to_owned(), list(position)));
    }
    if !near(rotation, &[0.0, 0.0, 0.0, 1.0]) {
        transform.push(("rotation".to_owned(), list(rotation)));
    }
    if !near(scale, &[1.0; 3]) {
        transform.push(("scale".to_owned(), list(scale)));
    }
    if !transform.is_empty() {
        fields.push(("transform".to_owned(), Value::Struct(transform)));
    }
    if !parts.is_empty() {
        let items = parts.iter().map(|part| {
            let mut fields = vec![("mesh".to_owned(), text(&part.mesh))];
            if let Some(material) = &part.material {
                fields.push(("material".to_owned(), text(material)));
            }
            Value::Struct(fields)
        });
        fields.push(("meshes".to_owned(), Value::List(items.collect())));
    }
    Value::Struct(fields)
}

/// The nodes of a model, in file order, with the unit factor applied to their translations.
///
/// # Errors
/// `ATL-IMPORT-0007` for a node or transform that is not valid, `0008` for a limit.
pub(super) fn read_nodes(doc: &GltfDoc, unit: f64, limits: &GltfLimits) -> Result<Vec<Node>> {
    let items = array(&doc.root, "nodes")?;
    within("node_count", items.len(), limits.node_count)?;
    let mut nodes = Vec::with_capacity(items.len());
    for (at, item) in items.iter().enumerate() {
        nodes.push(read_node(doc, item, at, items.len(), unit)?);
    }
    Ok(nodes)
}

/// The parent of each node (the first node that lists it as a child).
pub(super) fn parents(nodes: &[Node]) -> Vec<Option<usize>> {
    let mut parent = vec![None; nodes.len()];
    for (at, node) in nodes.iter().enumerate() {
        for child in &node.children {
            if let Some(slot) = parent.get_mut(*child) {
                slot.get_or_insert(at);
            }
        }
    }
    parent
}

/// The scene document value of a model, and whether each node is in it. `parts[m]` are the
/// products of mesh `m`.
///
/// # Errors
/// `ATL-IMPORT-0007` for a hierarchy that is not valid, `0008` for a limit.
pub(super) fn scene(
    doc: &GltfDoc,
    nodes: &[Node],
    parts: &[Vec<MeshPart>],
    limits: &GltfLimits,
) -> Result<(Value, Vec<bool>)> {
    let order = visit_order(doc, nodes, limits)?;
    let mut shown = vec![false; nodes.len()];
    for (at, _) in &order {
        shown[*at] = true;
    }
    let mut used = BTreeSet::new();
    let mut ids: Vec<String> = vec![String::new(); nodes.len()];
    let (mut entities, mut relations) = (Vec::new(), Vec::new());
    for (at, parent) in order {
        let mut id = None;
        for attempt in 0..ID_TRIES {
            let candidate = StableId::derive("ent", format!("{at}.{attempt}").as_bytes())?;
            if used.insert(candidate.as_str().to_owned()) {
                id = Some(candidate.as_str().to_owned());
                break;
            }
        }
        let id = id.ok_or_else(|| damaged("could not derive a unique entity id"))?;
        let node_parts = nodes[at].mesh.map_or(&[][..], |mesh| &parts[mesh][..]);
        entities.push(entity_value(&id, &nodes[at], node_parts));
        if let Some(parent) = parent {
            relations.push(Value::Struct(vec![
                ("kind".to_owned(), text("parent")),
                ("from".to_owned(), text(&id)),
                ("to".to_owned(), text(&ids[parent])),
            ]));
        }
        ids[at] = id;
    }
    let mut fields = Vec::new();
    if !entities.is_empty() {
        fields.push(("entities".to_owned(), Value::List(entities)));
    }
    if !relations.is_empty() {
        fields.push(("relations".to_owned(), Value::List(relations)));
    }
    Ok((Value::Struct(fields), shown))
}
