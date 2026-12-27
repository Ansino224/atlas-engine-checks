//! CPU skinning (AN-5): the reference and the oracle of the GPU path. Each vertex is moved by
//! the blend of up to four palette matrices (linear blend skinning): the blended matrix
//! `B = w0 * M[j0] + w1 * M[j1] + w2 * M[j2] + w3 * M[j3]` moves the position as a point; the
//! normal goes through the cofactor matrix of `B`'s linear part (its inverse transpose times its
//! determinant, so a non-uniform scale keeps it perpendicular to the surface), with the sign of
//! the determinant so it stays outward under a mirror, then is normalised; the tangent goes
//! through the linear part and is normalised, its handedness `w` turned by a mirror. The order
//! of operations is fixed and the same as the GPU shader's (`atlas-render`'s `skin.wgsl`).

use atlas_core::{err, Result};

use crate::errors::BAD_SKIN;
use crate::pose::{Matrix, IDENTITY_MATRIX};

/// The rest vertices of a skinned mesh and their influences, one entry per vertex.
#[derive(Clone, Copy, Debug)]
pub struct SkinVertices<'a> {
    /// Positions in bind space.
    pub positions: &'a [[f32; 3]],
    /// Unit normals in bind space.
    pub normals: &'a [[f32; 3]],
    /// Unit tangents with the handedness in `w`, or empty.
    pub tangents: &'a [[f32; 4]],
    /// Four palette indices per vertex.
    pub joints: &'a [[u16; 4]],
    /// The weights of `joints` (they sum to one; a zero weight ignores its joint).
    pub weights: &'a [[f32; 4]],
}

/// Skinned vertices, their buffers kept between calls.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skinned {
    /// Positions.
    pub positions: Vec<[f32; 3]>,
    /// Unit normals.
    pub normals: Vec<[f32; 3]>,
    /// Unit tangents with the handedness in `w`; empty when the source has none.
    pub tangents: Vec<[f32; 4]>,
}

/// Checks the arrays of `source` against each other and its joints against `palette`.
fn check(source: &SkinVertices<'_>, palette: &[Matrix]) -> Result<()> {
    let count = source.positions.len();
    let bad = |reason: String| Err(err!(BAD_SKIN, reason = reason));
    if source.normals.len() != count
        || source.joints.len() != count
        || source.weights.len() != count
        || !(source.tangents.is_empty() || source.tangents.len() == count)
    {
        return bad(format!(
            "{count} positions, {} normals, {} tangents, {} joints and {} weights",
            source.normals.len(),
            source.tangents.len(),
            source.joints.len(),
            source.weights.len()
        ));
    }
    if let Some((vertex, joint)) = source.joints.iter().enumerate().find_map(|(v, js)| {
        js.iter()
            .find(|j| usize::from(**j) >= palette.len())
            .map(|j| (v, *j))
    }) {
        return bad(format!(
            "vertex {vertex} names joint {joint}, but the palette has {} matrices",
            palette.len()
        ));
    }
    Ok(())
}

/// `w0 * a + w1 * b + w2 * c + w3 * d`, element by element, in that order.
fn blend4(m: [&Matrix; 4], w: [f32; 4]) -> Matrix {
    let mut out = [0.0; 16];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = m[0][i] * w[0] + m[1][i] * w[1] + m[2][i] * w[2] + m[3][i] * w[3];
    }
    out
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `columns * v` for a 3 by 3 matrix given by its columns.
fn apply(columns: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|row| {
        columns[0][row] * v[0] + columns[1][row] * v[1] + columns[2][row] * v[2]
    })
}

/// `v` of length one, or `fallback` when `v` has no length.
fn normalised(v: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let length = dot(v, v).sqrt();
    if length > 0.0 && length.is_finite() {
        v.map(|c| c / length)
    } else {
        fallback
    }
}

/// Skins `source` by `palette` into `out`.
///
/// # Errors
/// `ATL-ANIM-0009` when the arrays of `source` differ in length or a joint is outside
/// `palette`.
pub fn skin(source: &SkinVertices<'_>, palette: &[Matrix], out: &mut Skinned) -> Result<()> {
    check(source, palette)?;
    out.positions.clear();
    out.normals.clear();
    out.tangents.clear();
    let vertices = source.positions.iter().zip(source.normals);
    for (vertex, ((p, n), (joints, weights))) in vertices
        .zip(source.joints.iter().zip(source.weights))
        .enumerate()
    {
        // Checked above: every joint is inside the palette.
        let pick = |k: usize| {
            palette
                .get(usize::from(joints[k]))
                .unwrap_or(&IDENTITY_MATRIX)
        };
        let b = blend4([pick(0), pick(1), pick(2), pick(3)], *weights);
        out.positions.push(std::array::from_fn(|row| {
            b[row] * p[0] + b[4 + row] * p[1] + b[8 + row] * p[2] + b[12 + row]
        }));
        let (x, y, z) = ([b[0], b[1], b[2]], [b[4], b[5], b[6]], [b[8], b[9], b[10]]);
        let sign = if dot(x, cross(y, z)) < 0.0 { -1.0 } else { 1.0 };
        let cofactor = [cross(y, z), cross(z, x), cross(x, y)].map(|c| c.map(|v| v * sign));
        out.normals.push(normalised(apply(&cofactor, *n), *n));
        if let Some(t) = source.tangents.get(vertex) {
            let along = normalised(apply(&[x, y, z], [t[0], t[1], t[2]]), [t[0], t[1], t[2]]);
            out.tangents
                .push([along[0], along[1], along[2], t[3] * sign]);
        }
    }
    Ok(())
}
