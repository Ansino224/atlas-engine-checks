//! The skeleton's bone order, local to model and the skinning palette.

#![expect(
    clippy::unwrap_used,
    clippy::needless_range_loop,
    reason = "a test unwraps its own data and indexes parallel lists"
)]

use atlas_anim::{
    local_to_model, sample, skinning_palette, BoneDesc, BoneTransform, Channel, Clip, Cursor,
    Interpolation, Matrix, Pose, Skeleton, TrackDesc, IDENTITY_MATRIX,
};

fn bone(name: &str, parent: Option<usize>, rest: BoneTransform) -> BoneDesc {
    BoneDesc {
        name: name.to_owned(),
        parent,
        rest,
        inverse_bind: IDENTITY_MATRIX,
    }
}

fn moved(x: f32, y: f32, z: f32) -> BoneTransform {
    BoneTransform {
        translation: [x, y, z],
        ..BoneTransform::IDENTITY
    }
}

fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

fn names(skeleton: &Skeleton) -> Vec<&str> {
    (0..skeleton.len())
        .map(|b| skeleton.name(b).unwrap_or(""))
        .collect()
}

#[test]
fn skeleton_orders_parents_before_children() {
    let id = BoneTransform::IDENTITY;
    let bones = [
        bone("hand", Some(1), id),
        bone("arm", Some(2), id),
        bone("root", None, id),
        bone("head", Some(2), id),
    ];
    let skeleton = Skeleton::new(&bones).unwrap();
    assert_eq!(names(&skeleton), ["root", "arm", "hand", "head"]);
    assert_eq!(skeleton.parents(), [None, Some(0), Some(1), Some(0)]);
    for (bone, parent) in skeleton.parents().iter().enumerate() {
        assert!(parent.is_none_or(|p| p < bone), "bone {bone}");
    }
    for source in 0..bones.len() {
        let b = skeleton.bone_of_source(source).unwrap();
        assert_eq!(skeleton.source_of(b), Some(source));
        assert_eq!(skeleton.name(b), Some(bones[source].name.as_str()));
    }
    assert_eq!(skeleton.bone_of_source(4), None);
    assert_eq!(skeleton.find("head"), Some(3));

    let sorted = [
        bone("a", None, id),
        bone("b", Some(0), id),
        bone("c", None, id),
        bone("d", Some(2), id),
    ];
    let kept = Skeleton::new(&sorted).unwrap();
    assert_eq!(names(&kept), ["a", "b", "c", "d"]);
    assert_eq!(kept.parents(), [None, Some(0), None, Some(2)]);
}

#[test]
fn skeleton_refuses_cycles_and_missing_parents_with_a_coded_error() {
    let id = BoneTransform::IDENTITY;
    let cases: [Vec<BoneDesc>; 5] = [
        vec![],
        vec![bone("a", Some(1), id), bone("b", Some(0), id)],
        vec![bone("a", Some(0), id)],
        vec![bone("a", None, id), bone("b", Some(2), id)],
        vec![bone("a", None, moved(f32::NAN, 0.0, 0.0))],
    ];
    for bones in &cases {
        let error = Skeleton::new(bones).unwrap_err();
        assert_eq!(code(&error), "ATL-ANIM-0001", "{bones:?}");
    }
    let mut bind = bone("a", None, id);
    bind.inverse_bind[5] = f32::INFINITY;
    assert_eq!(code(&Skeleton::new(&[bind]).unwrap_err()), "ATL-ANIM-0001");
}

/// A three-bone chain given child first: grandchild, child, root.
fn bent_chain() -> Skeleton {
    let half = 0.5_f32.sqrt();
    let root = BoneTransform {
        translation: [1.0, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [2.0, 2.0, 2.0],
    };
    let child = BoneTransform {
        translation: [1.0, 0.0, 0.0],
        rotation: [0.0, 0.0, half, half],
        scale: [1.0, 1.0, 1.0],
    };
    Skeleton::new(&[
        bone("grand", Some(1), moved(1.0, 0.0, 0.0)),
        bone("child", Some(2), child),
        bone("root", None, root),
    ])
    .unwrap()
}

fn position(m: &Matrix) -> [f32; 3] {
    [m[12], m[13], m[14]]
}

fn assert_near(got: [f32; 3], want: [f32; 3]) {
    for axis in 0..3 {
        assert!((got[axis] - want[axis]).abs() < 1e-6, "{got:?} != {want:?}");
    }
}

#[test]
fn local_to_model_composes_parent_first() {
    let skeleton = bent_chain();
    let mut model = Vec::new();
    local_to_model(&skeleton, skeleton.rest_pose(), &mut model).unwrap();
    assert_eq!(model.len(), 3);
    let at = |name: &str| position(&model[skeleton.find(name).unwrap()]);
    assert_near(at("root"), [1.0, 0.0, 0.0]);
    assert_near(at("child"), [3.0, 0.0, 0.0]);
    // The child turns a quarter about z, so the grandchild's x becomes y, scaled by the root.
    assert_near(at("grand"), [3.0, 2.0, 0.0]);
    let grand = &model[skeleton.find("grand").unwrap()];
    assert_near([grand[0], grand[1], grand[2]], [0.0, 2.0, 0.0]);

    let wrong = Pose::new(2);
    let error = local_to_model(&skeleton, &wrong, &mut model).unwrap_err();
    assert_eq!(code(&error), "ATL-ANIM-0004");
}

/// The inverse of a column-major matrix, in `f64` (Gauss-Jordan with partial pivoting).
fn inverse(m: &Matrix) -> Matrix {
    let mut a = [[0.0_f64; 8]; 4];
    for (row, line) in a.iter_mut().enumerate() {
        for column in 0..4 {
            line[column] = f64::from(m[column * 4 + row]);
        }
        line[4 + row] = 1.0;
    }
    for pivot in 0..4 {
        let best = (pivot..4)
            .max_by(|&x, &y| a[x][pivot].abs().total_cmp(&a[y][pivot].abs()))
            .unwrap();
        a.swap(pivot, best);
        let p = a[pivot][pivot];
        for value in &mut a[pivot] {
            *value /= p;
        }
        for row in 0..4 {
            if row != pivot {
                let f = a[row][pivot];
                for column in 0..8 {
                    a[row][column] -= f * a[pivot][column];
                }
            }
        }
    }
    let mut out = [0.0_f32; 16];
    for (row, line) in a.iter().enumerate() {
        for column in 0..4 {
            out[column * 4 + row] = line[4 + column] as f32;
        }
    }
    out
}

#[test]
fn rest_pose_palette_is_identity() {
    let plain = bent_chain();
    let mut model = Vec::new();
    local_to_model(&plain, plain.rest_pose(), &mut model).unwrap();
    // Rebuild the skeleton in its source order with the inverse bind of each rest matrix.
    let mut bones = Vec::new();
    for source in 0..plain.len() {
        let b = plain.bone_of_source(source).unwrap();
        bones.push(BoneDesc {
            name: plain.name(b).unwrap().to_owned(),
            parent: plain.parents()[b].map(|p| plain.source_of(p).unwrap()),
            rest: plain.rest_pose().bone(b).unwrap(),
            inverse_bind: inverse(&model[b]),
        });
    }
    let skeleton = Skeleton::new(&bones).unwrap();
    let mut palette = Vec::new();
    local_to_model(&skeleton, skeleton.rest_pose(), &mut model).unwrap();
    skinning_palette(&skeleton, &model, &mut palette).unwrap();
    assert_eq!(palette.len(), 3);
    for matrix in &palette {
        for (i, (got, want)) in matrix.iter().zip(IDENTITY_MATRIX).enumerate() {
            assert!((got - want).abs() < 1e-5, "element {i}: {matrix:?}");
        }
    }
    let error = skinning_palette(&skeleton, &model[..2], &mut palette).unwrap_err();
    assert_eq!(code(&error), "ATL-ANIM-0004");
}

/// The product of two column-major matrices, written out here as the test's own oracle.
fn product(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [0.0_f32; 16];
    for column in 0..4 {
        for row in 0..4 {
            out[column * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[column * 4 + k]).sum();
        }
    }
    out
}

#[test]
fn palette_is_model_times_inverse_bind_in_the_source_order() {
    // Source order x, y, z with y the root and z the parent of x: bones y, z, x, a permutation
    // that is not its own inverse.
    let half = 0.5_f32.sqrt();
    let turned = BoneTransform {
        translation: [0.0, 1.0, 0.0],
        rotation: [half, 0.0, 0.0, half],
        scale: [1.0, 1.0, 1.0],
    };
    let mut bones = [
        bone("x", Some(2), moved(0.0, 0.0, 2.0)),
        bone("y", None, turned),
        bone("z", Some(1), moved(3.0, 0.0, 0.0)),
    ];
    for (i, desc) in bones.iter_mut().enumerate() {
        desc.inverse_bind[13] = -1.0 - i as f32;
        desc.inverse_bind[12] = 0.5;
    }
    let skeleton = Skeleton::new(&bones).unwrap();
    assert_eq!(names(&skeleton), ["y", "z", "x"]);
    let mut model = Vec::new();
    let mut palette = Vec::new();
    local_to_model(&skeleton, skeleton.rest_pose(), &mut model).unwrap();
    skinning_palette(&skeleton, &model, &mut palette).unwrap();
    for (source, desc) in bones.iter().enumerate() {
        let bone = skeleton.bone_of_source(source).unwrap();
        let want = product(&model[bone], &desc.inverse_bind);
        for (got, want) in palette[source].iter().zip(want) {
            assert!((got - want).abs() < 1e-6, "source {source}: {palette:?}");
        }
    }
}

/// A chain of `bones` bones, each with a linear rotation and translation track.
fn chain_with_clip(bones: usize) -> (Skeleton, Clip) {
    let descs: Vec<BoneDesc> = (0..bones)
        .map(|i| bone(&format!("b{i}"), i.checked_sub(1), moved(0.0, 1.0, 0.0)))
        .collect();
    let skeleton = Skeleton::new(&descs).unwrap();
    let half = 0.5_f32.sqrt();
    let mut tracks = Vec::new();
    for b in 0..bones {
        tracks.push(TrackDesc {
            bone: b,
            channel: Channel::Rotation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, 1.0],
            values: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, half, half],
        });
        tracks.push(TrackDesc {
            bone: b,
            channel: Channel::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, 0.5, 1.0],
            values: vec![0.0, 1.0, 0.0, 0.0, 2.0, 0.0, 0.0, 1.0, 0.0],
        });
    }
    let clip = Clip::new(&skeleton, tracks).unwrap();
    (skeleton, clip)
}

#[test]
fn evaluation_keeps_buffer_capacity() {
    let (skeleton, clip) = chain_with_clip(60);
    let mut pose = Pose::new(skeleton.len());
    let mut cursor = Cursor::new();
    let mut model = Vec::new();
    let mut palette = Vec::new();
    let mut evaluate = |time: f32, pose: &mut Pose| {
        cursor.sample(&clip, time, pose).unwrap();
        local_to_model(&skeleton, pose, &mut model).unwrap();
        skinning_palette(&skeleton, &model, &mut palette).unwrap();
        (
            pose.translations().as_ptr() as usize,
            pose.rotations().as_ptr() as usize,
            pose.scales().as_ptr() as usize,
            model.as_ptr() as usize,
            model.capacity(),
            palette.as_ptr() as usize,
            palette.capacity(),
        )
    };
    let first = evaluate(0.1, &mut pose);
    for step in 0..20_u8 {
        assert_eq!(evaluate(f32::from(step) * 0.07, &mut pose), first);
    }
    assert!(first.4 >= 60 && first.6 >= 60, "{first:?}");
    sample(&clip, 0.5, &mut pose).unwrap();
    assert_eq!(pose.translations().as_ptr() as usize, first.0);
}
