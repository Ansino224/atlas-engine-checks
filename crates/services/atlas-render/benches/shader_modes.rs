//! What each way to write a shader option costs (SH-3 of the shader system): `static` text,
//! `specialize` (an `override`), `dynamic` (a uniform branch) and the root ubershader, for three
//! options of the standard material. One command prints the frame times, the pipeline build times
//! with a cold and a warm cache, and what the rule of shader-system D4 makes of them:
//!
//! `cargo bench -p atlas-render --bench shader_modes`
//!
//! Every frame is drawn at 3840x2160 and timed on the card (timestamps round the scene pass, so
//! neither the read-back nor the processor is in it). The variants take turns, one frame each,
//! forwards and backwards, so a change of clock meets all of them. A build is a material type
//! made by the renderer: a shader module and its six pipelines. Cold is a shader that no cache
//! has seen (a number of this run is in it); warm is the same one on a new device, the next
//! start of a game. Variants that differ in the value of a `dynamic` option alone are one build.
//! `ATLAS_TEST_GPU=software` measures the software adapter, smaller and fewer:
//! it proves the bench and decides nothing. `cargo test --benches` runs it once over.

#[path = "shader_modes/rule.rs"]
mod rule;
#[path = "shader_modes/scene.rs"]
mod scene;
#[path = "shader_modes/variants.rs"]
mod variants;

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use atlas_core::{AtlasError, Result};
use atlas_rhi::{DeviceKind, Gpu};
use rule::{default_mode, root_ships, Cost, Row};
use scene::Stage;
use variants::{cells, rows, Case, Variant, OPTIONS};

/// How much is measured.
struct Plan {
    size: (u32, u32),
    textures: u32,
    warm_up: usize,
    frames: usize,
    builds: u32,
}

const CARD: Plan = Plan {
    size: (3840, 2160),
    textures: 1024,
    warm_up: 30,
    frames: 120,
    builds: 7,
};
const SOFTWARE: Plan = Plan {
    size: (640, 360),
    textures: 256,
    warm_up: 2,
    frames: 12,
    builds: 3,
};
const ONCE: Plan = Plan {
    size: (64, 36),
    textures: 16,
    warm_up: 0,
    frames: 1,
    builds: 1,
};

/// The build times of one variant, milliseconds, a sample per salt.
#[derive(Default)]
struct Builds {
    /// The shader module alone.
    module: Vec<f64>,
    /// The module and the pipelines, cold and warm.
    whole: [Vec<f64>; 2],
}

fn open() -> Result<Gpu> {
    if std::env::var("ATLAS_TEST_GPU").is_ok_and(|v| v == "software") {
        Gpu::headless_software()
    } else {
        Gpu::headless()
    }
}

fn clean(gpu: &Gpu) -> Result<()> {
    match gpu.take_errors().first() {
        None => Ok(()),
        Some(error) => Err(AtlasError::Internal(error.clone())),
    }
}

/// Builds every variant once per salt on `gpu` and adds the times to column `cache`.
fn build(
    gpu: &Gpu,
    salts: &[u32],
    cache: usize,
    times: &mut BTreeMap<Variant, Builds>,
) -> Result<()> {
    let mut stage = Stage::new(gpu, ONCE.size, ONCE.textures)?;
    let ms = |start: Instant| start.elapsed().as_secs_f64() * 1000.0;
    for salt in salts {
        for (variant, builds) in times.iter_mut() {
            let wgsl = variant.wgsl(*salt)?;
            let material = variant.material(*salt, stage.textures.map(Some))?;
            let start = Instant::now();
            let module = gpu.create_shader("shader modes", &wgsl)?;
            builds.module.push(ms(start));
            drop(module);
            let start = Instant::now();
            let id = stage.renderer.add_surface_material(gpu, &material)?;
            builds.whole[cache].push(ms(start));
            stage.renderer.remove_material(id)?;
        }
    }
    clean(gpu)
}

/// The scene pass of every variant on the card, milliseconds, a sample per round.
fn frames(gpu: &Gpu, plan: &Plan, variants: &BTreeSet<Variant>) -> Result<BTreeMap<Variant, Cost>> {
    let mut stage = Stage::new(gpu, plan.size, plan.textures)?;
    stage.renderer.set_gpu_timing(gpu, true)?;
    let mut drawn = Vec::new();
    for variant in variants {
        drawn.push((stage.add(gpu, *variant, 0)?, Vec::new()));
    }
    for round in 0..plan.warm_up + plan.frames {
        for turn in 0..drawn.len() {
            let at = if round % 2 == 0 {
                turn
            } else {
                drawn.len() - 1 - turn
            };
            let (material, times) = &mut drawn[at];
            stage.draw(gpu, *material)?;
            let timings = stage.renderer.gpu_timings().iter();
            let scene = timings.filter(|(name, _)| name.split('+').any(|pass| pass == "scene"));
            if round >= plan.warm_up {
                times.push(scene.map(|(_, ms)| ms).sum());
            }
        }
    }
    clean(gpu)?;
    let costs = drawn.into_iter().map(|(_, times)| Cost::of(times));
    Ok(variants.iter().copied().zip(costs).collect())
}

fn label(case: &Case) -> String {
    format!(
        "{:<12} {:<5}",
        case.name,
        if case.on { "on" } else { "off" }
    )
}

fn print_frames(cases: &[Case], table: &[Row]) {
    println!("\nscene pass on the adapter, ms, against the faster of the first two");
    println!("option       value   static           specialize       dynamic          root              spread");
    for (case, row) in cases.iter().zip(table) {
        let base = row[0].median.min(row[1].median);
        let cells: String = row
            .iter()
            .map(|cost| {
                let over = (cost.median / base - 1.0) * 100.0;
                format!("{:>9.3} {over:>+5.1} %", cost.median)
            })
            .collect();
        let spread = row.iter().map(|cost| cost.spread).fold(0.0, f64::max);
        println!("{}{cells} {:>6.1} %", label(case), spread * 100.0);
    }
}

/// The median build of `variant`: the module alone, then all of it cold and warm.
fn build_of(builds: &BTreeMap<Variant, Builds>, variant: Variant) -> [f64; 3] {
    let Builds {
        module,
        whole: [cold, warm],
    } = &builds[&variant.program()];
    [module, cold, warm].map(|times| Cost::of(times.clone()).median)
}

fn print_builds(cases: &[Case], builds: &BTreeMap<Variant, Builds>) {
    println!("\nbuild of a material type (a module and six pipelines), ms, cold and warm");
    println!(
        "option       value   static         specialize     dynamic        root         module"
    );
    for case in cases {
        let row = cells(case).map(|variant| build_of(builds, variant));
        let cells: String = row
            .iter()
            .map(|[_, cold, warm]| format!("{cold:>7.1} {warm:>7.1}"))
            .collect();
        println!("{}{cells} {:>7.1}", label(case), row[0][0]);
    }
}

/// What the rule of D4 makes of the two tables.
fn print_decisions(cases: &[Case], table: &[Row], builds: &BTreeMap<Variant, Builds>) {
    let again = "too much spread, measure again on a quiet machine";
    for (option, name) in OPTIONS.iter().enumerate() {
        // The on row: a whole text variant against one more set of pipelines of one module.
        let [text, constant, ..] = cells(&cases[2 * option]);
        let [_, static_build, _] = build_of(builds, text);
        let [module, whole, _] = build_of(builds, constant);
        let rows = &table[2 * option..2 * option + 2];
        match default_mode(rows, [static_build, whole - module]) {
            Some(mode) => println!("{name}: {mode:?}"),
            None => println!("{name}: {again}"),
        }
    }
    let ships = root_ships(table).map_or(again, |ships| if ships { "yes" } else { "no" });
    println!("D4 item 5, the root ships: {ships}");
}

fn main() -> Result<()> {
    let asked = std::env::args().any(|arg| arg == "--bench");
    let gpu = match open() {
        Ok(gpu) => gpu,
        Err(error) => {
            println!("nothing is measured: {error}");
            return Ok(());
        }
    };
    let info = gpu.adapter_info().clone();
    let software = info.kind == DeviceKind::Software;
    let plan = match (asked, software) {
        (false, _) => ONCE,
        (true, true) => SOFTWARE,
        (true, false) => CARD,
    };
    let cases = rows();
    let variants: BTreeSet<Variant> = cases.iter().flat_map(cells).collect();
    let mut builds: BTreeMap<Variant, Builds> = variants
        .iter()
        .map(|variant| (variant.program(), Builds::default()))
        .collect();
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    // Exact as `f32` in the shader, and another number in every run.
    let first = 1 + now.map_or(0, |t| t.as_millis() % 8_000_000) as u32;
    let salts: Vec<u32> = (first..first + plan.builds).collect();
    // The first pipelines of a device pay for what the library loads once.
    let first_of_all = cells(&cases[0])[0];
    let mut unused = BTreeMap::from([(first_of_all, Builds::default())]);
    build(&gpu, &[first + plan.builds], 0, &mut unused)?;
    build(&gpu, &salts, 0, &mut builds)?;
    let frame = frames(&gpu, &plan, &variants)?;
    drop(gpu);
    let gpu = open()?;
    build(&gpu, &[first + plan.builds], 1, &mut unused)?;
    build(&gpu, &salts, 1, &mut builds)?;

    let (width, height) = plan.size;
    let (name, backend, kind) = (&info.name, &info.backend, info.kind);
    println!("{name} ({backend}, {kind:?}), {width}x{height}");
    println!(
        "medians of {} frames of {} variants and {} builds of {} shaders",
        plan.frames,
        variants.len(),
        plan.builds,
        builds.len()
    );
    let of = |case| cells(case).map(|variant| frame[&variant]);
    let table: Vec<Row> = cases.iter().map(of).collect();
    print_frames(&cases, &table);
    print_builds(&cases, &builds);
    println!();
    if software || !asked {
        println!("the rule needs a card: nothing is decided");
    } else {
        print_decisions(&cases, &table, &builds);
    }
    Ok(())
}
