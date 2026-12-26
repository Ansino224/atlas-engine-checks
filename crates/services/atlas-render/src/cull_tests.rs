//! The frame's CPU work (audit 2026-11-28, O1, O12, O13): the instance runs built into one
//! reused buffer and grouped as the map version grouped them, the frame plan kept until the
//! format, samples or layers change, and the frustum test that drops what the camera cannot see
//! but never what it can, and never a shadow caster while the sun's shadow is on. The rendering
//! test needs a GPU adapter and skips with a message without one.

use std::collections::BTreeMap;

use atlas_math::{Mat4, Quat, Real, Transform, Vec3, Vec4};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};
use proptest::prelude::*;

use crate::cull::{item_sphere, Frustum, PictureCull};
use crate::instances::{instance_floats, Facing, Instances, MeshInfo, View};
use crate::plan::{plan_frame, Layers, PlanCache, PostKey};
use crate::shadow::{fit_cascades, touches};
use crate::{
    AlphaMode, Camera, DrawItem, Light, MeshData, NullRenderer, RenderBackend, Renderer, SunShadow,
};

/// A run as the map version made it: facing, blended, mesh, texture, material and floats.
type MapRun = (Facing, bool, usize, Option<usize>, Option<usize>, Vec<f32>);

/// The grouping of the renderer before 2026-11-29 (a `BTreeMap` of float vectors), kept as the
/// oracle of the sorted index list.
fn map_runs(items: &[DrawItem], camera: Vec3, info: &dyn Fn(usize) -> MeshInfo) -> Vec<MapRun> {
    type Key = (Facing, usize, Option<usize>, Option<usize>);
    let mut by_key: BTreeMap<Key, Vec<f32>> = BTreeMap::new();
    let mut blended: Vec<(Real, MapRun)> = Vec::new();
    for item in items {
        let mesh = info(item.mesh);
        let mut matrix = item.matrix;
        matrix.w_axis -= camera.extend(0.0);
        let data = instance_floats(item, &matrix, &mesh).to_vec();
        let facing = if mesh.double_sided {
            Facing::Both
        } else if data[23] < 0.0 {
            Facing::Mirrored
        } else {
            Facing::Front
        };
        if mesh.alpha == AlphaMode::Blend {
            let distance = matrix.transform_point3(mesh.centre).length_squared();
            let run = (facing, true, item.mesh, item.texture, item.material, data);
            blended.push((distance, run));
        } else {
            by_key
                .entry((facing, item.mesh, item.texture, item.material))
                .or_default()
                .extend(data);
        }
    }
    blended.sort_by(|a, b| b.0.total_cmp(&a.0));
    by_key
        .into_iter()
        .map(|((facing, mesh, texture, material), data)| {
            (facing, false, mesh, texture, material, data)
        })
        .chain(blended.into_iter().map(|(_, run)| run))
        .collect()
}

fn mesh_info(mesh: usize) -> MeshInfo {
    MeshInfo {
        double_sided: mesh == 1,
        alpha: match mesh {
            1 => AlphaMode::Mask { cutoff: 0.5 },
            2 => AlphaMode::Blend,
            _ => AlphaMode::Opaque,
        },
        centre: Vec3::new(0.1, -0.2, 0.3),
        radius: 0.9,
    }
}

fn item(mesh: usize, matrix: Mat4) -> DrawItem {
    DrawItem {
        mesh,
        matrix,
        color: [0.25, 0.5, 0.75, 1.0],
        texture: None,
        material: None,
    }
}

fn at(mesh: usize, x: Real, y: Real, z: Real) -> DrawItem {
    item(mesh, Mat4::from_translation(Vec3::new(x, y, z)))
}

fn no_cull(camera: Vec3) -> View<'static> {
    View {
        camera,
        frustum: None,
        keep_casters: false,
        layers: None,
    }
}

/// A camera at the origin looking down `-Z`, 60 degrees high, near plane at 0.1.
fn forward() -> Camera {
    Camera::looking_at(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y)
}

#[test]
fn instances_reuse_one_buffer_across_frames() {
    let items: Vec<DrawItem> = (0..300_u32)
        .map(|i| at(i as usize % 3, Real::from(i), 0.0, -5.0))
        .collect();
    let mut batch = Instances::default();
    batch.build(&items, no_cull(Vec3::ZERO), &mesh_info);
    let (pointer, bytes, runs) = (
        batch.bytes().as_ptr(),
        batch.bytes().to_vec(),
        batch.runs().to_vec(),
    );
    for frame in 0..3 {
        batch.build(&items, no_cull(Vec3::ZERO), &mesh_info);
        assert_eq!(
            batch.bytes().as_ptr(),
            pointer,
            "frame {frame}: same buffer"
        );
        assert_eq!(batch.bytes(), bytes.as_slice(), "frame {frame}: same bytes");
        assert_eq!(batch.runs(), runs.as_slice(), "frame {frame}: same runs");
    }
    // A smaller frame still writes into the same buffer.
    batch.build(&items[..10], no_cull(Vec3::ZERO), &mesh_info);
    assert_eq!(batch.bytes().as_ptr(), pointer);
    assert_eq!(batch.bytes().len(), 10 * 128);
}

fn arb_matrix() -> impl Strategy<Value = Mat4> {
    let scale = prop::sample::select(vec![-2.0, -1.0, -0.5, 0.5, 1.0, 3.0]);
    (
        prop::array::uniform3(scale),
        prop::array::uniform3(-0.5..0.5_f64),
        prop::array::uniform3(-50.0..50.0_f64),
    )
        .prop_map(|(s, shear, t)| {
            Mat4::from_cols(
                Vec4::new(s[0], shear[0], 0.0, 0.0),
                Vec4::new(shear[1], s[1], 0.0, 0.0),
                Vec4::new(0.0, shear[2], s[2], 0.0),
                Vec4::new(t[0], t[1], t[2], 1.0),
            )
        })
}

fn arb_item() -> impl Strategy<Value = DrawItem> {
    (
        0..3_usize,
        arb_matrix(),
        prop::option::of(0..2_usize),
        prop::option::of(0..2_usize),
        0..4_u8,
    )
        .prop_map(|(mesh, matrix, texture, material, red)| DrawItem {
            mesh,
            matrix,
            color: [f32::from(red), 0.0, 0.0, 1.0],
            texture,
            material,
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    /// The sorted index list makes the runs, floats and order the map of float vectors made.
    #[test]
    fn instance_runs_match_the_map_version(
        items in prop::collection::vec(arb_item(), 0..40),
        camera in prop::array::uniform3(-20.0..20.0_f64),
    ) {
        let camera = Vec3::from_array(camera);
        let mut batch = Instances::default();
        batch.build(&items, no_cull(camera), &mesh_info);
        let built: Vec<MapRun> = batch
            .runs()
            .iter()
            .map(|r| (r.facing, r.blend, r.mesh, r.texture, r.material, batch.floats(r)))
            .collect();
        prop_assert_eq!(built, map_runs(&items, camera, &mesh_info));
        let mut first = 0;
        for run in batch.runs() {
            prop_assert!(!run.shadow_only);
            prop_assert_eq!(run.first, first, "the runs tile the buffer in order");
            first += run.count;
        }
    }

    /// An item one of whose vertices is in the view is never culled, under any affine matrix
    /// (shear and mirrors included), any view and a camera far from the origin.
    #[test]
    fn frustum_never_culls_an_item_touching_the_view(
        angles in prop::array::uniform3(-3.1..3.1_f64),
        fov in 0.2..2.8_f64,
        aspect in 0.25..4.0_f64,
        near in 0.01..2.0_f64,
        depth in 0.0..1.0_f64,
        across in prop::array::uniform2(-1.0..=1.0_f64),
        linear in prop::array::uniform9(-4.0..4.0_f64),
        corner in prop::array::uniform3(prop::bool::ANY),
        far_away in prop::bool::ANY,
    ) {
        let rotation = Quat::from_rotation_y(angles[0])
            * Quat::from_rotation_x(angles[1])
            * Quat::from_rotation_z(angles[2]);
        let position = if far_away { Vec3::new(1.0e5, -3.0e4, 2.0e5) } else { Vec3::ZERO };
        let camera = Camera { position, rotation, fov_y: fov, near, far: 1000.0, ortho_height: None };
        let tan = (fov * 0.5).tan();
        // A point of the view in the camera's frame, then in the world relative to the camera.
        let d = near + depth * 500.0;
        let seen = Vec3::new(across[0] * d * tan * aspect, across[1] * d * tan, -d);
        let seen = rotation * seen;
        let l = linear;
        let lin = |v: Vec3| Vec3::new(
            l[0] * v.x + l[3] * v.y + l[6] * v.z,
            l[1] * v.x + l[4] * v.y + l[7] * v.z,
            l[2] * v.x + l[5] * v.y + l[8] * v.z,
        );
        // A corner of the unit cube lands on that point.
        let vertex = Vec3::new(
            if corner[0] { 0.5 } else { -0.5 },
            if corner[1] { 0.5 } else { -0.5 },
            if corner[2] { 0.5 } else { -0.5 },
        );
        let translation = seen - lin(vertex);
        let matrix = Mat4::from_cols(
            Vec4::new(l[0], l[1], l[2], 0.0),
            Vec4::new(l[3], l[4], l[5], 0.0),
            Vec4::new(l[6], l[7], l[8], 0.0),
            (translation + position).extend(1.0),
        );
        let cube = MeshInfo {
            double_sided: false,
            alpha: AlphaMode::Opaque,
            centre: Vec3::ZERO,
            radius: 0.75_f64.sqrt(),
        };
        let frustum = Frustum::new(&camera, aspect);
        prop_assert!(frustum.is_some());
        let mut batch = Instances::default();
        let view = View { camera: position, frustum: frustum.as_ref(), keep_casters: false, layers: None };
        batch.build(&[item(0, matrix)], view, &|_| cube);
        prop_assert_eq!(batch.stats(), (1, 1), "the touching item is drawn");
    }
}

#[test]
fn frame_plan_is_cached_until_format_changes() {
    let mut cache = PlanCache::default();
    assert_eq!(cache.json(), "", "nothing before the first frame");
    let format = TextureFormat::Rgba8Unorm;
    let lines = Layers {
        lines: true,
        ..Layers::default()
    };
    cache
        .prepare(format, 1, Layers::default(), PostKey::default())
        .unwrap();
    cache
        .prepare(format, 1, Layers::default(), PostKey::default())
        .unwrap();
    assert_eq!(cache.builds(), 1, "the same frame plans once");
    let expected = plan_frame(format, 1, Layers::default(), PostKey::default()).unwrap();
    assert_eq!(cache.json(), expected.compiled.to_json());
    cache.prepare(format, 1, lines, PostKey::default()).unwrap();
    assert_eq!(cache.builds(), 2, "a layer changed");
    assert!(cache.json().contains("debug-lines"));
    cache.prepare(format, 4, lines, PostKey::default()).unwrap();
    assert_eq!(cache.builds(), 3, "the samples changed");
    cache
        .prepare(TextureFormat::Rgba8UnormSrgb, 4, lines, PostKey::default())
        .unwrap();
    assert_eq!(cache.builds(), 4, "the format changed");
    cache
        .prepare(TextureFormat::Rgba8UnormSrgb, 4, lines, PostKey::default())
        .unwrap();
    assert_eq!(cache.builds(), 4);
    let fxaa = PostKey {
        on: true,
        fxaa: true,
        ..PostKey::default()
    };
    cache
        .prepare(TextureFormat::Rgba8UnormSrgb, 4, lines, fxaa)
        .unwrap();
    assert_eq!(cache.builds(), 5, "the post chain changed");
    assert!(cache.json().contains("aa.fxaa") && cache.json().contains("tonemap"));
    assert!(cache.current().is_ok());
}

#[test]
fn frustum_culls_items_outside_the_view() {
    let frustum = Frustum::new(&forward(), 1.0).unwrap();
    let cube = MeshData::cuboid([0.5; 3]);
    let info = MeshInfo {
        double_sided: false,
        alpha: AlphaMode::Opaque,
        centre: crate::mesh::mesh_centre(&cube),
        radius: crate::mesh::mesh_radius(&cube),
    };
    let sphere =
        |x: Real, y: Real, z: Real| item_sphere(&Mat4::from_translation(Vec3::new(x, y, z)), &info);
    let sees = |(c, r): (Vec3, Real)| frustum.sees(c, r);
    assert!(sees(sphere(0.0, 0.0, -10.0)), "straight ahead");
    assert!(!sees(sphere(0.0, 0.0, 5.0)), "behind the camera");
    assert!(!sees(sphere(0.0, 0.0, 1.0)), "behind the near plane");
    assert!(!sees(sphere(-100.0, 0.0, -10.0)), "far to the left");
    assert!(!sees(sphere(100.0, 0.0, -10.0)), "far to the right");
    assert!(!sees(sphere(0.0, 100.0, -10.0)), "far above");
    assert!(!sees(sphere(0.0, -100.0, -10.0)), "far below");
    // At depth 10 the view is 5.77 m to each side: a cube 6.5 m out is just outside.
    assert!(!sees(sphere(6.8, 0.0, -10.0)));
    assert!(sees(sphere(6.2, 0.0, -10.0)), "its sphere touches the edge");
    // Scale grows the sphere: the same place with a large cube is seen.
    let big =
        Mat4::from_translation(Vec3::new(6.8, 0.0, -10.0)) * Mat4::from_scale(Vec3::ONE * 3.0);
    let (c, r) = item_sphere(&big, &info);
    assert!(frustum.sees(c, r));
    // A wide target sees farther to the side than a square one.
    let wide = Frustum::new(&forward(), 2.0).unwrap();
    let (c, r) = sphere(8.0, 0.0, -10.0);
    assert!(wide.sees(c, r) && !frustum.sees(c, r));
    // A shear stretches some direction more than its longest column: the x-y shear with
    // columns (1, 0) and (1, 1) stretches by the golden ratio (1.618), its columns are at most
    // 1.414 long. The sphere must still hold the stretched unit vector.
    let shear = Mat4::from_cols(Vec4::X, Vec4::new(1.0, 1.0, 0.0, 0.0), Vec4::Z, Vec4::W);
    let unit = MeshInfo {
        double_sided: false,
        alpha: AlphaMode::Opaque,
        centre: Vec3::ZERO,
        radius: 1.0,
    };
    let (_, r) = item_sphere(&shear, &unit);
    let golden = 0.5 + 1.25_f64.sqrt();
    assert!(r >= golden, "{r} must reach the largest stretch {golden}");
    assert!(r < golden * 1.25, "and stay close to it: {r}");
    // Values that make no view cull nothing.
    let flat = Camera {
        fov_y: 0.0,
        ..forward()
    };
    assert!(Frustum::new(&flat, 1.0).is_none());
    assert!(Frustum::new(&forward(), Real::NAN).is_none());
    assert!(
        frustum.sees(Vec3::splat(Real::NAN), 1.0),
        "a number that is not finite is kept"
    );

    // The null renderer draws only what is seen, and plans no blended pass for a blended item
    // it culled.
    let mut null = NullRenderer::new(TextureFormat::Rgba8Unorm);
    let mesh = null.add_mesh(&cube).unwrap();
    let mut glass = MeshData::cuboid([0.5; 3]);
    glass.alpha = AlphaMode::Blend;
    let glass = null.add_mesh(&glass).unwrap();
    let light = Light {
        direction: Vec3::NEG_Y,
        ambient: 0.2,
    };
    let items = [
        at(mesh, 0.0, 0.0, -10.0),
        at(mesh, 0.0, 0.0, 5.0),
        at(mesh, -100.0, 0.0, -10.0),
        at(glass, 0.0, 0.0, 5.0),
    ];
    let stats = null.render(&forward(), &light, &items, [0.0; 4]).unwrap();
    assert_eq!((stats.draw_calls, stats.instances), (1, 1));
    assert_eq!(null.batch().bytes().len(), 128, "one instance uploaded");
    assert!(!null.frame_graph_json().contains("transparent"));
}

fn gpu() -> Option<Gpu> {
    let software = std::env::var("ATLAS_TEST_GPU").is_ok_and(|v| v == "software");
    let device = if software {
        Gpu::shared_headless_software()
    } else {
        Gpu::shared_headless()
    };
    match device {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

#[test]
fn shadow_casters_outside_the_camera_view_still_cast() {
    // On the CPU: with the sun's shadow on, an opaque item outside the view is a shadow-only
    // run after the drawn ones, not counted as drawn; a blended one is dropped.
    let camera = forward();
    let frustum = Frustum::new(&camera, 1.0).unwrap();
    let items = [
        at(0, 0.0, 0.0, -10.0),
        at(0, 0.0, 0.0, 5.0),
        at(2, 0.0, 0.0, 5.0),
        at(0, 1.0, 0.0, -10.0),
    ];
    let mut batch = Instances::default();
    let mut view = View {
        camera: camera.position,
        frustum: Some(&frustum),
        keep_casters: true,
        layers: None,
    };
    batch.build(&items, view, &mesh_info);
    let shape: Vec<(bool, bool, u32)> = batch
        .runs()
        .iter()
        .map(|r| (r.shadow_only, r.blend, r.count))
        .collect();
    assert_eq!(shape, [(false, false, 2), (true, false, 1)]);
    assert_eq!(batch.stats(), (1, 2));
    view.keep_casters = false;
    batch.build(&items, view, &mesh_info);
    assert_eq!(
        batch.runs().len(),
        1,
        "without the shadow nothing outside is kept"
    );

    // On the GPU: a cube high above and behind the camera shades the floor in the middle of the
    // picture.
    let Some(gpu) = gpu() else { return };
    let size = 64;
    let target = gpu
        .create_texture(
            "target",
            size,
            size,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    renderer.set_sun_shadow(Some(SunShadow {
        distance: 20.0,
        ..SunShadow::default()
    }));
    let floor = renderer
        .add_mesh(&gpu, &MeshData::cuboid([5.0, 0.05, 5.0]))
        .unwrap();
    let cube = renderer
        .add_mesh(&gpu, &MeshData::cuboid([1.0; 3]))
        .unwrap();
    let place = |mesh: usize, translation: Vec3| {
        item(
            mesh,
            Transform {
                translation,
                ..Transform::default()
            }
            .matrix(),
        )
    };
    let view = Camera::looking_at(Vec3::new(0.0, 5.0, 5.0), Vec3::ZERO, Vec3::Y);
    // The sun travels towards +X and down: the cube at (-8, 12, 0) shades the floor at the
    // origin, and it is far outside the camera's view.
    let sun = Light {
        direction: Vec3::new(1.0, -1.5, 0.0),
        ambient: 0.2,
    };
    let mut middle = |items: &[DrawItem]| {
        renderer
            .render(&gpu, &target, &view, &sun, items, [0.0, 0.0, 0.0, 1.0])
            .unwrap();
        assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
        let pixels = gpu.read_texture(&target).unwrap();
        let at = ((size / 2 * size + size / 2) * 4) as usize;
        (pixels[at], renderer.last_stats().instances)
    };
    let floor_only = [place(floor, Vec3::new(0.0, -0.05, 0.0))];
    let with_caster = [floor_only[0], place(cube, Vec3::new(-8.0, 12.0, 0.0))];
    let (lit, _) = middle(&floor_only);
    let (shaded, drawn) = middle(&with_caster);
    assert_eq!(drawn, 1, "the cube is outside the view: not drawn");
    assert!(
        u32::from(shaded) + 20 < u32::from(lit),
        "the cube's shadow reaches the floor: {shaded} against {lit}"
    );
}

/// The sun of the caster tests: down and towards +X.
const SUN: Vec3 = Vec3::new(1.0, -1.5, 0.0);

#[test]
fn an_unseen_caster_still_casts() {
    let camera = Camera::looking_at(Vec3::new(0.0, 5.0, 5.0), Vec3::ZERO, Vec3::Y);
    let settings = SunShadow {
        distance: 20.0,
        ..SunShadow::default()
    };
    let mut without = PictureCull::default();
    without.add_view(&camera, 1.0, u32::MAX);
    let mut with = without.clone();
    with.add_sun(&camera, 1.0, SUN, (&settings, 4096), u32::MAX);
    // Between the sun and what the camera sees, and out of its view.
    let caster = Vec3::new(-8.0, 12.0, 0.0);
    assert!(!without.sees(caster, 1.0, 1));
    assert!(with.sees(caster, 1.0, 1), "it shades the floor");
    let far_up = Vec3::ZERO - SUN * 1000.0;
    assert!(with.sees(far_up, 1.0, 1), "however far towards the sun");
    for other in [
        Vec3::new(200.0, 12.0, 0.0),
        Vec3::ZERO + SUN * 100.0,
        Vec3::new(-8.0, 12.0, 90.0),
    ] {
        assert!(
            !with.sees(other, 1.0, 1),
            "its shadow falls elsewhere: {other}"
        );
    }
    // The layers: only what the main camera draws casts.
    let mut layered = PictureCull::default();
    layered.add_sun(&camera, 1.0, SUN, (&settings, 4096), 0b01);
    assert!(layered.sees(caster, 1.0, 0b11));
    assert!(!layered.sees(caster, 1.0, 0b10));
}

#[test]
fn what_one_camera_of_a_frame_sees_is_seen() {
    let mut cull = PictureCull::default();
    assert!(!cull.sees(Vec3::NEG_Z, 1.0, 1), "no camera, no view");
    cull.add_view(&forward(), 1.0, 0b01);
    let back = Camera::looking_at(Vec3::ZERO, Vec3::Z, Vec3::Y);
    cull.add_view(&back, 1.0, 0b10);
    let (ahead, behind) = (Vec3::NEG_Z * 9.0, Vec3::Z * 9.0);
    assert!(cull.sees(ahead, 1.0, 0b01) && !cull.sees(ahead, 1.0, 0b10));
    assert!(cull.sees(behind, 1.0, 0b10) && !cull.sees(behind, 1.0, 0b01));
    assert!(cull.sees(behind, 1.0, 0b11));
    assert!(!cull.sees(Vec3::X * 90.0, 1.0, 0b11));
    // A camera that makes no view culls nothing, as in the renderer.
    let flat = Camera { fov_y: 0.0, ..back };
    cull.add_view(&flat, 1.0, 0b10);
    assert!(cull.sees(Vec3::X * 90.0, 1.0, 0b10));
    assert!(
        cull.sees(Vec3::new(Real::NAN, 0.0, 0.0), 1.0, 0b01),
        "not a number"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    /// What the renderer would draw, or put in the shadow map, is never dropped before it.
    #[test]
    fn the_cull_of_a_picture_keeps_all_the_renderer_would_keep(
        matrix in arb_matrix(),
        eye in prop::array::uniform3(-40.0..40.0_f64),
        far_away in prop::sample::select(vec![0.0, 1.0e7]),
        aspect in 0.5..2.5_f64,
        direction in prop::array::uniform3(-1.0..1.0_f64),
        cascades in 1_u32..=4,
        distance in 5.0..200.0_f32,
        ortho in prop::option::of(1.0..60.0_f64),
    ) {
        let origin = Vec3::new(far_away, 0.0, far_away);
        let eye = Vec3::from_array(eye) + origin;
        let camera = Camera {
            ortho_height: ortho,
            ..Camera::looking_at(eye, origin, Vec3::Y)
        };
        let direction = Vec3::from_array(direction);
        let settings = SunShadow { distance, cascades, ..SunShadow::default() };
        let mut cull = PictureCull::default();
        cull.add_view(&camera, aspect, 1);
        let mut views = cull.clone();
        cull.add_sun(&camera, aspect, direction, (&settings, 4096), 1);

        let mut world = matrix;
        world.w_axis += origin.extend(0.0);
        let mesh = mesh_info(0);
        let mut relative = world;
        relative.w_axis -= camera.position.extend(0.0);
        let (centre, radius) = item_sphere(&relative, &mesh);
        let seen = Frustum::new(&camera, aspect).is_none_or(|f| f.sees(centre, radius));
        let kept = |cull: &PictureCull| cull.sees_mesh(&world, (mesh.centre, mesh.radius), 1);
        prop_assert!(!seen || (kept(&cull) && kept(&views)));
        // The renderer fits the cascades to every caster, then asks each for its casters.
        let sphere = (centre + camera.position, radius);
        let fitted = fit_cascades(&camera, aspect, direction, &settings, 4096, &[sphere]);
        let cast = fitted.is_some_and(|c| c.views().iter().any(|v| touches(v, sphere.0, sphere.1)));
        prop_assert!(!cast || kept(&cull), "a caster of a cascade was dropped");
        // And it does drop: what neither has is mostly gone (the margins are small).
        views.add_sun(&camera, aspect, direction, (&settings, 4096), 0);
        let bigger = Frustum::new(&camera, aspect).is_none_or(|f| f.sees(centre, radius * 1.1 + 0.1));
        prop_assert!(bigger || !kept(&views));
    }
}
