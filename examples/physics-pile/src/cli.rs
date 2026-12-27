//! Strict command-line parsing: a typo is an error, never a silent fallback to a default.

use std::path::PathBuf;

use atlas_core::{AtlasError, Result};

/// Usage text printed for `--help` and after a parse error.
pub const USAGE: &str = "\
usage: example-physics-pile [options]
  --cubes N       cubes of the pile, 1 to 50000 (1000)
  --threads K     threads of a physics step
  --size WxH      window or picture size in pixels (1280x720)
  --frames N      run N frames in a window that is never shown, then stop
  --capture FILE  with --frames: no window, write the picture after the last frame
  --help          print this text
keys: Space drops a layer, R starts again, B changes the engine; right button turns, wheel zooms";

/// The most cubes of a pile: a world is made for 65536 bodies, and layers come on top.
const MAX_CUBES: usize = 50_000; // fixed: below `atlas_physics::Limits`

#[derive(Debug, PartialEq)]
pub struct Args {
    pub cubes: usize,
    pub threads: usize,
    pub size: (u32, u32),
    pub frames: Option<u32>,
    pub capture: Option<PathBuf>,
}

/// What the command line asks for.
#[derive(Debug, PartialEq)]
pub enum Command {
    Run(Args),
    Help,
}

/// The value after `option` as `read` takes it; no value, or one it refuses, is an error.
fn value<T>(option: &str, next: Option<String>, read: impl FnOnce(&str) -> Option<T>) -> Result<T> {
    let text = next
        .filter(|text| !text.starts_with("--"))
        .ok_or_else(|| AtlasError::InvalidArgument(format!("{option} needs a value")))?;
    read(&text).ok_or_else(|| {
        AtlasError::InvalidArgument(format!("{option}: `{text}` is not a value it takes"))
    })
}

fn size(text: &str) -> Option<(u32, u32)> {
    let (w, h) = text.split_once('x')?;
    let size = (w.parse().ok()?, h.parse().ok()?);
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// Parses the arguments after the program name. A later repeat of an option replaces the earlier
/// value. `--help` wins wherever it appears, but only if everything before it is valid.
///
/// # Errors
/// An unknown option, a missing or refused value, or `--capture` without `--frames`.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Command> {
    let mut parsed = Args {
        cubes: 1_000,
        threads: atlas_jobs::auto_workers(),
        size: (1280, 720),
        frames: None,
        capture: None,
    };
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let option = arg.as_str();
        match option {
            "--help" => return Ok(Command::Help),
            "--cubes" => {
                parsed.cubes = value(option, it.next(), |t| {
                    t.parse().ok().filter(|n| (1..=MAX_CUBES).contains(n))
                })?;
            }
            "--threads" => {
                parsed.threads = value(option, it.next(), |t| t.parse().ok().filter(|n| *n > 0))?;
            }
            "--size" => parsed.size = value(option, it.next(), size)?,
            "--frames" => {
                let frames = value(option, it.next(), |t| t.parse().ok().filter(|n| *n > 0))?;
                parsed.frames = Some(frames);
            }
            "--capture" => {
                let path = value(option, it.next(), |t| {
                    (!t.is_empty()).then(|| PathBuf::from(t))
                })?;
                parsed.capture = Some(path);
            }
            other => {
                let message = format!("unknown option `{other}`");
                return Err(AtlasError::InvalidArgument(message));
            }
        }
    }
    if parsed.capture.is_some() && parsed.frames.is_none() {
        let message = "--capture needs --frames, the frames before the picture";
        return Err(AtlasError::InvalidArgument(message.to_owned()));
    }
    Ok(Command::Run(parsed))
}
