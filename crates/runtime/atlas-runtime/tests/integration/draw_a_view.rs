//! A whole frame: the application loop gives a view, the renderer draws it, and the picture moves
//! smoothly with the blend between two ticks. Skips without a graphics adapter.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::sync::Arc;

use atlas_core::{AppBuilder, Profile, Result};
use atlas_math::{Transform, Vec3};
use atlas_render::{Camera, DrawItem, Light, MeshData, Renderer};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};
use atlas_runtime::{AppLoop, SimModule, Simulation, Snapshot, SnapshotPipe};

/// A cube that moves two units along x per tick.
struct Cube {
    x: f64,
    ticks: u64,
}

impl Simulation for Cube {
    fn step(&mut self, _: f64) -> Result<()> {
        self.x += 2.0;
        self.ticks += 1;
        Ok(())
    }

    fn extract(&self) -> Snapshot {
        let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 12.0), Vec3::ZERO, Vec3::Y);
        let light = Light {
            direction: Vec3::new(0.0, 0.0, -1.0),
            ambient: 0.3,
        };
        let mut s = Snapshot::new(self.ticks, camera, light, [0.0, 0.0, 0.0, 1.0]);
        s.push(
            1,
            DrawItem {
                mesh: 0,
                matrix: Transform {
                    translation: Vec3::new(self.x - 4.0, 0.0, 0.0),
                    ..Transform::default()
                }
                .matrix(),
                color: [1.0; 4],
                texture: None,
                material: None,
            },
        );
        s
    }
}

const SIZE: u32 = 96;

fn centre_of_light(gpu: &Gpu, renderer: &mut Renderer, snapshot: &Snapshot) -> f64 {
    let target = gpu
        .create_texture(
            "target",
            SIZE,
            SIZE,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    renderer
        .render(
            gpu,
            &target,
            &snapshot.camera,
            &snapshot.light,
            &snapshot.draw_items(),
            snapshot.clear,
        )
        .unwrap();
    let data = gpu.read_texture(&target).unwrap();
    let (mut sum, mut count) = (0.0, 0.0);
    for y in 0..SIZE {
        for x in 0..SIZE {
            if data[((y * SIZE + x) * 4) as usize] > 20 {
                sum += f64::from(x);
                count += 1.0;
            }
        }
    }
    assert!(count > 0.0, "the cube is on screen");
    sum / count
}

#[test]
fn the_picture_moves_with_the_blend_between_two_ticks() {
    let Ok(gpu) = Gpu::shared_headless() else {
        eprintln!("skipping: no graphics adapter");
        return;
    };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    renderer
        .add_mesh(&gpu, &MeshData::cuboid([1.0; 3]))
        .unwrap();

    let pipe = Arc::new(SnapshotPipe::new());
    let app = AppBuilder::new()
        .profile(Profile::Full)
        .fixed_rate(8)
        .add_module(SimModule::new(
            "cube",
            Cube { x: 0.0, ticks: 0 },
            Arc::clone(&pipe),
        ))
        .build()
        .unwrap();
    let mut frames = AppLoop::new(app, pipe);

    // Two ticks run (x = 2 then 4), 0.0625 s remain: the picture is half way from 2 to 4 -> x = 3.
    let _ = frames.frame(0.0).unwrap();
    let a = frames.frame(0.3125).unwrap();
    assert_eq!(a.ticks, 2);
    // A frame with no tick due moves the picture on, towards the newest tick.
    let b = frames.frame(0.03125).unwrap();
    assert_eq!(b.ticks, 0);
    assert!(b.alpha > a.alpha);
    let (first, second) = (
        centre_of_light(&gpu, &mut renderer, &a.snapshot),
        centre_of_light(&gpu, &mut renderer, &b.snapshot),
    );
    assert!(
        second > first + 0.5,
        "the cube moved right between the two frames: {first} then {second}"
    );
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
}
