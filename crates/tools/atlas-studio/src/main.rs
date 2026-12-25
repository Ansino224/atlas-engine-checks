//! `atlas-studio`: the Studio window, or `--screenshot` with no window. See the library.
//!
//! On Windows a Windows-subsystem program: started from Explorer or a shortcut it opens no
//! console window. Redirected output (a pipe, a file) arrives as before; a terminal that starts it
//! gets its text through [`atlas_platform_glue::attach_parent_console`].

// The owner's report of 2026-12-05: every start opened a console beside the Studio.
#![windows_subsystem = "windows"]

use std::process::ExitCode;
use std::time::{Duration, Instant};

use atlas_studio::cli::{parse, screenshot, Command, GateOptions, HELP};
use atlas_studio::fonts::bundled_fonts;
use atlas_studio::gate::GateReport;
use atlas_studio::session::{text_bridge, FAMILIES};
use atlas_text::FontSystem;
use atlas_ui_text::TextBridge;

/// The text system of the binary: the bundled faces (Inter, `JetBrains Mono`), and the fonts
/// installed on this machine only as fallback faces for scripts the bundled ones lack (the
/// library never reads them; a bundled family always wins over an installed one).
fn system_text() -> TextBridge {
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
/// never roaming): on Windows the install's `state\`, or `%LOCALAPPDATA%\Atlas Engine\state` for
/// a development build, with what the old `%LOCALAPPDATA%\Atlas\state` held copied once
/// ([`atlas_studio::state_place`]); `$XDG_STATE_HOME/atlas` or `~/.local/state/atlas` elsewhere.
/// Only the binary reads the environment.
#[cfg(feature = "window")]
fn user_state() -> Option<std::path::PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    if cfg!(windows) {
        let local = var("LOCALAPPDATA").map(std::path::PathBuf::from);
        let exe = std::env::current_exe().ok();
        let state = atlas_studio::state_place::state_folder(local.as_deref(), exe.as_deref())?;
        if let Some(local) = local {
            let old = local
                .join(atlas_install::OLD_ROOT_NAME)
                .join(atlas_install::STATE_DIR);
            let _ = atlas_studio::state_place::carry_over(&old, &state);
        }
        return Some(state);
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

/// Runs a chain of [`atlas_studio::gate`] and prints its lines.
fn gate(
    options: &GateOptions,
    chain: impl FnOnce(
        &GateOptions,
        TextBridge,
        &mut dyn FnMut() -> Duration,
        Option<&str>,
    ) -> GateReport,
) -> ExitCode {
    let text = match atlas_studio::gate::test_text() {
        Ok(text) => text,
        Err(e) => return fail(&e.to_string()),
    };
    let start = Instant::now();
    let report = chain(options, text, &mut || start.elapsed(), None);
    for line in &report.lines {
        println!("{line}"); // api-style: allow(print) the documented output of --gate-a and --gate-b
    }
    ExitCode::from(report.code)
}

fn main() -> ExitCode {
    // First, before anything prints: a terminal that started the Studio gets its text. Started
    // from Explorer there is no console to attach to, and none is opened.
    let _ = atlas_platform_glue::attach_parent_console();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // The one-file setup is this program with a payload after it (INS-7).
    if let Ok(exe) = std::env::current_exe() {
        args = atlas_studio::setup::arguments(&exe, args);
    }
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
        Ok(Command::Setup(options)) => {
            let done = atlas_studio::setup::run(&options, system_text);
            for line in &done.stdout {
                println!("{line}"); // api-style: allow(print) the documented --yes output
            }
            for line in &done.stderr {
                eprintln!("{line}"); // api-style: allow(print) a command-line tool reports problems on stderr
            }
            ExitCode::from(done.code)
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
        Ok(Command::GateA(options)) => gate(&options, atlas_studio::gate::run),
        Ok(Command::GateB(mut options)) => {
            options.runner = options.runner.or_else(sibling_runner);
            gate(&options, atlas_studio::gate::run_b)
        }
        #[cfg(feature = "window")]
        Ok(Command::Window(mut options)) => {
            options.default_runner(sibling_runner());
            if options.state.is_none() {
                options.state = user_state();
            }
            // A double-click on an Atlas file: its project's Studio is a process of its own. When
            // it does not start, the Hub's window says why.
            if let Some(file) = options.open.clone() {
                match atlas_studio::child::open(&file, &options) {
                    Ok(()) => return ExitCode::SUCCESS,
                    Err(error) => options.refused = Some(std::rc::Rc::new(error)),
                }
            }
            // Before the first window: the taskbar groups and pins by this id (WID-1). A
            // refusal leaves the system's own grouping by executable; nothing else changes. A
            // development build's id ends in `.Dev`; each window then gets its taskbar menu's
            // name, icon and command when it is made (WID-3, `shell::mark_window`).
            let mode = atlas_studio::shell::Mode::of(options.project.as_deref());
            let id = atlas_studio::shell::app_id(mode, atlas_studio::shell::RELEASE);
            let _ = atlas_platform_glue::set_app_id(&id);
            // While a window is open the uninstaller refuses to run (beta-installer section 6
            // step 1); the lock goes with the process. Without a state folder nothing is held.
            let shows = options
                .project
                .as_deref()
                .map_or_else(|| "Atlas Hub".to_owned(), |p| p.display().to_string());
            let _running = options
                .state
                .as_deref()
                .and_then(|state| atlas_install::RunningLock::hold(state, &shows).ok());
            // The Hub that ran while an update replaced it is removed by the new one, and a Studio
            // puts back a Hub an update took away and did not replace (section 7.5), off the
            // window's thread; when it cannot be, the next update or start tries again.
            std::thread::spawn(|| {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = atlas_install::remove_old_hub(&exe);
                    let _ = atlas_install::put_back_hub(&exe);
                }
            });
            match atlas_studio::window::run(&options, system_text()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(message) => fail(&message),
            }
        }
        #[cfg(not(feature = "window"))]
        Ok(Command::Window(_)) => fail("this build has no window; use --screenshot"),
    }
}
