//! Lights and depth in the viewport: a scene's `Light` entities reach the renderer through
//! `atlas-scene-render` and light the picture, and under reverse-Z the picked entity is the one
//! the picture shows, with the grid and the lines hidden behind it. GPU tests skip with a
//! message when there is no adapter.

use atlas_math::{Mat4, Vec3};
use atlas_render::{LightKind, MeshData};
use atlas_rhi::Gpu;

use super::meshes::ModelPart;
use super::model::items;
use super::pick::pick;
use super::render::{render_offscreen, ViewportRenderer};
use super::state::ViewState;
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::Rig;

fn gpu() -> Option<Gpu> {
    match Gpu::shared_headless() {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

const LIT: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_boxone1\", name: \"Box\", transform: { position: [0.0, 0.5, 0.0] },
      Look: { r: 0.8, g: 0.8, b: 0.8 } },
    { id: \"ent_lamp001\", name: \"Lamp\", transform: { position: [0.0, 2.0, 1.5] },
      Light: { kind: \"point\", color: [1.0, 0.5, 0.25], intensity: 20000000.0, range: 8.0 } },
    { id: \"ent_spot001\", name: \"Spot\", transform: { position: [3.0, 3.0, 0.0] },
      Light: { kind: \"spot\", inner_angle: 10.0, outer_angle: 20.0 } },
  ],
}
";

const BAD: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_lamp001\", name: \"Lamp\", Light: { kind: \"area\" } },
  ],
}
";

#[test]
fn scene_lights_light_the_viewport_through_scene_render() {
    let rig = Rig::with("lights", LIT, (640, 360), Lang::En, ThemeChoice::Dark);
    let view = &rig.studio().shared().view;
    let lights = view.lights();
    assert_eq!(lights.len(), 2, "{lights:?}");
    let lamp = lights[0];
    assert_eq!(lamp.kind, LightKind::Point);
    assert_eq!(lamp.position, Vec3::new(0.0, 2.0, 1.5));
    assert_eq!(
        lamp.color.map(f32::to_bits),
        [1.0_f32, 0.5, 0.25].map(f32::to_bits)
    );
    assert_eq!(lamp.intensity.to_bits(), 20_000_000.0_f32.to_bits());
    // The spot points along its entity's -Z, with the angles in radians.
    let spot = lights[1];
    assert!((spot.direction - Vec3::NEG_Z).length() < 1e-12);
    match spot.kind {
        LightKind::Spot { inner, outer } => {
            assert!((inner - 10.0_f32.to_radians()).abs() < 1e-6);
            assert!((outer - 20.0_f32.to_radians()).abs() < 1e-6);
        }
        LightKind::Point => panic!("a spot"),
    }
    let Some(gpu) = gpu() else { return };
    let size = (96, 64);
    let lit = render_offscreen(&gpu, view, size).unwrap();
    let mut dark = view.clone();
    dark.set_lights(Vec::new());
    let unlit = render_offscreen(&gpu, &dark, size).unwrap();
    let red = |rgba: &[u8]| rgba.chunks_exact(4).map(|p| u32::from(p[0])).sum::<u32>();
    assert!(red(&lit) > red(&unlit) + 1000, "the lamp lights the box");
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_bad_light_is_a_coded_problem_and_draws_nothing() {
    let rig = Rig::with("bad-light", BAD, (640, 360), Lang::En, ThemeChoice::Dark);
    let shared = rig.studio().shared();
    assert!(shared.view.lights().is_empty());
    let reported = shared.diagnostics.iter().any(|d| d.code == "ATL-DRAW-0004");
    assert!(reported, "{:?}", shared.diagnostics);
}

/// A view with a red unit cube at the origin and a blue one 4 m behind it on the view axis.
fn two_cubes() -> ViewState {
    let mut view = ViewState::default();
    for (name, colour) in [
        ("red", [1.0, 0.0, 0.0, 1.0]),
        ("blue", [0.0, 0.0, 1.0, 1.0]),
    ] {
        view.meshes.add_model(
            name,
            vec![ModelPart {
                mesh: MeshData::cuboid([0.5; 3]),
                matrix: Mat4::IDENTITY,
                color: colour,
                texture: None,
                material: None,
            }],
        );
    }
    view.camera_op(|c| {
        c.target = Vec3::ZERO;
        c.distance = 6.0;
        c.pitch = 0.3;
        c.yaw = 0.4;
    });
    let ahead = (view.camera().target - view.camera().eye()).normalize();
    let near = items(&view.meshes, "ent_near", "red", Mat4::IDENTITY);
    let far = items(
        &view.meshes,
        "ent_far",
        "blue",
        Mat4::from_translation(ahead * 4.0),
    );
    view.draw.set_entity("ent_near", near);
    view.draw.set_entity("ent_far", far);
    view
}

#[test]
fn grid_overlay_and_picking_follow_reverse_z() {
    let view = two_cubes();
    let size = (96_u32, 96_u32);
    let (w, h) = (f64::from(size.0), f64::from(size.1));
    let ray = view.camera().ray(w / 2.0, h / 2.0, w, h);
    let hit = pick(&ray, view.draw.items(), &view.meshes).map(|h| h.entity);
    assert_eq!(
        hit.as_deref(),
        Some("ent_near"),
        "the nearer cube is picked"
    );
    let Some(gpu) = gpu() else { return };
    let mut solid = ViewportRenderer::new(&gpu).unwrap().solid_only();
    solid.draw(&gpu, &view, size).unwrap();
    let solid = solid.read(&gpu).unwrap();
    let at = ((size.1 / 2 * size.0 + size.0 / 2) * 4) as usize;
    let centre = &solid[at..at + 4];
    assert!(
        centre[0] > 100 && centre[2] < 60,
        "the picture shows the picked cube: {centre:?}"
    );
    // With the grid, the axes and the horizon on, the cube still hides what is behind it.
    let full = render_offscreen(&gpu, &view, size).unwrap();
    assert_eq!(
        &full[at..at + 4],
        centre,
        "nothing behind the cube is drawn over it"
    );
    assert!(full != solid, "the grid and lines are drawn elsewhere");
    assert!(gpu.take_errors().is_empty());
}
