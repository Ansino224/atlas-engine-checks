//! Textured meshes: UVs on the built-in shapes, texture upload, colour space, and drawing.

use atlas_math::{Transform, Vec3};
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};

use crate::{Camera, DrawItem, Light, MeshData, Renderer};

pub(crate) const SIZE: u32 = 128;

pub(crate) fn gpu() -> Option<Gpu> {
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

fn target(gpu: &Gpu) -> Texture {
    gpu.create_texture(
        "target",
        SIZE,
        SIZE,
        TextureFormat::Rgba8Unorm,
        TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
    )
    .unwrap()
}

pub(crate) fn item(texture: Option<usize>, x: f64, color: [f32; 4]) -> DrawItem {
    DrawItem {
        mesh: 0,
        matrix: Transform {
            translation: Vec3::new(x, 0.0, 0.0),
            ..Transform::default()
        }
        .matrix(),
        color,
        texture,
        material: None,
    }
}

pub(crate) fn renderer(gpu: &Gpu) -> Renderer {
    let mut r = Renderer::new(gpu, TextureFormat::Rgba8Unorm).unwrap();
    r.add_mesh(gpu, &MeshData::cuboid([1.0; 3])).unwrap();
    r
}

pub(crate) fn picture(r: &mut Renderer, gpu: &Gpu, items: &[DrawItem]) -> Vec<u8> {
    let t = target(gpu);
    let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::new(0.0, 0.0, -1.0),
        ambient: 0.2,
    };
    r.render(gpu, &t, &camera, &light, items, [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&t).unwrap()
}

pub(crate) fn at(data: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * SIZE + x) * 4) as usize;
    [data[i], data[i + 1], data[i + 2], data[i + 3]]
}

fn close(a: [u8; 4], b: [u8; 4], tolerance: u8) -> bool {
    a.iter().zip(&b).all(|(x, y)| x.abs_diff(*y) <= tolerance)
}

/// The columns between which the lit pixels of row `y` lie.
pub(crate) fn extent(data: &[u8], y: u32) -> (u32, u32) {
    let lit: Vec<u32> = (0..SIZE)
        .filter(|&x| at(data, x, y)[..3] != [0, 0, 0])
        .collect();
    (*lit.first().unwrap(), *lit.last().unwrap())
}

#[test]
fn the_built_in_shapes_carry_uvs_inside_the_unit_square() {
    for (name, mesh) in [
        ("cuboid", MeshData::cuboid([1.0, 2.0, 3.0])),
        ("sphere", MeshData::uv_sphere(1.0, 8)),
        ("cone", MeshData::cone(1.0, 2.0, 8)),
    ] {
        assert_eq!(mesh.uvs.len(), mesh.positions.len(), "{name}");
        assert!(
            mesh.uvs.iter().flatten().all(|c| (0.0..=1.0).contains(c)),
            "{name}"
        );
        mesh.validate().unwrap();
    }
    let cube = MeshData::cuboid([1.0; 3]);
    for face in cube.uvs.chunks(4) {
        let mut corners = face.to_vec();
        corners.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(
            corners,
            [[0.0, 0.0], [0.0, 1.0], [1.0, 0.0], [1.0, 1.0]],
            "each face maps the whole texture"
        );
    }
}

/// Seen from outside, `u` grows to the right and `v` grows downwards on every triangle whose
/// texture coordinates are not degenerate: the image is neither mirrored nor upside down.
fn reads_right_way_round(mesh: &MeshData) -> Result<(), String> {
    let point = |i: u32| Vec3::from(mesh.positions[i as usize].map(f64::from));
    let uv = |i: u32| mesh.uvs[i as usize].map(f64::from);
    for tri in mesh.indices.chunks_exact(3) {
        let (e1, e2) = (point(tri[1]) - point(tri[0]), point(tri[2]) - point(tri[0]));
        let (u0, u1, u2) = (uv(tri[0]), uv(tri[1]), uv(tri[2]));
        let (du1, dv1, du2, dv2) = (u1[0] - u0[0], u1[1] - u0[1], u2[0] - u0[0], u2[1] - u0[1]);
        let det = du1 * dv2 - du2 * dv1;
        let outward = e1.cross(e2);
        if det.abs() < 1e-9 || outward.length() < 1e-9 {
            continue;
        }
        // The world directions in which u and v grow.
        let right = (e1 * dv2 - e2 * dv1) / det;
        let down = (e2 * du1 - e1 * du2) / det;
        if down.cross(right).dot(outward) <= 0.0 {
            return Err(format!("triangle {tri:?} reads mirrored or upside down"));
        }
    }
    Ok(())
}

#[test]
fn the_built_in_shapes_follow_one_uv_convention() {
    for (name, mesh) in [
        ("cuboid", MeshData::cuboid([1.0, 2.0, 3.0])),
        ("cone", MeshData::cone(1.0, 2.0, 8)),
    ] {
        reads_right_way_round(&mesh).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    // The side faces of the box carry the top of the picture up.
    let cube = MeshData::cuboid([1.0; 3]);
    for (position, uv) in cube.positions.iter().zip(&cube.uvs).take(8) {
        let top = position[1] > 0.0;
        assert_eq!(uv[1] == 0.0, top, "{position:?} {uv:?}");
    }
}

#[test]
#[expect(clippy::float_cmp, reason = "the compared values are exact")]
fn builtin_sphere_uv_matches_gltf_convention() {
    // glTF: v grows downwards, (0, 0) is the top left of the picture.
    let rings = 6_usize;
    let slices = rings * 2;
    let sphere = MeshData::uv_sphere(1.0, 6);
    let at = |ring: usize, slice: usize| sphere.uvs[ring * (slices + 1) + slice];
    for slice in 0..=slices {
        assert_eq!(at(0, slice)[1], 0.0, "the north pole is the top row");
        assert_eq!(at(rings, slice)[1], 1.0, "the south pole is the bottom row");
    }
    assert_eq!(at(3, 6), [0.5, 0.5], "the equator, half way round");
    assert!((at(2, 3)[1] - 1.0 / 3.0).abs() < 1e-6, "{:?}", at(2, 3));
    // Seen from outside, u grows eastwards (to the right with north up).
    reads_right_way_round(&sphere).unwrap();
}

#[test]
fn a_mesh_may_have_no_uvs_but_not_a_wrong_number_or_a_bad_value() {
    let mut mesh = MeshData::cuboid([1.0; 3]);
    mesh.uvs.clear();
    mesh.validate().unwrap();
    mesh.uvs = vec![[0.0, 0.0]; 5];
    assert!(mesh
        .validate()
        .unwrap_err()
        .to_string()
        .contains("ATL-RENDER-0001"));
    let mut bad = MeshData::cuboid([1.0; 3]);
    bad.uvs[3] = [f32::NAN, 0.0];
    assert!(bad.validate().is_err());
}

#[test]
fn a_texture_needs_a_size_and_exactly_that_much_data() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    for (w, h, len) in [(0, 2, 0), (2, 0, 0), (2, 2, 15), (2, 2, 17), (1, 1, 3)] {
        let message = r
            .add_texture(&gpu, w, h, &vec![255; len], false)
            .unwrap_err()
            .to_string();
        assert!(
            message.contains("ATL-RENDER-0012"),
            "{w}x{h} with {len} bytes: {message}"
        );
    }
    assert_eq!(r.add_texture(&gpu, 2, 2, &[255; 16], false).unwrap(), 0);
    assert_eq!(
        r.add_texture(&gpu, 1, 1, &[255; 4], true).unwrap(),
        1,
        "ids count from 0"
    );
}

#[test]
fn an_unknown_texture_id_is_a_coded_error() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    let t = target(&gpu);
    let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::new(0.0, 0.0, -1.0),
        ambient: 0.2,
    };
    let message = r
        .render(
            &gpu,
            &t,
            &camera,
            &light,
            &[item(Some(3), 0.0, [1.0; 4])],
            [0.0; 4],
        )
        .unwrap_err()
        .to_string();
    assert!(
        message.contains("ATL-RENDER-0011") && message.contains('3'),
        "{message}"
    );
}

#[test]
fn the_last_texture_id_works_and_the_next_one_does_not() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    r.add_texture(&gpu, 1, 1, &[255; 4], false).unwrap();
    let second = r.add_texture(&gpu, 1, 1, &[255, 0, 0, 255], false).unwrap();
    assert_eq!(second, 1);
    let t = target(&gpu);
    let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::new(0.0, 0.0, -1.0),
        ambient: 0.2,
    };
    r.render(
        &gpu,
        &t,
        &camera,
        &light,
        &[item(Some(1), 0.0, [1.0; 4])],
        [0.0; 4],
    )
    .unwrap();
    let message = r
        .render(
            &gpu,
            &t,
            &camera,
            &light,
            &[item(Some(2), 0.0, [1.0; 4])],
            [0.0; 4],
        )
        .unwrap_err()
        .to_string();
    assert!(message.contains("ATL-RENDER-0011"), "{message}");
}

#[test]
fn a_solid_texture_colours_the_surface_and_multiplies_the_item_colour() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    let red = r.add_texture(&gpu, 1, 1, &[255, 0, 0, 255], false).unwrap();
    let plain = picture(&mut r, &gpu, &[item(None, 0.0, [1.0, 1.0, 1.0, 1.0])]);
    let textured = picture(&mut r, &gpu, &[item(Some(red), 0.0, [1.0, 1.0, 1.0, 1.0])]);
    let (w, t) = (at(&plain, 64, 64), at(&textured, 64, 64));
    assert!(w[0] > 200 && w[1] > 200 && w[2] > 200, "white cube: {w:?}");
    assert!(t[0] > 200 && t[1] < 3 && t[2] < 3, "red texture: {t:?}");
    let tinted = picture(&mut r, &gpu, &[item(Some(red), 0.0, [1.0, 0.5, 1.0, 1.0])]);
    assert!(
        close(at(&tinted, 64, 64), t, 1),
        "red times (1, 0.5, 1) is still red"
    );
    let dark = picture(&mut r, &gpu, &[item(Some(red), 0.0, [0.5, 1.0, 1.0, 1.0])]);
    let d = at(&dark, 64, 64);
    assert!(
        d[0].abs_diff(t[0] / 2) <= 2,
        "item colour halves the red: {d:?} against {t:?}"
    );
}

#[test]
fn a_checker_texture_shows_its_four_texels_on_a_face() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    // Row 0: red, green. Row 1: blue, white.
    let texels = [
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
    ];
    let checker = r.add_texture(&gpu, 2, 2, &texels, false).unwrap();
    let data = picture(&mut r, &gpu, &[item(Some(checker), 0.0, [1.0; 4])]);
    let (left, right) = extent(&data, 64);
    let width = right - left;
    // Quarter and three quarters across the face, and the same vertically.
    let (qx, tx) = (left + width / 4, left + 3 * width / 4);
    let (top, bottom) = {
        let column: Vec<u32> = (0..SIZE)
            .filter(|&y| at(&data, 64, y)[..3] != [0, 0, 0])
            .collect();
        (*column.first().unwrap(), *column.last().unwrap())
    };
    let (qy, ty) = (top + (bottom - top) / 4, top + 3 * (bottom - top) / 4);
    let sample = |x: u32, y: u32| {
        let p = at(&data, x, y);
        (p[0] > 150, p[1] > 150, p[2] > 150)
    };
    let corners = [
        sample(qx, qy),
        sample(tx, qy),
        sample(qx, ty),
        sample(tx, ty),
    ];
    // Whatever way up the face is drawn, the four corners are four different texels.
    let mut seen = corners.to_vec();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 4, "four different colours: {corners:?}");
    assert!(seen.contains(&(true, false, false)) && seen.contains(&(false, true, false)));
    assert!(seen.contains(&(false, false, true)) && seen.contains(&(true, true, true)));
}

/// An 8 by 8 picture in four quadrants: red top left, green top right, blue bottom left,
/// white bottom right (rows from the top, as uploaded).
fn quadrants() -> Vec<u8> {
    let mut rgba = Vec::new();
    for y in 0..8 {
        for x in 0..8 {
            rgba.extend(match (x < 4, y < 4) {
                (true, true) => [255, 0, 0, 255],
                (false, true) => [0, 255, 0, 255],
                (true, false) => [0, 0, 255, 255],
                (false, false) => [255, 255, 255, 255],
            });
        }
    }
    rgba
}

/// Which quadrant colour is at the quarter points of the lit area of the picture: top left,
/// top right, bottom left, bottom right.
fn quarter_colours(data: &[u8]) -> [(bool, bool, bool); 4] {
    let (left, right) = extent(data, 64);
    let column: Vec<u32> = (0..SIZE)
        .filter(|&y| at(data, 64, y)[..3] != [0, 0, 0])
        .collect();
    let (top, bottom) = (*column.first().unwrap(), *column.last().unwrap());
    let (qx, tx) = (left + (right - left) / 4, left + 3 * (right - left) / 4);
    let (qy, ty) = (top + (bottom - top) / 4, top + 3 * (bottom - top) / 4);
    let sample = |x: u32, y: u32| {
        let p = at(data, x, y);
        (p[0] > 150, p[1] > 150, p[2] > 150)
    };
    [
        sample(qx, qy),
        sample(tx, qy),
        sample(qx, ty),
        sample(tx, ty),
    ]
}

#[test]
fn asymmetric_texture_shows_same_way_up_on_builtin_and_imported() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    // A square as an imported glTF model has it: uv (0, 0) at its top left corner.
    let imported = r
        .add_mesh(
            &gpu,
            &MeshData {
                positions: vec![
                    [-1.0, -1.0, 1.0],
                    [1.0, -1.0, 1.0],
                    [1.0, 1.0, 1.0],
                    [-1.0, 1.0, 1.0],
                ],
                normals: vec![[0.0, 0.0, 1.0]; 4],
                indices: vec![0, 1, 2, 0, 2, 3],
                uvs: vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
                double_sided: false,
                alpha: crate::AlphaMode::Opaque,
                tangents: Vec::new(),
                skin: None,
            },
        )
        .unwrap();
    let picture_id = r.add_texture(&gpu, 8, 8, &quadrants(), false).unwrap();
    let expected = [
        (true, false, false),
        (false, true, false),
        (false, false, true),
        (true, true, true),
    ];
    let builtin = picture(&mut r, &gpu, &[item(Some(picture_id), 0.0, [1.0; 4])]);
    assert_eq!(quarter_colours(&builtin), expected, "the box front face");
    let mut square = item(Some(picture_id), 0.0, [1.0; 4]);
    square.mesh = imported;
    let model = picture(&mut r, &gpu, &[square]);
    assert_eq!(quarter_colours(&model), expected, "the imported square");
}

#[test]
fn srgb_textures_are_decoded_to_linear_and_linear_ones_are_not() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    let grey = [128, 128, 128, 255];
    let encoded = r.add_texture(&gpu, 1, 1, &grey, true).unwrap();
    let linear = r.add_texture(&gpu, 1, 1, &grey, false).unwrap();
    let a = at(
        &picture(&mut r, &gpu, &[item(Some(encoded), 0.0, [1.0; 4])]),
        64,
        64,
    );
    let b = at(
        &picture(&mut r, &gpu, &[item(Some(linear), 0.0, [1.0; 4])]),
        64,
        64,
    );
    // sRGB 128 is about 0.2158 in linear light; a linear 128 is 0.502. The target is written
    // without conversion, and the light on the front face is at full strength.
    assert!(a[0].abs_diff(55) <= 3, "sRGB grey: {a:?}");
    assert!(b[0].abs_diff(128) <= 3, "linear grey: {b:?}");
}

#[test]
fn the_order_of_the_items_does_not_change_the_picture() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    let red = r.add_texture(&gpu, 1, 1, &[255, 0, 0, 255], false).unwrap();
    let blue = r.add_texture(&gpu, 1, 1, &[0, 0, 255, 255], false).unwrap();
    let items = [
        item(Some(red), -1.6, [1.0; 4]),
        item(Some(blue), 1.6, [1.0; 4]),
        item(None, 0.0, [0.0, 1.0, 0.0, 1.0]),
        item(Some(red), 0.0, [1.0; 4]),
    ];
    let forward = picture(&mut r, &gpu, &items);
    let mut reversed = items;
    reversed.reverse();
    assert_eq!(forward, picture(&mut r, &gpu, &reversed));
    let left = at(&forward, 20, 64);
    let right = at(&forward, 108, 64);
    assert!(left[0] > 150 && left[2] < 5, "red on the left: {left:?}");
    assert!(
        right[2] > 150 && right[0] < 5,
        "blue on the right: {right:?}"
    );
}

#[test]
fn untextured_items_look_exactly_as_they_did_before_textures_existed() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    let white = r.add_texture(&gpu, 1, 1, &[255; 4], false).unwrap();
    let none = picture(&mut r, &gpu, &[item(None, 0.0, [0.3, 0.6, 0.9, 1.0])]);
    let explicit = picture(
        &mut r,
        &gpu,
        &[item(Some(white), 0.0, [0.3, 0.6, 0.9, 1.0])],
    );
    assert_eq!(none, explicit, "no texture is a white texture");
}
