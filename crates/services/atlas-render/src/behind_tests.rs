//! Pipelines made while the frames go on (SH-6). That no frame waits is shown with the worker
//! held: the frames drawn meanwhile return, they make no pipelines themselves, and the material
//! is drawn once the worker is let go. Rendering tests need a GPU adapter and skip with a message
//! without one.

use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use atlas_jobs::Background;
use atlas_rhi::Gpu;
use atlas_shader::{OptionMode, ShaderRules};

use crate::alpha_tests::square;
use crate::surface_tests::gpu;
use crate::variant_tests::{colour, material, surface, FORMAT};
use crate::{AlphaMode, Pending, PipelineStats, Renderer, Surface};

/// Waiting for something that must happen: only a guard against a hang.
const HANG: Duration = Duration::from_mins(5);
const BLACK: [u8; 3] = [0; 3];

/// A renderer with a square, its pipelines made behind the frames.
fn renderer(gpu: &Gpu, pending: Pending) -> (Renderer, usize) {
    let mut r = Renderer::new(gpu, FORMAT).unwrap();
    let mesh = r.add_mesh(gpu, &square(1.0, AlphaMode::Opaque)).unwrap();
    r.make_pipelines_behind(gpu, pending);
    (r, mesh)
}

/// Has `r` build on a worker that does nothing until the sender goes. The worker is first, so it
/// is dropped last and a test that fails ends.
fn held(r: &mut Renderer) -> (Arc<Background>, Sender<()>) {
    let lane = Arc::new(Background::new(1).unwrap());
    let (go, wait) = mpsc::channel::<()>();
    let _ = lane.submit(move || {
        let _ = wait.recv();
    });
    r.behind().unwrap().build_on(Arc::clone(&lane));
    (lane, go)
}

/// Draws until nothing waits; the colour then.
fn settled(gpu: &Gpu, r: &mut Renderer, mesh: usize, material: usize) -> [u8; 3] {
    let start = Instant::now();
    loop {
        let drawn = colour(gpu, r, mesh, material);
        if r.pipeline_stats().waiting == 0 {
            return drawn;
        }
        assert!(start.elapsed() < HANG, "the pipelines never came");
        std::thread::yield_now();
    }
}

/// The surface of three options and the words of some choices of them.
fn options<const N: usize>(choices: [[u32; 3]; N]) -> (Arc<Surface>, [u32; N]) {
    let surface = surface([OptionMode::Specialize; 3], &ShaderRules::default());
    let bits = choices.map(|c| surface.material_type().option_bits(&c));
    (surface, bits)
}

/// What a renderer that makes the pipelines on the frame draws of the choices `options`.
fn in_place(gpu: &Gpu, options: u32) -> [u8; 3] {
    let own = surface([OptionMode::Specialize; 3], &ShaderRules::default());
    let mut r = Renderer::new(gpu, FORMAT).unwrap();
    let mesh = r.add_mesh(gpu, &square(1.0, AlphaMode::Opaque)).unwrap();
    let id = r.add_surface_material(gpu, &material(&own, options));
    colour(gpu, &mut r, mesh, id.unwrap())
}

#[test]
fn no_frame_waits_for_a_pipeline() {
    let Some(gpu) = gpu() else { return };
    let (mut r, mesh) = renderer(&gpu, Pending::Skip);
    let (_lane, go) = held(&mut r);
    let (surface, [one]) = options([[1, 0, 0]]);
    let id = r
        .add_surface_material(&gpu, &material(&surface, one))
        .unwrap();
    for frame in 1..=3 {
        assert_eq!(colour(&gpu, &mut r, mesh, id), BLACK, "nothing yet");
        let stats = PipelineStats {
            waiting: 1,
            failed: 0,
            miss_draws: frame,
        };
        assert_eq!(r.pipeline_stats(), stats);
    }
    drop(go);
    let whole = settled(&gpu, &mut r, mesh, id);
    assert_eq!(whole, in_place(&gpu, one));
    assert_ne!(whole, BLACK);
    assert_eq!(r.surfaces_made(), 1, "only the standard type's, on opening");
    let misses = r.pipeline_stats().miss_draws;
    colour(&gpu, &mut r, mesh, id);
    assert_eq!(r.pipeline_stats().miss_draws, misses, "no miss once ready");
}

#[test]
fn the_root_draws_while_a_second_variant_is_made() {
    let Some(gpu) = gpu() else { return };
    let (mut r, mesh) = renderer(&gpu, Pending::Ubershader);
    let (surface, [one, other, third]) = options([[1, 0, 0], [0, 1, 0], [1, 2, 1]]);
    let add = |r: &mut Renderer, options| {
        r.add_surface_material(&gpu, &material(&surface, options))
            .unwrap()
    };
    let first = add(&mut r, one);
    settled(&gpu, &mut r, mesh, first);
    assert_eq!(r.surface_count(), 2, "one variant asks for no root");
    let second = add(&mut r, other);
    settled(&gpu, &mut r, mesh, second);
    assert_eq!(r.surface_count(), 4, "the root and the second");
    // From here the root draws every new variant at once, in its own colours.
    let (_lane, go) = held(&mut r);
    let id = add(&mut r, third);
    let before = r.pipeline_stats().miss_draws;
    assert_eq!(colour(&gpu, &mut r, mesh, id), in_place(&gpu, third));
    let stats = r.pipeline_stats();
    assert_eq!((stats.waiting, stats.miss_draws), (1, before + 1));
    drop(go);
    assert_eq!(settled(&gpu, &mut r, mesh, id), in_place(&gpu, third));
    assert_eq!(r.surface_count(), 5);
    for id in [first, second, id] {
        r.remove_material(id).unwrap();
    }
    assert_eq!(r.surface_count(), 1, "the root goes with the last of them");
}

#[test]
fn what_was_made_ahead_is_never_missed() {
    let Some(gpu) = gpu() else { return };
    let (mut r, mesh) = renderer(&gpu, Pending::Skip);
    let (surface, words) = options([[1, 0, 0], [0, 1, 0]]);
    let maker = r.pipeline_maker(&gpu);
    let kept = Arc::clone(&surface);
    let ahead = std::thread::spawn(move || words.map(|w| maker.make(&kept, w).is_ok()));
    assert_eq!(ahead.join().unwrap(), [true; 2]);
    for options in words {
        let id = r
            .add_surface_material(&gpu, &material(&surface, options))
            .unwrap();
        assert_eq!(colour(&gpu, &mut r, mesh, id), in_place(&gpu, options));
    }
    assert_eq!(r.pipeline_stats(), PipelineStats::default());
    assert_eq!(r.surfaces_made(), 1);
}

#[test]
fn a_refused_pipeline_is_told_once_and_the_root_draws() {
    let Some(gpu) = gpu() else { return };
    let (mut r, mesh) = renderer(&gpu, Pending::Ubershader);
    let refusing = r.behind().unwrap();
    refusing.gpu().inject_pipeline_failure_of("pbr", 1);
    let (surface, [one]) = options([[1, 0, 0]]);
    let id = r
        .add_surface_material(&gpu, &material(&surface, one))
        .unwrap();
    assert_eq!(settled(&gpu, &mut r, mesh, id), in_place(&gpu, one));
    let stats = r.pipeline_stats();
    assert_eq!((stats.waiting, stats.failed), (0, 1));
    let warnings = r.take_warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0].code().to_string(), "ATL-SHADER-0007");
    assert!(warnings[0].to_string().contains("rock.atl"));
    // The next material of the variant neither asks again nor warns again.
    r.add_surface_material(&gpu, &material(&surface, one))
        .unwrap();
    colour(&gpu, &mut r, mesh, id);
    assert_eq!(r.pipeline_stats().waiting, 0);
    assert!(r.take_warnings().is_empty());
}

#[test]
fn a_refused_variant_that_comes_back_is_drawn_by_the_root() {
    let Some(gpu) = gpu() else { return };
    let (mut r, mesh) = renderer(&gpu, Pending::Ubershader);
    let behind = r.behind().unwrap();
    behind.gpu().inject_pipeline_failure_of("pbr", 1);
    let (surface, [one]) = options([[1, 0, 0]]);
    let add = |r: &mut Renderer| {
        let id = r.add_surface_material(&gpu, &material(&surface, one));
        id.unwrap()
    };
    let first = add(&mut r);
    settled(&gpu, &mut r, mesh, first);
    r.remove_material(first).unwrap();
    assert_eq!(r.surface_count(), 1, "the root went with it");
    let back = add(&mut r);
    assert_eq!(settled(&gpu, &mut r, mesh, back), in_place(&gpu, one));
    assert_eq!(r.pipeline_stats().failed, 1);
}

#[test]
fn a_root_that_is_there_is_not_made_again() {
    let Some(gpu) = gpu() else { return };
    let (mut r, mesh) = renderer(&gpu, Pending::Ubershader);
    let (surface, [one, other, third]) = options([[1, 0, 0], [0, 1, 0], [1, 2, 1]]);
    for options in [one, other] {
        let id = r.add_surface_material(&gpu, &material(&surface, options));
        settled(&gpu, &mut r, mesh, id.unwrap());
    }
    // The surface no longer knows of the root's pipelines; the renderer still draws with them.
    surface.forget_made();
    let behind = r.behind().unwrap();
    behind.gpu().inject_pipeline_failure_of("pbr", 1);
    let id = r
        .add_surface_material(&gpu, &material(&surface, third))
        .unwrap();
    assert_eq!(r.pipeline_stats().waiting, 1, "the third only");
    // It is refused, and the root still is not asked for.
    let start = Instant::now();
    while r.pipeline_stats().failed == 0 {
        assert!(start.elapsed() < HANG, "the refusal never came");
        colour(&gpu, &mut r, mesh, id);
    }
    assert_eq!(r.pipeline_stats().waiting, 0);
    assert_eq!(colour(&gpu, &mut r, mesh, id), in_place(&gpu, third));
}

#[test]
fn a_placeholder_shows_the_item_until_then() {
    let Some(gpu) = gpu() else { return };
    let (mut r, mesh) = renderer(&gpu, Pending::Placeholder);
    let (_lane, go) = held(&mut r);
    let (surface, [one]) = options([[1, 0, 0]]);
    let id = r
        .add_surface_material(&gpu, &material(&surface, one))
        .unwrap();
    let shown = colour(&gpu, &mut r, mesh, id);
    assert_ne!(shown, BLACK);
    drop(go);
    let whole = settled(&gpu, &mut r, mesh, id);
    assert_eq!(whole, in_place(&gpu, one));
    assert_ne!(whole, shown);
}

#[test]
fn a_material_removed_while_it_waits_leaves_nothing() {
    let Some(gpu) = gpu() else { return };
    let (mut r, mesh) = renderer(&gpu, Pending::Skip);
    let (surface, [one]) = options([[1, 0, 0]]);
    let id = r
        .add_surface_material(&gpu, &material(&surface, one))
        .unwrap();
    colour(&gpu, &mut r, mesh, id);
    r.remove_material(id).unwrap();
    let standard = r.add_material(&gpu, &crate::Material::default()).unwrap();
    settled(&gpu, &mut r, mesh, standard);
    assert_eq!(r.surface_count(), 1);
}

#[test]
fn the_names_of_the_settings_are_read_back() {
    for pending in Pending::ALL {
        assert_eq!(Pending::from_name(pending.name()), Some(pending));
    }
    assert_eq!(Pending::from_name("wait"), None);
}
