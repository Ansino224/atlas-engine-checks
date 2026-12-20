use crate::{Mat4, ToGpu, Vec3};

/// The bit patterns, so the comparisons are exact.
fn bits<const N: usize>(values: [f32; N]) -> [u32; N] {
    values.map(f32::to_bits)
}

#[test]
fn a_real_vector_reaches_the_gpu_rounded_to_f32_in_either_precision() {
    let gpu: glam::Vec3 = Vec3::new(1.5, -2.25, 0.1).to_gpu();
    assert_eq!(bits(gpu.to_array()), bits([1.5, -2.25, 0.1]));
    // both impls, whichever one `Vec3` is in this build
    let want = bits([0.1, 3.0, -7.5]);
    assert_eq!(
        bits(glam::DVec3::new(0.1, 3.0, -7.5).to_gpu().to_array()),
        want
    );
    assert_eq!(
        bits(glam::Vec3::new(0.1, 3.0, -7.5).to_gpu().to_array()),
        want
    );
}

#[test]
fn a_real_matrix_reaches_the_gpu_column_by_column() {
    let gpu: glam::Mat4 = Mat4::from_cols_array(&[
        0.1, -1.5, 2.0, 3.25, 4.0, 5.5, -6.0, 7.0, 8.0, 9.75, 10.0, -11.0, 12.5, 13.0, 14.0, 1.0e-3,
    ])
    .to_gpu();
    let want: [f32; 16] = [
        0.1, -1.5, 2.0, 3.25, 4.0, 5.5, -6.0, 7.0, 8.0, 9.75, 10.0, -11.0, 12.5, 13.0, 14.0, 1.0e-3,
    ];
    assert_eq!(bits(gpu.to_cols_array()), bits(want));
    let single = glam::Mat4::from_cols_array(&want);
    let widened = glam::DMat4::from_cols_array(&want.map(f64::from));
    assert_eq!(bits(widened.to_gpu().to_cols_array()), bits(want));
    assert_eq!(bits(single.to_gpu().to_cols_array()), bits(want));
}
