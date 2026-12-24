//! The variants of a material type (SH-5): the root variant draws what each variant with its
//! choices built in draws, a variant exists only when a material needs it, two of them share a
//! shader when only constants differ, and past the budget the root variant draws the rest.
//! Rendering tests need a GPU adapter and skip with a message without one.

use std::sync::Arc;

use atlas_math::Vec3;
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};
use atlas_shader::{MaterialType, OptionKind, OptionMode, ShaderOption, ShaderRules};

use crate::alpha_tests::square;
use crate::surface_tests::gpu;
use crate::{AlphaMode, Camera, DrawItem, Light, Renderer, Surface, SurfaceMaterial};

const SIZE: u32 = 32;
pub(crate) const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
/// Each option changes a channel of what it gives off, or the brightness of all.
pub(crate) const SURFACE: &str = "fn surface(input: SurfaceInput) -> SurfaceOutput {
    var out = surface_defaults(input);
    out.base_color = vec3<f32>(0.0);
    out.emissive = vec3<f32>(0.0, 0.1, 0.0);
    @if(moss) {
        out.emissive.g += 0.4;
    }
    @if(tone_warm || (moss && tone_cold)) {
        out.emissive.r += 0.3;
    }
    if (option_tone() == OPTION_TONE_COLD) {
        out.emissive.b += 0.5;
    }
    out.emissive *= f32(option_layers()) / 4.0;
    return out;
}
";

fn option(name: &str, kind: OptionKind, mode: OptionMode) -> ShaderOption {
    ShaderOption {
        id: format!("o_{name}"),
        name: name.to_owned(),
        kind,
        default: 0,
        rank: 0,
        cost: 0,
        mode,
        pinned: false,
        feature: None,
    }
}

/// The surface with a flag, one of three and 2 to 4, in these modes.
pub(crate) fn surface(modes: [OptionMode; 3], rules: &ShaderRules) -> Arc<Surface> {
    Surface::compile_with(rock(modes), &[module(SURFACE)], rules).unwrap()
}

/// The module of the surface with this text.
pub(crate) fn module(text: &str) -> (String, String, String) {
    let [name, file, text] = ["project::rock", "shaders/rock.wgsl", text].map(str::to_owned);
    (name, file, text)
}

/// The type of [`surface`].
pub(crate) fn rock(modes: [OptionMode; 3]) -> MaterialType {
    let tones = ["plain", "warm", "cold"].map(str::to_owned).to_vec();
    let options = vec![
        option("moss", OptionKind::Bool, modes[0]),
        option("tone", OptionKind::Enum(tones), modes[1]),
        option("layers", OptionKind::Range { min: 2, max: 4 }, modes[2]),
    ];
    MaterialType::new("rock.atl", "project::rock", Vec::new(), Vec::new())
        .and_then(|ty| ty.with_options(options))
        .unwrap()
}

/// Every choice of the three options.
fn every_choice(surface: &Surface) -> Vec<u32> {
    let all = (0..2).flat_map(|m| (0..3).flat_map(move |t| (0..3).map(move |l| [m, t, l])));
    let ty = surface.material_type();
    all.map(|choices| ty.option_bits(&choices)).collect()
}

pub(crate) fn material(surface: &Arc<Surface>, options: u32) -> SurfaceMaterial {
    SurfaceMaterial {
        surface: Arc::clone(surface),
        params: Vec::new(),
        textures: Vec::new(),
        options,
    }
}

/// The middle pixel of a square of the material, drawn alone.
pub(crate) fn colour(gpu: &Gpu, r: &mut Renderer, mesh: usize, material: usize) -> [u8; 3] {
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
    let target = gpu
        .create_texture("target", SIZE, SIZE, FORMAT, usage)
        .unwrap();
    let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 2.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::NEG_Z,
        ambient: 0.0,
    };
    let item = DrawItem {
        mesh,
        matrix: atlas_math::Mat4::IDENTITY,
        color: [1.0; 4],
        texture: None,
        material: Some(material),
    };
    r.render(gpu, &target, &camera, &light, &[item], [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    let pixels = gpu.read_texture(&target).unwrap();
    let at = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    [pixels[at], pixels[at + 1], pixels[at + 2]]
}

#[test]
fn the_root_variant_draws_what_every_variant_draws() {
    use OptionMode::{Dynamic, Specialize, Static};
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, FORMAT).unwrap();
    let mesh = r.add_mesh(&gpu, &square(1.0, AlphaMode::Opaque)).unwrap();
    let rules = ShaderRules::default();
    let mut drawn = |modes: [OptionMode; 3]| -> Vec<[u8; 3]> {
        let surface = surface(modes, &rules);
        let mut seen = Vec::new();
        for options in every_choice(&surface) {
            let id = r
                .add_surface_material(&gpu, &material(&surface, options))
                .unwrap();
            seen.push(colour(&gpu, &mut r, mesh, id));
            r.remove_material(id).unwrap();
        }
        seen
    };
    let root = drawn([Dynamic; 3]);
    let mut different = root.clone();
    different.sort_unstable();
    different.dedup();
    assert!(different.len() >= 12, "the options are seen: {different:?}");
    for modes in [
        [Static; 3],
        [Specialize; 3],
        [Static, Specialize, Dynamic],
        [Specialize, Dynamic, Static],
    ] {
        for (at, (built_in, read)) in drawn(modes).iter().zip(&root).enumerate() {
            // A compiler may contract a constant's arithmetic another way: one step.
            let near = built_in.iter().zip(read).all(|(a, b)| a.abs_diff(*b) <= 1);
            assert!(near, "{modes:?}, choice {at}: {built_in:?} and {read:?}");
        }
    }
}

#[test]
fn a_variant_is_there_only_when_a_material_needs_it() {
    use OptionMode::{Dynamic, Specialize, Static};
    let rules = ShaderRules::default();
    let made = |modes: [OptionMode; 3], choices: &[[u32; 3]]| {
        let surface = surface(modes, &rules);
        let bits: Vec<u32> = choices
            .iter()
            .map(|choices| surface.material_type().option_bits(choices))
            .collect();
        let keys: Vec<_> = bits
            .iter()
            .map(|bits| surface.variant(*bits).unwrap().key)
            .collect();
        (surface.variant_count(), keys)
    };
    let two = [[1, 0, 0], [1, 2, 0]];
    let (count, _) = made([Specialize; 3], &[]);
    assert_eq!(count, 0, "none before a material");
    let (count, keys) = made([Specialize; 3], &two);
    assert_eq!(count, 2);
    assert_eq!(keys[0].0, keys[1].0, "one shader");
    assert_ne!(keys[0], keys[1], "two sets of pipelines");
    let (count, keys) = made([Static; 3], &two);
    assert_eq!(count, 2);
    assert_ne!(keys[0].0, keys[1].0, "two shaders");
    let (count, keys) = made([Specialize, Dynamic, Specialize], &two);
    assert_eq!((count, keys[0]), (1, keys[1]), "a branch makes none");
    let (count, keys) = made([Dynamic; 3], &two);
    assert_eq!((count, keys[0]), (0, keys[1]), "the root draws all");
}

#[test]
fn past_the_budget_the_root_variant_draws_the_rest() {
    let modes = [OptionMode::Specialize; 3];
    let rules = |variants, pipelines| ShaderRules::new(None, variants, pipelines);
    let roots = |modes, rules: &ShaderRules| {
        let surface = surface(modes, rules);
        let root = surface.root().key;
        let drawn = every_choice(&surface)
            .into_iter()
            .map(|options| surface.variant(options).unwrap().key);
        let roots = drawn.filter(|key| *key == root).count();
        (roots, surface.variant_count())
    };
    assert_eq!(roots(modes, &rules(64, 256)), (0, 18));
    assert_eq!(roots(modes, &rules(64, 107)), (1, 17));
    assert_eq!(roots(modes, &rules(1, 256)), (0, 18), "one shader");
    let text = [OptionMode::Static; 3];
    assert_eq!(roots(text, &rules(5, 256)), (13, 5));

    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, FORMAT).unwrap();
    let surface = surface(modes, &rules(64, 12));
    let choices = every_choice(&surface);
    for options in &choices {
        r.add_surface_material(&gpu, &material(&surface, *options))
            .unwrap();
    }
    assert_eq!(r.surface_count(), 4, "the standard one, two and the root");
    assert_eq!(r.surfaces_made(), 4);
}

#[test]
fn a_variant_made_ahead_is_the_one_drawn_with() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, FORMAT).unwrap();
    let surface = surface([OptionMode::Specialize; 3], &ShaderRules::default());
    let bits = |choices: [u32; 3]| surface.material_type().option_bits(&choices);
    let (one, other) = (bits([1, 0, 0]), bits([0, 1, 0]));
    surface.prepare(&gpu, (FORMAT, 1), one).unwrap();
    r.add_surface_material(&gpu, &material(&surface, one))
        .unwrap();
    assert_eq!(r.surfaces_made(), 1, "the standard type's");
    r.add_surface_material(&gpu, &material(&surface, other))
        .unwrap();
    assert_eq!(r.surfaces_made(), 2, "made for another choice");
}
