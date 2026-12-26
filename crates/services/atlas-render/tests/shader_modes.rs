//! The shader variants that `benches/shader_modes.rs` measures (SH-3): every mode of an option
//! draws one picture, an option changes it, the shader measured is the engine's own one, and the
//! rule that turns the numbers into a default mode. The pictures need a GPU adapter and skip with
//! a message without one; `ATLAS_TEST_GPU=software` draws them on the software adapter.

#![expect(clippy::unwrap_used, reason = "a helper of a test fails the test")]

#[path = "../benches/shader_modes/rule.rs"]
mod rule;
#[path = "../benches/shader_modes/scene.rs"]
mod scene;
#[path = "../benches/shader_modes/variants.rs"]
mod variants;

use atlas_render::Material;
use atlas_rhi::Gpu;
use rule::{default_mode, root_ships, Cost, Row};
use scene::Stage;
use variants::{cells, rows, Mode, Variant, BASE, COAT, EMISSIVE, METALLIC, OPTIONS, ROUGHNESS};

const SIZE: (u32, u32) = (192, 108);

fn gpu() -> Option<Gpu> {
    let software = std::env::var("ATLAS_TEST_GPU").is_ok_and(|v| v == "software");
    let device = if software {
        Gpu::shared_headless_software()
    } else {
        Gpu::shared_headless()
    };
    device.map_err(|e| eprintln!("skipping GPU test: {e}")).ok()
}

fn picture(gpu: &Gpu, stage: &mut Stage, material: usize) -> Vec<u8> {
    stage.draw(gpu, material).unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    gpu.read_texture(&stage.target).unwrap()
}

/// The largest difference of a channel, and how many channels differ by more than
/// the two levels two modes may.
fn difference(a: &[u8], b: &[u8]) -> (u8, usize) {
    assert_eq!(a.len(), b.len());
    let each = || a.iter().zip(b).map(|(a, b)| a.abs_diff(*b));
    (each().max().unwrap_or(0), each().filter(|d| *d > 2).count())
}

#[test]
fn all_four_modes_draw_the_same_picture_within_tolerance() {
    let Some(gpu) = gpu() else { return };
    let mut stage = Stage::new(&gpu, SIZE, 128).unwrap();
    let mut draw = |variant: Variant| {
        let material = stage.add(&gpu, variant, 0).unwrap();
        picture(&gpu, &mut stage, material)
    };
    let all_on = draw(cells(&rows()[0])[0]);
    for row in rows() {
        let [first, rest @ ..] = cells(&row).map(&mut draw);
        for (mode, other) in ["specialize", "dynamic", "root"].iter().zip(&rest) {
            let (most, _) = difference(&first, other);
            assert!(
                most <= 2,
                "{} {}: {mode} is {most} levels off",
                row.name,
                row.on
            );
        }
        let (most, changed) = difference(&all_on, &first);
        if row.on {
            assert_eq!(
                changed, 0,
                "{} on is the picture with every option",
                row.name
            );
        } else {
            // A picture that did not change would mean an option that costs nothing.
            assert!(
                changed > 200,
                "{} off: {changed} channels, {most} levels",
                row.name
            );
        }
    }
}

#[test]
fn the_shader_measured_draws_what_the_engine_draws() {
    let Some(gpu) = gpu() else { return };
    let mut stage = Stage::new(&gpu, SIZE, 128).unwrap();
    let measured = Variant {
        modes: [Mode::Static; OPTIONS.len()],
        on: std::array::from_fn(|option| option != COAT),
    };
    let measured = stage.add(&gpu, measured, 0).unwrap();
    let [base, orm, normal, occlusion, emissive] = stage.textures.map(Some);
    let engine = Material {
        base_colour: BASE,
        base_colour_texture: base,
        metallic: METALLIC,
        roughness: ROUGHNESS,
        metallic_roughness_texture: orm,
        normal_texture: normal,
        normal_scale: 1.0,
        occlusion_texture: occlusion,
        occlusion_strength: 1.0,
        emissive: EMISSIVE,
        emissive_texture: emissive,
    };
    let engine = stage.renderer.add_material(&gpu, &engine).unwrap();
    let (a, b) = (
        picture(&gpu, &mut stage, measured),
        picture(&gpu, &mut stage, engine),
    );
    let (most, _) = difference(&a, &b);
    assert!(most <= 2, "{most} levels from the engine's own material");
}

#[test]
fn a_salt_makes_another_shader_and_the_same_picture() {
    let on = cells(&rows()[0])[0];
    let key = |salt| on.material(salt, [None; 5]).unwrap().surface.key();
    let keys = [0, 1, 2].map(key);
    assert!(keys[0] != keys[1] && keys[1] != keys[2]);
    assert_eq!(keys[1], key(1));
    let Some(gpu) = gpu() else { return };
    let mut stage = Stage::new(&gpu, SIZE, 128).unwrap();
    let [plain, salted] = [0, 7].map(|salt| {
        let material = stage.add(&gpu, on, salt).unwrap();
        picture(&gpu, &mut stage, material)
    });
    assert!(difference(&plain, &salted).0 <= 2);
}

#[test]
fn values_of_dynamic_options_share_a_build() {
    let on_and_off = |at: usize| [&rows()[0], &rows()[1]].map(|case| cells(case)[at].program());
    for (cell, shared) in [false, false, true, true].into_iter().enumerate() {
        let [on, off] = on_and_off(cell);
        assert_eq!(on == off, shared);
        assert_eq!(on.wgsl(0).unwrap() == off.wgsl(0).unwrap(), shared);
    }
}

#[test]
fn only_static_text_is_gone_when_its_option_is_off() {
    for case in rows().iter().filter(|case| case.set[COAT]) {
        let text = cells(case).map(|variant| variant.wgsl(0).unwrap());
        let has = |what: &str| [0, 1, 2, 3].map(|cell| text[cell].contains(what));
        assert_eq!(has("fn coat_light"), [case.on, true, true, true]);
        assert_eq!(has("override use_coat"), [false, true, false, false]);
        assert_eq!(has("if (params_use_coat())"), [false, false, true, true]);
    }
}

/// Two rows (option on, option off) with these frame times in the order of `cells`.
fn table(on: [f64; 4], off: [f64; 4]) -> [Row; 2] {
    [on, off].map(|row| {
        row.map(|median| Cost {
            median,
            spread: 0.01,
        })
    })
}

#[test]
fn the_rule_takes_the_freest_mode_that_costs_nothing_worth() {
    let mode = |on, off, builds| default_mode(&table(on, off), builds);
    let cheap = [60.0, 50.0];
    let even = [1.0, 1.0, 1.0, 1.0];
    assert_eq!(mode(even, even, cheap), Some(Mode::Dynamic));
    let edge = [1.0, 1.0, 1.03, 2.0];
    assert_eq!(
        mode(edge, edge, cheap),
        Some(Mode::Dynamic),
        "3 % is inside"
    );
    let dear = [1.0, 1.0, 1.04, 1.04];
    assert_eq!(
        mode(even, dear, cheap),
        Some(Mode::Specialize),
        "the worse row decides"
    );
    assert_eq!(mode(dear, even, cheap), Some(Mode::Specialize));
    let folds_badly = [1.0, 1.03, 1.1, 1.1];
    assert_eq!(mode(even, folds_badly, cheap), Some(Mode::Static));
    assert_eq!(
        mode(dear, dear, [50.0, 60.0]),
        Some(Mode::Static),
        "it builds slower"
    );
    let faster_folded = [1.04, 1.0, 1.04, 1.04];
    assert_eq!(
        mode(even, faster_folded, cheap),
        Some(Mode::Specialize),
        "a branch is held against the fastest mode without one"
    );
}

#[test]
fn a_table_with_too_much_spread_decides_nothing() {
    let mut rows = table([1.0; 4], [1.0; 4]);
    assert_eq!(root_ships(&rows), Some(true));
    rows[1][2].spread = 0.06;
    assert_eq!(default_mode(&rows, [60.0, 50.0]), None);
    assert_eq!(root_ships(&rows), None);
}

#[test]
fn the_root_ships_within_fifteen_percent_in_every_row() {
    let root = |cost| table([1.0, 1.0, 1.0, 1.0], [1.1, 1.0, 1.0, cost]);
    assert_eq!(root_ships(&root(1.15)), Some(true));
    assert_eq!(root_ships(&root(1.16)), Some(false));
}

#[test]
fn a_cost_is_the_median_and_the_middle_half_around_it() {
    let cost = Cost::of(vec![4.0, 1.0, 100.0, 2.0, 3.0]);
    assert!((cost.median - 3.0).abs() < 1e-12);
    assert!((cost.spread - 2.0 / 3.0).abs() < 1e-12, "(4 - 2) / 3");
    let none = Cost::of(Vec::new());
    assert!(none.median.is_nan() && default_mode(&[[none; 4]; 2], [1.0, 1.0]).is_none());
}
