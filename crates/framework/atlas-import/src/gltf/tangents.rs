//! Tangents for meshes that have none (render-core V1-7): the frame a normal map is read in.
//!
//! Own method, after the published algorithms (no code copied): each triangle's tangent is the
//! direction in which `u` grows across it and its bitangent the direction in which `v` grows
//! (Lengyel, "Computing Tangent Space Basis Vectors for an Arbitrary Mesh", 2001); a vertex
//! sums those of its triangles weighted by its corner (`1 - cos` of the corner angle, where
//! `MikkTSpace` weights by the angle itself, Mikkelsen, "Simulation of Wrinkled Surfaces
//! Revisited", 2008), the sum is made perpendicular to the
//! vertex normal (Gram-Schmidt) and normalised, and `w` is the handedness: `w * cross(normal,
//! tangent)` points up the picture (where `v` shrinks), the glTF convention. Unlike `MikkTSpace`,
//! vertices are never split where triangles disagree, so a vertex on a mirrored seam gets the
//! handedness of the larger side. On meshes without such seams the tangents agree with
//! `MikkTSpace` in direction and handedness, and differ only by the weighting of a vertex's
//! triangles.

/// The smallest UV-area of a triangle (the determinant) that gives it a direction.
const DEGENERATE: f64 = 1e-12; // fixed: below it the triangle's texture coordinates are a line or a point

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    a.map(|v| v * s)
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn wide<const N: usize>(v: [f32; N]) -> [f64; N] {
    v.map(f64::from)
}

/// The weight of a corner between edges `a` and `b`: one minus the cosine of its angle (0 for a
/// zero edge), which grows with the angle as the angle itself does and needs no platform
/// trigonometry on this deterministic path (ADR 0025).
fn corner_weight(a: [f64; 3], b: [f64; 3]) -> f64 {
    let lengths = (dot(a, a) * dot(b, b)).sqrt();
    if lengths <= 0.0 {
        return 0.0;
    }
    1.0 - (dot(a, b) / lengths).clamp(-1.0, 1.0)
}

/// A unit vector across `n` (any, for a vertex whose triangles give no direction).
fn across(n: [f64; 3]) -> [f64; 3] {
    let axis = if n[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let t = sub(axis, scale(n, dot(n, axis)));
    scale(t, 1.0 / dot(t, t).sqrt())
}

/// Unit tangents with their handedness in `w` for a triangle list, one per position. Indices
/// outside the vertices and missing normals or coordinates are skipped (the caller has checked
/// them); a vertex with no usable triangle gets a tangent across its normal and `w = 1`.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "vertex data is f32; the values are unit vectors"
)]
pub fn generate_tangents(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
) -> Vec<[f32; 4]> {
    let count = positions.len();
    let mut tangents = vec![[0.0_f64; 3]; count];
    let mut bitangents = vec![[0.0_f64; 3]; count];
    for tri in indices.chunks_exact(3) {
        let at = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        if at.iter().any(|&i| i >= count || i >= uvs.len()) {
            continue;
        }
        let corners = at.map(|i| wide(positions[i]));
        let uv = at.map(|i| wide(uvs[i]));
        let (e1, e2) = (sub(corners[1], corners[0]), sub(corners[2], corners[0]));
        let (du1, dv1) = (uv[1][0] - uv[0][0], uv[1][1] - uv[0][1]);
        let (du2, dv2) = (uv[2][0] - uv[0][0], uv[2][1] - uv[0][1]);
        let det = du1 * dv2 - du2 * dv1;
        if det.abs() < DEGENERATE {
            continue;
        }
        let along_u = scale(sub(scale(e1, dv2), scale(e2, dv1)), 1.0 / det);
        let along_v = scale(sub(scale(e2, du1), scale(e1, du2)), 1.0 / det);
        for corner in 0..3 {
            let here = corners[corner];
            let (prev, next) = (corners[(corner + 2) % 3], corners[(corner + 1) % 3]);
            let weight = corner_weight(sub(next, here), sub(prev, here));
            let vertex = at[corner];
            tangents[vertex] = add(tangents[vertex], scale(along_u, weight));
            bitangents[vertex] = add(bitangents[vertex], scale(along_v, weight));
        }
    }
    (0..count)
        .map(|i| {
            let n = normals.get(i).map_or([0.0, 0.0, 1.0], |n| wide(*n));
            let n_len = dot(n, n).sqrt();
            let n = if n_len > 0.0 {
                scale(n, 1.0 / n_len)
            } else {
                [0.0, 0.0, 1.0]
            };
            let t = sub(tangents[i], scale(n, dot(n, tangents[i])));
            let length = dot(t, t).sqrt();
            let t = if length > 1e-9 {
                scale(t, 1.0 / length)
            } else {
                across(n)
            };
            // w * cross(n, t) must point where v shrinks, against the bitangent.
            let w = if dot(cross(n, t), bitangents[i]) > 0.0 {
                -1.0
            } else {
                1.0
            };
            [t[0] as f32, t[1] as f32, t[2] as f32, w]
        })
        .collect()
}
