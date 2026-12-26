//! The 3D pass with user content the device refuses: a texture or mesh that cannot be uploaded
//! becomes a marker and a reported problem, never an error that closes the Studio. GPU tests
//! skip with a message when there is no adapter.

use atlas_render::MeshData;
use atlas_rhi::Gpu;

use super::camera::ShadingMode;
use super::meshes::{ModelPart, TextureData};
use super::model::items;
use super::render::{
    pass_light, problem_lines, render_offscreen, render_offscreen_reporting, ViewportRenderer,
};
use super::state::ViewState;

fn gpu() -> Option<Gpu> {
    match Gpu::shared_headless() {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

/// A view with one entity showing model `name`: one box part, with `texture` when given.
fn view_with(name: &str, mesh: MeshData, texture: Option<TextureData>) -> ViewState {
    let mut view = ViewState::default();
    let texture_name = texture.map(|t| {
        let key = format!("{name}/picture");
        view.meshes.add_texture(&key, t);
        key
    });
    view.meshes.add_model(
        name,
        vec![ModelPart {
            mesh,
            matrix: atlas_math::Mat4::IDENTITY,
            color: [1.0; 4],
            texture: texture_name,
            material: None,
        }],
    );
    let placed = items(&view.meshes, "ent_user", name, atlas_math::Mat4::IDENTITY);
    view.draw.set_entity("ent_user", placed);
    let bounds = view.bounds().unwrap();
    view.camera_op(|c| c.frame(&bounds, 1.0));
    view
}

fn picture(width: u32, height: u32) -> TextureData {
    TextureData {
        width,
        height,
        rgba: vec![200; (width * height * 4) as usize],
        srgb: true,
        sampler: atlas_render::SamplerDesc::default(),
    }
}

/// A picture whose pixels are one byte short: the renderer refuses it (`ATL-RENDER-0012`).
fn broken_picture() -> TextureData {
    let mut t = picture(2, 2);
    t.rgba.pop();
    t
}

/// Whether a lit grey (the marker) shows: nearly neutral and bright, where the sky of the
/// preview look is blue and the ground below the horizon is dark.
fn shows_marker(rgba: &[u8]) -> bool {
    rgba.chunks_exact(4).any(|p| {
        let (low, high) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
        high - low <= 20 && low > 120 && high < 235
    })
}

#[test]
fn failed_texture_upload_becomes_marker_and_problem_not_exit() {
    let Some(gpu) = gpu() else { return };
    let mut view = view_with("wide", MeshData::cuboid([0.5; 3]), Some(broken_picture()));
    let mut r = ViewportRenderer::new(&gpu).unwrap().solid_only();
    assert!(r.draw(&gpu, &view, (96, 64)).unwrap(), "drawn, not refused");
    let problems = r.take_problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].0, "ent_user");
    assert!(problems[0].1.to_string().contains("ATL-RENDER-0012"));
    // The marker only: there is no ground slab.
    assert_eq!(r.renderer_mut().last_stats().instances, 1);
    assert!(shows_marker(&r.read(&gpu).unwrap()));
    // The next pass draws the marker again without a second report.
    view.touch();
    assert!(r.draw(&gpu, &view, (96, 64)).unwrap());
    assert!(r.take_problems().is_empty(), "reported once");
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn failed_mesh_upload_becomes_marker_and_problem_not_exit() {
    let Some(gpu) = gpu() else { return };
    let mut broken = MeshData::cuboid([0.5; 3]);
    broken.indices[2] = 999;
    let view = view_with("broken", broken, None);
    let mut r = ViewportRenderer::new(&gpu).unwrap().solid_only();
    assert!(r.draw(&gpu, &view, (96, 64)).unwrap());
    let problems = r.take_problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].0, "ent_user");
    assert!(problems[0].1.to_string().contains("ATL-RENDER-0001"));
    assert_eq!(r.renderer_mut().last_stats().instances, 1);
    assert!(shows_marker(&r.read(&gpu).unwrap()));
}

#[test]
fn oversize_texture_9000x8_screenshot_does_not_exit() {
    let Some(gpu) = gpu() else { return };
    let view = view_with("strip", MeshData::cuboid([0.5; 3]), Some(picture(9000, 8)));
    // The path of `atlas-studio --screenshot`.
    let rgba = render_offscreen(&gpu, &view, (96, 64)).unwrap();
    assert_eq!(rgba.len(), 96 * 64 * 4);
    // Within the device limit or over it, the texture draws (over it, from a smaller mip).
    let mut r = ViewportRenderer::new(&gpu).unwrap();
    assert!(r.draw(&gpu, &view, (96, 64)).unwrap());
    assert!(r.take_problems().is_empty());
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_texture_over_the_device_limit_draws_smaller_not_as_a_marker() {
    let Some(gpu) = gpu() else { return };
    let side = gpu.max_texture_side() + 1;
    let view = view_with("wide", MeshData::cuboid([0.5; 3]), Some(picture(side, 1)));
    let mut r = ViewportRenderer::new(&gpu).unwrap().solid_only();
    assert!(r.draw(&gpu, &view, (96, 64)).unwrap());
    assert!(
        r.take_problems().is_empty(),
        "uploaded from the first mip that fits"
    );
    assert_eq!(
        r.renderer_mut().last_stats().instances,
        1,
        "the model, no marker"
    );
    assert!(gpu.take_errors().is_empty());
}

/// A view with a unit cube of `colour` at height `y`, seen from the side and a little above.
fn cube_at(y: f64) -> ViewState {
    let mut view = ViewState::default();
    view.meshes.add_model(
        "cube",
        vec![ModelPart {
            mesh: MeshData::cuboid([1.0; 3]),
            matrix: atlas_math::Mat4::IDENTITY,
            color: [0.8, 0.8, 0.8, 1.0],
            texture: None,
            material: None,
        }],
    );
    let placed = items(
        &view.meshes,
        "ent_cube",
        "cube",
        atlas_math::Mat4::from_translation(atlas_math::Vec3::new(0.0, y, 0.0)),
    );
    view.draw.set_entity("ent_cube", placed);
    view.camera_op(|c| {
        c.target = atlas_math::Vec3::new(0.0, y, 0.0);
        c.distance = 6.0;
        c.pitch = 0.25;
        c.yaw = 0.6;
    });
    view
}

fn lit_at(rgba: &[u8], size: (u32, u32), x: u32, y: u32) -> bool {
    let at = ((y * size.0 + x) * 4) as usize;
    rgba[at] > 70 && rgba[at + 1] > 70 && rgba[at + 2] > 70
}

#[test]
fn ground_is_not_opaque_object_below_is_visible() {
    let Some(gpu) = gpu() else { return };
    let size = (96, 96);
    let view = cube_at(-1.0);
    let mut r = ViewportRenderer::new(&gpu).unwrap().solid_only();
    assert!(r.draw(&gpu, &view, size).unwrap());
    // Only the cube is drawn: there is no slab for it to hide behind or inside.
    assert_eq!(r.renderer_mut().last_stats().instances, 1);
    let rgba = r.read(&gpu).unwrap();
    assert!(
        lit_at(&rgba, size, size.0 / 2, size.1 / 2),
        "the cube below y = 0 shows"
    );
    // With the grid pass on, it still shows under the grid.
    let mut full = ViewportRenderer::new(&gpu).unwrap();
    assert!(full.draw(&gpu, &view, size).unwrap());
    let rgba = full.read(&gpu).unwrap();
    assert!(lit_at(&rgba, size, size.0 / 2, size.1 / 2));
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn object_at_y0_shows_both_halves_under_grid() {
    let Some(gpu) = gpu() else { return };
    let size = (96, 96);
    let view = cube_at(0.0);
    let mut r = ViewportRenderer::new(&gpu).unwrap();
    assert!(r.draw(&gpu, &view, size).unwrap());
    let rgba = r.read(&gpu).unwrap();
    // The cube spans y = -1 to 1 and the camera looks at its centre: a column through the
    // middle is lit above and below the ground plane.
    let (x, mid) = (size.0 / 2, size.1 / 2);
    assert!(lit_at(&rgba, size, x, mid - 12), "the half above the plane");
    assert!(lit_at(&rgba, size, x, mid + 12), "the half below the plane");
    assert!(gpu.take_errors().is_empty());
}

/// The share of the bright pixels (the cube's) that are within 2 of `value` in every channel.
fn share_at(rgba: &[u8], value: u8) -> f64 {
    let bright: Vec<&[u8]> = rgba.chunks_exact(4).filter(|p| p[0] > 150).collect();
    let at = bright
        .iter()
        .filter(|p| p[..3].iter().all(|c| c.abs_diff(value) <= 2))
        .count();
    at as f64 / bright.len().max(1) as f64
}

#[test]
fn unlit_shading_draws_base_colour_only() {
    let mut view = cube_at(0.0);
    // Lit: the scene's look, its sun and its lights.
    let lit = pass_light(&view);
    assert_eq!(lit.shading, Some(view.shading()));
    assert_eq!(lit.light, view.shading().light);
    assert!(lit.local);
    let generation = view.generation();
    view.camera_op(|c| c.shading = ShadingMode::Unlit);
    assert!(view.generation() > generation, "the picture is redrawn");
    // Unlit: no look, no sun, no local light; the whole colour is ambient.
    let flat = pass_light(&view);
    assert_eq!(flat.shading, None);
    assert!((flat.light.ambient - 1.0).abs() < f32::EPSILON);
    assert!(!flat.local);
    let Some(gpu) = gpu() else { return };
    let size = (96, 96);
    let mut r = ViewportRenderer::new(&gpu).unwrap().solid_only();
    assert!(r.draw(&gpu, &view, size).unwrap());
    // The base colour 0.8 is 231 in sRGB: every face of the cube shows it, lit by nothing.
    let unlit = share_at(&r.read(&gpu).unwrap(), 231);
    assert!(unlit > 0.9, "{unlit}");
    view.camera_op(|c| c.shading = ShadingMode::Lit);
    assert!(r.draw(&gpu, &view, size).unwrap());
    let shaded = share_at(&r.read(&gpu).unwrap(), 231);
    assert!(shaded < 0.5, "the lit faces differ: {shaded}");
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn the_grid_toggle_leaves_the_grid_out_of_the_pass() {
    let Some(gpu) = gpu() else { return };
    let size = (96, 96);
    let mut view = cube_at(2.0);
    view.camera_op(|c| c.pitch = 0.6);
    let mut r = ViewportRenderer::new(&gpu).unwrap();
    assert!(r.draw(&gpu, &view, size).unwrap());
    let with = r.read(&gpu).unwrap();
    view.camera_op(|c| c.grid = false);
    assert!(r.draw(&gpu, &view, size).unwrap());
    let without = r.read(&gpu).unwrap();
    // The ground under the raised cube shows the grid's lines only with the grid on.
    let lower = |rgba: &[u8]| rgba[rgba.len() * 3 / 4..].to_vec();
    assert_ne!(lower(&with), lower(&without), "the grid is drawn when on");
    view.camera_op(|c| c.grid = true);
    assert!(r.draw(&gpu, &view, size).unwrap());
    assert_eq!(r.read(&gpu).unwrap(), with, "and comes back the same");
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn screenshot_reports_a_gpu_error_in_console() {
    let Some(gpu) = gpu() else { return };
    let buffer = gpu.create_buffer_with("probe", atlas_rhi::BufferUsage::UNIFORM, &[0; 16]);
    gpu.write_buffer(&buffer, 2, &[1, 2, 3, 4]);
    let view = view_with("plain", MeshData::cuboid([0.5; 3]), None);
    let (_, problems) = render_offscreen_reporting(&gpu, &view, (96, 64)).unwrap();
    let lines = problem_lines(&problems);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("ATL-RHI-0005: "), "{lines:?}");
}

#[test]
fn screenshot_reports_refused_upload_in_console() {
    let Some(gpu) = gpu() else { return };
    let view = view_with("wide", MeshData::cuboid([0.5; 3]), Some(broken_picture()));
    let (rgba, problems) = render_offscreen_reporting(&gpu, &view, (96, 64)).unwrap();
    assert_eq!(rgba.len(), 96 * 64 * 4);
    let lines = problem_lines(&problems);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("ent_user") && lines[0].contains("ATL-RENDER-0012"),
        "{lines:?}"
    );
}
