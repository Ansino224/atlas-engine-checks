//! CPU skinning: the rest pose leaves the mesh as it is, the blend matches a slow reference in
//! `f64`, normals go through the inverse transpose, and bad input is a coded error.

#![expect(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    clippy::type_complexity,
    clippy::needless_range_loop,
    reason = "a test unwraps its own data, makes small values from small integers, names \
              weights and axes by letter and indexes parallel lists"
)]

use atlas_anim::{
    local_to_model, skin, skinning_palette, BoneDesc, BoneTransform, Matrix, Skeleton,
    SkinVertices, Skinned, IDENTITY_MATRIX,
};

fn translated(x: f32, y: f32, z: f32) -> Matrix {
    let mut m = IDENTITY_MATRIX;
    m[12] = x;
    m[13] = y;
    m[14] = z;
    m
}

/// A two-bone chain along +Y: the root at the origin, the second bone one metre up, with inverse
/// bind matrices that undo the rest pose.
fn chain() -> Skeleton {
    let rest = |y: f32| BoneTransform {
        translation: [0.0, y, 0.0],
        ..BoneTransform::IDENTITY
    };
    Skeleton::new(&[
        BoneDesc {
            name: "root".to_owned(),
            parent: None,
            rest: rest(0.0),
            inverse_bind: IDENTITY_MATRIX,
        },
        BoneDesc {
            name: "tip".to_owned(),
            parent: Some(0),
            rest: rest(1.0),
            inverse_bind: translated(0.0, -1.0, 0.0),
        },
    ])
    .unwrap()
}

/// A column of `count` vertices from y = 0 to y = 2 with weights that move from the root to
/// the tip, normals pointing out along +X and tangents along +Y.
fn column(
    count: usize,
) -> (
    Vec<[f32; 3]>,
    Vec<[f32; 3]>,
    Vec<[f32; 4]>,
    Vec<[u16; 4]>,
    Vec<[f32; 4]>,
) {
    let mut positions = Vec::new();
    let mut weights = Vec::new();
    for i in 0..count {
        let t = i as f32 / (count - 1) as f32;
        positions.push([0.25, 2.0 * t, 0.0]);
        weights.push([1.0 - t, t, 0.0, 0.0]);
    }
    (
        positions,
        vec![[1.0, 0.0, 0.0]; count],
        vec![[0.0, 1.0, 0.0, 1.0]; count],
        vec![[0, 1, 0, 0]; count],
        weights,
    )
}

fn close(a: &[f32], b: &[f32], tolerance: f32) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance)
}

#[test]
fn rest_pose_skin_equals_unskinned_mesh() {
    let skeleton = chain();
    let mut model = Vec::new();
    local_to_model(&skeleton, skeleton.rest_pose(), &mut model).unwrap();
    let mut palette = Vec::new();
    skinning_palette(&skeleton, &model, &mut palette).unwrap();
    let (positions, normals, tangents, joints, weights) = column(9);
    let source = SkinVertices {
        positions: &positions,
        normals: &normals,
        tangents: &tangents,
        joints: &joints,
        weights: &weights,
    };
    let mut out = Skinned::default();
    skin(&source, &palette, &mut out).unwrap();
    assert_eq!(out.positions.len(), positions.len());
    for (i, p) in positions.iter().enumerate() {
        assert!(close(&out.positions[i], p, 1e-6), "position {i}");
        assert!(close(&out.normals[i], &normals[i], 1e-6), "normal {i}");
        assert!(close(&out.tangents[i], &tangents[i], 1e-6), "tangent {i}");
    }
}

/// The skinned position as the sum of each weighted joint's moved point, in `f64`.
fn reference(p: [f32; 3], joints: [u16; 4], weights: [f32; 4], palette: &[Matrix]) -> [f64; 3] {
    let mut out = [0.0_f64; 3];
    for (joint, weight) in joints.iter().zip(weights) {
        let m = &palette[usize::from(*joint)];
        for (row, slot) in out.iter_mut().enumerate() {
            let moved = f64::from(m[row]) * f64::from(p[0])
                + f64::from(m[4 + row]) * f64::from(p[1])
                + f64::from(m[8 + row]) * f64::from(p[2])
                + f64::from(m[12 + row]);
            *slot += f64::from(weight) * moved;
        }
    }
    out
}

#[test]
fn cpu_skin_matches_reference_weights() {
    // Three bones turned and moved differently; every vertex blends up to four of them.
    let turn = |angle: f32, x: f32| -> Matrix {
        let (s, c) = (angle.sin(), angle.cos());
        [
            c,
            s,
            0.0,
            0.0,
            -s,
            c,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
            0.0,
            x,
            0.5 * x,
            -x,
            1.0,
        ]
    };
    let palette = [turn(0.3, 0.1), turn(-0.8, 1.5), turn(1.2, -0.7)];
    let count = 64;
    let mut positions = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    for i in 0..count {
        let f = i as f32;
        positions.push([f * 0.1 - 3.0, (f * 0.37).sin(), (f * 0.11).cos() * 2.0]);
        let j = (i % 3) as u16;
        joints.push([j, (j + 1) % 3, (j + 2) % 3, j]);
        let a = 0.1 + 0.8 * ((i % 7) as f32 / 7.0);
        let b = (1.0 - a) * 0.6;
        let c = (1.0 - a - b) * 0.5;
        weights.push([a, b, c, 1.0 - a - b - c]);
    }
    let normals = vec![[0.0, 1.0, 0.0]; count];
    let source = SkinVertices {
        positions: &positions,
        normals: &normals,
        tangents: &[],
        joints: &joints,
        weights: &weights,
    };
    let mut out = Skinned::default();
    skin(&source, &palette, &mut out).unwrap();
    assert_eq!(out.positions.len(), count);
    assert!(out.tangents.is_empty(), "no tangents in, none out");
    for i in 0..count {
        let want = reference(positions[i], joints[i], weights[i], &palette);
        for axis in 0..3 {
            let got = f64::from(out.positions[i][axis]);
            assert!(
                (got - want[axis]).abs() < 1e-5,
                "vertex {i} axis {axis}: {got} against {}",
                want[axis]
            );
        }
        let n = out.normals[i];
        let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!(
            (length - 1.0).abs() < 1e-5,
            "normal {i} has length {length}"
        );
    }
}

#[test]
fn normals_are_skinned_with_the_inverse_transpose() {
    // One bone stretched twice along X and turned a little: a surface with the normal (1, 1, 0)
    // keeps it perpendicular to its (skinned) tangent only through the inverse transpose.
    let mut stretch = IDENTITY_MATRIX;
    stretch[0] = 2.0;
    stretch[1] = 0.1;
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let positions = [[1.0, 0.0, 0.0]];
    let normals = [[s, s, 0.0]];
    let tangents = [[s, -s, 0.0, 1.0]];
    let source = SkinVertices {
        positions: &positions,
        normals: &normals,
        tangents: &tangents,
        joints: &[[0, 0, 0, 0]],
        weights: &[[1.0, 0.0, 0.0, 0.0]],
    };
    let mut out = Skinned::default();
    skin(&source, &[stretch], &mut out).unwrap();
    let n = out.normals[0];
    let t = out.tangents[0];
    let dot = n[0] * t[0] + n[1] * t[1] + n[2] * t[2];
    assert!(dot.abs() < 1e-6, "normal and tangent meet at {dot}");
    let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    assert!((length - 1.0).abs() < 1e-6, "the normal is unit: {length}");
    // A plain transform of the normal would lean it towards X; the inverse transpose leans it
    // towards Y.
    assert!(n[1] > n[0], "normal {n:?}");
    assert!((t[3] - 1.0).abs() < 1e-6, "handedness kept");
}

#[test]
fn mirrored_bone_keeps_normals_outward() {
    let mut mirror = IDENTITY_MATRIX;
    mirror[0] = -1.0;
    let source = SkinVertices {
        positions: &[[1.0, 0.0, 0.0]],
        normals: &[[1.0, 0.0, 0.0]],
        tangents: &[[0.0, 1.0, 0.0, 1.0]],
        joints: &[[0, 0, 0, 0]],
        weights: &[[1.0, 0.0, 0.0, 0.0]],
    };
    let mut out = Skinned::default();
    skin(&source, &[mirror], &mut out).unwrap();
    assert!(close(&out.positions[0], &[-1.0, 0.0, 0.0], 1e-6));
    assert!(
        close(&out.normals[0], &[-1.0, 0.0, 0.0], 1e-6),
        "{:?}",
        out.normals[0]
    );
    assert!(
        (out.tangents[0][3] + 1.0).abs() < 1e-6,
        "the handedness turns"
    );
}

#[test]
fn skin_keeps_buffer_capacity() {
    let (positions, normals, tangents, joints, weights) = column(32);
    let source = SkinVertices {
        positions: &positions,
        normals: &normals,
        tangents: &tangents,
        joints: &joints,
        weights: &weights,
    };
    let palette = [IDENTITY_MATRIX, translated(0.0, 0.5, 0.0)];
    let mut out = Skinned::default();
    skin(&source, &palette, &mut out).unwrap();
    let before = (
        out.positions.as_ptr(),
        out.normals.as_ptr(),
        out.tangents.as_ptr(),
    );
    skin(&source, &palette, &mut out).unwrap();
    assert_eq!(
        before,
        (
            out.positions.as_ptr(),
            out.normals.as_ptr(),
            out.tangents.as_ptr()
        )
    );
    assert_eq!(out.positions.len(), 32);
}

#[test]
fn bad_skin_input_is_a_coded_error() {
    let (positions, normals, tangents, joints, weights) = column(4);
    let mut out = Skinned::default();
    let short = SkinVertices {
        positions: &positions,
        normals: &normals,
        tangents: &tangents,
        joints: &joints[..3],
        weights: &weights,
    };
    let error = skin(&short, &[IDENTITY_MATRIX; 2], &mut out).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-ANIM-0009", "{error}");
    let source = SkinVertices {
        positions: &positions,
        normals: &normals,
        tangents: &tangents,
        joints: &joints,
        weights: &weights,
    };
    // Joint 1 is outside a palette of one matrix.
    let error = skin(&source, &[IDENTITY_MATRIX], &mut out).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-ANIM-0009", "{error}");
    assert!(error.to_string().contains("joint 1"), "{error}");
}
