//! The command line: a typo is an error.

use std::path::PathBuf;
use std::str::FromStr;

use atlas_core::{AtlasError, Result};

use crate::bake::TILE;

/// Printed for `--help` and after a mistake.
// fixed: the text of the options
pub const USAGE: &str = "\
usage: example-terrain-spike [options]
  --cells N        metres along a side, a power of two of at least 256 (4096)
  --seed S         seed of the ground (1)
  --size WxH       pixels (1920x1080)
  --error P        pixels of error both ways are set to (1)
  --threads K      worker threads (4)
  --repeats N      timed pictures of each view (32)
  --walk N         steps of the walk (240)
  --no-software    only the first device, without WARP
  --pictures DIR   write each picture as a PPM file into a folder that exists";

/// What to run.
#[derive(Debug, PartialEq)]
pub struct Args {
    /// Metres along a side.
    pub cells: usize,
    /// Seed of the ground.
    pub seed: u32,
    /// Pixels.
    pub size: (u32, u32),
    /// Pixels of error.
    pub error: f64,
    /// Worker threads.
    pub threads: usize,
    /// Timed pictures of each view.
    pub repeats: usize,
    /// Steps of the walk.
    pub walk: usize,
    /// Skip WARP.
    pub no_software: bool,
    /// Where pictures go.
    pub pictures: Option<PathBuf>,
}

/// Parses the arguments after the program name; `None` for `--help`.
///
/// # Errors
/// `AtlasError::InvalidArgument` for an unknown option or a value out of range.
pub fn parse(args: impl Iterator<Item = String>) -> Result<Option<Args>> {
    let mut parsed = Args {
        cells: 4096,
        seed: 1,
        size: (1920, 1080),
        error: 1.0,
        threads: 4,
        repeats: 32,
        walk: 240,
        no_software: false,
        pictures: None,
    };
    let mut args = args;
    while let Some(option) = args.next() {
        let mut value = || args.next().unwrap_or_default();
        match option.as_str() {
            "--help" => return Ok(None),
            "--no-software" => parsed.no_software = true,
            "--cells" => parsed.cells = number(&option, &value())?,
            "--seed" => parsed.seed = number(&option, &value())?,
            "--error" => parsed.error = number(&option, &value())?,
            "--threads" => parsed.threads = number(&option, &value())?,
            "--repeats" => parsed.repeats = number(&option, &value())?,
            "--walk" => parsed.walk = number(&option, &value())?,
            "--pictures" => parsed.pictures = Some(value().into()),
            "--size" => {
                let text = value();
                let (width, height) = text.split_once('x').unwrap_or_default();
                parsed.size = (number(&option, width)?, number(&option, height)?);
            }
            _ => return Err(invalid(format!("unknown option `{option}`"))),
        }
    }
    let ground = parsed.cells.is_power_of_two() && (2 * TILE..=8192).contains(&parsed.cells);
    if !ground
        || parsed.size.0.min(parsed.size.1) < 16
        || parsed.error.is_nan()
        || parsed.error <= 0.0
    {
        return Err(invalid("a value is out of range".to_owned()));
    }
    Ok(Some(parsed))
}

fn invalid(detail: String) -> AtlasError {
    AtlasError::InvalidArgument(detail)
}

fn number<T: FromStr>(option: &str, text: &str) -> Result<T> {
    text.parse()
        .map_err(|_| invalid(format!("{option}: `{text}` is not a value")))
}
