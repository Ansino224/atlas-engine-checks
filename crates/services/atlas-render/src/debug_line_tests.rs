//! Debug lines and shapes: thickness, depth, lifetime and the gizmo reference image.

use atlas_math::{Quat, Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::tests::{
    assert_reference, camera_at, front_light, gpu, item, pixel, CLEAR, LINE_TOLERANCE, SIZE,
};
use crate::{Camera, DrawItem, Grade, MeshData, Renderer, ToneMap};

const YELLOW: [f32; 4] = [1.0, 1.0, 0.0, 1.0];
const YELLOW_BYTES: [u8; 4] = [255, 255, 0, 255];

/// Renders `items` and then whatever `lines` queues on the renderer, into an 8-bit target.
fn render_lines(
    gpu: &Gpu,
    meshes: &[MeshData],
    cam: &Camera,
    items: &[DrawItem],
    grade: Grade,
    lines: impl FnOnce(&mut Renderer),
) -> Vec<u8> {
    let mut renderer = Renderer::new(gpu, TextureFormat::Rgba8Unorm).unwrap();
    for mesh in meshes {
        renderer.add_mesh(gpu, mesh).unwrap();
    }
    renderer.set_grade(grade);
    lines(&mut renderer);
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
        .render(gpu, &target, cam, &front_light(), items, CLEAR)
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
}

/// Every pixel that is not the clear colour, as `(x, y, rgba)`.
fn lit_pixels(data: &[u8]) -> Vec<(u32, u32, [u8; 4])> {
    let mut out = Vec::new();
    for y in 0..SIZE {
        for x in 0..SIZE {
            let p = pixel(data, x, y);
            if p != [0, 0, 0, 255] {
                out.push((x, y, p));
            }
        }
    }
    out
}

fn no_grade() -> Grade {
    Grade::default()
}

#[test]
fn a_debug_line_is_one_pixel_thick_and_spans_its_projected_length() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO);
    let data = render_lines(&gpu, &[], &cam, &[], no_grade(), |r| {
        r.debug_line(Vec3::new(-1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), YELLOW);
    });
    let lit = lit_pixels(&data);
    assert!(!lit.is_empty(), "the line must be visible");
    assert!(
        lit.iter().all(|p| p.2 == YELLOW_BYTES),
        "flat colour, no blending: {lit:?}"
    );
    assert!(
        lit.iter().all(|p| (63..=64).contains(&p.1)),
        "one row: {lit:?}"
    );
    assert!(
        lit.iter().filter(|p| p.0 == 64).count() <= 2,
        "one pixel thick"
    );
    // 105 / 6 pixels per unit at this distance: the ends are about 17.5 pixels from the centre.
    let (min_x, max_x) = (
        lit.iter().map(|p| p.0).min().unwrap(),
        lit.iter().map(|p| p.0).max().unwrap(),
    );
    assert!((45..=48).contains(&min_x), "left end {min_x}");
    assert!((80..=83).contains(&max_x), "right end {max_x}");
}

#[test]
fn debug_lines_are_hidden_behind_solid_geometry_and_visible_beside_it() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO);
    let cube = [item(0, Vec3::ZERO, [1.0, 0.0, 0.0, 1.0])];
    // A line behind the cube, wider than it.
    let data = render_lines(
        &gpu,
        &[MeshData::cuboid([0.5, 0.5, 0.5])],
        &cam,
        &cube,
        no_grade(),
        |r| {
            r.debug_line(
                Vec3::new(-2.0, 0.0, -1.0),
                Vec3::new(2.0, 0.0, -1.0),
                YELLOW,
            );
        },
    );
    let row: Vec<[u8; 4]> = [63, 64]
        .iter()
        .flat_map(|&y| (0..SIZE).map(move |x| (x, y)))
        .map(|(x, y)| pixel(&data, x, y))
        .collect();
    assert!(
        pixel(&data, 64, 64) == [255, 0, 0, 255],
        "the cube hides the middle of the line"
    );
    assert!(row.contains(&YELLOW_BYTES), "the ends beside the cube show");
    let line_x: Vec<u32> = lit_pixels(&data)
        .iter()
        .filter(|p| p.2 == YELLOW_BYTES)
        .map(|p| p.0)
        .collect();
    assert!(
        line_x.iter().all(|&x| !(56..=72).contains(&x)),
        "nothing yellow where the cube is: {line_x:?}"
    );
}

#[test]
fn a_line_in_front_of_the_cube_is_drawn_over_it() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO);
    let cube = [item(0, Vec3::ZERO, [1.0, 0.0, 0.0, 1.0])];
    let data = render_lines(
        &gpu,
        &[MeshData::cuboid([0.5, 0.5, 0.5])],
        &cam,
        &cube,
        no_grade(),
        |r| {
            r.debug_line(Vec3::new(-1.0, 0.0, 2.0), Vec3::new(1.0, 0.0, 2.0), YELLOW);
        },
    );
    let in_front = [63, 64]
        .iter()
        .any(|&y| pixel(&data, 64, y) == YELLOW_BYTES);
    assert!(in_front, "the line is nearer than the cube");
}

#[test]
fn lines_last_one_frame_and_the_next_frame_starts_empty() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO);
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let target = gpu
        .create_texture(
            "target",
            SIZE,
            SIZE,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    renderer.debug_line(Vec3::new(-1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), YELLOW);
    assert_eq!(renderer.pending_debug_lines(), 1);
    renderer
        .render(&gpu, &target, &cam, &front_light(), &[], CLEAR)
        .unwrap();
    assert_eq!(
        renderer.pending_debug_lines(),
        0,
        "drawn lines are forgotten"
    );
    assert!(!lit_pixels(&gpu.read_texture(&target).unwrap()).is_empty());
    renderer
        .render(&gpu, &target, &cam, &front_light(), &[], CLEAR)
        .unwrap();
    assert!(
        lit_pixels(&gpu.read_texture(&target).unwrap()).is_empty(),
        "nothing queued, nothing drawn"
    );
}

#[test]
fn debug_lines_ignore_exposure_and_tone_mapping() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO);
    let strong = Grade {
        tone_map: ToneMap::Aces,
        exposure_ev: 2.0,
        ..Grade::default()
    };
    let data = render_lines(&gpu, &[], &cam, &[], strong, |r| {
        r.debug_line(
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            [0.5, 0.5, 0.5, 1.0],
        );
    });
    let lit = lit_pixels(&data);
    assert!(!lit.is_empty());
    assert!(
        lit.iter()
            .all(|p| p.2[..3].iter().all(|c| (127..=128).contains(c)) && p.2[3] == 255),
        "an overlay shows its own colour: {lit:?}"
    );
}

#[test]
fn lines_with_non_finite_ends_are_dropped_and_never_reach_the_gpu() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    renderer.debug_line(Vec3::new(f64::NAN, 0.0, 0.0), Vec3::ZERO, YELLOW);
    renderer.debug_line(Vec3::ZERO, Vec3::new(0.0, f64::INFINITY, 0.0), YELLOW);
    renderer.debug_line(Vec3::ZERO, Vec3::X, [f32::NAN, 0.0, 0.0, 1.0]);
    assert_eq!(renderer.pending_debug_lines(), 0);
    renderer.debug_line(Vec3::ZERO, Vec3::X, YELLOW);
    assert_eq!(renderer.pending_debug_lines(), 1);
}

#[test]
fn a_box_is_twelve_edges_and_axes_are_three_coloured_lines() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    renderer.debug_aabb(Vec3::splat(-1.0), Vec3::splat(1.0), YELLOW);
    assert_eq!(renderer.pending_debug_lines(), 12);
    renderer.debug_axes(&Transform::default(), 2.0);
    assert_eq!(renderer.pending_debug_lines(), 15);
    let cam = camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO);
    let data = render_lines(&gpu, &[], &cam, &[], no_grade(), |r| {
        r.debug_axes(&Transform::default(), 2.0);
    });
    let lit = lit_pixels(&data);
    let has = |color: [u8; 4]| lit.iter().any(|p| p.2 == color);
    assert!(has([255, 0, 0, 255]), "x axis is red");
    assert!(has([0, 255, 0, 255]), "y axis is green");
    // The z axis points at the camera: it is a point, possibly a single blue pixel, or hidden
    // by the other two; only the first two are required to show.
    let red_x: Vec<u32> = lit
        .iter()
        .filter(|p| p.2 == [255, 0, 0, 255])
        .map(|p| p.0)
        .collect();
    assert!(
        red_x.iter().all(|&x| x >= 63),
        "the +x axis goes right of the centre"
    );
    let green_y: Vec<u32> = lit
        .iter()
        .filter(|p| p.2 == [0, 255, 0, 255])
        .map(|p| p.1)
        .collect();
    assert!(
        green_y.iter().all(|&y| y <= 64),
        "the +y axis goes up the screen (small y)"
    );
}

#[test]
fn axes_follow_the_translation_and_rotation_of_their_transform() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let transform = Transform {
        translation: Vec3::new(1.0, 2.0, 3.0),
        rotation: Quat::from_rotation_z(std::f64::consts::FRAC_PI_2),
        ..Transform::default()
    };
    renderer.debug_axes(&transform, 2.0);
    let lines = &renderer.pending_lines;
    assert_eq!(lines.len(), 3);
    let near = |a: Vec3, b: Vec3| (a - b).length() < 1e-9;
    // A quarter turn about z sends x to y, y to -x and z to z.
    assert!(
        near(lines[0].from, Vec3::new(1.0, 2.0, 3.0))
            && near(lines[0].to, Vec3::new(1.0, 4.0, 3.0))
    );
    assert!(near(lines[1].to, Vec3::new(-1.0, 2.0, 3.0)));
    assert!(near(lines[2].to, Vec3::new(1.0, 2.0, 5.0)));
    assert_eq!(
        [lines[0].color, lines[1].color, lines[2].color],
        [
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, 1.0],
            [0.0, 0.0, 1.0, 1.0]
        ]
    );
}

#[test]
fn a_box_has_each_edge_once_and_every_edge_joins_two_corners() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    renderer.debug_aabb(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 2.0, 3.0), YELLOW);
    let mut seen = Vec::new();
    for line in &renderer.pending_lines {
        let delta = (line.to - line.from).abs();
        let axes = [delta.x, delta.y, delta.z];
        assert_eq!(
            axes.iter().filter(|d| **d > 0.0).count(),
            1,
            "an edge runs along one axis"
        );
        let length: f64 = axes.iter().sum();
        assert!(
            [1.0, 2.0, 3.0].iter().any(|l| (l - length).abs() < 1e-12),
            "full edge length {length}"
        );
        let key = [line.from.to_array(), line.to.to_array()];
        assert!(!seen.contains(&key), "no edge twice");
        seen.push(key);
    }
    assert_eq!(seen.len(), 12);
}

#[test]
fn many_thousands_of_lines_draw_with_clean_validation_and_growth() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(0.0, 0.0, 30.0), Vec3::ZERO);
    let data = render_lines(&gpu, &[], &cam, &[], no_grade(), |r| {
        for i in 0..20_000_u32 {
            let f = f64::from(i) * 0.001;
            r.debug_line(
                Vec3::new(f.sin() * 5.0, f.cos() * 5.0, 0.0),
                Vec3::new(f.cos() * 6.0, f.sin() * 6.0, 1.0),
                YELLOW,
            );
        }
    });
    assert!(lit_pixels(&data).len() > 500, "a visible tangle of lines");
}

#[test]
fn lines_far_from_the_origin_render_exactly_like_lines_near_it() {
    let Some(gpu) = gpu() else { return };
    let draw = |offset: f64| {
        let cam = camera_at(Vec3::new(offset, 0.0, 6.0), Vec3::new(offset, 0.0, 0.0));
        render_lines(&gpu, &[], &cam, &[], no_grade(), |r| {
            r.debug_line(
                Vec3::new(offset - 1.0, -0.5, 0.0),
                Vec3::new(offset + 1.0, 0.5, 0.0),
                YELLOW,
            );
        })
    };
    assert_eq!(
        draw(0.0),
        draw(1.0e9),
        "camera-relative subtraction happens in f64"
    );
}

#[test]
fn a_debug_gizmo_scene_matches_its_reference_image() {
    let Some(gpu) = gpu() else { return };
    let cam = camera_at(Vec3::new(3.0, 2.5, 6.0), Vec3::ZERO);
    let cube = [item(0, Vec3::ZERO, [0.7, 0.7, 0.75, 1.0])];
    let data = render_lines(
        &gpu,
        &[MeshData::cuboid([0.5, 0.5, 0.5])],
        &cam,
        &cube,
        no_grade(),
        |r| {
            r.debug_aabb(Vec3::splat(-1.0), Vec3::splat(1.0), [1.0, 1.0, 0.0, 1.0]);
            r.debug_axes(&Transform::default(), 1.5);
            r.debug_line(
                Vec3::new(-2.0, -1.0, -2.0),
                Vec3::new(2.0, 1.5, 2.0),
                [0.2, 1.0, 1.0, 1.0],
            );
        },
    );
    assert_reference("debug_gizmos", data, LINE_TOLERANCE);
}
