//! The orthographic projection of [`Camera`]: sizes do not change with depth, the depth is
//! reversed, what is outside the box is culled and nothing inside it, distance fog (a distance
//! from an eye a parallel view has not) is off, the sky is one direction, and the sun's shadow
//! and its contact part stay. Rendering tests need a GPU adapter and skip with a message without
//! one (`ATLAS_TEST_GPU=software` draws with the software one).

use atlas_math::{Mat4, Real, Transform, Vec3, Vec4};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

use crate::cull::Frustum;
use crate::lighting::sky_color;
use crate::shadow::slice_sphere;
use crate::shadow_tests::gpu;
use crate::{Camera, ContactShadow, DrawItem, Light, MeshData, Renderer, SceneLighting, SunShadow};

const SIZE: u32 = 128;

fn flat(from: Vec3, to: Vec3, height: Real) -> Camera {
    Camera {
        ortho_height: Some(height),
        near: -50.0,
        far: 100.0,
        ..Camera::looking_at(from, to, Vec3::Y)
    }
}

fn clip(camera: &Camera, aspect: Real, p: Vec3) -> Vec4 {
    let m = Mat4::from_cols_array(&camera.view_projection(aspect).map(Real::from));
    m * Vec4::from((p - camera.position, 1.0))
}

fn cube(at: Vec3, scale: Vec3, c: [f32; 3]) -> DrawItem {
    DrawItem {
        mesh: 0,
        matrix: Transform {
            translation: at,
            scale,
            ..Transform::default()
        }
        .matrix(),
        color: [c[0], c[1], c[2], 1.0],
        texture: None,
        material: None,
    }
}

fn lighting() -> SceneLighting {
    SceneLighting {
        zenith: [0.1, 0.2, 0.6],
        horizon: [0.3, 0.5, 0.9],
        ground: [0.2, 0.15, 0.1],
        sun_color: [1.0; 3],
        sun_intensity: 1.0,
        fog_start: 5.0,
        fog_end: 20.0,
        ..SceneLighting::default()
    }
}

const LIGHT: Light = Light {
    direction: Vec3::new(0.9, -1.0, 0.2),
    ambient: 0.3,
};

fn draw(
    gpu: &Gpu,
    camera: &Camera,
    items: &[DrawItem],
    setup: impl FnOnce(&mut Renderer),
) -> Vec<u8> {
    let format = TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(gpu, format).unwrap();
    renderer.add_mesh(gpu, &MeshData::cuboid([0.5; 3])).unwrap();
    setup(&mut renderer);
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
    let target = gpu
        .create_texture("target", SIZE, SIZE, format, usage)
        .unwrap();
    renderer
        .render(gpu, &target, camera, &LIGHT, items, [0.0; 4])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
}

fn at(data: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * SIZE + x) * 4) as usize;
    [data[i], data[i + 1], data[i + 2]]
}

#[test]
fn orthographic_sizes_do_not_change_with_depth_and_depth_is_reversed() {
    let camera = flat(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, 8.0);
    // Four units up is the top edge, at any depth; the aspect widens the sides.
    for z in [-60.0, 0.0, 9.0, 30.0] {
        let c = clip(&camera, 2.0, Vec3::new(8.0, 4.0, z));
        assert!((c.w - 1.0).abs() < 1.0e-9, "{c}");
        assert!(
            (c.x - 1.0).abs() < 1.0e-6 && (c.y - 1.0).abs() < 1.0e-6,
            "{c}"
        );
    }
    let depth = |z: Real| clip(&camera, 2.0, Vec3::new(0.0, 0.0, z)).z;
    // Near is 50 m behind the eye (z = 60), far 100 m ahead (z = -90).
    assert!((depth(60.0) - 1.0).abs() < 1.0e-6 && depth(-90.0).abs() < 1.0e-6);
    assert!(depth(1.0) > depth(0.0) && depth(0.0) > depth(-1.0));
}

#[test]
fn an_orthographic_view_culls_outside_its_box_only() {
    let camera = flat(Vec3::ZERO, Vec3::NEG_Z, 8.0);
    let view = Frustum::new(&camera, 2.0).unwrap();
    // Behind the eye but in front of the near plane, and far ahead: the same size, both seen.
    for p in [
        Vec3::new(7.9, 3.9, -80.0),
        Vec3::new(-7.9, -3.9, 40.0),
        Vec3::new(8.9, 0.0, -5.0),
    ] {
        assert!(view.sees(p, 1.0), "{p}");
    }
    for p in [
        Vec3::new(9.1, 0.0, -80.0),
        Vec3::new(0.0, -5.1, -5.0),
        Vec3::new(0.0, 0.0, 51.1),
    ] {
        assert!(!view.sees(p, 1.0), "{p}");
    }
}

#[test]
fn a_slice_of_an_orthographic_view_is_bounded_by_its_sphere() {
    let camera = flat(Vec3::new(3.0, 2.0, 5.0), Vec3::new(0.0, 1.0, 0.0), 6.0);
    let (centre, radius) = slice_sphere(&camera, 1.5, 4.0, 20.0);
    for depth in [4.0, 20.0] {
        for (x, y) in [(4.5, 3.0), (-4.5, 3.0), (4.5, -3.0), (-4.5, -3.0)] {
            let corner = camera.position + camera.rotation * Vec3::new(x, y, -depth);
            assert!(corner.distance(centre) <= radius + 1.0e-9, "{corner}");
        }
    }
    assert!(radius < 10.0, "no larger than the box needs: {radius}");
}

#[test]
fn orthographic_draws_the_scene_without_fog_of_the_eye() {
    let Some(gpu) = gpu() else { return };
    let items = [cube(Vec3::ZERO, Vec3::splat(2.0), [0.6, 0.3, 0.1])];
    // The eye's place along its axis is no part of a parallel view: the same picture from 5 m
    // and from 45 m, though the fog of a perspective view hides everything past 20 m.
    let pictures: Vec<Vec<u8>> = [5.0, 45.0]
        .iter()
        .map(|d| {
            let camera = flat(Vec3::new(0.0, 0.0, *d), Vec3::ZERO, 4.0);
            draw(&gpu, &camera, &items, |r| r.set_lighting(Some(lighting())))
        })
        .collect();
    let (near, far) = (
        at(&pictures[0], SIZE / 2, SIZE / 2),
        at(&pictures[1], SIZE / 2, SIZE / 2),
    );
    assert!(
        near.iter().zip(far).all(|(a, b)| a.abs_diff(b) <= 1),
        "{near:?} {far:?}"
    );
    assert!(
        near[0] > near[2],
        "the cube's own colour, no blue: {near:?}"
    );
    // The cube is half the view high, wherever the eye is.
    let covered = (0..SIZE)
        .filter(|y| at(&pictures[1], SIZE / 2, *y)[0] > at(&pictures[1], SIZE / 2, *y)[2])
        .count();
    assert!((62..=66).contains(&covered), "{covered} rows");
    // A perspective view keeps its fog.
    let lens = Camera::looking_at(Vec3::new(0.0, 0.0, 45.0), Vec3::ZERO, Vec3::Y);
    let fogged = draw(&gpu, &lens, &items, |r| r.set_lighting(Some(lighting())));
    let p = at(&fogged, SIZE / 2, SIZE / 2);
    assert!(p[2] > p[0], "{p:?}");
}

#[test]
fn an_orthographic_sky_is_the_colour_of_its_one_direction() {
    let Some(gpu) = gpu() else { return };
    let camera = flat(Vec3::ZERO, Vec3::new(0.0, 1.0, -1.0), 4.0);
    let data = draw(&gpu, &camera, &[], |r| r.set_lighting(Some(lighting())));
    let want = sky_color(0.5_f32.sqrt(), [0.0; 3], &lighting()).map(|v| v * 255.0);
    for (x, y) in [(2, 2), (64, 64), (125, 120)] {
        let p = at(&data, x, y);
        for (a, b) in p.iter().zip(want) {
            assert!((f32::from(*a) - b).abs() <= 1.5, "{p:?} {want:?}");
        }
    }
}

#[test]
fn an_orthographic_view_keeps_the_suns_shadow_and_its_contact() {
    let Some(gpu) = gpu() else { return };
    let grey = [0.8; 3];
    let items = [
        cube(Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 1.0, 20.0), grey),
        cube(Vec3::new(0.0, 0.5, 0.0), Vec3::ONE, grey),
    ];
    let camera = flat(Vec3::new(8.0, 8.0, 4.0), Vec3::ZERO, 6.0);
    let plain = draw(&gpu, &camera, &items, |_| {});
    let shadowed = draw(&gpu, &camera, &items, |r| {
        r.set_sun_shadow(Some(SunShadow::default()));
    });
    let contact = draw(&gpu, &camera, &items, |r| {
        r.set_sun_shadow(Some(SunShadow::default()));
        r.set_contact_shadow(Some(ContactShadow {
            thickness: 0.5,
            ..ContactShadow::default()
        }));
    });
    let only_contact = draw(&gpu, &camera, &items, |r| {
        r.set_sun_shadow(Some(SunShadow {
            // Too far up to darken anything: what is darker comes from the ray alone.
            depth_bias: 1.0e6,
            ..SunShadow::default()
        }));
        r.set_contact_shadow(Some(ContactShadow {
            thickness: 0.5,
            ..ContactShadow::default()
        }));
    });
    let darker = |a: &[u8], b: &[u8]| {
        (0..SIZE * SIZE)
            .filter(|i| b[(*i * 4) as usize].saturating_add(40) < a[(*i * 4) as usize])
            .count()
    };
    let (cast, both) = (darker(&plain, &shadowed), darker(&plain, &contact));
    let (wrong, ray) = (darker(&shadowed, &contact), darker(&plain, &only_contact));
    println!("cast {cast} both {both} wrong {wrong} ray {ray}");
    assert!((50..3000).contains(&cast), "a shadow of the cube: {cast}");
    assert!(both >= cast, "the shadow stays");
    // The ray finds the foot of the cube and agrees with the map.
    assert!(ray > 5 && ray < cast + 100, "the contact part: {ray}");
    assert!(wrong < 100, "{wrong} pixels darkened");
}
