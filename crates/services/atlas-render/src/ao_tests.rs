//! Cheap ambient occlusion (PP-4a): off, the frame of before it bit for bit with no pass and no
//! texture; on, the depth prepass drawn without contact shadows, the normal rebuilt from depth, a
//! bare floor left alone, the floor beside a box darkened and nothing past the radius, and only
//! the ambient light touched. Rendering tests need a GPU adapter and skip with a message without
//! one.

use atlas_config::{Config, Configurable, Layer};
use atlas_math::{Quat, Real, Transform, Vec3};
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};
use atlas_shader::MaterialType;

use crate::lights_tests::sky;
use crate::shaders::{self, Program};
use crate::shadow_tests::{camera, cube_on_floor, gpu, red, SIZE};
use crate::{
    AlphaMode, AoMode, Camera, CameraClear, CameraStack, ContactShadow, DrawItem, Light, Material,
    MeshData, RenderSettings, Renderer, StackCamera, SunShadow, Surface, ViewSize, ViewTexture,
};

/// The lit shader and the material template as they were before PP-4a.
const LIT_BEFORE: &str = include_str!("../tests/fixtures/lit_before_pp4a.wgsl");
const PBR_BEFORE: &str = include_str!("../tests/fixtures/pbr_before_pp4a.wgsl");

const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
/// Light from everywhere and none from the sun: a surface shows its colour, darkened by the
/// occlusion alone.
const AMBIENT: Light = Light {
    direction: Vec3::NEG_Y,
    ambient: 1.0,
};

fn target(gpu: &Gpu, (width, height): (u32, u32)) -> Texture {
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
    gpu.create_texture("target", width, height, FORMAT, usage)
        .unwrap()
}

fn draw(
    gpu: &Gpu,
    r: &mut Renderer,
    camera: &Camera,
    light: &Light,
    items: &[DrawItem],
) -> Vec<u8> {
    let target = target(gpu, (SIZE, SIZE));
    r.render(gpu, &target, camera, light, items, [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    let errors = gpu.take_errors();
    assert!(
        errors.is_empty(),
        "GPU validation must be clean: {errors:?}"
    );
    gpu.read_texture(&target).unwrap()
}

fn placed(mesh: usize, translation: Vec3, rotation: Quat) -> DrawItem {
    let place = Transform {
        translation,
        rotation,
        ..Transform::default()
    };
    DrawItem {
        mesh,
        matrix: place.matrix(),
        color: [0.8, 0.8, 0.8, 1.0],
        texture: None,
        material: None,
    }
}

fn draws(r: &Renderer, pass: &str) -> bool {
    r.frame_graph_json()
        .contains(&format!("\"name\":\"{pass}\""))
}

/// The box on a floor in ambient light alone, with `mode`.
fn box_on_floor(gpu: &Gpu, camera: &Camera, mode: AoMode) -> Vec<u8> {
    let mut r = Renderer::new(gpu, FORMAT).unwrap();
    r.set_ambient_occlusion(mode);
    let items = cube_on_floor(gpu, &mut r);
    draw(gpu, &mut r, camera, &AMBIENT, &items)
}

#[test]
fn ao_off_is_bit_identical_and_has_no_pass() {
    let Some(gpu) = gpu() else { return };
    let before = Surface::compile(
        MaterialType::standard(),
        &[
            ("atlas::lit_common", "lit_before_pp4a.wgsl", LIT_BEFORE),
            ("atlas::pbr", "pbr_before_pp4a.wgsl", PBR_BEFORE),
        ]
        .map(|(name, file, text)| (name.to_owned(), file.to_owned(), text.to_owned())),
    )
    .unwrap();
    let light = Light {
        direction: Vec3::new(1.0, -1.5, 0.3),
        ambient: 0.4,
    };
    for (lighting, shadows, samples) in [
        (None, false, 1),
        (None, true, 1),
        (Some(sky()), true, 1),
        (Some(sky()), true, 4),
    ] {
        for material in [false, true] {
            let case = format!("{} {shadows} {samples} {material}", lighting.is_some());
            let picture = |r: &mut Renderer, old: bool| {
                r.set_lighting(lighting);
                r.set_sun_shadow(shadows.then(SunShadow::default));
                r.set_contact_shadow(shadows.then(ContactShadow::default));
                let mut items = cube_on_floor(&gpu, r);
                if material {
                    let standard = Material::default();
                    let id = if old {
                        r.add_surface_material(&gpu, &standard.of_standard(&before))
                    } else {
                        r.add_material(&gpu, &standard)
                    };
                    let id = id.unwrap();
                    for item in &mut items {
                        item.material = Some(id);
                    }
                }
                draw(&gpu, r, &camera(), &light, &items)
            };
            let made = || Renderer::with_samples(&gpu, FORMAT, samples).unwrap();
            let mut old = made();
            old.set_shader_source(&gpu, LIT_BEFORE).unwrap();
            let expected = picture(&mut old, true);

            let mut now = made();
            assert_eq!(now.ambient_occlusion(), AoMode::Off, "off by default");
            assert!(picture(&mut now, false) == expected, "{case}: off");
            assert!(!draws(&now, "ambient-occlusion"), "{case}");
            assert_eq!(draws(&now, "depth-prepass"), shadows, "{case}");
            assert_eq!(now.frame_graph_json(), old.frame_graph_json(), "{case}");
            assert!(now.occlusion_term().is_none(), "{case}: no texture");

            now.set_ambient_occlusion(AoMode::Cheap);
            assert!(picture(&mut now, false) != expected, "{case}: on shows");
            now.set_ambient_occlusion(AoMode::Off);
            assert!(picture(&mut now, false) == expected, "{case}: off again");
            assert!(
                now.occlusion_term().is_none(),
                "{case}: the texture is freed"
            );
        }
    }
}

#[test]
fn ao_on_draws_the_prepass_without_contact_shadows() {
    let Some(gpu) = gpu() else { return };
    for samples in [1, 4] {
        let mut r = Renderer::with_samples(&gpu, FORMAT, samples).unwrap();
        r.set_ambient_occlusion(AoMode::Cheap);
        let items = cube_on_floor(&gpu, &mut r);
        draw(&gpu, &mut r, &camera(), &AMBIENT, &items);
        let json = r.frame_graph_json();
        let at = |pass: &str| {
            json.find(&format!("\"name\":\"{pass}\""))
                .unwrap_or_else(|| panic!("no {pass}: {json}"))
        };
        assert!(at("depth-prepass") < at("ambient-occlusion"), "{json}");
        assert!(at("ambient-occlusion") < at("scene"), "{json}");
        assert!(!draws(&r, "shadow"), "{json}");
    }
}

/// The occlusion pass writing the normal it rebuilds, each part moved to 0..1, in the place of
/// its term.
fn normals_source() -> String {
    let source = shaders::source(Program::Occlusion).unwrap();
    assert_eq!(source.matches("fn fs_occlusion(").count(), 1);
    format!(
        "{}
@fragment
fn fs_occlusion(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {{
    let texel = vec2<i32>(at.xy);
    return vec4<f32>(0.5 + 0.5 * occlusion_normal(texel, occlusion_depth(texel)), 1.0);
}}
",
        source.replace("fn fs_occlusion(", "fn fs_term(")
    )
}

#[test]
fn the_normal_from_depth_matches_a_known_plane() {
    let source = normals_source();
    atlas_shader::validate_wgsl("normals", &source).unwrap();
    let Some(gpu) = gpu() else { return };
    let turns = [
        Quat::IDENTITY,
        Quat::from_rotation_z(0.6),
        Quat::from_rotation_x(-0.3),
        Quat::from_rotation_x(1.2),
    ];
    for centre in [Vec3::ZERO, Vec3::new(1.0e6, -2.0e5, 5.0e5)] {
        for ortho_height in [None, Some(6.0)] {
            for turn in turns {
                let mut r = Renderer::new(&gpu, FORMAT).unwrap();
                r.set_ambient_occlusion(AoMode::Cheap);
                let plane = r
                    .add_mesh(&gpu, &MeshData::cuboid([20.0, 0.01, 20.0]))
                    .unwrap();
                let items = [placed(plane, centre, turn)];
                let eye = Vec3::new(1.0, 3.0, 4.0);
                let mut camera = Camera::looking_at(centre + eye, centre, Vec3::Y);
                camera.ortho_height = ortho_height;
                // The first frame makes the pass, the second draws with the other text.
                draw(&gpu, &mut r, &camera, &AMBIENT, &items);
                r.draw_occlusion_with(&gpu, &source).unwrap();
                draw(&gpu, &mut r, &camera, &AMBIENT, &items);
                let picture = gpu.read_texture(r.occlusion_term().unwrap()).unwrap();
                let up = turn * Vec3::Y;
                let normal = if up.dot(eye) < 0.0 { -up } else { up };
                for y in (SIZE / 2 - 32..SIZE / 2 + 32).step_by(7) {
                    for x in (SIZE / 2 - 32..SIZE / 2 + 32).step_by(7) {
                        let i = ((y * SIZE + x) * 4) as usize;
                        let part = |k: usize| Real::from(picture[i + k]) / 255.0 * 2.0 - 1.0;
                        let seen = Vec3::new(part(0), part(1), part(2));
                        assert!(
                            (seen - normal).abs().max_element() < 0.02,
                            "{centre:?} {ortho_height:?} {x},{y}: {seen:?}, not {normal:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn an_open_floor_is_not_darkened() {
    let Some(gpu) = gpu() else { return };
    let above = Camera::looking_at(Vec3::new(0.0, 6.0, 2.0), Vec3::ZERO, Vec3::Y);
    let along = Camera::looking_at(
        Vec3::new(0.0, 0.6, 6.0),
        Vec3::new(0.0, 0.0, -40.0),
        Vec3::Y,
    );
    let near = Camera::looking_at(Vec3::new(0.0, 0.3, 0.3), Vec3::ZERO, Vec3::Y);
    let parallel = Camera {
        ortho_height: Some(8.0),
        ..above
    };
    for (case, camera) in [above, along, near, parallel].iter().enumerate() {
        let picture = |mode: AoMode| {
            let mut r = Renderer::new(&gpu, FORMAT).unwrap();
            r.set_ambient_occlusion(mode);
            let floor = r
                .add_mesh(&gpu, &MeshData::cuboid([60.0, 0.05, 60.0]))
                .unwrap();
            let items = [placed(floor, Vec3::new(0.0, -0.05, 0.0), Quat::IDENTITY)];
            draw(&gpu, &mut r, camera, &AMBIENT, &items)
        };
        assert!(
            picture(AoMode::Cheap) == picture(AoMode::Off),
            "camera {case}: a floor does not occlude itself"
        );
    }
}

#[test]
fn a_box_darkens_the_floor_beside_it() {
    let Some(gpu) = gpu() else { return };
    // `red` reads the picture of a perspective view: the same eye.
    let off = box_on_floor(&gpu, &camera(), AoMode::Off);
    let on = box_on_floor(&gpu, &camera(), AoMode::Cheap);
    // The front face of the box is at z = 0.5.
    let floor = |z: Real| Vec3::new(0.0, 0.0, z);
    let lost = |p: Vec3| i32::from(red(&off, p)) - i32::from(red(&on, p));
    assert!(lost(floor(0.56)) >= 15, "{}", lost(floor(0.56)));
    assert!(lost(floor(0.56)) > lost(floor(0.85)), "it fades out");
    // Past the radius (0.5 m) and the pixels of the blur nothing changes, nor on the open faces.
    for p in [
        floor(1.2),
        floor(2.5),
        Vec3::new(2.0, 0.0, 1.0),
        Vec3::new(0.0, 1.0, 0.0),
    ] {
        assert_eq!(lost(p), 0, "{p:?}");
    }
}

#[test]
fn a_box_darkens_the_floor_in_a_parallel_view() {
    let Some(gpu) = gpu() else { return };
    let camera = Camera {
        ortho_height: Some(8.0),
        ..camera()
    };
    let off = box_on_floor(&gpu, &camera, AoMode::Off);
    let on = box_on_floor(&gpu, &camera, AoMode::Cheap);
    let darker = off
        .chunks_exact(4)
        .zip(on.chunks_exact(4))
        .filter(|(a, b)| i32::from(a[0]) - i32::from(b[0]) >= 15)
        .count();
    let all = (SIZE * SIZE) as usize;
    assert!(darker > 50 && darker < all / 10, "{darker} of {all}");
}

#[test]
fn ao_does_not_touch_the_sun_or_emissive() {
    let Some(gpu) = gpu() else { return };
    let glow = Material {
        emissive: [0.1, 0.2, 0.3],
        ..Material::default()
    };
    for lighting in [None, Some(sky())] {
        for material in [false, true] {
            let picture = |mode: AoMode, ambient: f32| {
                let mut r = Renderer::new(&gpu, FORMAT).unwrap();
                r.set_ambient_occlusion(mode);
                r.set_lighting(lighting);
                let id = r.add_material(&gpu, &glow).unwrap();
                let mut items = cube_on_floor(&gpu, &mut r);
                for item in items.iter_mut().filter(|_| material) {
                    item.material = Some(id);
                }
                let light = Light {
                    direction: Vec3::new(0.4, -1.0, -0.6),
                    ambient,
                };
                draw(&gpu, &mut r, &camera(), &light, &items)
            };
            let case = format!("{} {material}", lighting.is_some());
            assert!(
                picture(AoMode::Cheap, 0.0) == picture(AoMode::Off, 0.0),
                "{case}: without ambient light nothing changes"
            );
            assert!(
                picture(AoMode::Cheap, 0.5) != picture(AoMode::Off, 0.5),
                "{case}: the ambient light is darkened"
            );
        }
    }
}

/// A surface that is not in the prepass does not take the occlusion of what is behind it.
#[test]
fn a_blended_pane_in_front_of_a_corner_is_not_darkened() {
    let Some(gpu) = gpu() else { return };
    let picture = |mode: AoMode| {
        let mut r = Renderer::new(&gpu, FORMAT).unwrap();
        r.set_ambient_occlusion(mode);
        let mut items = cube_on_floor(&gpu, &mut r);
        let mut pane = MeshData::cuboid([3.0, 3.0, 0.01]);
        pane.alpha = AlphaMode::Blend;
        let pane = r.add_mesh(&gpu, &pane).unwrap();
        let turn = Quat::from_rotation_x(Real::to_radians(-45.0));
        items.push(placed(pane, Vec3::new(0.0, 2.5, 2.5), turn));
        draw(&gpu, &mut r, &camera(), &AMBIENT, &items)
    };
    // The pane covers the whole picture.
    let same = picture(AoMode::Off) == picture(AoMode::Cheap);
    assert!(same, "the picture changed"); // no `assert_eq`: it would print every pixel
}

/// The term belongs to the main camera: a camera of the stack and a view draw without it, and
/// leave the main picture as it is.
#[test]
fn the_other_cameras_of_a_frame_draw_without_it() {
    let Some(gpu) = gpu() else { return };
    let small = target(&gpu, (SIZE, SIZE));
    let picture = |mode: AoMode, stacked: bool, view: bool| {
        let mut r = Renderer::new(&gpu, FORMAT).unwrap();
        r.set_ambient_occlusion(mode);
        let items = cube_on_floor(&gpu, &mut r);
        let main = Camera::looking_at(Vec3::new(3.0, 2.0, 3.0), Vec3::ZERO, Vec3::Y);
        // The stacked camera draws everything again over a cleared picture.
        let cameras = [StackCamera {
            camera: camera(),
            layers: u32::MAX,
            clear: CameraClear::Colour,
        }];
        let stack = CameraStack {
            cameras: &cameras[..usize::from(stacked)],
            ..CameraStack::default()
        };
        if view {
            let map = ViewTexture {
                name: "map",
                texture: None,
                size: ViewSize::Fixed(48, 32),
                camera: camera(),
                stack: CameraStack::default(),
            };
            r.render_views(&gpu, &small, &[map], &AMBIENT, &items, [0.0; 4])
                .unwrap();
        }
        r.render_stack(&gpu, &small, (&main, &stack), &AMBIENT, &items, [0.0; 4])
            .unwrap();
        assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
        gpu.read_texture(&small).unwrap()
    };
    let (off, on) = (AoMode::Off, AoMode::Cheap);
    let same = picture(on, false, false) == picture(off, false, false);
    assert!(!same, "the occlusion changed nothing");
    assert!(
        picture(on, true, false) == picture(off, true, false),
        "stack"
    );
    assert!(
        picture(on, false, true) == picture(on, false, false),
        "view"
    );
}

#[test]
fn the_term_follows_the_size_the_scene_is_drawn_at() {
    let Some(gpu) = gpu() else { return };
    let settings = RenderSettings {
        scale: 0.5,
        ao: AoMode::Cheap,
        ..RenderSettings::default()
    };
    let mut r = Renderer::with_settings(&gpu, FORMAT, &settings).unwrap();
    assert_eq!(r.ambient_occlusion(), AoMode::Cheap, "from the settings");
    let mut items = cube_on_floor(&gpu, &mut r);
    let material = r.add_material(&gpu, &Material::default()).unwrap();
    items[1].material = Some(material);
    for (size, drawn) in [((256, 128), (128, 64)), ((96, 200), (48, 100))] {
        let target = target(&gpu, size);
        r.render(&gpu, &target, &camera(), &AMBIENT, &items, [0.0; 4])
            .unwrap();
        assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
        let term = r.occlusion_term().unwrap();
        assert_eq!((term.width(), term.height()), drawn);
    }
}

#[test]
fn a_refused_occlusion_pass_is_off_with_one_warning() {
    let Some(gpu) = gpu() else { return };
    gpu.inject_pipeline_failure_of("atlas-render occlusion", u32::MAX);
    let mut r = Renderer::new(&gpu, FORMAT).unwrap();
    r.set_ambient_occlusion(AoMode::Cheap);
    let items = cube_on_floor(&gpu, &mut r);
    let mut warnings = Vec::new();
    for _ in 0..2 {
        draw(&gpu, &mut r, &camera(), &AMBIENT, &items);
        warnings.extend(r.take_warnings());
        assert!(!draws(&r, "ambient-occlusion") && !draws(&r, "depth-prepass"));
    }
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let text = warnings[0].to_string();
    assert!(text.contains("the ambient occlusion"), "{text}");
}

#[test]
fn the_setting_names_every_mode_and_is_off_by_default() {
    for mode in AoMode::ALL {
        assert_eq!(AoMode::from_name(mode.name()), Some(mode));
    }
    assert_eq!(AoMode::from_name("gtao"), None, "not built yet");
    let mut config = Config::new(RenderSettings::specs()).unwrap();
    assert_eq!(RenderSettings::read(&config).ao, AoMode::Off);
    config
        .set(Layer::Project, "render.post.ao", "cheap".into())
        .unwrap();
    assert_eq!(RenderSettings::read(&config).ao, AoMode::Cheap);
    let unknown = config.set(Layer::Project, "render.post.ao", "gtao".into());
    assert!(unknown.is_err());
}
