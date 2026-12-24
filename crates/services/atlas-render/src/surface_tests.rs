//! Material types with a code surface: the standard type against the V1-7 shader it replaced, the
//! errors of a project's surface, what a value and a texture change, and what the renderer keeps.
//! Rendering tests need a GPU adapter and skip with a message without one.

use std::sync::Arc;

use atlas_math::{Real, Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};
use atlas_shader::{validate_wgsl, MaterialType, Param, ParamKind, TextureRole, TextureSlot};

use crate::alpha_tests::square;
use crate::{
    AlphaMode, Camera, DrawItem, Light, LightKind, LocalLight, Material, MeshData, Renderer,
    SceneLighting, SunShadow, Surface, SurfaceMaterial,
};

const SIZE: u32 = 128;
const FILE: &str = "shaders/paint.wgsl";

pub(crate) fn gpu() -> Option<Gpu> {
    let software = std::env::var("ATLAS_TEST_GPU").is_ok_and(|v| v == "software");
    let device = if software {
        Gpu::shared_headless_software()
    } else {
        Gpu::shared_headless()
    };
    device.map_err(|e| eprintln!("skipping GPU test: {e}")).ok()
}

fn item(mesh: usize, at: Vec3, material: usize) -> DrawItem {
    DrawItem {
        mesh,
        matrix: Transform {
            translation: at,
            ..Transform::default()
        }
        .matrix(),
        color: [1.0; 4],
        texture: None,
        material: Some(material),
    }
}

/// The picture of `items` seen from +z, linear RGBA.
fn picture(gpu: &Gpu, r: &mut Renderer, items: &[DrawItem]) -> Vec<u8> {
    let target = gpu
        .create_texture(
            "target",
            SIZE,
            SIZE,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::new(-0.4, -0.6, -0.7),
        ambient: 0.3,
    };
    r.render(gpu, &target, &camera, &light, items, [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target).unwrap()
}

/// The V1-7 shader of the standard material, reading the block of the type `standard`, with the
/// lighting formulas of today in the place of its own (`furnace_tests.rs` holds those).
fn v1_7_source() -> String {
    let formulas = |text: &str| {
        let (_, after) = text.split_once("fn pbr_light(").unwrap();
        after.split_once("@fragment\n").unwrap().0.to_owned()
    };
    let old = include_str!("../tests/fixtures/pbr_v1_7.wgsl");
    let text = old
        .replace(&formulas(old), &formulas(include_str!("pbr.wgsl")))
        .replace(
            "    let diffuse = base.rgb * (1.0 - metallic);\n",
            "",
        )
        .replace(
            "    let n_dot_v = max(dot(n, v), 1.0e-4);\n    let ao",
            "    let share = lobe_share(max(dot(n, v), 1.0e-4), sqrt(sqrt(a2)));\n    let diffuse = diffuse_color(base.rgb, metallic, share);\n    let ao",
        )
        .replace(
            "env_brdf(f0, n_dot_v, perceptual)",
            "(f0 * (share.x - share.y) + vec3<f32>(share.y))",
        )
        .replace("import atlas::lit_common;\n", "")
        .replace(
            "@group(0) @binding(5) var<uniform> material: MaterialParams;",
            "struct Standard { base: vec4<f32>, emissive: vec4<f32>, metallic: f32, roughness: f32, normal_scale: f32, occlusion: f32, bound: u32 };\n@group(0) @binding(5) var<uniform> standard: Standard;",
        )
        .replace(
            "    let side = select(-1.0, 1.0, front) * in.mirror;\n",
            "    let side = select(-1.0, 1.0, front) * in.mirror;\n    let material = MaterialParams(standard.base, vec4<f32>(standard.emissive.rgb, standard.normal_scale), vec4<f32>(standard.metallic, standard.roughness, standard.occlusion, f32((standard.bound >> 2u) & 1u)), vec4<f32>(0.0));\n",
        );
    format!("{}{text}", include_str!("shader.wgsl"))
}

#[test]
fn standard_type_draws_the_v1_7_picture() {
    let source = v1_7_source();
    validate_wgsl("v1_7", &source).unwrap();
    let Some(gpu) = gpu() else { return };
    let draw = |old: bool| {
        let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
        if old {
            r.draw_standard_with(&gpu, &source).unwrap();
        }
        r.set_lighting(Some(SceneLighting {
            zenith: [0.2, 0.4, 0.8],
            horizon: [0.7, 0.75, 0.8],
            ground: [0.4, 0.3, 0.2],
            ground_color: [0.35, 0.3, 0.25],
            sun_color: [1.0, 0.95, 0.9],
            sun_intensity: 1.5,
            ..SceneLighting::default()
        }));
        r.set_sun_shadow(Some(SunShadow::default()));
        r.set_lights(vec![LocalLight {
            kind: LightKind::Point,
            position: Vec3::new(1.0, 1.5, 2.0),
            direction: Vec3::NEG_Y,
            color: [1.0, 0.8, 0.6],
            intensity: 2.0,
            range: 8.0,
        }]);
        let mut mesh = MeshData::uv_sphere(0.7, 32);
        mesh.tangents = vec![[1.0, 0.0, 0.0, 1.0]; mesh.positions.len()];
        let sphere = r.add_mesh(&gpu, &mesh).unwrap();
        let mut texture = |texel: [u8; 16], srgb| r.add_texture(&gpu, 2, 2, &texel, srgb).unwrap();
        let checks = [
            255, 255, 255, 255, 90, 140, 200, 255, 90, 140, 200, 255, 255, 255, 255, 255,
        ];
        let bumps = [
            218, 128, 218, 255, 128, 128, 255, 255, 128, 218, 218, 255, 60, 90, 220, 255,
        ];
        let (colour, data, normal) = (
            texture(checks, true),
            texture(checks, false),
            texture(bumps, false),
        );
        let materials = [
            Material {
                base_colour: [0.8, 0.4, 0.2, 1.0],
                roughness: 0.25,
                ..Material::default()
            },
            Material {
                base_colour_texture: Some(colour),
                metallic: 0.9,
                metallic_roughness_texture: Some(data),
                normal_texture: Some(normal),
                normal_scale: 0.7,
                ..Material::default()
            },
            Material {
                occlusion_texture: Some(data),
                occlusion_strength: 0.6,
                emissive: [0.1, 0.3, 0.2],
                emissive_texture: Some(colour),
                ..Material::default()
            },
        ];
        let items: Vec<DrawItem> = materials
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let id = r.add_material(&gpu, m).unwrap();
                item(sphere, Vec3::new(1.4 * i as Real - 1.4, 0.0, 0.0), id)
            })
            .collect();
        picture(&gpu, &mut r, &items)
    };
    let (new, old) = (draw(false), draw(true));
    let lit = old.chunks_exact(4).filter(|p| p[0] > 20).count();
    assert!(lit > 2000, "{lit} lit pixels");
    // The same operations in the same order; a compiler may still contract one another way.
    let most = new.iter().zip(&old).map(|(a, b)| a.abs_diff(*b)).max();
    assert!(most <= Some(1), "{most:?}");
}

/// The type of a project: a colour, how much it glows and a picture.
fn paint_type() -> MaterialType {
    paint_type_with([1.0; 4], None)
}

/// [`paint_type`] with other defaults and ranges.
fn paint_type_with(default: [f64; 4], range: Option<[f64; 2]>) -> MaterialType {
    let param = |name: &str, kind| Param {
        id: format!("p_{name}"),
        name: name.into(),
        kind,
        colour: kind == ParamKind::Vec4,
        default,
        range,
    };
    MaterialType::new(
        "materials/paint.material-type.atl",
        "project::paint",
        vec![
            param("tint", ParamKind::Vec4),
            param("glow", ParamKind::F32),
        ],
        vec![TextureSlot {
            id: "t_base".into(),
            name: "picture".into(),
            role: TextureRole::BaseColor,
        }],
    )
    .unwrap()
}

/// A surface that shows its tint times its picture as light, with no lighting.
const PAINT: &str = "import project::mask;\n\nfn surface(input: SurfaceInput) -> SurfaceOutput {\n    var out = surface_defaults(input);\n    out.base_color = vec3<f32>(0.0);\n    out.emissive = params_tint().rgb * sample_picture(input.uv).rgb * params_glow() * mask(input.uv);\n    return out;\n}\n";
const MASK: &str =
    "fn mask(uv: vec2<f32>) -> f32 {\n    return select(0.0, 1.0, uv.x >= 0.0);\n}\n";

fn modules(paint: &str) -> Vec<(String, String, String)> {
    let own = |name: &str, file: &str, text: &str| (name.into(), file.into(), text.into());
    vec![
        own("project::paint", FILE, paint),
        own("project::mask", "shaders/mask.wgsl", MASK),
    ]
}

fn paint() -> Arc<Surface> {
    Surface::compile(paint_type(), &modules(PAINT)).unwrap()
}

#[test]
fn code_surface_error_maps_to_project_file_line() {
    let place = |text: &str| {
        let error = Surface::compile(paint_type(), &modules(text)).unwrap_err();
        let diagnostic = error.to_diagnostic();
        let at = diagnostic.location.clone().unwrap();
        (diagnostic.code.to_string(), at.file, at.line)
    };
    let here = |code: &str, line| (code.to_owned(), FILE.to_owned(), line);
    assert_eq!(
        place(&PAINT.replace("params_glow()", "params_shine()")),
        here("ATL-SHADER-0002", 6)
    );
    assert_eq!(
        place(&PAINT.replace("project::mask", "project::nowhere")),
        here("ATL-SHADER-0001", 1)
    );
    assert_eq!(
        place(&PAINT.replace("fn surface(", "fn paint(")),
        here("ATL-SHADER-0003", 1)
    );
    // A hook of another shape is an error where it is written, not in the engine's file.
    assert_eq!(
        place("\nfn surface(x: f32) -> f32 {\n    return x;\n}\n"),
        here("ATL-SHADER-0003", 2)
    );
    // A binding of its own is one the pass does not set.
    let bound = PAINT.replace(
        "\nfn surface",
        "@group(0) @binding(40) var other: texture_2d<f32>;\nfn surface",
    );
    let bound = bound.replace("params_glow()", "textureLoad(other, vec2<i32>(0), 0).x");
    assert_eq!(place(&bound), here("ATL-SHADER-0003", 2));
}

fn painted(surface: &Arc<Surface>, tint: [f64; 4], glow: f64) -> SurfaceMaterial {
    SurfaceMaterial {
        surface: Arc::clone(surface),
        params: vec![tint, [glow, 0.0, 0.0, 0.0]],
        textures: vec![None],
        options: 0,
    }
}

fn centre(pixels: &[u8]) -> [u8; 3] {
    let at = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    [pixels[at], pixels[at + 1], pixels[at + 2]]
}

#[test]
fn value_change_never_changes_the_pipeline_key() {
    let surface = paint();
    // The key is of the text and the bindings; what a document says of the type is not in it.
    let other = paint_type_with([0.25; 4], Some([0.0, 9.0]));
    let other = Surface::compile(other, &modules(PAINT)).unwrap();
    assert_eq!(surface.key(), other.key());
    let edited = Surface::compile(paint_type(), &modules(&PAINT.replace("0.0)", "0.1)"))).unwrap();
    assert_ne!(surface.key(), edited.key());
    assert_ne!(surface.key(), Surface::standard().unwrap().key());

    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let mesh = r.add_mesh(&gpu, &square(1.0, AlphaMode::Opaque)).unwrap();
    assert_eq!(r.surface_count(), 1, "the standard type");
    let mut seen = Vec::new();
    let mut ids = Vec::new();
    for (i, tint) in [
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0, 1.0],
    ]
    .into_iter()
    .enumerate()
    {
        let from = if i == 1 { &other } else { &surface };
        let id = r
            .add_surface_material(&gpu, &painted(from, tint, 0.5))
            .unwrap();
        assert_eq!(r.surface_count(), 2, "one set of pipelines for every value");
        seen.push(centre(&picture(
            &gpu,
            &mut r,
            &[item(mesh, Vec3::ZERO, id)],
        )));
        ids.push(id);
    }
    for (i, colour) in seen.iter().enumerate() {
        for (c, v) in colour.iter().enumerate() {
            let expected = if c == i { 128 } else { 0 };
            // The ambient's reflection of a black surface adds a little.
            assert!(v.abs_diff(expected) <= 16, "{seen:?}");
        }
    }
    let id = r
        .add_surface_material(&gpu, &painted(&edited, [1.0; 4], 0.5))
        .unwrap();
    assert_eq!(r.surface_count(), 3);
    // A type nothing uses leaves with its last material; the standard one stays.
    r.remove_material(id).unwrap();
    assert_eq!(r.surface_count(), 2);
    r.remove_material(ids[0]).unwrap();
    r.remove_material(ids[1]).unwrap();
    assert_eq!(r.surface_count(), 2);
    r.remove_material(ids[2]).unwrap();
    assert_eq!(r.surface_count(), 1);
}

#[test]
fn an_item_s_texture_replaces_the_base_colour_picture() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let mesh = r.add_mesh(&gpu, &square(1.0, AlphaMode::Opaque)).unwrap();
    let green = r.add_texture(&gpu, 1, 1, &[0, 255, 0, 255], true).unwrap();
    let red = r.add_texture(&gpu, 1, 1, &[255, 0, 0, 255], true).unwrap();
    let mut material = painted(&paint(), [1.0; 4], 1.0);
    material.textures = vec![Some(green)];
    let id = r.add_surface_material(&gpu, &material).unwrap();
    let standard = r.add_material(&gpu, &Material::default()).unwrap();
    let mut shown = |texture| {
        // A standard item beside it: each is drawn with its own pipeline.
        let beside = item(mesh, Vec3::new(1.5, 0.0, 0.0), standard);
        let own = DrawItem {
            texture,
            ..item(mesh, Vec3::ZERO, id)
        };
        centre(&picture(&gpu, &mut r, &[own, beside]))
    };
    let (own, other) = (shown(None), shown(Some(red)));
    assert!(own[1] > 200 && own[0] < 40, "{own:?}");
    assert!(other[0] > 200 && other[1] < 40, "{other:?}");
    // The texture stays while the material samples it.
    let error = r.remove_texture(green).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-RENDER-0019");
}

#[test]
fn a_surface_material_of_the_wrong_shape_is_refused() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let good = painted(&paint(), [1.0; 4], 1.0);
    let mut few = good.clone();
    few.params.pop();
    let mut many = good.clone();
    many.textures.push(None);
    let mut unknown = good;
    unknown.textures = vec![Some(7)];
    for bad in [few, many, unknown] {
        let error = r.add_surface_material(&gpu, &bad).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-RENDER-0014");
    }
    assert_eq!((r.material_count(), r.surface_count()), (0, 1));
}

#[test]
fn a_surface_may_have_no_parameter_and_every_role() {
    let slot = |name: &str, role| TextureSlot {
        id: format!("t_{name}"),
        name: name.into(),
        role,
    };
    let roles = [
        TextureRole::BaseColor,
        TextureRole::Normal,
        TextureRole::Orm,
        TextureRole::Emissive,
        TextureRole::Mask,
        TextureRole::Mask,
        TextureRole::Mask,
        TextureRole::Mask,
    ];
    let slots: Vec<TextureSlot> = roles
        .iter()
        .enumerate()
        .map(|(i, r)| slot(&format!("s{i}"), *r))
        .collect();
    let reads = (0..8)
        .map(|i| format!("    out.emissive += sample_s{i}(input.uv).rgb * 0.1;\n"))
        .collect::<Vec<_>>()
        .concat();
    let text = format!("fn surface(input: SurfaceInput) -> SurfaceOutput {{\n    var out = surface_defaults(input);\n    out.normal = surface_normal_from_map(input, sample_s1(input.uv).xyz, 1.0);\n{reads}    return out;\n}}\n");
    let compile = |slots: Vec<TextureSlot>, text: &str| {
        let ty = MaterialType::new("a.atl", "project::a", Vec::new(), slots).unwrap();
        let modules = [("project::a".into(), "shaders/a.wgsl".into(), text.into())];
        Surface::compile(ty, &modules).unwrap()
    };
    let full = compile(slots, &text);
    let bare = compile(
        Vec::new(),
        "fn surface(input: SurfaceInput) -> SurfaceOutput {\n    return surface_defaults(input);\n}\n",
    );
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let mesh = r.add_mesh(&gpu, &square(1.0, AlphaMode::Opaque)).unwrap();
    for (surface, textures) in [(full, 8), (bare, 0)] {
        let material = SurfaceMaterial {
            surface,
            params: Vec::new(),
            textures: vec![None; textures],
            options: 0,
        };
        let id = r.add_surface_material(&gpu, &material).unwrap();
        let seen = centre(&picture(&gpu, &mut r, &[item(mesh, Vec3::ZERO, id)]));
        assert!(seen.iter().all(|c| *c > 60), "{seen:?}");
    }
}

#[test]
fn a_normal_slot_without_a_picture_reads_the_flat_normal() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let mesh = r.add_mesh(&gpu, &square(1.0, AlphaMode::Opaque)).unwrap();
    let mut shown = |glow: &str| {
        let slot = TextureSlot {
            id: "t_bumps".into(),
            name: "bumps".into(),
            role: TextureRole::Normal,
        };
        let ty = MaterialType::new("a.atl", "project::a", Vec::new(), vec![slot]).unwrap();
        let text = format!("fn surface(input: SurfaceInput) -> SurfaceOutput {{\n    var out = surface_defaults(input);\n    out.base_color = {glow};\n    return out;\n}}\n");
        let modules = [("project::a".into(), "shaders/a.wgsl".into(), text)];
        let material = SurfaceMaterial {
            surface: Surface::compile(ty, &modules).unwrap(),
            params: Vec::new(),
            textures: vec![None],
            options: 0,
        };
        let id = r.add_surface_material(&gpu, &material).unwrap();
        picture(&gpu, &mut r, &[item(mesh, Vec3::ZERO, id)])
    };
    let read = shown("sample_bumps(input.uv).rgb");
    let mut is = |glow: &str| read == shown(glow);
    assert!(is("vec3<f32>(0.5, 0.5, 1.0)"), "the flat normal");
    assert!(!is("vec3<f32>(1.0)"), "not white");
}

#[test]
fn a_material_that_does_not_fit_its_type_is_refused() {
    let whole = Material::default().of_standard(&Surface::standard().unwrap());
    whole.validate(&|_| false).unwrap();
    let refused = |change: &dyn Fn(&mut SurfaceMaterial)| {
        let mut material = whole.clone();
        change(&mut material);
        material.validate(&|id| id == 3).unwrap_err().to_string()
    };
    for (error, says) in [
        (refused(&|m| m.params[0][2] = f64::NAN), "base_color"),
        (refused(&|m| m.params[2][0] = f64::INFINITY), "metallic"),
        (refused(&|m| m.params.truncate(5)), "parameters"),
        (refused(&|m| m.textures.push(None)), "textures"),
        (refused(&|m| m.textures[4] = Some(7)), "texture 7"),
    ] {
        assert!(error.starts_with("ATL-RENDER-0014"), "{error}");
        assert!(error.contains(says), "{error}");
    }
    let mut known = whole.clone();
    known.textures[4] = Some(3);
    known.validate(&|id| id == 3).unwrap();
}

#[test]
fn pipelines_made_ahead_on_another_thread_are_the_ones_drawn_with() {
    let Some(gpu) = gpu() else { return };
    let format = TextureFormat::Rgba8Unorm;
    let mut r = Renderer::new(&gpu, format).unwrap();
    let mesh = r.add_mesh(&gpu, &square(1.0, AlphaMode::Opaque)).unwrap();
    assert_eq!(r.surfaces_made(), 1, "the standard type");
    let edit = |n: u32| {
        let text = PAINT.replace("0.0)", &format!("0.0{n})"));
        Surface::compile(paint_type(), &modules(&text)).unwrap()
    };
    let ahead = |surface: &Arc<Surface>, samples: u32| {
        let (worker, surface) = (gpu.for_worker(), Arc::clone(surface));
        let work = move || surface.prepare(&worker, (format, samples), 0).unwrap();
        std::thread::spawn(work).join().unwrap();
    };
    let shown = |r: &mut Renderer, surface: &Arc<Surface>| {
        let red = painted(surface, [1.0, 0.0, 0.0, 1.0], 0.5);
        let id = r.add_surface_material(&gpu, &red).unwrap();
        (id, centre(&picture(&gpu, r, &[item(mesh, Vec3::ZERO, id)])))
    };
    let first = edit(1);
    ahead(&first, 1);
    let (id, red) = shown(&mut r, &first);
    assert!(red[0] > 100 && red[1] < 20, "{red:?}");
    assert_eq!(r.surfaces_made(), 1, "none were made on the frame");
    // They are the renderer's now, and go with its last material.
    r.remove_material(id).unwrap();
    assert_eq!(r.surface_count(), 1);
    let (id, _) = shown(&mut r, &first);
    assert_eq!(r.surfaces_made(), 2, "made again: nothing was kept aside");
    r.remove_material(id).unwrap();
    // Those of another target are not taken.
    let second = edit(2);
    ahead(&second, 4);
    let _ = shown(&mut r, &second);
    assert_eq!(r.surfaces_made(), 3);
    // A renderer with samples draws the scene in another format than its target's.
    let mut smooth = Renderer::with_samples(&gpu, format, 4).unwrap();
    let before = smooth.surfaces_made();
    let third = edit(3);
    ahead(&third, 4);
    let red = painted(&third, [1.0, 0.0, 0.0, 1.0], 0.5);
    smooth.add_surface_material(&gpu, &red).unwrap();
    assert_eq!(smooth.surfaces_made(), before);
    assert!(gpu.take_errors().is_empty());
}

/// A preview draws with one pipeline of the set (T-213): the same picture, and nothing of a set
/// that is not whole reaches a renderer of the surface itself.
#[test]
fn a_first_look_draws_the_same_and_the_surface_waits_for_the_whole_set() {
    let Some(gpu) = gpu() else { return };
    let format = TextureFormat::Rgba8Unorm;
    let target = (format, 1);
    let mut r = Renderer::new(&gpu, format).unwrap();
    let cube = r.add_mesh(&gpu, &MeshData::cuboid([0.5; 3])).unwrap();
    let glass = r.add_mesh(&gpu, &square(1.0, AlphaMode::Blend)).unwrap();
    let surface = Surface::compile(paint_type(), &modules(PAINT)).unwrap();
    let mut shown = |surface: &Arc<Surface>, mesh: usize| {
        let red = painted(surface, [1.0, 0.0, 0.0, 1.0], 0.5);
        let id = r.add_surface_material(&gpu, &red).unwrap();
        let picture = picture(&gpu, &mut r, &[item(mesh, Vec3::ZERO, id)]);
        r.remove_material(id).unwrap();
        (picture, r.surfaces_made())
    };
    let look = surface.first_look(&gpu, target, 0).unwrap();
    let (first, made) = shown(&look, cube);
    assert_eq!(
        made, 1,
        "the standard type's only: the look brought its own"
    );
    // The surface itself has none to give yet: its renderer makes the whole set.
    let (whole, made) = shown(&surface, cube);
    assert_eq!(made, 2);
    assert!(first == whole, "the same pixels");
    assert!(centre(&first)[0] > 100);
    // Once the rest is made it gives them all, those that blend too.
    surface.first_look(&gpu, target, 0).unwrap();
    surface.prepare(&gpu, target, 0).unwrap();
    let (blended, made) = shown(&surface, glass);
    assert_eq!(made, 2, "made ahead");
    assert!(centre(&blended)[0] > 50);
    assert!(gpu.take_errors().is_empty());
}

/// Each later pipeline of the set that the device refuses is the error of [`Surface::prepare`],
/// and the surface gives none of the set.
#[test]
fn a_refusal_in_the_rest_of_the_set_is_told() {
    let Some(gpu) = gpu() else { return };
    let format = TextureFormat::Rgba8Unorm;
    let target = (format, 1);
    let mut r = Renderer::new(&gpu, format).unwrap();
    let surface = Surface::compile(paint_type(), &modules(PAINT)).unwrap();
    surface.first_look(&gpu, target, 0).unwrap();
    let refusing = gpu.for_worker();
    refusing.inject_pipeline_failure_of("pbr", 1);
    let error = surface.prepare(&refusing, target, 0).unwrap_err();
    assert!(error.to_string().starts_with("ATL-RHI-0011"), "{error}");
    let red = painted(&surface, [1.0, 0.0, 0.0, 1.0], 0.5);
    r.add_surface_material(&gpu, &red).unwrap();
    assert_eq!(r.surfaces_made(), 2, "nothing of the set was given");
    let _ = gpu.take_errors();
}
