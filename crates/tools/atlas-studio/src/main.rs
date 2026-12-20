//! `atlas-studio`: the Studio window, or `--screenshot` with no window. See the library.

use std::process::ExitCode;
use std::time::Instant;

use atlas_studio::cli::{parse, screenshot, Command, HELP};
use atlas_studio::fonts::bundled_fonts;
use atlas_studio::session::{text_bridge, FAMILIES};
use atlas_text::FontSystem;

/// The text system of the binary: the bundled faces (Inter, `JetBrains Mono`), and the fonts
/// installed on this machine only as fallback faces for scripts the bundled ones lack (the
/// library never reads them; a bundled family always wins over an installed one).
fn system_text() -> atlas_ui_text::TextBridge {
    let mut fonts = bundled_fonts().unwrap_or_else(|_| FontSystem::new());
    fonts.load_system_fonts();
    text_bridge(fonts, FAMILIES)
}

/// The `atlas` executable next to this one, the runner Play uses by default. A missing one is
/// still given: the Studio asks it at start, disables Play and says how to build it.
fn sibling_runner() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(
        exe.parent()?
            .join(format!("atlas{}", std::env::consts::EXE_SUFFIX)),
    )
}

/// The person's state folder (design `studio-settings-and-new-project.md` section 3: local,
/// never roaming): `%LOCALAPPDATA%/Atlas/state` on Windows, `$XDG_STATE_HOME/atlas` or
/// `~/.local/state/atlas` elsewhere. Only the binary reads the environment.
#[cfg(feature = "window")]
fn user_state() -> Option<std::path::PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    if cfg!(windows) {
        return var("LOCALAPPDATA")
            .map(|d| std::path::PathBuf::from(d).join("Atlas").join("state"));
    }
    var("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| var("HOME").map(|h| std::path::PathBuf::from(h).join(".local").join("state")))
        .map(|d| d.join("atlas"))
}

fn fail(message: &str) -> ExitCode {
    eprintln!("error: {message}"); // api-style: allow(print) a command-line tool reports problems on stderr
    ExitCode::from(1)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse(&args) {
        Err(usage) => {
            for line in usage.lines() {
                eprintln!("{line}"); // api-style: allow(print) usage errors go to stderr
            }
            ExitCode::from(2)
        }
        Ok(Command::Help) => {
            print!("{HELP}"); // api-style: allow(print) the documented --help output
            ExitCode::SUCCESS
        }
        Ok(Command::Screenshot(mut options)) => {
            if options.runner.is_none() {
                options.runner = sibling_runner();
            }
            match screenshot(&options, system_text()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(message) => fail(&message),
            }
        }
        Ok(Command::Profile(options)) => {
            match atlas_studio::profile::run(&options, &system_text()) {
                Ok(table) => {
                    print!("{table}"); // api-style: allow(print) the documented --profile output
                    ExitCode::SUCCESS
                }
                Err(message) => fail(&message),
            }
        }
        Ok(Command::GateA(options)) => {
            let text = match atlas_studio::gate::test_text() {
                Ok(text) => text,
                Err(e) => return fail(&e.to_string()),
            };
            let start = Instant::now();
            let report = atlas_studio::gate::run(&options, text, &mut || start.elapsed(), None);
            for line in &report.lines {
                println!("{line}"); // api-style: allow(print) the documented --gate-a output
            }
            ExitCode::from(report.code)
        }
        #[cfg(feature = "window")]
        Ok(Command::Window(mut options)) => {
            if options.runner.is_none() {
                options.runner = sibling_runner();
            }
            if options.state.is_none() {
                options.state = user_state();
            }
            match atlas_studio::window::run(&options, system_text()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(message) => fail(&message),
            }
        }
        #[cfg(not(feature = "window"))]
        Ok(Command::Window(_)) => fail("this build has no window; use --screenshot"),
    }
}
