//! What the default look costs on the graphics card, by pass group: a measurement, run by hand
//! (`cargo test -p atlas-scene-render --lib -- --ignored sky_cost --nocapture`).

use atlas_math::{Transform, Vec3};
use atlas_render::{Camera, DrawItem, MeshData, RenderSettings, Renderer};
use atlas_rhi::{TextureFormat, TextureUsage};

use crate::environment::{apply, default_shading};
use crate::environment_tests::gpu;

#[test]
#[ignore = "a measurement, not a check"]
fn sky_cost_of_a_frame() {
    let Some(gpu) = gpu() else { return };
    let s = default_shading();
    let format = TextureFormat::Rgba8UnormSrgb;
    let mut renderer = Renderer::with_settings(&gpu, format, &RenderSettings::default()).unwrap();
    renderer
        .add_mesh(&gpu, &MeshData::cuboid([0.5; 3]))
        .unwrap();
    apply(&mut renderer, Some(&s));
    renderer.set_gpu_timing(&gpu, true).unwrap();
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
    let target = gpu
        .create_texture("target", 1600, 900, format, usage)
        .unwrap();
    let floor = DrawItem {
        mesh: 0,
        matrix: Transform {
            translation: Vec3::new(0.0, -0.5, 0.0),
            scale: Vec3::new(800.0, 1.0, 800.0),
            ..Transform::default()
        }
        .matrix(),
        color: [0.35, 0.42, 0.33, 1.0],
        texture: None,
        material: None,
    };
    let sun = -s.light.direction;
    for (name, dir, items) in [
        ("sky and sun", sun, &[][..]),
        ("ground, no floor", Vec3::new(0.0, -0.2, -1.0), &[][..]),
        ("floor to the fog", Vec3::new(0.0, -0.1, -1.0), &[floor][..]),
    ] {
        let eye = Vec3::new(0.0, 3.0, 0.0);
        let camera = Camera::looking_at(eye, eye + dir, Vec3::Y);
        let mut all: Vec<(String, Vec<f64>)> = Vec::new();
        for frame in 0..320 {
            renderer
                .render(&gpu, &target, &camera, &s.light, items, [0.0; 4])
                .unwrap();
            if frame < 20 {
                continue;
            }
            for (group, ms) in renderer.gpu_timings() {
                match all.iter_mut().find(|(g, _)| g == group) {
                    Some((_, v)) => v.push(*ms),
                    None => all.push((group.clone(), vec![*ms])),
                }
            }
        }
        for (group, mut v) in all {
            v.sort_by(f64::total_cmp);
            println!(
                "{name}: {group}: fastest {:.4} ms, median {:.4} ms",
                v[0],
                v[v.len() / 2]
            );
        }
    }
}
