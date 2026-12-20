//! Skinning on the CPU against the GPU (AN-5 of the animation design): 1, 10 and 100 characters
//! of 60 bones and 5 000 vertices each, every palette changed every frame, one frame drawn and
//! waited for (the picture read back, a 64 by 64 target). `frame_static` is the same frame with
//! no palette changed, so the cost of skinning is a row minus it. The faster path is the
//! renderer's default (`SkinPath`); the numbers are in `docs/limitations/targets.md`. Run with
//! `cargo bench -p atlas-render --bench skin`; `ATLAS_TEST_GPU=software` measures the software
//! adapter.

use std::f32::consts::PI;

use atlas_math::{Mat4, Vec3};
use atlas_render::{AlphaMode, Camera, DrawItem, Light, MeshData, Renderer, SkinPath, VertexSkin};
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};

const CHARACTERS: [usize; 3] = [1, 10, 100];
const BONES: usize = 60;
const RINGS: usize = 50;
const SLICES: usize = 100;
const SIDE: u32 = 64;

fn main() {
    divan::main();
}

/// A column of `RINGS` rings of `SLICES` vertices (5 000), `BONES` metres tall, each vertex
/// shared by the two bones around its height.
#[expect(
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    reason = "small counts; the corners of a quad are a and b"
)]
fn character() -> MeshData {
    let mut mesh = MeshData::cuboid([0.5; 3]);
    mesh.positions.clear();
    mesh.normals.clear();
    mesh.uvs.clear();
    mesh.tangents.clear();
    mesh.indices.clear();
    let mut skin = VertexSkin::default();
    for ring in 0..RINGS {
        let y = (BONES - 1) as f32 * ring as f32 / (RINGS - 1) as f32;
        let bone = (y.floor() as usize).min(BONES - 2);
        let t = y - bone as f32;
        for slice in 0..SLICES {
            let (s, c) = (2.0 * PI * slice as f32 / SLICES as f32).sin_cos();
            mesh.positions.push([0.5 * c, y, 0.5 * s]);
            mesh.normals.push([c, 0.0, s]);
            mesh.uvs.push([0.0, 0.0]);
            mesh.tangents.push([-s, 0.0, c, 1.0]);
            let b = u16::try_from(bone).unwrap_or(0);
            skin.joints.push([b, b + 1, 0, 0]);
            skin.weights.push([1.0 - t, t, 0.0, 0.0]);
        }
    }
    let slices = u32::try_from(SLICES).unwrap_or(0);
    for ring in 0..u32::try_from(RINGS - 1).unwrap_or(0) {
        for slice in 0..slices {
            let a = ring * slices + slice;
            let b = ring * slices + (slice + 1) % slices;
            mesh.indices
                .extend([a, a + slices, b, b, a + slices, b + slices]);
        }
    }
    mesh.alpha = AlphaMode::Opaque;
    mesh.skin = Some(skin);
    mesh
}

/// Bone `b` turned by `angle * b / BONES` about +Z around the point (0, b, 0).
#[expect(clippy::cast_precision_loss, reason = "small counts")]
fn palette(angle: f32) -> Vec<[f32; 16]> {
    (0..BONES)
        .map(|b| {
            let (s, c) = (angle * b as f32 / BONES as f32).sin_cos();
            let y = b as f32;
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
                s * y,
                y - c * y,
                0.0,
                1.0,
            ]
        })
        .collect()
}

struct Scene {
    gpu: Gpu,
    renderer: Renderer,
    target: Texture,
    meshes: Vec<usize>,
    items: Vec<DrawItem>,
    camera: Camera,
    light: Light,
}

fn scene(count: usize, path: SkinPath) -> Option<Scene> {
    let software = std::env::var("ATLAS_TEST_GPU").is_ok_and(|v| v == "software");
    let gpu = if software {
        Gpu::headless_software()
    } else {
        Gpu::headless()
    };
    let gpu = match gpu {
        Ok(gpu) => gpu,
        Err(error) => {
            eprintln!("skipping the skin bench: {error}");
            return None;
        }
    };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).ok()?;
    renderer.set_skinning(path);
    let mesh = character();
    let meshes: Vec<usize> = (0..count)
        .filter_map(|_| renderer.add_mesh(&gpu, &mesh).ok())
        .collect();
    #[expect(clippy::cast_precision_loss, reason = "small counts")]
    let items = meshes
        .iter()
        .enumerate()
        .map(|(i, m)| DrawItem {
            mesh: *m,
            matrix: Mat4::from_translation(Vec3::new(
                (i % 10) as f64 * 2.0,
                0.0,
                (i / 10) as f64 * 2.0,
            )),
            color: [1.0; 4],
            texture: None,
            material: None,
        })
        .collect();
    let target = gpu
        .create_texture(
            "bench",
            SIDE,
            SIDE,
            TextureFormat::Rgba8UnormSrgb,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .ok()?;
    Some(Scene {
        gpu,
        renderer,
        target,
        meshes,
        items,
        camera: Camera::looking_at(
            Vec3::new(10.0, 30.0, 120.0),
            Vec3::new(10.0, 30.0, 0.0),
            Vec3::Y,
        ),
        light: Light {
            direction: Vec3::new(-0.3, -1.0, -0.2),
            ambient: 0.2,
        },
    })
}

impl Scene {
    /// One frame drawn and waited for; with `pose`, every palette is set first.
    fn frame(&mut self, pose: Option<f32>) {
        if let Some(angle) = pose {
            let palette = palette(angle);
            for mesh in &self.meshes {
                let _ = self.renderer.set_skin_palette(*mesh, &palette);
            }
        }
        let drawn = self.renderer.render(
            &self.gpu,
            &self.target,
            &self.camera,
            &self.light,
            &self.items,
            [0.0, 0.0, 0.0, 1.0],
        );
        let pixels = self.gpu.read_texture(&self.target);
        divan::black_box_drop((drawn.is_ok(), pixels.map(|p| p.len())));
    }
}

fn run(bencher: divan::Bencher<'_, '_>, count: usize, path: SkinPath, moving: bool) {
    let Some(mut scene) = scene(count, path) else {
        return;
    };
    let mut angle = 0.0_f32;
    bencher.bench_local(|| {
        angle = (angle + 0.01) % 1.0;
        scene.frame(moving.then_some(angle));
    });
}

#[divan::bench(args = CHARACTERS, sample_count = 20)]
fn skin_cpu(bencher: divan::Bencher<'_, '_>, count: usize) {
    run(bencher, count, SkinPath::Cpu, true);
}

#[divan::bench(args = CHARACTERS, sample_count = 20)]
fn skin_gpu(bencher: divan::Bencher<'_, '_>, count: usize) {
    run(bencher, count, SkinPath::Gpu, true);
}

#[divan::bench(args = CHARACTERS, sample_count = 20)]
fn frame_static(bencher: divan::Bencher<'_, '_>, count: usize) {
    run(bencher, count, SkinPath::Gpu, false);
}
