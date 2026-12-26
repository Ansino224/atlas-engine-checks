//! The view's first frame and its icons (audit SA-9 and SA-10): the first view frames the content
//! and not an outsize floor; an entity with nothing to draw is an icon of its kind, picked,
//! box-selected, framed and hidden like the rest, away in a run; a selected light and camera show
//! their shape; a parallel view stands where the perspective one stood.

use atlas_math::{Mat4, Quat, Vec3};
use atlas_platform::{ButtonState, MouseButton, PlatformEvent};
use atlas_ui::layout::Rect;
use atlas_ui_style::StudioIcon;

use super::bridge::SceneDraw;
use super::camera::{Projection, ViewportCamera};
use super::composite::out_of_view_layer;
use super::gizmo::project;
use super::icons::{camera_lines, icon_name, selected_shapes, shown, ICON_SIZE};
use super::overlay::LineKind;
use super::panel::{view_node, ID};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, CTRL};

const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_floor1\", name: \"Floor\", transform: { position: [0.0, -0.5, 0.0] },
      Look: { r: 0.4, g: 0.4, b: 0.4, sx: 80.0, sy: 1.0, sz: 80.0 } },
    { id: \"ent_crate1\", name: \"Crate\", transform: { position: [6.0, 0.5, 1.0] },
      Look: { r: 0.6, g: 0.4, b: 0.2, sx: 1.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_crate2\", name: \"Crate\", transform: { position: [8.0, 0.5, 1.0] },
      Look: { r: 0.6, g: 0.4, b: 0.2, sx: 1.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_lamps1\", name: \"Lamp\", transform: { position: [6.0, 3.0, 2.0] },
      Light: { kind: \"point\", color: [1.0, 1.0, 1.0], intensity: 100.0, range: 2.0, inner_angle: 30.0, outer_angle: 45.0 } },
    { id: \"ent_spots1\", name: \"Spot\", transform: { position: [7.0, 3.0, 0.0] },
      Light: { kind: \"spot\", color: [1.0, 1.0, 1.0], intensity: 100.0, range: 2.0, inner_angle: 30.0, outer_angle: 45.0 } },
    { id: \"ent_camera1\", name: \"Camera\", transform: { position: [8.0, 2.0, 3.0] },
      Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 1000.0, ortho_height: 0.0 } },
    { id: \"ent_empty1\", name: \"Empty\", transform: { position: [7.0, 0.5, 1.0] } },
    { id: \"ent_bodies1\", name: \"Wall\", transform: { position: [5.0, 1.5, 1.0] },
      Collider: { shape: \"box\", half_extents: { x: 0.5, y: 0.5, z: 0.5 } } },
    { id: \"ent_model1\", name: \"Model\", transform: { position: [9.0, 1.0, 1.0] },
      Mesh: { path: \"\", texture: \"\", color: [] } },
    { id: \"ent_group1\", name: \"Group\", transform: { position: [7.0, 1.0, 1.0] } },
    { id: \"ent_child1\", name: \"Part\", transform: { position: [0.0, 0.0, 0.0] },
      Look: { r: 0.6, g: 0.4, b: 0.2, sx: 0.4, sy: 0.4, sz: 0.4 } },
    { id: \"ent_envir1\", name: \"Environment\", Environment: { ambient: 0.4 } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_child1\", to: \"ent_group1\" },
  ],
}
";

pub(crate) fn rig(test: &str) -> Rig {
    Rig::with(test, SCENE, (1280, 720), Lang::En, ThemeChoice::Dark)
}

fn view_rect(r: &Rig) -> Rect {
    let node = view_node(r.tree(), r.panel(ID).unwrap()).unwrap();
    r.tree().layout_abs_rect(node).unwrap()
}

fn camera(r: &Rig) -> ViewportCamera {
    *r.studio().shared().view.camera()
}

fn mouse(pressed: bool) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state: if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
    }
}

/// The middle of an entity's icon on the surface.
fn icon_at(r: &Rig, id: &str) -> (f64, f64) {
    let rect = r.mark(&icon_name(id)).expect("an icon");
    assert!(
        (rect.w - ICON_SIZE).abs() < 0.5 && (rect.h - ICON_SIZE).abs() < 0.5,
        "{rect:?}"
    );
    (
        f64::from(rect.x + rect.w / 2.0),
        f64::from(rect.y + rect.h / 2.0),
    )
}

fn click(r: &mut Rig, (x, y): (f64, f64)) {
    r.events(&[PlatformEvent::MouseMove { x, y }, mouse(true), mouse(false)]);
    r.settle();
}

#[test]
fn the_first_view_ignores_an_outsize_floor() {
    let r = rig("sa9-first-view");
    let c = camera(&r);
    // The content is a few metres round (7, 0.5, 1); the floor is 80 m.
    assert!(
        c.target.distance(Vec3::new(7.0, 0.5, 1.0)) < 1.0,
        "{:?}",
        c.target
    );
    assert!(c.distance < 12.0, "{}", c.distance);
    for p in [Vec3::new(6.0, 0.5, 1.0), Vec3::new(8.0, 0.5, 1.0)] {
        assert!(project(&c, p, 800.0, 600.0).is_some());
    }
    // The far plane still holds the whole scene.
    assert!(c.scene_radius > 50.0, "{}", c.scene_radius);
    // A scene of large things only is framed whole, and so is one floor alone.
    let big = SCENE.replace("sx: 1.0, sy: 1.0, sz: 1.0", "sx: 30.0, sy: 1.0, sz: 30.0");
    let r = Rig::with(
        "sa9-first-big",
        &big,
        (1280, 720),
        Lang::En,
        ThemeChoice::Dark,
    );
    assert!(camera(&r).distance > 60.0, "{}", camera(&r).distance);
    // A saved camera is kept.
    let r = rig("sa9-first-saved");
    let saved = ViewportCamera {
        distance: 33.0,
        ..ViewportCamera::default()
    };
    let file = r.dir.path().join(crate::shell::CAMERA_FILE);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, saved.to_text()).unwrap();
    let mut r = r;
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().open(&dir).expect("opens again");
    r.settle();
    assert_eq!(camera(&r).distance.to_bits(), 33.0_f64.to_bits());
}

#[test]
fn an_entity_with_nothing_to_draw_is_an_icon() {
    let mut r = rig("sa10-icons");
    let view = &r.studio().shared().view;
    // No grey box for any of them, and an icon of its kind.
    let icons: Vec<(String, StudioIcon)> = view
        .draw
        .icons()
        .map(|(id, icon, _)| (id.to_owned(), icon))
        .collect();
    let want = [
        ("ent_bodies1", StudioIcon::Collider),
        ("ent_camera1", StudioIcon::Camera),
        ("ent_empty1", StudioIcon::Entity),
        ("ent_lamps1", StudioIcon::Light),
        ("ent_model1", StudioIcon::Entity),
        ("ent_spots1", StudioIcon::Spot),
    ];
    assert_eq!(icons, want.map(|(id, i)| (id.to_owned(), i)));
    // The group is shown by its part, which an icon would cover.
    assert!(view.draw.icon("ent_group1").is_none());
    for (id, _) in &icons {
        assert!(view.draw.of(id).is_empty(), "{id} draws nothing");
    }
    // A mark of the view's layer, the same size from near and far, and picked.
    let node = view_node(r.tree(), r.panel(ID).unwrap()).unwrap();
    assert!(out_of_view_layer(r.tree(), node).is_empty());
    let at = icon_at(&r, "ent_lamps1");
    click(&mut r, at);
    assert_eq!(r.selected(), ["ent_lamps1"]);
    let at = icon_at(&r, "ent_lamps1");
    r.events(&[
        PlatformEvent::MouseMove { x: at.0, y: at.1 },
        PlatformEvent::Scroll { dx: 0.0, dy: -4.0 },
    ]);
    r.settle();
    let at = icon_at(&r, "ent_camera1");
    click(&mut r, at);
    assert_eq!(r.selected(), ["ent_camera1"]);
    // Off the icon's plate the click is on the picture.
    let (x, y) = icon_at(&r, "ent_camera1");
    // Clear of the gizmo too, which the select tool has not.
    r.key(atlas_platform::Key::Char('Q'), &[]);
    click(&mut r, (x, y - f64::from(ICON_SIZE)));
    assert_ne!(r.selected(), ["ent_camera1"]);
    // The eye hides the icon too.
    let scene = r
        .studio()
        .shared()
        .project
        .as_ref()
        .unwrap()
        .scene()
        .unwrap();
    let mut draw = SceneDraw::default();
    draw.sync(scene);
    draw.set_hidden(scene, "ent_lamps1", true);
    assert!(draw.icons().all(|(id, _, _)| id != "ent_lamps1"));
}

#[test]
fn icons_are_box_selected_and_framed() {
    let mut r = rig("sa10-box");
    let (c, rect) = (camera(&r), view_rect(&r));
    let all = shown(
        &r.studio().shared().view.draw,
        &c,
        (f64::from(rect.w), f64::from(rect.h)),
    );
    let lamp = all.iter().find(|i| i.entity == "ent_lamps1").unwrap();
    let at = (
        f64::from(rect.x) + lamp.at[0],
        f64::from(rect.y) + lamp.at[1],
    );
    let drawn = icon_at(&r, "ent_lamps1");
    assert!((drawn.0 - at.0).abs() < 1.0 && (drawn.1 - at.1).abs() < 1.0);
    // The select tool draws a box from empty picture over the lamp only.
    r.key(atlas_platform::Key::Char('Q'), &[]);
    let ids = super::icons::covered(
        r.studio().shared(),
        (
            [lamp.at[0] + 15.0, lamp.at[1] + 15.0],
            [lamp.at[0] - 15.0, lamp.at[1] - 15.0],
        ),
        (f64::from(rect.w), f64::from(rect.h)),
    );
    assert_eq!(ids, ["ent_lamps1"]);
    // Framing the selection goes to the icon.
    click(&mut r, at);
    assert_eq!(r.selected(), ["ent_lamps1"]);
    let b = r.studio().shared().view.selected_bounds().expect("bounds");
    assert!(b.center().distance(Vec3::new(6.0, 3.0, 2.0)) < 1.0e-9);
    assert!(b.half_extents().length() > 0.1);
    // With Ctrl the box takes it out again (the pointer path).
    let press = |x: f64, y: f64| PlatformEvent::MouseMove { x, y };
    r.events(&[
        crate::studio_support::key(CTRL, true),
        press(at.0, at.1),
        mouse(true),
        mouse(false),
        crate::studio_support::key(CTRL, false),
    ]);
    r.settle();
    assert!(r.selected().is_empty(), "{:?}", r.selected());
}

#[test]
fn a_selected_light_and_camera_show_their_shape() {
    let mut r = rig("sa10-shapes");
    let shapes = |r: &Rig| selected_shapes(&r.studio().shared().view);
    assert!(shapes(&r).is_empty());
    r.click_row("ent_lamps1", &[]);
    let lines = shapes(&r);
    let centre = Vec3::new(6.0, 3.0, 2.0);
    assert!(lines.len() >= 96 && lines.iter().all(|l| l.kind == LineKind::Shape));
    for l in &lines {
        assert!((l.from.distance(centre) - 2.0).abs() < 1.0e-6, "its range");
    }
    r.click_row("ent_spots1", &[]);
    let lines = shapes(&r);
    let apex = Vec3::new(7.0, 3.0, 0.0);
    let rays: Vec<_> = lines.iter().filter(|l| l.from == apex).collect();
    assert_eq!(rays.len(), 4);
    for l in rays {
        assert!((l.to.distance(apex) - 2.0).abs() < 1.0e-6, "{l:?}");
        let cos = (l.to - apex).normalize().dot(Vec3::NEG_Z);
        assert!((cos - 0.5_f64.sqrt()).abs() < 1.0e-6, "45 degrees: {cos}");
    }
    r.click_row("ent_camera1", &[]);
    let lines = shapes(&r);
    assert_eq!(lines.len(), 8);
    let eye = Vec3::new(8.0, 2.0, 3.0);
    assert_eq!(lines.iter().filter(|l| l.from == eye).count(), 4);
    assert!(lines.iter().all(|l| l.to.z < 3.0), "it looks along -z");
    r.click_row("ent_crate1", &[]);
    assert!(shapes(&r).is_empty());
}

#[test]
fn a_parallel_view_stands_where_the_perspective_one_stood() {
    let lens = ViewportCamera::default();
    let mut flat = lens;
    flat.set_projection(Projection::Orthographic);
    assert_eq!(flat.eye(), lens.eye(), "Play from Here starts there");
    let drawn = flat.to_camera();
    assert_eq!(drawn.position, lens.eye());
    let height = 2.0 * lens.distance * (lens.fov_y / 2.0).tan();
    assert!((drawn.ortho_height.unwrap() - height).abs() < 1.0e-9);
    assert_eq!(lens.to_camera().ortho_height, None);
    assert!(drawn.near < 0.0, "what is behind the eye is drawn too");
    // The ray of a pixel goes through what it shows, and starts behind the eye.
    let p = flat.target + flat.axes().0 * 2.0 - flat.axes().2 * 30.0;
    let at = project(&flat, p, 800.0, 600.0).expect("in a parallel view nothing is behind");
    let ray = flat.ray(at[0], at[1], 800.0, 600.0);
    let along = (p - ray.origin).dot(ray.dir.normalize());
    assert!(along > 0.0 && (ray.origin + ray.dir.normalize() * along).distance(p) < 1.0e-9);
    // A view saved by an older Studio (a far eye with a half degree lens) shows the same frame.
    let fov = 0.5_f64.to_radians();
    let far = lens.distance * (lens.fov_y / 2.0).tan() / (fov / 2.0).tan();
    let old = flat
        .to_text()
        .replace(
            &format!("distance {}", flat.distance),
            &format!("distance {far}"),
        )
        .replace(&format!("fov {}", flat.fov_y), &format!("fov {fov}"));
    let read = ViewportCamera::from_text(&old).unwrap();
    assert!((read.distance - lens.distance).abs() < 1.0e-9 * lens.distance);
    assert_eq!(read.fov_y.to_bits(), lens.fov_y.to_bits());
}

#[test]
fn icons_are_away_while_a_run_is_live() {
    let mut r = rig("sa10-run");
    let fake = crate::play::tests::Shared::default();
    let launcher = crate::play::tests::FakeLauncher(fake.clone());
    r.s.app_mut().set_launcher(Box::new(launcher));
    let rect = view_rect(&r);
    let size = (f64::from(rect.w), f64::from(rect.h));
    let all = |r: &Rig| super::icons::covered(r.studio().shared(), ([0.0; 2], size.into()), size);
    assert!(!all(&r).is_empty() && r.mark(&icon_name("ent_lamps1")).is_some());
    r.key(atlas_platform::Key::F(5), &[]);
    r.settle();
    assert!(r.studio().shared().play.state().is_live());
    assert!(all(&r).is_empty(), "nothing to pick in a run");
    assert_eq!(r.mark(&icon_name("ent_lamps1")), None);
}

/// The scene with a wall between the eye and the lamp; seen from the far side it is not.
fn walled() -> String {
    let wall =
        "    { id: \"ent_wallin1\", name: \"Wall\", transform: { position: [6.0, 3.0, 3.0] },
      Look: { r: 0.6, g: 0.4, b: 0.2, sx: 2.0, sy: 2.0, sz: 0.1 } },
    { id: \"ent_camera1\"";
    SCENE.replace("    { id: \"ent_camera1\"", wall)
}

#[test]
fn an_icon_behind_a_wall_is_dimmed() {
    let scene = walled();
    let mut r = Rig::with(
        "sa16-behind",
        &scene,
        (1280, 720),
        Lang::En,
        ThemeChoice::Dark,
    );
    let look_from = |r: &mut Rig, yaw: f64| {
        r.s.app_mut().shared_mut().view.camera_op(|c| {
            c.target = Vec3::new(6.0, 3.0, 2.0);
            c.distance = 6.0;
            c.pitch = 0.0;
            c.yaw = yaw;
        });
        r.settle();
    };
    let alpha = |r: &Rig, id: &str| {
        let icon = r.studio().mark(&icon_name(id)).expect("an icon");
        icon.style.bg.a
    };
    look_from(&mut r, 0.0);
    let behind = alpha(&r, "ent_lamps1");
    look_from(&mut r, std::f64::consts::PI);
    let clear = alpha(&r, "ent_lamps1");
    println!("behind {behind} clear {clear}");
    assert!(
        behind > 0 && u32::from(behind) * 2 < u32::from(clear),
        "{behind} {clear}"
    );
    // Behind the wall a click is on the wall, and the lamp is picked in the hierarchy; a selected
    // icon is never dimmed.
    look_from(&mut r, 0.0);
    let at = icon_at(&r, "ent_lamps1");
    r.key(atlas_platform::Key::Char('Q'), &[]);
    click(&mut r, at);
    assert_eq!(r.selected(), ["ent_wallin1"]);
    r.click_row("ent_lamps1", &[]);
    assert_eq!(r.selected(), ["ent_lamps1"]);
    r.events(&[PlatformEvent::MouseMove { x: 2.0, y: 2.0 }]);
    r.settle();
    assert_eq!(r.studio().shared().view.hovered(), None);
    assert_eq!(alpha(&r, "ent_lamps1"), clear);
}

/// The name over a selected entity behind a wall: its plate is fainter than from the other side
/// and its text has the contrast of the audit on that plate, whatever the picture behind it is.
#[test]
fn a_name_behind_something_can_be_read() {
    use atlas_ui_style::{contrast_ratio, Rgba};
    let scene = walled();
    for theme in [ThemeChoice::Dark, ThemeChoice::Light] {
        let mut r = Rig::with("uns2-behind", &scene, (1280, 720), Lang::En, theme);
        r.click_row("ent_lamps1", &[]);
        let label = |r: &mut Rig, yaw: f64| {
            r.s.app_mut().shared_mut().view.camera_op(|c| {
                c.target = Vec3::new(6.0, 3.0, 2.0);
                c.distance = 6.0;
                c.pitch = 0.0;
                c.yaw = yaw;
            });
            r.settle();
            let name = super::labels::label_name("ent_lamps1");
            r.studio().mark(&name).expect("a label").clone()
        };
        let behind = label(&mut r, 0.0);
        let clear = label(&mut r, std::f64::consts::PI);
        assert_eq!(clear.style.bg.a, 255);
        assert!(behind.style.bg.a < clear.style.bg.a, "a fainter plate");
        // Nothing fades the text with the plate it is drawn over.
        let text = &behind.inside[0].style;
        assert_eq!((behind.style.opacity_pct, text.opacity_pct), (100, 100));
        assert_eq!(text.fg.a, 255);
        let least = r.tree().style_context().theme().kind.minimums().text;
        for picture in [Rgba::rgb(0, 0, 0), Rgba::rgb(255, 255, 255)] {
            let ratio = contrast_ratio(text.fg, behind.style.bg.over(picture));
            assert!(ratio >= least, "{ratio:.2} over {picture}");
        }
    }
}

/// The outline of a camera is the view a run has from it: square corners, the same size and
/// along the way it points under a stretched parent, and there at all on an entity with no size.
#[test]
fn the_outline_of_a_camera_under_a_scaled_parent_has_square_corners() {
    let camera = atlas_scene::Camera::default();
    let own = Mat4::from_quat(Quat::from_rotation_y(0.7) * Quat::from_rotation_x(-0.4));
    let mut plain = None;
    for scale in [
        Vec3::ONE,
        Vec3::new(4.0, 1.0, 1.0),
        Vec3::new(-1.0, 0.3, 2.0),
        Vec3::ZERO,
    ] {
        let world = Mat4::from_scale(scale) * own;
        let lines = camera_lines(&camera, &world);
        // Every other line is an edge of the far side, in turn.
        let edges: Vec<Vec3> = lines.iter().step_by(2).map(|l| l.to - l.from).collect();
        assert_eq!(edges.len(), 4);
        for pair in edges.windows(2) {
            assert!(pair[0].length() > 0.1, "{scale:?}: {edges:?}");
            let corner = pair[0].normalize().dot(pair[1].normalize());
            assert!(corner.abs() < 1e-9, "{scale:?}: {corner}");
        }
        let far = lines.iter().step_by(2).map(|l| l.from).sum::<Vec3>() / 4.0;
        let reach = *plain.get_or_insert(far.length());
        assert!((far.length() - reach).abs() < 1e-6, "{scale:?}: {far:?}");
        if scale != Vec3::ZERO {
            let ahead = world.transform_vector3(Vec3::NEG_Z).normalize();
            assert!(
                (far.normalize() - ahead).length() < 1e-6,
                "{scale:?}: {far:?}"
            );
        }
    }
}
