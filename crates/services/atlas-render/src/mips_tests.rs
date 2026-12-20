//! Mips and samplers in the renderer (render-core V1-3): a tiled ground seen at a grazing
//! angle averages to grey instead of shimmering (a reference image, solid pass only), each
//! texture draws with its own sampler from a small cache, and a texture over the device limit
//! is uploaded from the first mip level that fits instead of being refused.

use atlas_image::{Image, ReferenceSet, Tolerance};
use atlas_math::{Mat4, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::texture_tests::{at, extent, gpu, item, picture, renderer, SIZE};
use crate::textures::levels_to_skip;
use crate::{
    AddressMode, AlphaMode, Camera, DrawItem, FilterMode, Light, MeshData, Renderer, SamplerDesc,
};

/// Trilinear filtering of a minified checker is rounded a little differently by each
/// implementation: the card and the software adapter differ by 47.0 dB, SSIM 0.9994.
const TOLERANCE: Tolerance = Tolerance {
    min_psnr: 42.0,
    min_ssim: 0.998,
};

/// A ground of `side` metres at y = 0 centred under the origin, its texture repeated once a
/// metre, seen from both sides.
fn ground(side: f32) -> MeshData {
    let h = side / 2.0;
    MeshData {
        positions: vec![[-h, 0.0, -h], [h, 0.0, -h], [h, 0.0, h], [-h, 0.0, h]],
        normals: vec![[0.0, 1.0, 0.0]; 4],
        indices: vec![0, 2, 1, 0, 3, 2],
        uvs: vec![[0.0, 0.0], [side, 0.0], [side, side], [0.0, side]],
        double_sided: true,
        alpha: AlphaMode::Opaque,
        tangents: Vec::new(),
        skin: None,
    }
}

/// An 8 by 8 checker of 4 by 4 black and white blocks (sRGB bytes).
fn checker() -> Vec<u8> {
    (0..64)
        .flat_map(|i| {
            let (x, y) = (i % 8 / 4, i / 8 / 4);
            let v = if (x + y) % 2 == 0 { 0 } else { 255 };
            [v, v, v, 255]
        })
        .collect()
}

/// The ground from 1 m up, looking at the horizon (row 64), into a linear target.
fn grazing(gpu: &Gpu, sampler: SamplerDesc) -> Vec<u8> {
    let mut r = Renderer::new(gpu, TextureFormat::Rgba8Unorm).unwrap();
    let mesh = r.add_mesh(gpu, &ground(400.0)).unwrap();
    let texture = r
        .add_texture_sampled(gpu, 8, 8, &checker(), true, sampler)
        .unwrap();
    let target = gpu
        .create_texture(
            "grazing",
            SIZE,
            SIZE,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    let camera = Camera::looking_at(
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 1.0, -100.0),
        Vec3::Y,
    );
    let light = Light {
        direction: Vec3::new(0.0, -1.0, 0.0),
        ambient: 0.2,
    };
    let items = [DrawItem {
        mesh,
        matrix: Mat4::IDENTITY,
        color: [1.0; 4],
        texture: Some(texture),
        material: None,
    }];
    r.render(gpu, &target, &camera, &light, &items, [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert!(gpu.take_errors().is_empty());
    gpu.read_texture(&target).unwrap()
}

/// The largest distance of a red value from the mean in the rows just below the horizon,
/// where one pixel covers many texels.
fn far_band_spread(rgba: &[u8]) -> (u8, f64) {
    let reds: Vec<u8> = (66..=74)
        .flat_map(|y| (16..SIZE - 16).map(move |x| (x, y)))
        .map(|(x, y)| rgba[((y * SIZE + x) * 4) as usize])
        .collect();
    let mean = reds.iter().map(|&v| f64::from(v)).sum::<f64>() / reds.len() as f64;
    let spread = reds
        .iter()
        .map(|&v| (f64::from(v) - mean).abs())
        .fold(0.0, f64::max);
    (spread.round().clamp(0.0, 255.0) as u8, mean)
}

#[test]
fn grazing_checkerboard_gpu_reference_without_moire() {
    let Some(gpu) = gpu() else { return };
    let pixels = grazing(&gpu, SamplerDesc::default());
    // Far away the checker is its average, half the light, not black and white stripes.
    let (spread, mean) = far_band_spread(&pixels);
    assert!(
        spread <= 24,
        "moire: values {spread} from the mean {mean:.0}"
    );
    assert!((70.0..=140.0).contains(&mean), "a mid grey: {mean:.0}");
    let set = ReferenceSet::from_env(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reference"));
    let image = Image::new(SIZE, SIZE, pixels).unwrap();
    let outcome = set
        .check("grazing_checkerboard", &image, TOLERANCE)
        .unwrap();
    if let atlas_image::Outcome::Matched(m) = outcome {
        println!(
            "reference grazing_checkerboard: PSNR {:.1} dB, SSIM {:.4}, spread {spread}",
            m.psnr, m.ssim
        );
    }
}

#[test]
fn sampler_cache_reuses_equal_descs() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    let first = r.sampler_count();
    let nearest = SamplerDesc::new(FilterMode::Nearest, AddressMode::Clamp);
    for _ in 0..3 {
        r.add_texture_sampled(&gpu, 1, 1, &[255; 4], false, nearest)
            .unwrap();
    }
    r.add_texture(&gpu, 1, 1, &[255; 4], false).unwrap();
    assert_eq!(r.sampler_count(), first + 1, "one more: the nearest one");
    let anisotropic = SamplerDesc {
        anisotropy: 8,
        ..SamplerDesc::default()
    };
    r.add_texture_sampled(&gpu, 1, 1, &[255; 4], false, anisotropic)
        .unwrap();
    assert_eq!(r.sampler_count(), first + 2);
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_nearest_clamp_sampler_draws_hard_texels() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    let texels = [[255, 0, 0, 255], [0, 0, 255, 255]].concat();
    let nearest = SamplerDesc::new(FilterMode::Nearest, AddressMode::Clamp);
    let hard = r
        .add_texture_sampled(&gpu, 2, 1, &texels, false, nearest)
        .unwrap();
    let soft = r.add_texture(&gpu, 2, 1, &texels, false).unwrap();
    let blends = |data: &[u8]| {
        let (left, right) = extent(data, 64);
        (left + 2..right - 2)
            .filter(|&x| {
                let p = at(data, x, 64);
                p[0] > 40 && p[2] > 40
            })
            .count()
    };
    let hard_picture = picture(&mut r, &gpu, &[item(Some(hard), 0.0, [1.0; 4])]);
    let soft_picture = picture(&mut r, &gpu, &[item(Some(soft), 0.0, [1.0; 4])]);
    assert_eq!(blends(&hard_picture), 0, "red and blue only");
    assert!(blends(&soft_picture) > 4, "the linear sampler blends them");
}

#[test]
fn upload_clamps_to_device_limit() {
    assert_eq!(levels_to_skip(8, 8, 8), 0);
    assert_eq!(levels_to_skip(16_385, 1, 16_384), 1);
    assert_eq!(levels_to_skip(100, 3, 10), 4, "100, 50, 25, 12, then 6");
    assert_eq!(levels_to_skip(3, 40_000, 4), 13, "40 000 >> 13 is 4");
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    let side = gpu.max_texture_side() + 1;
    let wide = r
        .add_texture(&gpu, side, 1, &[200; 4].repeat(side as usize), true)
        .unwrap();
    let (width, height, levels) = r.texture_size(wide).unwrap();
    assert_eq!((width, height), (side / 2, 1), "the first level that fits");
    assert_eq!(levels, atlas_rhi::mip_level_count(width, height));
    let small = r.add_texture(&gpu, 4, 2, &[9; 32], false).unwrap();
    assert_eq!(r.texture_size(small), Some((4, 2, 3)), "a full chain");
    assert!(gpu.take_errors().is_empty());
}
