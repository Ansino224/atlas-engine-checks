//! Play in this process: `atlas run --control` on a thread instead of a child process, for a
//! Gate B chain with no `atlas` executable (its own test). Everything else of Play is the same: the
//! copy, the loopback view, the control lines, the live reload.

use std::io::{BufRead, BufReader, PipeWriter, Write};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;

use atlas_cli::errors::RUN_START;
use atlas_core::{err, AtlasError, Result};
use atlas_runtime::camera::CameraAt;
use atlas_runtime::{read_controls, tick_wait};

use crate::play::process::launch_args;
use crate::play::{Exit, Launcher, PlayMode, RunChild, ViewAddress};

/// Starts runs on threads of this process.
pub(super) struct InProcess;

/// A run on a thread; its end is its exit code.
struct Running {
    /// The control lines; `None` once closed, which ends the run.
    input: Option<PipeWriter>,
    lines: Receiver<String>,
    run: Option<JoinHandle<u8>>,
}

fn refused(e: &std::io::Error) -> AtlasError {
    err!(RUN_START, reason = e.kind())
}

fn start(
    folder: &Path,
    mode: PlayMode,
    view: Option<&ViewAddress>,
    camera: Option<&CameraAt>,
) -> Result<Box<dyn RunChild>> {
    let args: Vec<String> = launch_args(folder, mode, view, camera)
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let cwd = folder.to_path_buf();
    let (controls, input) = std::io::pipe().map_err(|e| refused(&e))?;
    let (out, output) = std::io::pipe().map_err(|e| refused(&e))?;
    let (send, lines) = mpsc::channel();
    let errors = send.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(out)
            .lines()
            .map_while(std::result::Result::ok)
        {
            if send.send(line).is_err() {
                return;
            }
        }
    });
    let run = std::thread::spawn(move || {
        let controls = read_controls(controls);
        let outcome = atlas_cli::run_controlled_command(
            &args,
            &cwd,
            &mut || controls.try_recv().ok(),
            &mut tick_wait(),
            output,
        );
        for line in outcome.stderr {
            let _ = errors.send(line);
        }
        outcome.code
    });
    Ok(Box::new(Running {
        input: Some(input),
        lines,
        run: Some(run),
    }))
}

impl Launcher for InProcess {
    fn launch(&mut self, folder: &Path) -> Result<Box<dyn RunChild>> {
        start(folder, PlayMode::Headless, None, None)
    }

    fn launch_view(
        &mut self,
        folder: &Path,
        view: &ViewAddress,
        camera: Option<&CameraAt>,
    ) -> Result<Box<dyn RunChild>> {
        start(folder, PlayMode::Game, Some(view), camera)
    }
}

impl RunChild for Running {
    fn send(&mut self, line: &str) -> bool {
        self.input
            .as_mut()
            .is_some_and(|input| writeln!(input, "{line}").is_ok())
    }

    fn close_input(&mut self) {
        self.input = None;
    }

    fn lines(&mut self) -> Vec<String> {
        self.lines.try_iter().collect()
    }

    fn exit(&mut self) -> Option<Exit> {
        if !self.run.as_ref()?.is_finished() {
            return None;
        }
        let code = self.run.take()?.join();
        Some(Exit::Code(code.map_or(1, i32::from)))
    }

    fn kill(&mut self) {
        // A thread cannot be ended from outside: it stops at the end of its input.
        self.close_input();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // The run writes in its folder: it ends before the folder is removed.
        self.input = None;
        if let Some(run) = self.run.take() {
            let _ = run.join();
        }
    }
}

/// The bytes of a Windows program that holds nothing: what an export copies when there is no
/// runner to copy, so its pack can be played in this process.
pub(super) fn stand_in() -> Vec<u8> {
    // Offset and value of every number that is not zero, as PE32+ names them.
    const FIELDS: [(usize, u32); 15] = [
        (0x3c, 0x40),        // where the header is
        (0x44, 0x0001_8664), // x64, one section
        (0x54, 0x0002_00f0), // the size of the optional header; an executable
        (0x58, 0x20b),       // PE32+
        (0x60, 0x200),       // initialised data
        (0x78, 0x1000),      // the alignment of a section in memory
        (0x7c, 0x200),       // and in the file
        (0x90, 0x2000),      // the size of the image
        (0x94, 0x200),       // the size of the headers
        (0x9c, 3),           // a program of the console
        (0xc4, 16),          // directories
        (0x150, 0x200),      // the section: its size in memory
        (0x154, 0x1000),     // its address
        (0x158, 0x200),      // its size in the file
        (0x15c, 0x200),      // its place in the file
    ]; // fixed: the least image a loader reads
    let mut image = vec![0; 0x400];
    let mut put = |at: usize, bytes: &[u8]| {
        for (to, from) in image.iter_mut().skip(at).zip(bytes) {
            *to = *from;
        }
    };
    put(0, b"MZ");
    put(0x40, b"PE\0\0");
    put(0x148, b".data");
    for (at, value) in FIELDS {
        put(at, &value.to_le_bytes());
    }
    image
}
