//! The figures of the Gate B chain: how long a tick and a picture of the sample take over the
//! scripted input of one scenario, and the peak memory of the game Play started. They are told, never
//! judged: a slow or busy machine passes the gate, and one with no adapter has no frame time.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use atlas_core::Result;
use atlas_runtime::capture::Capturer;

use super::b::stage_error;
use super::Ctx;
use crate::frame_stats::Series;

/// The scenario whose input the figures run over: the same one each time, so they compare.
const SCENARIO: &str = "tests/walk_and_collide.scenario.atl"; // fixed: the longest walk of the sample
/// The ticks of the figures.
const TICKS: u64 = 1200; // fixed: twenty seconds, past the end of the scenario
/// A picture is drawn every this many ticks.
const PICTURE_EVERY: u64 = 10; // fixed: 120 pictures, enough for a p95
/// The size of the pictures.
const SIZE: (u32, u32) = (1280, 720); // fixed: the size of the goal of the Game panel (T-103)

/// The detail of the figures stage; `memory` is what was read of the game's process.
pub(super) fn figures(
    ctx: &Ctx,
    now: &mut dyn FnMut() -> Duration,
    memory: &str,
) -> Result<String> {
    let recording = ctx.dir.with_file_name("figures.atl");
    let path = |p: &Path| p.to_string_lossy().into_owned();
    let args = [
        "run".to_owned(),
        path(&ctx.dir),
        "--replay".to_owned(),
        path(&ctx.dir.join(SCENARIO)),
        "--record".to_owned(),
        path(&recording),
        "--frames".to_owned(),
        TICKS.to_string(),
    ];
    let said = atlas_cli::execute(&args, &ctx.dir);
    if said.code != 0 {
        return Err(stage_error("figures", said.stderr.join(" ")));
    }
    let (seed, rate) = atlas_runtime::recorded_values(&recording)?;
    let mut run = atlas_runtime::run_project(&ctx.dir, |project| {
        project.run_at(Some(seed), Some(rate));
    })?;
    run.replay_file(&recording)?;
    // An error of the card is a figure that is missing, never a failed gate.
    let mut card = atlas_rhi::Gpu::headless()
        .and_then(|gpu| Capturer::new(&run, Arc::new(gpu)))
        .map_err(|e| e.to_string());
    let (mut ticks, mut frames) = (Series::default(), Series::default());
    for tick in 1..=TICKS {
        let start = now();
        run.step()?;
        ticks.push(now().saturating_sub(start));
        if tick % PICTURE_EVERY != 0 {
            continue;
        }
        if let Ok(capturer) = card.as_mut() {
            let start = now();
            match capturer.picture(&run, SIZE) {
                Ok(_) => frames.push(now().saturating_sub(start)),
                Err(e) => card = Err(e.to_string()),
            }
        }
    }
    let frames = match card {
        Ok(_) => frames.line(&format!(
            "frame {}x{} off screen with its read back",
            SIZE.0, SIZE.1
        )),
        Err(e) => format!("frame skipped: {e}"),
    };
    Ok(format!("{}; {frames}; {memory}", ticks.line("tick")))
}

/// The peak working set of the `runner` process this process started, as text.
pub(super) fn peak_memory(runner: &Path) -> String {
    if !cfg!(windows) {
        return "peak memory not measured on this system".to_owned();
    }
    let ask = format!(
        "(Get-CimInstance Win32_Process -Filter \"ParentProcessId={} and Name='{}'\" | Measure-Object PeakWorkingSetSize -Maximum).Maximum",
        std::process::id(),
        runner.file_name().unwrap_or_default().to_string_lossy()
    );
    let answer = crate::child::command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &ask])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<u64>()
                .ok()
        });
    match answer {
        // The system counts it in KiB.
        Some(kib) => format!("peak memory {} MiB (the game in Play)", kib / 1024),
        None => "peak memory not measured: the system gave no answer".to_owned(),
    }
}
