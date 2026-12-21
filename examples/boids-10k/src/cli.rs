//! Strict command-line parsing: a typo is an error, never a silent fallback to a default.

use std::path::PathBuf;

use atlas_core::{AtlasError, Result};
use atlas_rhi::PresentMode;

/// Usage text printed for `--help` and after a parse error.
pub const USAGE: &str = "\
usage: example-boids-10k [options]
  --boids N        number of boids
  --ticks T        simulation ticks (bench and snapshot)
  --threads K      worker threads
  --size WxH       window or picture size in pixels
  --seed S         random seed
  --frames N       window mode: stop after N frames
  --snapshot FILE  no window: write a picture after the ticks
  --bench          headless benchmark
  --no-vsync       present without waiting for vertical sync
  --hidden         window mode: never show the window or take the focus
  --help           print this text";

#[derive(Debug, PartialEq)]
pub struct Args {
    pub boids: usize,
    pub ticks: u64,
    pub threads: usize,
    pub seed: u64,
    pub size: (u32, u32),
    pub frames: Option<u64>,
    pub snapshot: Option<PathBuf>,
    pub bench: bool,
    pub hidden: bool,
    pub present: PresentMode,
}

/// What the command line asks for.
#[derive(Debug, PartialEq)]
pub enum Command {
    Run(Args),
    Help,
}

fn invalid(detail: String) -> AtlasError {
    AtlasError::InvalidArgument(detail)
}

/// The value after `option`; a missing value or one that looks like another option is an error.
fn value(option: &str, next: Option<String>) -> Result<String> {
    match next {
        Some(text) if !text.starts_with("--") => Ok(text),
        _ => Err(invalid(format!("{option} needs a value"))),
    }
}

fn number<T: std::str::FromStr>(option: &str, next: Option<String>) -> Result<T> {
    let text = value(option, next)?;
    text.parse()
        .map_err(|_| invalid(format!("{option}: `{text}` is not a valid number")))
}

fn size(option: &str, next: Option<String>) -> Result<(u32, u32)> {
    let text = value(option, next)?;
    text.split_once('x')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .ok_or_else(|| invalid(format!("{option}: `{text}` is not a size like 1280x720")))
}

fn path(option: &str, next: Option<String>) -> Result<PathBuf> {
    let text = value(option, next)?;
    if text.is_empty() {
        return Err(invalid(format!("{option}: `` is not a file name")));
    }
    Ok(PathBuf::from(text))
}

/// Parses the arguments after the program name. A later repeat of an option replaces the earlier
/// value. `--help` wins wherever it appears, but only if everything before it is valid.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Command> {
    let mut parsed = Args {
        boids: 10_000,
        ticks: 300,
        threads: std::thread::available_parallelism().map_or(1, usize::from),
        seed: 1,
        size: (1280, 720),
        frames: None,
        snapshot: None,
        bench: false,
        hidden: false,
        present: PresentMode::Vsync,
    };
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let option = arg.as_str();
        match option {
            "--help" => return Ok(Command::Help),
            "--boids" => parsed.boids = number(option, it.next())?,
            "--ticks" => parsed.ticks = number(option, it.next())?,
            "--threads" => parsed.threads = number(option, it.next())?,
            "--seed" => parsed.seed = number(option, it.next())?,
            "--frames" => parsed.frames = Some(number(option, it.next())?),
            "--snapshot" => parsed.snapshot = Some(path(option, it.next())?),
            "--size" => parsed.size = size(option, it.next())?,
            "--bench" => parsed.bench = true,
            "--hidden" => parsed.hidden = true,
            "--no-vsync" => parsed.present = PresentMode::Immediate,
            other => return Err(invalid(format!("unknown option `{other}`"))),
        }
    }
    Ok(Command::Run(parsed))
}
