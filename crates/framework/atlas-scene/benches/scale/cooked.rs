//! The cooked row of `flat.rs -- --report` (TG-13, T-60): the flat scene cooked to a file, then
//! loaded by a process of its own, so its peak working set is that of the load alone.
//!
//! The parent writes the file and starts itself with [`CHILD_FLAG`]. The child reads the file, checks
//! it, spawns it and runs the first transform pass, prints the time of each stage and waits while
//! the parent asks the operating system for its peak working set (Windows only, through
//! `PowerShell`; a line says when it is not known).

use std::io::{BufRead, BufReader, Write as _};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use atlas_core::{AtlasError, Result};
use atlas_ecs::World;
use atlas_scene::{cook_scene, propagate_if_changed, CookedScene, HierarchyCache, Registry};

use crate::{flat, load};

/// The flag of the process that loads a cooked file.
pub const CHILD_FLAG: &str = "--load-cooked"; // fixed: the child protocol of this file
/// The key of the measured file; a run takes it from the hashes of its pack.
const KEY: [u8; 32] = [0x13; 32]; // fixed: any value, the same in both processes

/// The times of one load in milliseconds (read, open, spawn, first pass) and the size of the file
/// and the peak working set in megabytes.
pub struct Row {
    pub stages: [f64; 4],
    pub file: f64,
    pub peak: Option<f64>,
}

impl Row {
    /// What the load took in milliseconds.
    pub fn total(&self) -> f64 {
        self.stages.iter().sum()
    }
}

fn failed(what: &str, error: impl std::fmt::Display) -> AtlasError {
    AtlasError::Internal(format!("{what}: {error}"))
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1_000.0
}

/// The cooked bytes of the flat scene of `entities` entities.
///
/// # Errors
/// The errors of the stages of the text path and of the cook.
pub fn cooked(entities: usize) -> Result<Vec<u8>> {
    let text = flat::scene_text(entities, flat::SEED);
    let table = load::flatten_scene(&load::parse_scene(&text, &load::measurement_limits())?)?;
    cook_scene(&table, &[], &KEY)
}

/// Loads `bytes` into a new world and runs its first transform pass; the time of each stage.
///
/// # Errors
/// The errors of a stage, or a pass that wrote a matrix.
pub fn load_bytes(bytes: &[u8]) -> Result<([f64; 3], World)> {
    let start = Instant::now();
    let scene = CookedScene::open("flat", bytes, &KEY)?;
    let open = start.elapsed();
    let start = Instant::now();
    let mut world = World::new();
    scene.spawn(&mut world, &Registry::new())?;
    let spawn = start.elapsed();
    drop(scene);
    let start = Instant::now();
    let report = propagate_if_changed(&mut world, &mut HierarchyCache::default())?;
    let pass = start.elapsed();
    match report {
        Some(report) if report.updated == 0 => Ok(([ms(open), ms(spawn), ms(pass)], world)),
        other => Err(failed(
            "the first pass was not skipped",
            format!("{other:?}"),
        )),
    }
}

/// The child: loads the file `path`, prints the stages and waits for a line.
///
/// # Errors
/// The errors of reading and loading.
pub fn child(path: &str) -> Result<()> {
    let start = Instant::now();
    let bytes = std::fs::read(path).map_err(|e| failed("the cooked file", e))?;
    let read = ms(start.elapsed());
    let ([open, spawn, pass], world) = load_bytes(&bytes)?;
    println!("{read} {open} {spawn} {pass} {}", world.len());
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|e| failed("the parent", e))?;
    Ok(())
}

/// The peak working set of the process `id` in megabytes.
fn peak_of(id: u32) -> Option<f64> {
    let command = format!("(Get-Process -Id {id}).PeakWorkingSet64");
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &command])
        .output()
        .ok()?;
    let bytes: f64 = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .ok()?;
    Some(bytes / 1e6)
}

/// Cooks the flat scene of `entities` entities and loads it in a process of its own.
///
/// # Errors
/// The errors of the cook, of the child and of the files.
pub fn measure(entities: usize) -> Result<Row> {
    let name = format!("atlas-cooked-{}-{entities}", std::process::id());
    let path = std::env::temp_dir().join(name);
    let bytes = cooked(entities)?;
    let file = bytes.len() as f64 / 1e6;
    std::fs::write(&path, &bytes).map_err(|e| failed("the cooked file", e))?;
    drop(bytes);
    let row = run_child(&path, entities, file);
    let _ = std::fs::remove_file(&path);
    row
}

fn run_child(path: &std::path::Path, entities: usize, file: f64) -> Result<Row> {
    let exe = std::env::current_exe().map_err(|e| failed("this benchmark", e))?;
    let mut child = Command::new(exe)
        .arg(CHILD_FLAG)
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| failed("the child", e))?;
    let mut line = String::new();
    if let Some(out) = child.stdout.take() {
        BufReader::new(out)
            .read_line(&mut line)
            .map_err(|e| failed("the child", e))?;
    }
    let peak = peak_of(child.id());
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(b"\n");
    }
    child.wait().map_err(|e| failed("the child", e))?;
    let numbers: Vec<f64> = line
        .split(' ')
        .filter_map(|n| n.trim().parse().ok())
        .collect();
    match numbers.as_slice() {
        [read, open, spawn, pass, spawned] if (*spawned - entities as f64).abs() < 0.5 => Ok(Row {
            stages: [*read, *open, *spawn, *pass],
            file,
            peak,
        }),
        _ => Err(failed("the child said", line)),
    }
}
