//! The white furnace (SH-23): a white object in an evenly white world gives back all the light it
//! gets, so it cannot be told from the world. More light than that is light the shader made, less
//! is light it lost (T-206: 0.98 to 1.005 of it). White plates turned away from a parallel view by
//! known angles, one for each roughness and metallic step, are drawn into a float target in three
//! white worlds: the constant ambient, the white sky of the scene lighting, and lights from every
//! side at once, which the test puts in the place of the template's sun. Rendering tests need a
//! GPU adapter and skip with a message without one.
//!
//! No material type of the engine is stylised: the standard type and the types of projects share
//! one template, and a mesh without a material is a plain Lambert surface. A type that glows, has a
//! base colour over one or an occlusion under one does not keep the light, on purpose.

use std::sync::Arc;

use atlas_math::{Quat, Real, Transform, Vec3};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};
use atlas_shader::{MaterialType, Param, ParamKind};

use crate::alpha_tests::square;
use crate::skin_tests::{bend, cylinder};
use crate::tests::gpu;
use crate::{
    shader_modules, AlphaMode, Camera, DrawItem, Light, Material, MeshData, Renderer,
    SceneLighting, Surface, SurfaceMaterial,
};

/// What T-206 lets a material give back of the light it gets.
const LEAST: f32 = 0.98;
const MOST: f32 = 1.005;

/// Pixels across a cell of the picture; a plate covers all of them.
const CELL: u32 = 4;
/// Roughness goes from 0 to 1 in tenths.
const ROUGHNESS: usize = 11;
const METALLIC: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
/// The cosines of the angles between the plates and the view: 0 to 87 degrees.
const FACING: [f32; 7] = [1.0, 0.8, 0.6, 0.4, 0.2, 0.1, 0.05];

/// A world that sends the same light, 1, from every side.
#[derive(Clone, Copy, Debug, PartialEq)]
enum World {
    /// The ambient constant, without scene lighting.
    Ambient,
    /// The scene lighting with a white sky over a white ground and no sun.
    Sky,
    /// No ambient; the lights of [`EVERY_SIDE`].
    Lights,
}

const WORLDS: [World; 3] = [World::Ambient, World::Sky, World::Lights];

/// The light of a white world as the sum of lights: `pbr_light` over 512 directions spread as a
/// Lambert surface weighs them and 512 mirrored in the normals of the GGX lobe the eye sees, each
/// weighed by how often either way picks it, so a mirror and a chalk are both summed to 0.001.
const EVERY_SIDE: &str = "fn light_of_every_side(n: vec3<f32>, v: vec3<f32>, diffuse: vec3<f32>,
                       f0: vec3<f32>, a2: f32) -> vec3<f32> {
    let facing = dot(n, v);
    let aside = v - n * facing;
    let across = select(vec3<f32>(1.0, 0.0, 0.0), aside, dot(aside, aside) > 1.0e-6);
    let t = normalize(across - n * dot(n, across));
    let b = cross(n, t);
    let eye = vec3<f32>(sqrt(max(1.0 - facing * facing, 0.0)), 0.0, facing);
    let alpha = sqrt(a2);
    let low = normalize(vec3<f32>(alpha * eye.x, 0.0, eye.z));
    let seen = 2.0 * (eye.z + sqrt(a2 + (1.0 - a2) * eye.z * eye.z));
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < 512u; i = i + 1u) {
        let u = (f32(i) + 0.5) / 512.0;
        let turn = 2.0 * PI * f32(reverseBits(i)) * 2.3283064e-10;
        let ring = vec2<f32>(cos(turn), sin(turn));
        let z = (1.0 - u) * (1.0 + low.z) - low.z;
        let cap = vec3<f32>(ring * sqrt(max(1.0 - z * z, 0.0)), z) + low;
        let bump = normalize(vec3<f32>(alpha * cap.xy, max(cap.z, 1.0e-6)));
        var ways = array<vec3<f32>, 2>(
            vec3<f32>(ring * sqrt(u), sqrt(1.0 - u)),
            2.0 * dot(eye, bump) * bump - eye,
        );
        for (var k = 0u; k < 2u; k = k + 1u) {
            let l = ways[k];
            if (l.z > 0.0) {
                let h = normalize(l + eye);
                let den = a2 * h.z * h.z + dot(h.xy, h.xy);
                let chance = l.z / PI + a2 / (PI * den * den * seen);
                let world = normalize(t * l.x + b * l.y + n * l.z);
                sum = sum + pbr_light(n, v, world, diffuse, f0, a2, vec3<f32>(1.0)) / (PI * chance);
            }
        }
    }
    return sum / 512.0;
}

";

/// The lit template with [`EVERY_SIDE`] where the sun is.
fn template_of_every_side() -> (String, String, String) {
    let engine = shader_modules().iter().find(|m| m.0 == "atlas::pbr");
    let engine = engine.unwrap().2;
    assert_eq!(
        engine.matches("pbr_light(").count(),
        3,
        "the function, the sun and the local lights: a light with a formula of its own needs its own furnace"
    );
    let put = |text: &str, from: &str, to: &str| {
        assert_eq!(
            text.matches(from).count(),
            1,
            "the template changed: {from}"
        );
        text.replace(from, to)
    };
    let entry = "@fragment\nfn fs_pbr(";
    let text = put(engine, entry, &format!("{EVERY_SIDE}{entry}"));
    let text = put(
        &text,
        "pbr_light(n, v, l_sun, diffuse, f0, a2, sun_radiance * shadow)",
        "light_of_every_side(n, v, diffuse, f0, a2)",
    );
    ("atlas::pbr".into(), "furnace/pbr.wgsl".into(), text)
}

/// A kind of material: the type drawn in a world, and its material of a metallic and a roughness.
#[derive(Clone, Copy, Debug)]
enum Kind {
    /// The engine's own type.
    Standard,
    /// A project's surface function whose base colour is this much times white.
    Project(f64),
}

impl Kind {
    fn surface(self, world: World) -> Arc<Surface> {
        let mut modules = Vec::new();
        if world == World::Lights {
            modules.push(template_of_every_side());
        }
        let Kind::Project(_) = self else {
            return Surface::compile(MaterialType::standard(), &modules).unwrap();
        };
        let text = "fn surface(input: SurfaceInput) -> SurfaceOutput {
    var out = surface_defaults(input);
    out.base_color = out.base_color * params_gain();
    out.metallic = params_metallic();
    out.roughness = params_roughness();
    return out;
}
";
        modules.push(("project::white".into(), "white.wgsl".into(), text.into()));
        let param = |name: &str| Param {
            id: format!("p_{name}"),
            name: name.into(),
            kind: ParamKind::F32,
            colour: false,
            default: [1.0; 4],
            range: None,
        };
        let params = ["gain", "metallic", "roughness"].map(param).to_vec();
        let ty = MaterialType::new("white.atl", "project::white", params, Vec::new()).unwrap();
        Surface::compile(ty, &modules).unwrap()
    }

    fn material(self, surface: &Arc<Surface>, metallic: f32, roughness: f32) -> SurfaceMaterial {
        let one = |v: f64| [v, 0.0, 0.0, 0.0];
        match self {
            Kind::Standard => Material {
                metallic,
                roughness,
                ..Material::default()
            }
            .of_standard(surface),
            Kind::Project(gain) => SurfaceMaterial {
                surface: Arc::clone(surface),
                params: vec![one(gain), one(metallic.into()), one(roughness.into())],
                textures: Vec::new(),
                options: 0,
            },
        }
    }
}

/// The number a half float holds.
fn half(bytes: &[u8]) -> f32 {
    let bits = u16::from_le_bytes([bytes[0], bytes[1]]);
    let (exponent, part) = (i32::from((bits >> 10) & 31), f32::from(bits & 0x3ff));
    let size = match exponent {
        0 => part * 2.0_f32.powi(-24),
        31 => return f32::NAN,
        _ => (1024.0 + part) * 2.0_f32.powi(exponent - 25),
    };
    if bits & 0x8000 == 0 {
        size
    } else {
        -size
    }
}

/// The pixels of `items` in `world`, as red, green, blue and alpha.
fn picture(
    gpu: &Gpu,
    r: &mut Renderer,
    world: World,
    camera: &Camera,
    size: [u32; 2],
    items: &[DrawItem],
) -> Vec<[f32; 4]> {
    if world == World::Sky {
        let white = [1.0; 3];
        r.set_lighting(Some(SceneLighting {
            zenith: white,
            horizon: white,
            ground: white,
            ground_color: white,
            sky: false,
            ..SceneLighting::default()
        }));
    }
    let target = gpu
        .create_texture(
            "furnace",
            size[0],
            size[1],
            TextureFormat::Rgba16Float,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .unwrap();
    // Without scene lighting the sun has what the ambient leaves: nothing beside a whole one.
    let light = Light {
        direction: Vec3::NEG_Z,
        ambient: if world == World::Lights { 0.0 } else { 1.0 },
    };
    r.render(gpu, &target, camera, &light, items, [0.0; 4])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&target)
        .unwrap()
        .chunks_exact(8)
        .map(|p| [0, 2, 4, 6].map(|at| half(&p[at..])))
        .collect()
}

/// What a plate gives back.
#[derive(Clone, Copy, Debug)]
struct Plate {
    roughness: f32,
    metallic: f32,
    /// The cosine of its angle to the view.
    facing: f32,
    least: f32,
    most: f32,
}

/// Every plate of `kind` in `world`: a row for each angle, a column for each metallic and
/// roughness step.
fn plates(gpu: &Gpu, kind: Kind, world: World) -> Vec<Plate> {
    let mut r = Renderer::new(gpu, TextureFormat::Rgba16Float).unwrap();
    let mesh = r.add_mesh(gpu, &square(0.5, AlphaMode::Opaque)).unwrap();
    let surface = kind.surface(world);
    let columns: Vec<(f32, f32)> = METALLIC
        .iter()
        .flat_map(|m| (0..ROUGHNESS).map(move |step| (*m, step as f32 / 10.0)))
        .collect();
    let (wide, high) = (columns.len(), FACING.len());
    let mut items = Vec::new();
    for (column, &(metallic, roughness)) in columns.iter().enumerate() {
        let material = kind.material(&surface, metallic, roughness);
        let material = r.add_surface_material(gpu, &material).unwrap();
        for (row, facing) in FACING.iter().enumerate() {
            let facing = Real::from(*facing);
            let at = Vec3::new(
                column as Real + 0.5 - 0.5 * wide as Real,
                0.5 * high as Real - row as Real - 0.5,
                0.0,
            );
            // Longer by as much as the turn makes it look shorter.
            let turned = Transform {
                translation: at,
                rotation: Quat::from_rotation_x(-facing.acos()),
                scale: Vec3::new(0.8, 0.8 / facing, 1.0),
            };
            items.push(DrawItem {
                mesh,
                matrix: turned.matrix(),
                color: [1.0; 4],
                texture: None,
                material: Some(material),
            });
        }
    }
    let mut camera = Camera::looking_at(Vec3::new(0.0, 0.0, 20.0), Vec3::ZERO, Vec3::Y);
    camera.ortho_height = Some(high as Real);
    let size = [wide as u32 * CELL, high as u32 * CELL];
    let pixels = picture(gpu, &mut r, world, &camera, size, &items);
    let mut out = Vec::new();
    for (row, &facing) in FACING.iter().enumerate() {
        for (column, &(metallic, roughness)) in columns.iter().enumerate() {
            let mut plate = Plate {
                roughness,
                metallic,
                facing,
                least: f32::MAX,
                most: f32::MIN,
            };
            for at in 0..(CELL * CELL) as usize {
                let (x, y) = (at % CELL as usize, at / CELL as usize);
                let line = (row * CELL as usize + y) * size[0] as usize;
                let pixel = pixels[line + column * CELL as usize + x];
                assert!(
                    pixel.iter().all(|c| c.is_finite()) && pixel[3] > 0.5,
                    "{kind:?} {world:?} {plate:?}: {pixel:?}"
                );
                for c in &pixel[..3] {
                    plate.least = plate.least.min(*c);
                    plate.most = plate.most.max(*c);
                }
            }
            out.push(plate);
        }
    }
    out
}

fn darkest(plates: &[Plate]) -> Plate {
    *plates
        .iter()
        .min_by(|a, b| a.least.total_cmp(&b.least))
        .unwrap()
}

fn brightest(plates: &[Plate]) -> Plate {
    *plates
        .iter()
        .max_by(|a, b| a.most.total_cmp(&b.most))
        .unwrap()
}

#[test]
fn no_material_makes_light_in_a_white_world() {
    let Some(gpu) = gpu() else { return };
    let mut made = Vec::new();
    for kind in [Kind::Standard, Kind::Project(1.0)] {
        for world in WORLDS {
            let worst = brightest(&plates(&gpu, kind, world));
            println!("{kind:?} {world:?}: most {worst:?}");
            if worst.most > MOST {
                made.push((kind, world, worst));
            }
        }
    }
    assert!(made.is_empty(), "light is made: {made:#?}");
}

#[test]
fn the_loss_of_each_roughness_is_reported() {
    let Some(gpu) = gpu() else { return };
    let mut lost = Vec::new();
    for world in WORLDS {
        let all = plates(&gpu, Kind::Standard, world);
        for step in 0..ROUGHNESS {
            let roughness = step as f32 / 10.0;
            let of_step: Vec<Plate> = all
                .iter()
                .filter(|p| (p.roughness - roughness).abs() < 0.01)
                .copied()
                .collect();
            let (low, high) = (darkest(&of_step), brightest(&of_step));
            println!(
                "{world:?} roughness {roughness:.1}: {:.4} (metallic {}, n.v {}) to {:.4} (metallic {}, n.v {})",
                low.least, low.metallic, low.facing, high.most, high.metallic, high.facing
            );
            if low.least < LEAST {
                lost.push((world, low));
            }
        }
    }
    assert!(lost.is_empty(), "light is lost: {lost:#?}");
}

#[test]
fn a_type_that_doubles_its_light_fails_the_furnace() {
    let Some(gpu) = gpu() else { return };
    for world in WORLDS {
        let worst = brightest(&plates(&gpu, Kind::Project(2.0), world));
        assert!(worst.most > 1.5, "{world:?}: {worst:?}");
    }
}

#[test]
fn the_furnace_is_the_same_on_the_software_adapter() {
    let Some(gpu) = gpu() else { return };
    let software = match Gpu::shared_headless_software() {
        Ok(gpu) => gpu,
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            return;
        }
    };
    for world in WORLDS {
        let one = plates(&gpu, Kind::Standard, world);
        let other = plates(&software, Kind::Standard, world);
        for (a, b) in one.iter().zip(&other) {
            let apart = (a.least - b.least).abs().max((a.most - b.most).abs());
            assert!(apart < 0.005, "{world:?}: {a:?} against {b:?}");
        }
    }
}

/// Curved and skinned meshes, seen by the eye of a perspective view: the paths that share the
/// fragment stage of the plates, and the mesh without a material, which has its own.
#[test]
fn every_mesh_vanishes_in_a_white_world() {
    let Some(gpu) = gpu() else { return };
    let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, Vec3::Y);
    for world in [World::Ambient, World::Sky] {
        for metallic in [None, Some(0.0), Some(1.0)] {
            for skinned in [false, true] {
                let mut r = Renderer::new(&gpu, TextureFormat::Rgba16Float).unwrap();
                let mesh = if skinned {
                    let mesh = r.add_mesh(&gpu, &cylinder(17, 24)).unwrap();
                    r.set_skin_palette(mesh, &bend(1.0)).unwrap();
                    mesh
                } else {
                    r.add_mesh(&gpu, &MeshData::uv_sphere(1.0, 32)).unwrap()
                };
                let material = metallic.map(|metallic| {
                    let material = Material {
                        metallic,
                        roughness: 0.6,
                        ..Material::default()
                    };
                    r.add_material(&gpu, &material).unwrap()
                });
                let item = DrawItem {
                    mesh,
                    matrix: Transform::default().matrix(),
                    color: [1.0; 4],
                    texture: None,
                    material,
                };
                let pixels = picture(&gpu, &mut r, world, &camera, [64, 64], &[item]);
                let drawn: Vec<_> = pixels.iter().filter(|p| p[3] > 0.5).collect();
                assert!(drawn.len() > 100, "{} pixels", drawn.len());
                for pixel in drawn {
                    assert!(
                        pixel[..3].iter().all(|c| (LEAST..=MOST).contains(c)),
                        "{world:?}, metallic {metallic:?}, skinned {skinned}: {pixel:?}"
                    );
                }
            }
        }
    }
}

/// The mesh without a material under lights: eight suns at even steps of height over it (each
/// stands for a ring, and rings of even height have even shares of the sky).
#[test]
fn a_plain_mesh_gives_back_the_light_of_every_sun() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, TextureFormat::Rgba16Float).unwrap();
    let mesh = r.add_mesh(&gpu, &square(1.0, AlphaMode::Opaque)).unwrap();
    let mut camera = Camera::looking_at(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, Vec3::Y);
    camera.ortho_height = Some(1.0);
    let item = DrawItem {
        mesh,
        matrix: Transform::default().matrix(),
        color: [1.0; 4],
        texture: None,
        material: None,
    };
    let mut sum = 0.0;
    for step in 0..8_u8 {
        let up = (Real::from(step) + 0.5) / 8.0;
        let to_sun = Vec3::new((1.0 - up * up).sqrt(), 0.0, up);
        let target = gpu
            .create_texture(
                "furnace",
                4,
                4,
                TextureFormat::Rgba16Float,
                TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
            )
            .unwrap();
        let light = Light {
            direction: -to_sun,
            ambient: 0.0,
        };
        r.render(&gpu, &target, &camera, &light, &[item], [0.0; 4])
            .unwrap();
        sum += 2.0 * half(&gpu.read_texture(&target).unwrap()) / 8.0;
    }
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    assert!((LEAST..=MOST).contains(&sum), "{sum}");
}
