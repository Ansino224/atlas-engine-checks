//! The viewport panel in the Studio, driven by platform events: a click selects and the
//! hierarchy and inspector follow, a hierarchy selection is outlined, the camera drags, wheel and
//! keys, the dirty flag, the CPU golden around a stand-in picture, and the GPU pass (skipped
//! with a message when the machine has no graphics adapter).

#![expect(
    clippy::float_cmp,
    reason = "the expected values are exact by construction"
)]

use atlas_math::Vec3;
use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_ui::layout::Rect;

use super::bridge_tests::SCENE;
use super::camera::{
    Projection, ShadingMode, ViewportCamera, DOLLY_PER_LINE, HOME_PITCH, HOME_YAW, ORBIT_PER_PX,
};
use super::overlay::{AXES, BAR, GRID, PROJECTION, SHADING};
use super::panel::{view_node, ID};
use super::state::needs_draw;
use crate::panels::{hierarchy, inspector};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{key, Rig, CTRL, SHIFT};

fn rig(test: &str) -> Rig {
    Rig::with(test, SCENE, (1280, 720), Lang::En, ThemeChoice::Dark)
}

pub(super) fn view_rect(r: &Rig) -> Rect {
    let content = r.panel(ID).expect("viewport shown");
    let node = view_node(r.tree(), content).expect("view node");
    r.tree().layout_abs_rect(node).expect("laid out")
}

pub(super) fn camera(r: &Rig) -> ViewportCamera {
    *r.studio().shared().view.camera()
}

/// Where a world point appears in the view, in logical pixels of the surface.
#[expect(clippy::many_single_char_names, reason = "projection maths")]
fn screen(r: &Rig, p: Vec3) -> (f64, f64) {
    let rect = view_rect(r);
    let c = camera(r);
    let (right, up, forward) = c.axes();
    let v = p - c.eye();
    let z = v.dot(forward);
    let t = (c.fov_y / 2.0).tan();
    let aspect = f64::from(rect.w) / f64::from(rect.h);
    let nx = v.dot(right) / (z * t * aspect);
    let ny = v.dot(up) / (z * t);
    (
        f64::from(rect.x) + f64::from(rect.w) * (nx + 1.0) * 0.5,
        f64::from(rect.y) + (1.0 - ny) / 2.0 * f64::from(rect.h),
    )
}

pub(super) fn mouse(button: MouseButton, pressed: bool) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button,
        state: if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
    }
}

pub(super) fn at(x: f64, y: f64) -> PlatformEvent {
    PlatformEvent::MouseMove { x, y }
}

fn click_at(r: &mut Rig, (x, y): (f64, f64), held: &[PKey]) {
    let mut ev = vec![at(x, y)];
    ev.extend(held.iter().map(|k| key(*k, true)));
    ev.push(mouse(MouseButton::Left, true));
    ev.push(mouse(MouseButton::Left, false));
    ev.extend(held.iter().map(|k| key(*k, false)));
    r.events(&ev);
}

/// A drag with `button` from the middle of the view by `dx`, `dy`, keys held around it.
fn drag(r: &mut Rig, button: MouseButton, dx: f64, dy: f64, held: &[PKey]) {
    let rect = view_rect(r);
    let (x, y) = (
        f64::from(rect.x + rect.w / 2.0),
        f64::from(rect.y + rect.h / 2.0),
    );
    let mut ev: Vec<PlatformEvent> = held.iter().map(|k| key(*k, true)).collect();
    ev.extend([at(x, y), mouse(button, true)]);
    r.events(&ev);
    r.events(&[at(x + dx, y + dy)]);
    let mut ev = vec![mouse(button, false)];
    ev.extend(held.iter().map(|k| key(*k, false)));
    r.events(&ev);
}

fn centre(r: &Rig) -> (f64, f64) {
    let rect = view_rect(r);
    (
        f64::from(rect.x + rect.w / 2.0),
        f64::from(rect.y + rect.h / 2.0),
    )
}

#[test]
fn the_viewport_shows_every_entity_and_frames_the_scene() {
    let r = rig("vp-shows");
    let view = &r.studio().shared().view;
    assert_eq!(view.draw.len(), 4);
    let bounds = view.content_bounds().unwrap();
    let c = camera(&r);
    assert_eq!(c.target, bounds.center());
    assert_eq!((c.yaw, c.pitch), (HOME_YAW, HOME_PITCH));
    let rect = view_rect(&r);
    assert!(rect.w > 400.0 && rect.h > 300.0, "{rect:?}");
    assert!(r.studio().viewport_rect(r.tree()).is_some());
}

#[test]
fn a_click_selects_the_entity_and_the_hierarchy_and_inspector_follow() {
    let mut r = rig("vp-click");
    let p = screen(&r, Vec3::new(2.0, 1.0, 0.0));
    click_at(&mut r, p, &[]);
    assert_eq!(r.selected(), ["ent_sphere"]);
    let i = r.panel(inspector::ID).unwrap();
    assert!(r.under(i, &[inspector::GRID, "f:Look.shape"]).is_some());
    let row = r.row("ent_sphere");
    let flags = r.tree().flags(row).unwrap();
    assert!(flags.contains(atlas_ui_style::component::StateFlags::SELECTED));
    assert_eq!(r.studio().shared().view.selected(), ["ent_sphere"]);
}

#[test]
fn ctrl_toggles_shift_adds_and_empty_space_clears() {
    let mut r = rig("vp-modifiers");
    let sphere = screen(&r, Vec3::new(2.0, 1.0, 0.0));
    let crate_ = screen(&r, Vec3::new(-2.0, 0.5, 1.0));
    click_at(&mut r, sphere, &[]);
    click_at(&mut r, crate_, &[SHIFT]);
    assert_eq!(r.selected(), ["ent_sphere", "ent_crate"]);
    // The gizmo stands on the last one selected; the middle of its entity still selects.
    click_at(&mut r, crate_, &[CTRL]);
    assert_eq!(r.selected(), ["ent_sphere"]);
    let rect = view_rect(&r);
    let sky = (f64::from(rect.x + 4.0), f64::from(rect.y + 4.0));
    click_at(&mut r, sky, &[CTRL]);
    assert_eq!(r.selected(), ["ent_sphere"]);
    click_at(&mut r, sky, &[]);
    assert!(r.selected().is_empty());
}

#[test]
fn a_hierarchy_selection_is_outlined_in_the_viewport() {
    let mut r = rig("vp-outline");
    let before = r.studio().shared().view.generation();
    r.click_row("ent_crate", &[]);
    let view = &r.studio().shared().view;
    assert_eq!(view.selected(), ["ent_crate"]);
    assert!(view.generation() > before);
    let row = r.row("ent_crate");
    assert!(r
        .tree()
        .flags(row)
        .unwrap()
        .contains(atlas_ui_style::component::StateFlags::SELECTED));
    let _ = hierarchy::ID;
}

#[test]
fn middle_drag_orbits_and_with_shift_pans() {
    let mut r = rig("vp-orbit");
    let start = camera(&r);
    let generation = r.studio().shared().view.generation();
    drag(&mut r, MouseButton::Middle, 100.0, 0.0, &[]);
    let c = camera(&r);
    assert!(
        r.studio().shared().view.generation() > generation,
        "a camera move dirties the picture"
    );
    assert!((c.yaw - (start.yaw - 100.0 * ORBIT_PER_PX)).abs() < 1e-12);
    assert!(r.selected().is_empty(), "a drag selects nothing");
    drag(&mut r, MouseButton::Middle, 0.0, 30.0, &[SHIFT]);
    let panned = camera(&r);
    assert_ne!(panned.target, c.target);
    assert_eq!((panned.yaw, panned.distance), (c.yaw, c.distance));
}

#[test]
fn alt_left_drag_orbits() {
    let mut r = rig("vp-alt");
    let start = camera(&r);
    drag(&mut r, MouseButton::Left, 50.0, 0.0, &[PKey::Alt]);
    assert!((camera(&r).yaw - (start.yaw - 50.0 * ORBIT_PER_PX)).abs() < 1e-12);
    assert!(r.selected().is_empty());
}

#[test]
fn the_wheel_dollies_toward_the_target() {
    let mut r = rig("vp-wheel");
    let start = camera(&r);
    let (x, y) = centre(&r);
    r.events(&[at(x, y), PlatformEvent::Scroll { dx: 0.0, dy: 1.0 }]);
    assert!((camera(&r).distance - start.distance * DOLLY_PER_LINE).abs() < 1e-9);
}

#[test]
fn keys_frame_the_selection_and_reset_the_view() {
    let mut r = rig("vp-keys");
    let sphere = screen(&r, Vec3::new(2.0, 1.0, 0.0));
    click_at(&mut r, sphere, &[]);
    r.key(PKey::Char('F'), &[]);
    let c = camera(&r);
    assert!((c.target - Vec3::new(2.0, 1.0, 0.0)).abs().max_element() < 1e-9);
    // the unit sphere: radius sqrt(0.75), 60 degrees, margin 1.1
    assert!((c.distance - 0.75_f64.sqrt() / 0.5 * 1.1).abs() < 1e-9);
    r.key(PKey::Home, &[]);
    let home = camera(&r);
    assert_eq!((home.yaw, home.pitch), (HOME_YAW, HOME_PITCH));
    let bounds = r.studio().shared().view.content_bounds().unwrap();
    assert_eq!(home.target, bounds.center());
    // Without the right button W does not fly.
    r.key(PKey::Char('W'), &[]);
    assert_eq!(camera(&r).target, home.target);
}

#[test]
fn an_idle_frame_leaves_the_picture_clean_and_an_edit_dirties_it() {
    let mut r = rig("vp-dirty");
    let g = r.studio().shared().view.generation();
    let drawn = Some((g, 800, 500));
    for _ in 0..5 {
        r.s.frame(&[], crate::studio_support::FRAME);
    }
    assert_eq!(r.studio().shared().view.generation(), g);
    assert!(!needs_draw(drawn, g, (800, 500)));
    assert!(needs_draw(drawn, g, (801, 500)), "a resize draws");
    assert!(!needs_draw(None, g, (0, 500)), "an empty view never draws");
    let args = crate::project::obj(&[
        ("id", crate::project::text("ent_sphere")),
        ("path", crate::project::text("Look.r")),
        ("value", atlas_reflect::Value::Float(0.25)),
    ]);
    r.s.app_mut()
        .shared_mut()
        .project
        .as_mut()
        .unwrap()
        .run("scene.entity.set", args)
        .unwrap();
    r.s.frame(&[], crate::studio_support::FRAME);
    let g2 = r.studio().shared().view.generation();
    assert!(g2 > g);
    assert!(needs_draw(drawn, g2, (800, 500)));
    assert_eq!(
        r.studio().shared().view.draw.of("ent_sphere")[0].color[0],
        0.25
    );
}

#[test]
fn the_interface_around_a_stand_in_picture_matches_its_golden() {
    let r = rig("vp-golden");
    let png = crate::cli::picture(&r.s, Some(super::composite::fake_view)).unwrap();
    crate::tests::golden("studio_viewport_fake_en_dark", &png);
}

/// The stats plate over the picture, if declared.
fn stats_plate(r: &Rig) -> Option<atlas_ui::UiNode> {
    let view = view_node(r.tree(), r.panel(ID)?)?;
    r.under(view, &[super::overlay::STATS])
}

/// The text of the plate's row cell `name`.
fn stats_text(r: &Rig, name: &str) -> Option<String> {
    let tree = r.tree();
    let mut stack = vec![stats_plate(r)?];
    while let Some(n) = stack.pop() {
        if tree.local_key(n) == Some(atlas_ui::LocalKey::named(name)) {
            return tree.text(n).map(str::to_owned);
        }
        stack.extend(tree.children(n));
    }
    None
}

/// The numbers a window would give: 60 frames a second, 16.4 ms, 412 draws of 900 instances
/// and 1 234 567 triangles.
fn feed_stats(r: &mut Rig) {
    let shared = r.s.app_mut().shared_mut();
    *shared.frame = Some(crate::chrome::FrameRate { fps: 60, ms: 16.4 });
    *shared.scene_stats = Some(atlas_render::FrameStats {
        draw_calls: 412,
        instances: 900,
        line_vertices: 0,
        triangles: 1_234_567,
    });
}

/// Runs the stats command as the View menu does; a queued command runs with the next input, a
/// move over the empty console under the picture (nothing of the scene hovered).
fn toggle_stats(r: &mut Rig) {
    let none = atlas_reflect::Value::Struct(Vec::new());
    let shared = r.s.app_mut().shared_mut();
    shared.run(super::overlay::VIEW_STATS, none).unwrap();
    let pic = view_rect(r);
    r.events(&[at(
        f64::from(pic.x + 20.0),
        f64::from(pic.y + pic.h + 120.0),
    )]);
    r.settle();
}

const ROWS: [&str; 5] = ["fps", "ms", "draws", "instances", "triangles"];

#[test]
fn stats_off_declares_no_plate() {
    let mut r = rig("pd1-off");
    feed_stats(&mut r);
    r.settle();
    assert_eq!(stats_plate(&r), None, "off by default");
    toggle_stats(&mut r);
    assert!(stats_plate(&r).is_some());
    toggle_stats(&mut r);
    assert_eq!(stats_plate(&r), None, "off again");
}

#[test]
fn scene_stats_plate_shows_draws_and_triangles() {
    let mut r = rig("pd1-plate");
    feed_stats(&mut r);
    toggle_stats(&mut r);
    let shown: Vec<Option<String>> = ROWS.iter().map(|n| stats_text(&r, n)).collect();
    // Each number in the room of its widest value, right-aligned (owner bug 2026-12-05).
    let want = [
        " 60 fps",
        " 16.4 ms",
        "draws   412",
        "inst    900",
        "tri   1.2M",
    ];
    assert_eq!(shown, want.map(|t| Some(t.to_owned())));
    // The plate sits at the top right under the axis gizmo, aligned with it.
    let plate = r.tree().layout_abs_rect(stats_plate(&r).unwrap()).unwrap();
    let view = view_node(r.tree(), r.panel(ID).unwrap()).unwrap();
    let gizmo = r.under(view, &[AXES]).unwrap();
    let g = r.tree().layout_abs_rect(gizmo).unwrap();
    assert!(plate.y >= g.y + g.h, "{plate:?} under {g:?}");
    assert!(
        (plate.x + plate.w - (g.x + g.w)).abs() < 0.5,
        "{plate:?} {g:?}"
    );
    // Without a window there are no numbers: dashes, never a made-up value.
    let shared = r.s.app_mut().shared_mut();
    *shared.frame = None;
    *shared.scene_stats = None;
    r.settle();
    for name in ROWS {
        let text = stats_text(&r, name).unwrap();
        assert!(text.contains('-') && !text.contains('0'), "{name}: {text}");
    }
}

#[test]
fn stats_plate_keeps_its_size_while_the_numbers_change() {
    // Owner bug 2026-12-05: the readouts moved with every frame because each cell was as wide as
    // its digits. Every number keeps the room of its widest value, right-aligned.
    let mut r = rig("pd1-steady");
    feed_stats(&mut r);
    toggle_stats(&mut r);
    let mut seen = Vec::new();
    for (fps, ms, draws, instances, triangles) in
        [(9, 111.1, 7, 8, 950), (144, 6.9, 412, 900, 1_234_567)]
    {
        let shared = r.s.app_mut().shared_mut();
        *shared.frame = Some(crate::chrome::FrameRate { fps, ms });
        *shared.scene_stats = Some(atlas_render::FrameStats {
            draw_calls: draws,
            instances,
            line_vertices: 0,
            triangles,
        });
        shared.changed = true;
        r.settle();
        let tree = r.tree();
        let plate = tree.layout_abs_rect(stats_plate(&r).unwrap()).unwrap();
        let mut cells = vec![plate];
        let mut stack = vec![stats_plate(&r).unwrap()];
        while let Some(n) = stack.pop() {
            for name in ROWS {
                if tree.local_key(n) == Some(atlas_ui::LocalKey::named(name)) {
                    cells.push(tree.layout_abs_rect(n).unwrap());
                }
            }
            stack.extend(tree.children(n));
        }
        seen.push(cells);
    }
    assert_eq!(seen[0], seen[1], "the plate and its cells moved");
}

#[test]
fn f3_toggles_stats_in_the_focused_viewport() {
    let mut r = rig("pd1-f3");
    feed_stats(&mut r);
    // A click in a corner of the picture gives the viewport the focus.
    let pic = view_rect(&r);
    r.events(&[
        at(f64::from(pic.x + 20.0), f64::from(pic.y + pic.h - 20.0)),
        mouse(MouseButton::Left, true),
        mouse(MouseButton::Left, false),
    ]);
    r.key(PKey::F(3), &[]);
    assert!(stats_plate(&r).is_some(), "F3 shows the plate");
    r.key(PKey::F(3), &[]);
    assert_eq!(stats_plate(&r), None, "F3 again hides it");
    // With another panel focused F3 is not the viewport's.
    r.click_row("ent_crate", &[]);
    r.key(PKey::F(3), &[]);
    assert_eq!(stats_plate(&r), None);
}

#[test]
fn the_stats_plate_matches_its_golden() {
    let mut r = rig("pd1-golden");
    feed_stats(&mut r);
    toggle_stats(&mut r);
    let png = crate::cli::picture(&r.s, Some(super::composite::fake_view)).unwrap();
    crate::tests::golden("studio_scene_stats_en_dark", &png);
}

fn gpu() -> Option<atlas_rhi::Gpu> {
    match atlas_rhi::Gpu::shared_headless() {
        Ok(g) => Some(g),
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

#[test]
fn the_gpu_pass_draws_only_when_the_model_or_the_size_changed() {
    let Some(gpu) = gpu() else { return };
    let r = rig("vp-gpu-dirty");
    let view = &r.studio().shared().view;
    let mut renderer = super::render::ViewportRenderer::new(&gpu).unwrap();
    assert!(renderer.draw(&gpu, view, (320, 200)).unwrap());
    assert!(
        !renderer.draw(&gpu, view, (320, 200)).unwrap(),
        "idle: no pass"
    );
    assert!(renderer.draw(&gpu, view, (321, 200)).unwrap(), "resized");
    assert_eq!(renderer.passes(), 2);
    let pixels = renderer.read(&gpu).unwrap();
    assert_eq!(pixels.len(), 321 * 200 * 4);
}

#[test]
fn the_gpu_picture_matches_its_reference_across_drivers() {
    let Some(gpu) = gpu() else { return };
    let mut r = rig("vp-gpu-reference");
    r.click_row("ent_crate", &[]);
    let mut solid = super::render::ViewportRenderer::new(&gpu)
        .unwrap()
        .solid_only();
    solid
        .draw(&gpu, &r.studio().shared().view, (480, 300))
        .unwrap();
    let rgba = solid.read(&gpu).unwrap();
    let image = atlas_image::Image::new(480, 300, rgba).unwrap();
    // Rasterisation differs slightly between adapters: PSNR 40 dB and SSIM 0.99, the tolerance
    // the renderer's own references use. Rewritten only with ATLAS_UPDATE_REFERENCES=1.
    let refs = atlas_image::ReferenceSet::from_env(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("reference"),
    );
    refs.check(
        "viewport_scene",
        &image,
        atlas_image::Tolerance::ACROSS_DRIVERS,
    )
    .unwrap();
    // The whole Studio with the picture, for a look by hand.
    let png = crate::cli::picture(&r.s, None).unwrap();
    let dir = std::env::temp_dir().join("atlas-studio-golden");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("studio_viewport_gpu.png"), png).unwrap();
}

#[test]
fn the_camera_is_saved_with_the_project_and_comes_back_on_open() {
    let mut r = rig("vp-camera-save");
    drag(&mut r, MouseButton::Right, 60.0, 20.0, &[]);
    let moved = camera(&r);
    r.key(PKey::Char('S'), &[CTRL]);
    let crate::studio_support::Rig { s, dir } = r;
    drop(s); // the session lock
    let file = dir.path().join(crate::shell::CAMERA_FILE);
    assert!(file.exists(), "the camera is written on save");
    let mut again = crate::session::Session::studio(
        crate::tests::bridge(),
        &crate::studio_support::options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    again.app_mut().open(dir.path()).unwrap();
    again.settle();
    assert_eq!(*again.app().shared().view.camera(), moved);
}

/// A node of the viewport's overlays: `path` under the view node.
fn overlay_node(r: &Rig, path: &[&str]) -> atlas_ui::UiNode {
    let view = view_node(r.tree(), r.panel(ID).unwrap()).unwrap();
    r.under(view, path)
        .unwrap_or_else(|| panic!("no overlay {path:?}"))
}

#[test]
fn axis_ball_click_aligns_the_view() {
    let mut r = rig("vp-axis-ball");
    let p = screen(&r, Vec3::new(2.0, 1.0, 0.0));
    click_at(&mut r, p, &[]);
    assert_eq!(r.selected(), ["ent_sphere"]);
    let target = camera(&r).target;
    for (name, back) in [
        ("axis_x", Vec3::X),
        ("axis_y", Vec3::Y),
        ("axis_z", Vec3::Z),
    ] {
        let ball = overlay_node(&r, &[AXES, name]);
        let at = r.tree().layout_abs_rect(ball);
        let v = view_rect(&r);
        let inside = at.is_some_and(|b| b.x > v.x && b.x + b.w < v.x + v.w && b.y > v.y);
        assert!(inside, "{name} in the view: {at:?}");
        r.click_node(ball, &[]);
        let c = camera(&r);
        assert!(
            c.back().dot(back) > 0.999,
            "{name} at {at:?}: {:?}",
            c.back()
        );
        assert_eq!(c.target, target, "{name}: the target stays");
        // A second click looks from the other side.
        let ball = overlay_node(&r, &[AXES, name]);
        r.click_node(ball, &[]);
        assert!(camera(&r).back().dot(-back) > 0.999, "-{name}");
    }
    assert_eq!(
        r.selected(),
        ["ent_sphere"],
        "a ball is not a click on the scene"
    );
    // The overlays are marks of the view's layer, under every popup and menu.
    let view = view_node(r.tree(), r.panel(ID).unwrap()).unwrap();
    assert!(super::composite::out_of_view_layer(r.tree(), view).is_empty());
}

#[test]
fn the_view_bar_switches_projection_and_shading() {
    let mut r = rig("vp-view-bar");
    let before = camera(&r);
    r.click_node(overlay_node(&r, &[BAR, PROJECTION]), &[]);
    let c = camera(&r);
    assert_eq!(c.projection, Projection::Orthographic);
    assert!((c.view_distance() - before.distance).abs() < 1e-9 * before.distance);
    let label = overlay_node(&r, &[BAR, PROJECTION, "label"]);
    assert_eq!(r.tree().text(label), Some("Orthographic"));
    r.click_node(overlay_node(&r, &[BAR, PROJECTION]), &[]);
    assert_eq!(camera(&r).projection, Projection::Perspective);
    r.click_node(overlay_node(&r, &[BAR, SHADING]), &[]);
    assert_eq!(camera(&r).shading, ShadingMode::Unlit);
    let label = overlay_node(&r, &[BAR, SHADING, "label"]);
    assert_eq!(r.tree().text(label), Some("Unlit"));
}

#[test]
fn grid_toggle_is_saved_with_the_camera() {
    let mut r = rig("vp-grid-save");
    assert!(camera(&r).grid);
    let generation = r.studio().shared().view.generation();
    r.click_node(overlay_node(&r, &[BAR, GRID]), &[]);
    assert!(!camera(&r).grid);
    assert!(
        r.studio().shared().view.generation() > generation,
        "the picture is redrawn"
    );
    r.key(PKey::Char('S'), &[CTRL]);
    let crate::studio_support::Rig { s, dir } = r;
    drop(s); // the session lock
    let text = std::fs::read_to_string(dir.path().join(crate::shell::CAMERA_FILE)).unwrap();
    assert!(text.contains("grid off\n"), "{text}");
    let mut again = crate::session::Session::studio(
        crate::tests::bridge(),
        &crate::studio_support::options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    again.app_mut().open(dir.path()).unwrap();
    again.settle();
    assert!(!again.app().shared().view.camera().grid);
}
