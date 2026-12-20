//! Skinned meshes (AN-5): a two-bone cylinder bent at its middle, skinned on the CPU and on the
//! GPU (the compute pre-pass), compared vertex by vertex and drawn against a reference image
//! through the default anti-aliasing (MSAA 4x and the tone-map pass). Rendering tests need a GPU
//! adapter and skip with a message without one; `ATLAS_UPDATE_REFERENCES=1` creates or replaces
//! the reference.

#![expect(
    clippy::many_single_char_names,
    reason = "the corners of a quad are a, b, c, d"
)]

use std::f32::consts::PI;

use atlas_anim::{skin, SkinVertices, Skinned};
use atlas_image::{Image, ReferenceSet, Tolerance};
use atlas_math::{Mat4, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::tests::{camera_at, front_light, gpu};
use crate::{
    AlphaMode, Camera, DrawItem, MeshData, RenderSettings, Renderer, SkinPath, VertexSkin,
};

const SIZE: u32 = 128;
const CLEAR: [f64; 4] = [0.02, 0.02, 0.03, 1.0];
const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// The tolerance of the other mesh references (`reference_tests.rs`).
const TOLERANCE: Tolerance = Tolerance {
    min_psnr: 60.0,
    min_ssim: 0.999,
};

/// A cylinder of radius 0.25 from y = 0 to y = 2 with `rings` rings of `slices` vertices: bone 0
/// holds the bottom, bone 1 the top, and the weights cross over between y = 0.75 and y = 1.25.
#[expect(
    clippy::cast_precision_loss,
    reason = "ring and slice counts are small"
)]
pub(crate) fn cylinder(rings: u32, slices: u32) -> MeshData {
    let mut mesh = MeshData {
        positions: Vec::new(),
        normals: Vec::new(),
        indices: Vec::new(),
        uvs: Vec::new(),
        tangents: Vec::new(),
        double_sided: false,
        alpha: AlphaMode::Opaque,
        skin: Some(VertexSkin::default()),
    };
    let mut skin = VertexSkin::default();
    for ring in 0..rings {
        let y = 2.0 * ring as f32 / (rings - 1) as f32;
        let t = ((y - 0.75) / 0.5).clamp(0.0, 1.0);
        for slice in 0..slices {
            let a = 2.0 * PI * slice as f32 / slices as f32;
            let (s, c) = a.sin_cos();
            mesh.positions.push([0.25 * c, y, 0.25 * s]);
            mesh.normals.push([c, 0.0, s]);
            mesh.tangents.push([-s, 0.0, c, 1.0]);
            mesh.uvs.push([slice as f32 / slices as f32, y / 2.0]);
            skin.joints.push([0, 1, 0, 0]);
            skin.weights.push([1.0 - t, t, 0.0, 0.0]);
        }
    }
    for ring in 0..rings - 1 {
        for slice in 0..slices {
            let a = ring * slices + slice;
            let b = ring * slices + (slice + 1) % slices;
            let (c, d) = (a + slices, b + slices);
            // Counter-clockwise seen from outside.
            mesh.indices.extend([a, c, b, b, c, d]);
        }
    }
    mesh.skin = Some(skin);
    mesh
}

/// The palette of the cylinder with its top bone turned by `angle` about +Z at y = 1: bone 0
/// stays, bone 1 is `T(0, 1, 0) * R(angle) * T(0, -1, 0)` (its model matrix times its inverse
/// bind).
pub(crate) fn bend(angle: f32) -> Vec<[f32; 16]> {
    let (s, c) = angle.sin_cos();
    // R moves (x, y - 1) to (c x - s (y - 1), s x + c (y - 1)), then + 1 on y.
    let tip = [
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
        s,
        1.0 - c,
        0.0,
        1.0,
    ];
    vec![IDENTITY, tip]
}

fn item(mesh: usize, x: f64) -> DrawItem {
    DrawItem {
        mesh,
        matrix: Mat4::from_translation(Vec3::new(x, -1.0, 0.0)),
        color: [0.9, 0.6, 0.3, 1.0],
        texture: None,
        material: None,
    }
}

fn camera() -> Camera {
    camera_at(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO)
}

fn target(gpu: &Gpu) -> atlas_rhi::Texture {
    gpu.create_texture(
        "target",
        SIZE,
        SIZE,
        TextureFormat::Rgba8UnormSrgb,
        TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
    )
    .unwrap()
}

/// Draws the cylinder bent by `angle` with `path` through the default anti-aliasing, and
/// returns the picture and the skinned vertices read back.
fn draw_bent(gpu: &Gpu, path: SkinPath, angle: f32) -> (Vec<u8>, Vec<f32>) {
    let settings = RenderSettings::default();
    let mut renderer =
        Renderer::with_settings(gpu, TextureFormat::Rgba8UnormSrgb, &settings).unwrap();
    renderer.set_skinning(path);
    let mesh = renderer.add_mesh(gpu, &cylinder(17, 24)).unwrap();
    renderer.set_skin_palette(mesh, &bend(angle)).unwrap();
    let target = target(gpu);
    renderer
        .render(
            gpu,
            &target,
            &camera(),
            &front_light(),
            &[item(mesh, 0.0)],
            CLEAR,
        )
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    let vertices = renderer.skinned_vertices(gpu, mesh).unwrap();
    (gpu.read_texture(&target).unwrap(), vertices)
}

/// The cylinder skinned on the CPU by `atlas-anim`, interleaved as the vertex buffer holds it.
fn cpu_reference(mesh: &MeshData, palette: &[[f32; 16]]) -> Vec<f32> {
    let skin_data = mesh.skin.as_ref().unwrap();
    let source = SkinVertices {
        positions: &mesh.positions,
        normals: &mesh.normals,
        tangents: &mesh.tangents,
        joints: &skin_data.joints,
        weights: &skin_data.weights,
    };
    let mut out = Skinned::default();
    skin(&source, palette, &mut out).unwrap();
    (0..mesh.positions.len())
        .flat_map(|i| {
            let (p, n, t, uv) = (
                out.positions[i],
                out.normals[i],
                out.tangents[i],
                mesh.uvs[i],
            );
            [
                p[0], p[1], p[2], n[0], n[1], n[2], uv[0], uv[1], t[0], t[1], t[2], t[3],
            ]
        })
        .collect()
}

#[test]
fn gpu_skin_matches_cpu_skin_within_1e4() {
    let Some(gpu) = gpu() else { return };
    let angle = PI / 3.0;
    let want = cpu_reference(&cylinder(17, 24), &bend(angle));
    for path in [SkinPath::Gpu, SkinPath::Cpu] {
        let (_, got) = draw_bent(&gpu, path, angle);
        assert_eq!(got.len(), want.len(), "{path:?}");
        let worst = got
            .iter()
            .zip(&want)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        println!("{path:?}: largest difference from the CPU reference {worst:e}");
        assert!(worst <= 1e-4, "{path:?}: {worst}");
    }
}

#[test]
fn every_mesh_skins_by_its_own_palette_frame_after_frame() {
    let Some(gpu) = gpu() else { return };
    // Three meshes share the palette buffer at their offsets; each frame changes some of them,
    // so the buffer is written again (not only made) and each mesh must read its own matrices.
    let mesh = cylinder(9, 12);
    let frames: [[f32; 3]; 3] = [[0.2, -0.4, 0.7], [0.9, -0.4, -1.1], [0.9, 1.3, -1.1]];
    for path in [SkinPath::Gpu, SkinPath::Cpu] {
        let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
        renderer.set_skinning(path);
        let ids: Vec<usize> = (0..3)
            .map(|_| renderer.add_mesh(&gpu, &mesh).unwrap())
            .collect();
        let items: Vec<DrawItem> = ids.iter().map(|id| item(*id, 0.0)).collect();
        let target = target(&gpu);
        for angles in frames {
            for (id, angle) in ids.iter().zip(angles) {
                renderer.set_skin_palette(*id, &bend(angle)).unwrap();
            }
            renderer
                .render(&gpu, &target, &camera(), &front_light(), &items, CLEAR)
                .unwrap();
            for (id, angle) in ids.iter().zip(angles) {
                let got = renderer.skinned_vertices(&gpu, *id).unwrap();
                let want = cpu_reference(&mesh, &bend(angle));
                let worst = got
                    .iter()
                    .zip(&want)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0_f32, f32::max);
                assert!(worst <= 1e-4, "{path:?} mesh {id} at {angle}: {worst}");
            }
        }
    }
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn skinned_bent_cylinder_golden() {
    let Some(gpu) = gpu() else { return };
    let (gpu_picture, _) = draw_bent(&gpu, SkinPath::Gpu, PI / 3.0);
    let (cpu_picture, _) = draw_bent(&gpu, SkinPath::Cpu, PI / 3.0);
    let set = ReferenceSet::from_env(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reference"));
    for (path, pixels) in [("gpu", gpu_picture), ("cpu", cpu_picture)] {
        let image = Image::new(SIZE, SIZE, pixels).unwrap();
        let outcome = set
            .check("skinned_bent_cylinder", &image, TOLERANCE)
            .unwrap();
        if let atlas_image::Outcome::Matched(m) = outcome {
            println!(
                "{path}: PSNR {:.1} dB, SSIM {:.4}, {} pixels differ",
                m.psnr, m.ssim, m.differing_pixels
            );
        }
    }
}

#[test]
fn rest_pose_skinned_mesh_draws_as_the_unskinned_one() {
    let Some(gpu) = gpu() else { return };
    let skinned = cylinder(9, 16);
    let plain = MeshData {
        skin: None,
        ..skinned.clone()
    };
    let draw = |mesh: &MeshData, palette: Option<Vec<[f32; 16]>>| {
        let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
        renderer.set_skinning(SkinPath::Gpu);
        let id = renderer.add_mesh(&gpu, mesh).unwrap();
        if let Some(palette) = palette {
            renderer.set_skin_palette(id, &palette).unwrap();
        }
        let target = target(&gpu);
        renderer
            .render(
                &gpu,
                &target,
                &camera(),
                &front_light(),
                &[item(id, 0.0)],
                CLEAR,
            )
            .unwrap();
        gpu.read_texture(&target).unwrap()
    };
    let want = draw(&plain, None);
    assert_eq!(
        draw(&skinned, None),
        want,
        "the bind pose before any palette"
    );
    let at_rest = draw(&skinned, Some(vec![IDENTITY; 2]));
    let worst = at_rest
        .iter()
        .zip(&want)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    assert!(
        worst <= 1,
        "an identity palette changes a channel by {worst}"
    );
}

#[test]
fn palette_uploads_once_per_frame() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    renderer.set_skinning(SkinPath::Gpu);
    let meshes: Vec<usize> = (0..3)
        .map(|_| renderer.add_mesh(&gpu, &cylinder(5, 8)).unwrap())
        .collect();
    let items: Vec<DrawItem> = meshes
        .iter()
        .zip([-1.0, 0.0, 1.0])
        .map(|(m, x)| item(*m, x))
        .collect();
    let target = target(&gpu);
    for (m, angle) in meshes.iter().zip([0.2, 0.4, 0.6]) {
        renderer.set_skin_palette(*m, &bend(angle)).unwrap();
    }
    let frame = |renderer: &mut Renderer| {
        renderer
            .render(&gpu, &target, &camera(), &front_light(), &items, CLEAR)
            .unwrap();
        renderer.skin_stats()
    };
    let stats = frame(&mut renderer);
    assert_eq!(stats.palette_uploads, 1, "{stats:?}");
    assert_eq!(stats.meshes, 3, "{stats:?}");
    assert_eq!(stats.vertices, 3 * 5 * 8, "{stats:?}");
    // Nothing moved: nothing is skinned or uploaded again.
    let stats = frame(&mut renderer);
    assert_eq!((stats.palette_uploads, stats.meshes), (0, 0), "{stats:?}");
    // One moved: one upload, one mesh.
    renderer.set_skin_palette(meshes[1], &bend(0.9)).unwrap();
    let stats = frame(&mut renderer);
    assert_eq!((stats.palette_uploads, stats.meshes), (1, 1), "{stats:?}");
    // The same palette again (a presenter sets it every frame): nothing.
    for (m, angle) in meshes.iter().zip([0.2, 0.9, 0.6]) {
        renderer.set_skin_palette(*m, &bend(angle)).unwrap();
    }
    let stats = frame(&mut renderer);
    assert_eq!((stats.palette_uploads, stats.meshes), (0, 0), "{stats:?}");
    // On the CPU path the palette never goes to the GPU: the skinned vertices do.
    renderer.set_skinning(SkinPath::Cpu);
    renderer.set_skin_palette(meshes[0], &bend(0.1)).unwrap();
    let stats = frame(&mut renderer);
    assert_eq!((stats.palette_uploads, stats.meshes), (0, 1), "{stats:?}");
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_palette_that_does_not_fit_is_a_coded_error() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    let skinned = renderer.add_mesh(&gpu, &cylinder(3, 4)).unwrap();
    let plain = renderer
        .add_mesh(&gpu, &MeshData::cuboid([0.5; 3]))
        .unwrap();
    let code = |r: atlas_core::Result<()>| r.unwrap_err().code().to_string();
    assert_eq!(
        code(renderer.set_skin_palette(9, &bend(0.1))),
        "ATL-RENDER-0003"
    );
    assert_eq!(
        code(renderer.set_skin_palette(plain, &bend(0.1))),
        "ATL-RENDER-0001"
    );
    assert_eq!(
        code(renderer.set_skin_palette(skinned, &[IDENTITY])),
        "ATL-RENDER-0001"
    );
    let mut bad = bend(0.1);
    bad[1][12] = f32::NAN;
    assert_eq!(
        code(renderer.set_skin_palette(skinned, &bad)),
        "ATL-RENDER-0001"
    );
}

#[test]
fn skin_arrays_must_match_the_vertices() {
    let mut mesh = cylinder(3, 4);
    assert!(mesh.validate().is_ok());
    if let Some(skin) = mesh.skin.as_mut() {
        skin.weights.pop();
    }
    let error = mesh.validate().unwrap_err().to_string();
    assert!(error.contains("ATL-RENDER-0001"), "{error}");
    let mut mesh = cylinder(3, 4);
    if let Some(skin) = mesh.skin.as_mut() {
        skin.weights[0][1] = f32::INFINITY;
    }
    assert!(mesh.validate().is_err());
    let mut mesh = cylinder(3, 4);
    if let Some(skin) = mesh.skin.as_mut() {
        skin.weights[2][0] = -0.5;
    }
    assert!(mesh.validate().is_err(), "a negative weight");
}

#[test]
fn a_bent_mesh_is_not_culled_by_its_rest_bounds() {
    let Some(gpu) = gpu() else { return };
    // The top bone moved five metres down: the top of the cylinder hangs far below its rest
    // bounds (y 0 to 2), and a camera that sees only that part must still draw the mesh.
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    let mesh = renderer.add_mesh(&gpu, &cylinder(17, 24)).unwrap();
    let mut down = IDENTITY;
    down[13] = -5.0;
    renderer.set_skin_palette(mesh, &[IDENTITY, down]).unwrap();
    let target = target(&gpu);
    let below = camera_at(Vec3::new(0.0, -3.4, 2.0), Vec3::new(0.0, -3.4, 0.0));
    let items = [DrawItem {
        matrix: Mat4::IDENTITY,
        ..item(mesh, 0.0)
    }];
    renderer
        .render(&gpu, &target, &below, &front_light(), &items, CLEAR)
        .unwrap();
    assert_eq!(
        renderer.last_stats().instances,
        1,
        "the bent mesh is in view"
    );
}

#[test]
fn skin_stats_are_zero_without_skinned_meshes() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    let cube = renderer
        .add_mesh(&gpu, &MeshData::cuboid([0.5; 3]))
        .unwrap();
    let target = target(&gpu);
    renderer
        .render(
            &gpu,
            &target,
            &camera(),
            &front_light(),
            &[item(cube, 0.0)],
            CLEAR,
        )
        .unwrap();
    assert_eq!(renderer.skin_stats(), crate::SkinStats::default());
}

/// Making the pipeline takes a quarter of a second on a software adapter (open-async,
/// 2026-12-20): a scene that opens shows its characters at rest without it.
#[test]
fn meshes_at_rest_make_no_skinning_pipeline() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    let target = target(&gpu);
    let mesh = cylinder(5, 8);
    let ids = [(); 2].map(|()| r.add_mesh(&gpu, &mesh).unwrap());
    let draw = |r: &mut Renderer, id: usize| {
        let light = front_light();
        r.render(&gpu, &target, &camera(), &light, &[item(id, 0.0)], CLEAR)
            .unwrap();
        (r.skins.has_pipeline(), r.skin_stats().meshes)
    };
    assert_eq!(draw(&mut r, ids[0]), (false, 0));
    r.remove_mesh(ids[0]).unwrap();
    assert_eq!(draw(&mut r, ids[1]), (false, 0), "the other one only moved");
    let rest = r.skinned_vertices(&gpu, ids[1]).unwrap();
    let mut palette = [IDENTITY; 2];
    palette[1][12] = 1.0;
    r.set_skin_palette(ids[1], &palette).unwrap();
    assert_eq!(draw(&mut r, ids[1]), (true, 1));
    let bent = r.skinned_vertices(&gpu, ids[1]).unwrap();
    assert!(bent != rest, "from its new place in the palette");
    let expected = cpu_reference(&mesh, &palette);
    let off = bent.iter().zip(&expected).map(|(a, b)| (a - b).abs());
    assert!(off.fold(0.0, f32::max) < 1e-4);
}
