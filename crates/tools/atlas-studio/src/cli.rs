//! The command line: options, usage errors (exit 2 with a fix line) and the screenshot command,
//! which builds the same session as the window and never creates one.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use atlas_ui_text::TextBridge;

use crate::open::Show;
use crate::profile::ProfileOptions;
use crate::session::{Session, SessionOptions, ThemeChoice};
use crate::shell::Studio;
use crate::strings::Lang;

/// The text of `--help`.
pub const HELP: &str = "atlas-studio: the Atlas Studio shell

usage:
  atlas-studio [options]                      open the window
  atlas-studio --open <file>                  open the project that holds an Atlas file, at the file
  atlas-studio --screenshot <out.png> [options]   write the Studio as a PNG, no window
  atlas-studio --profile [options]            print where the frame time goes, no window
  atlas-studio --gate-a [--keep DIR] [--runner PATH] [--update]   the Gate A chain, no window
  atlas-studio --gate-b [--keep DIR] [--runner PATH] [--update]   the Gate B chain, no window
  atlas-studio --setup <file> [--root DIR] [--yes]   install Atlas from a setup, payload or release
  atlas-studio --uninstall [--root DIR] [--yes]      uninstall Atlas (settings stay unless ticked)

options:
  --project DIR     open this project folder (without it: the start screen)
  --scene PATH      window only, with --project: open this scene of it (a project path)
  --select PATH     window only, with --project: select this file of it in Files
  --state DIR       the person's state folder with the recent projects (default for the window:
                    the user's local state folder; --screenshot without it shows no start screen)
  --size WxH        drawable size in physical pixels (default 1280x720 for a screenshot)
  --scale S         physical pixels per logical pixel (default 1; the window uses its own)
  --ui-scale P      the interface scale in percent, 100 to 200, on top of the screen's (default 100)
  --lang en|es      interface language (default en)
  --theme dark|light  theme (default dark)
  --script \"...\"    interaction script, for example \"move 100 40; down left; up left\"
                    statements: move X Y, down|up BUTTON, wheel DX DY, key [mod+]KEY, text T,
                    wait MS, cancel; coordinates are logical pixels; the window also takes
                    lose-device and lose-surface (as a driver reset or a display change)
  --stats           window only: print frame times to standard error on exit
  --hidden          window only: never show the window and never take the focus
  --paced           with --stats: keep the vertical sync and the rests of a person's window
  --seconds N       window only: exit N seconds after the script ended; --stats averages count
                    those only (its spread line counts the script too)
  --frames N        window: exit after N frames; --profile: frames measured per case (default 120)
  --runner PATH     the atlas executable Play and the gates run (default for the window,
                    --screenshot and --gate-b: the one next to this one; build both with `cargo studio`)
  --gate-a          run the Gate A chain with no window: new project, import, edit through MCP,
                    check, build, run headless, save, reopen, screenshot; one line per stage
  --gate-b          run the Gate B chain with no window over a copy of samples/third-person: check,
                    every scenario, a script and a texture reloaded in Play, a runtime error in
                    the console, the exported game, times and memory; one line per stage
  --keep DIR        --gate-a, --gate-b: build the project in DIR (new) and keep it
  --update          --gate-a, --gate-b: rewrite the expected hashes and the golden picture
  --root DIR        --setup and --uninstall: the install folder (default
                    %LOCALAPPDATA%\\Atlas Engine, or the install this program belongs to);
                    --lang, --theme, --scale, --hidden, --frames and --screenshot work with both
  --yes             --setup and --uninstall: no window
  --help            this text

keys: F5 play, Shift+F5 stop, Ctrl+K command palette (alias Ctrl+Shift+P), Ctrl+O open, Ctrl+S save, Ctrl+Z undo, Ctrl+Y redo,
F2 rename, Delete delete, Ctrl+D duplicate, Ctrl+Shift+N create, Ctrl+T theme, Ctrl+L language.
--profile without --project measures the demo panel; with it, the Studio over that project.
"; // fixed: the documented output of --help

/// A command line that cannot be used: what is wrong and how to fix it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Usage {
    /// What is wrong.
    pub message: String,
    /// How to fix it.
    pub fix: String,
}

impl Usage {
    fn new(message: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            fix: fix.into(),
        }
    }

    /// The two lines to print: `error: ...` and `  fix: ...`.
    #[must_use]
    pub fn lines(&self) -> [String; 2] {
        [
            format!("error: {}", self.message),
            format!("  fix: {}", self.fix),
        ]
    }
}

/// The screenshot command.
#[derive(Clone, Debug)]
pub struct ScreenshotOptions {
    /// Where to write the PNG.
    pub path: PathBuf,
    /// The session.
    pub session: SessionOptions,
    /// The interaction script to run before the picture.
    pub script: Option<String>,
    /// The project folder to open.
    pub project: Option<PathBuf>,
    /// The `atlas` executable Play runs (`--runner`; the binary defaults to the one next to it).
    pub runner: Option<PathBuf>,
    /// The person's state folder (`--state`): the recent projects of the start screen.
    pub state: Option<PathBuf>,
}

/// The window command.
#[derive(Clone, Debug)]
pub struct WindowOptions {
    /// The session (the window decides its own scale and size unless given).
    pub session: SessionOptions,
    /// The size to request for the window, if given.
    pub size: Option<(u32, u32)>,
    /// The scale to force instead of the window's own, if given.
    pub scale: Option<f64>,
    /// The interface scale on top of the screen's (`--ui-scale`, 1.0 to 2.0).
    pub ui_scale: f64,
    /// A script injected frame by frame.
    pub script: Option<String>,
    /// Print frame times on exit.
    pub stats: bool,
    /// A window that is never shown.
    pub hidden: bool,
    /// Keep the vertical sync and the rests while measuring (`--paced`).
    pub paced: bool,
    /// Exit this long after the script ended, and measure only that time (`--seconds`).
    pub seconds: Option<u64>,
    /// Exit after this many frames.
    pub frames: Option<u64>,
    /// The project folder to open.
    pub project: Option<PathBuf>,
    /// The `atlas` executable Play runs (`--runner`; the binary defaults to the one next to it).
    pub runner: Option<PathBuf>,
    /// The person's state folder (`--state`; the binary defaults to the user's own): the
    /// recent projects of the start screen.
    pub state: Option<PathBuf>,
    /// The file to open in its project's own Studio (`--open`).
    pub open: Option<PathBuf>,
    /// What the project shows first (`--scene`, `--select`).
    pub show: Show,
    /// Why the file of `--open` did not open: the Hub's window says it.
    pub refused: Option<Rc<atlas_core::AtlasError>>,
}

impl WindowOptions {
    /// The runner Play uses when none was given: `beside`, the one next to this program. The Hub
    /// runs nothing and names none, so each project's Studio uses the one of its own release.
    pub fn default_runner(&mut self, beside: Option<PathBuf>) {
        if self.runner.is_none() && self.project.is_some() {
            self.runner = beside;
        }
    }
}

/// The options of the Gate A and Gate B commands.
#[derive(Clone, Debug, Default)]
pub struct GateOptions {
    /// Keep the project in this folder instead of a temporary one (it must not exist yet).
    pub keep: Option<PathBuf>,
    /// The `atlas` executable for the run stage; without it the run is in this process.
    pub runner: Option<PathBuf>,
    /// Rewrite the expected hashes and the golden picture instead of comparing.
    pub update: bool,
    /// The cargo program the native stage needs (default `cargo` on the `PATH`; the tests name
    /// a missing one).
    pub cargo: Option<std::ffi::OsString>,
}

/// The setup and uninstall command (INS-7): a window, a picture of it, or (`--yes`) neither.
#[derive(Clone, Debug)]
pub struct SetupOptions {
    /// The uninstall instead of the setup (`--uninstall`).
    pub uninstall: bool,
    /// The setup, payload zip or release folder to install (`--setup`); without it this program's
    /// own payload.
    pub payload: Option<PathBuf>,
    /// The install folder (`--root`).
    pub root: Option<PathBuf>,
    /// Without a window (`--yes`).
    pub yes: bool,
    /// This is the uninstaller's temporary copy, started by that program (`--from-copy`).
    pub from_copy: Option<PathBuf>,
    /// Write the window as a PNG instead of opening it.
    pub screenshot: Option<PathBuf>,
    /// The session (the window's size is its own).
    pub session: SessionOptions,
    /// The scale to force instead of the screen's, if given.
    pub scale: Option<f64>,
    /// A window that is never shown.
    pub hidden: bool,
    /// Exit after this many frames.
    pub frames: Option<u64>,
}

/// What the command line asks for.
#[derive(Clone, Debug)]
pub enum Command {
    /// Install or uninstall Atlas.
    Setup(SetupOptions),
    /// Print the help.
    Help,
    /// Write a PNG.
    Screenshot(ScreenshotOptions),
    /// Print the frame time breakdown, with no window.
    Profile(ProfileOptions),
    /// Open the window.
    Window(WindowOptions),
    /// Run the Gate A chain with no window.
    GateA(GateOptions),
    /// Run the Gate B chain with no window.
    GateB(GateOptions),
}

fn size(text: &str) -> Result<(u32, u32), Usage> {
    let bad = || {
        Usage::new(
            format!("`{text}` is not a size"),
            "write the size as WIDTHxHEIGHT in pixels, for example 1280x720",
        )
    };
    let (w, h) = text.split_once('x').ok_or_else(bad)?;
    let (w, h) = (
        w.parse::<u32>().map_err(|_| bad())?,
        h.parse::<u32>().map_err(|_| bad())?,
    );
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        // fixed: the largest texture every supported adapter accepts
        return Err(bad());
    }
    Ok((w, h))
}

fn scale(text: &str) -> Result<f64, Usage> {
    text.parse::<f64>()
        .ok()
        .filter(|s| s.is_finite() && *s > 0.0 && *s <= 8.0) // fixed: the largest scale factor in use
        .ok_or_else(|| {
            Usage::new(
                format!("`{text}` is not a scale"),
                "use a number above 0, for example 1 or 2",
            )
        })
}

/// The interface scale of `--ui-scale`: a whole percentage from 100 to 200, as a factor.
fn ui_scale(text: &str) -> Result<f64, Usage> {
    text.parse::<u32>()
        .ok()
        .filter(|p| (UI_SCALE_MIN..=UI_SCALE_MAX).contains(p))
        .map(|p| f64::from(p) / 100.0)
        .ok_or_else(|| {
            Usage::new(
                format!("`{text}` is not an interface scale"),
                "use a percentage from 100 to 200, for example 150",
            )
        })
}

/// The smallest and largest interface scale in percent.
/// The Studio's default drawable in logical pixels: the screenshots, the goldens, the Gate A
/// picture, and the size the built-in layout's shares are measured at.
pub const DEFAULT_SIZE: (u32, u32) = (1280, 720); // fixed: the default window of the Studio

const UI_SCALE_MIN: u32 = 100; // fixed: the canvas size
const UI_SCALE_MAX: u32 = 200; // fixed: twice the canvas size, the owner's range

fn lang(text: &str) -> Result<Lang, Usage> {
    Lang::parse(text)
        .ok_or_else(|| Usage::new(format!("`{text}` is not a language"), "use en or es"))
}

fn theme(text: &str) -> Result<ThemeChoice, Usage> {
    match text {
        "dark" => Ok(ThemeChoice::Dark),
        "light" => Ok(ThemeChoice::Light),
        other => Err(Usage::new(
            format!("`{other}` is not a theme"),
            "use dark or light",
        )),
    }
}

/// A whole number of `what` of the command line.
fn count(text: &str, what: &str) -> Result<u64, Usage> {
    text.parse::<u64>().map_err(|_| {
        Usage::new(
            format!("`{text}` is not a {what} count"),
            "use a whole number",
        )
    })
}

/// `--gate-a` or `--gate-b` with its options, or a usage error for its options without one.
fn gate_command(gate: Option<&str>, options: GateOptions) -> Result<Option<Command>, Usage> {
    match gate {
        Some("--gate-b") => return Ok(Some(Command::GateB(options))),
        Some(_) => return Ok(Some(Command::GateA(options))),
        None => {}
    }
    if options.update || options.keep.is_some() {
        return Err(Usage::new(
            "--update and --keep belong to --gate-a and --gate-b",
            "write one of them too, or leave them out",
        ));
    }
    Ok(None)
}

/// The options of [`SetupOptions`] alone, as they are read.
#[derive(Default)]
struct SetupArgs {
    uninstall: bool,
    payload: Option<PathBuf>,
    root: Option<PathBuf>,
    yes: bool,
    from_copy: Option<PathBuf>,
}

impl SetupArgs {
    /// Whether the command line asks for the setup or the uninstaller.
    fn given(&self) -> bool {
        self.uninstall || self.payload.is_some() || self.root.is_some() || self.yes
    }

    /// What cannot be asked together with `options`, the rest of the command line.
    fn check(&self, args: &[String], picture: bool) -> Result<(), Usage> {
        if self.from_copy.is_some() && !self.uninstall {
            return Err(Usage::new(
                "--from-copy belongs to --uninstall",
                "the uninstaller writes it for its own copy; leave it out",
            ));
        }
        if !self.given() {
            return Ok(());
        }
        if self.uninstall && self.payload.is_some() {
            return Err(Usage::new(
                "--setup and --uninstall are two works",
                "write one of them",
            ));
        }
        if self.yes && picture {
            return Err(Usage::new(
                "--yes shows no window to picture",
                "leave out --yes or --screenshot",
            ));
        }
        // What names other work or the Studio's own window.
        let other = [
            "--open",
            "--scene",
            "--select",
            "--project",
            "--state",
            "--size",
            "--ui-scale",
            "--script",
            "--stats",
            "--profile",
            "--paced",
            "--seconds",
            "--gate-a",
            "--gate-b",
            "--update",
            "--keep",
            "--runner",
        ];
        match args.iter().find(|arg| other.contains(&arg.as_str())) {
            Some(arg) => Err(Usage::new(
                format!("{arg} does not go with --setup and --uninstall"),
                "leave it out; run atlas-studio --help",
            )),
            None => Ok(()),
        }
    }
}

/// The options that name a file to show, as they are read.
#[derive(Default)]
struct ShowArgs {
    open: Option<PathBuf>,
    scene: Option<String>,
    select: Option<String>,
}

impl ShowArgs {
    /// What the window shows first, refusing what does not go together; `project` and `window`
    /// say whether a project was given and whether the command is the window.
    fn check(&self, project: bool, window: bool) -> Result<Show, Usage> {
        let show = match (&self.scene, &self.select) {
            (Some(_), Some(_)) => {
                return Err(Usage::new(
                    "--scene and --select are two things to show",
                    "write one of them",
                ))
            }
            (Some(path), None) => Show::Scene(path.clone()),
            (None, Some(path)) => Show::File(path.clone()),
            (None, None) => Show::Last,
        };
        if (self.open.is_some() || show != Show::Last) && !window {
            return Err(Usage::new(
                "--open, --scene and --select open the window",
                "leave out --screenshot, --profile, --gate-a and --gate-b",
            ));
        }
        if self.open.is_some() && (project || show != Show::Last) {
            return Err(Usage::new(
                "--open finds the project of its file",
                "leave out --project, --scene and --select",
            ));
        }
        if let Show::Scene(path) | Show::File(path) = &show {
            if !project {
                return Err(Usage::new(
                    "--scene and --select name a file of a project",
                    "write --project with its folder",
                ));
            }
            atlas_assets::ProjectPath::new(path).map_err(|e| {
                Usage::new(e.to_string(), "write the path from the project's folder")
            })?;
        }
        Ok(show)
    }
}

/// Reads the command line (without the program name).
///
/// # Errors
/// An unknown option, a missing or malformed value, or a stray argument.
#[expect(
    clippy::too_many_lines,
    reason = "one flat match over every option of the command line"
)]
pub fn parse(args: &[String]) -> Result<Command, Usage> {
    let mut session = SessionOptions {
        size: DEFAULT_SIZE,
        scale: 1.0,
        lang: Lang::En,
        theme: ThemeChoice::Dark,
    };
    let (mut shot, mut script, mut stats, mut hidden, mut frames) =
        (None, None, false, false, None);
    let (mut paced, mut seconds) = (false, None);
    let (mut size_given, mut scale_given) = (None, None);
    let mut interface = 1.0;
    let mut profile = false;
    let (mut project, mut state_dir) = (None, None);
    let (mut gate, mut keep, mut runner, mut update) = (None, None, None, false);
    let mut setup = SetupArgs::default();
    let mut file = ShowArgs::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| {
            it.next().cloned().ok_or_else(|| {
                Usage::new(
                    format!("{name} needs a value"),
                    format!("write {name} followed by its value"),
                )
            })
        };
        match arg.as_str() {
            "--help" | "-h" => return Ok(Command::Help),
            "--screenshot" => shot = Some(PathBuf::from(value("--screenshot")?)),
            "--size" => {
                session.size = size(&value("--size")?)?;
                size_given = Some(session.size);
            }
            "--scale" => {
                session.scale = scale(&value("--scale")?)?;
                scale_given = Some(session.scale);
            }
            "--ui-scale" => interface = ui_scale(&value("--ui-scale")?)?,
            "--lang" => session.lang = lang(&value("--lang")?)?,
            "--theme" => session.theme = theme(&value("--theme")?)?,
            "--script" => script = Some(value("--script")?),
            "--project" => project = Some(PathBuf::from(value("--project")?)),
            "--open" => file.open = Some(PathBuf::from(value("--open")?)),
            "--scene" => file.scene = Some(value("--scene")?),
            "--select" => file.select = Some(value("--select")?),
            "--state" => state_dir = Some(PathBuf::from(value("--state")?)),
            "--stats" => stats = true,
            "--profile" => profile = true,
            "--paced" => paced = true,
            "--seconds" => seconds = Some(count(&value("--seconds")?, "seconds")?),
            "--gate-a" | "--gate-b" => {
                if gate.replace(arg.as_str()).is_some_and(|g| g != arg) {
                    return Err(Usage::new(
                        "--gate-a and --gate-b are two chains",
                        "write one of them",
                    ));
                }
            }
            "--update" => update = true,
            "--keep" => keep = Some(PathBuf::from(value("--keep")?)),
            "--runner" => runner = Some(PathBuf::from(value("--runner")?)),
            "--hidden" => hidden = true,
            "--setup" => setup.payload = Some(PathBuf::from(value("--setup")?)),
            "--uninstall" => setup.uninstall = true,
            "--root" => setup.root = Some(PathBuf::from(value("--root")?)),
            "--yes" => setup.yes = true,
            "--from-copy" => setup.from_copy = Some(PathBuf::from(value("--from-copy")?)),
            "--frames" => frames = Some(count(&value("--frames")?, "frame")?),
            other if other.starts_with('-') => {
                return Err(Usage::new(
                    format!("unknown option `{other}`"),
                    "run atlas-studio --help for the options",
                ))
            }
            other => {
                return Err(Usage::new(
                    format!("unexpected argument `{other}`"),
                    "options start with --; run atlas-studio --help",
                ))
            }
        }
    }
    setup.check(args, shot.is_some())?;
    if setup.given() {
        return Ok(Command::Setup(SetupOptions {
            uninstall: setup.uninstall,
            payload: setup.payload,
            root: setup.root,
            yes: setup.yes,
            from_copy: setup.from_copy,
            screenshot: shot,
            session,
            scale: scale_given,
            hidden,
            frames,
        }));
    }
    let first = file.check(
        project.is_some(),
        shot.is_none() && !profile && gate.is_none(),
    )?;
    let options = GateOptions {
        keep,
        runner,
        update,
        cargo: None,
    };
    if let Some(command) = gate_command(gate, options.clone())? {
        return Ok(command);
    }
    let runner = options.runner;
    // A screenshot and a profile have no screen scale: the interface scale multiplies theirs.
    let mut scaled = session;
    scaled.scale *= interface;
    if profile {
        return Ok(Command::Profile(ProfileOptions {
            session: scaled,
            frames: frames.map_or(120, |n| usize::try_from(n).unwrap_or(usize::MAX)), // fixed: enough frames for a stable median
            project,
        }));
    }
    Ok(match shot {
        Some(path) => Command::Screenshot(ScreenshotOptions {
            path,
            session: scaled,
            script,
            project,
            runner,
            state: state_dir,
        }),
        None => Command::Window(WindowOptions {
            session,
            size: size_given,
            scale: scale_given,
            ui_scale: interface,
            script,
            stats,
            paced,
            seconds,
            hidden,
            frames,
            project,
            runner,
            state: state_dir,
            open: file.open,
            show: first,
            refused: None,
        }),
    })
}

/// A Studio session with `project` open, if given, and the recent projects of the person's
/// `state` folder, if given (the start screen when no project is open; an open is recorded), with
/// the person's saved theme, accent and interface scale from the same folder.
///
/// # Errors
/// The project cannot be opened; the message names the coded error.
pub fn studio_session(
    text: TextBridge,
    options: &SessionOptions,
    project: Option<&Path>,
    state: Option<&Path>,
) -> Result<Session<Studio>, String> {
    let project = project.map(|dir| (dir, &Show::Last));
    session_over(text, options, project, state, true)
}

/// The session of the window: [`studio_session`] of its project, at what it shows.
///
/// # Errors
/// As [`studio_session`].
pub fn window_session(
    text: TextBridge,
    options: &WindowOptions,
) -> Result<Session<Studio>, String> {
    let project = options.project.as_deref().map(|dir| (dir, &options.show));
    let state = options.state.as_deref();
    session_over(text, &options.session, project, state, true)
}

/// [`studio_session`]; `writes` false keeps the recent list in memory (a run that only looks).
/// A project under the system temporary folder is a scratch copy the list does not record.
fn session_over(
    text: TextBridge,
    options: &SessionOptions,
    project: Option<(&Path, &Show)>,
    state: Option<&Path>,
    writes: bool,
) -> Result<Session<Studio>, String> {
    let mut session = Session::studio(text, options);
    if let Some(dir) = state {
        let clock = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let app = session.app_mut();
        app.set_clock(clock);
        app.set_scratch_folder(std::env::temp_dir());
        app.set_recent_file(dir.join(crate::start::recent::RECENT_FILE));
        if !writes {
            app.keep_recent_in_memory();
        }
        app.set_prefs_file(dir.join(crate::prefs::PREFS_FILE));
    }
    if let Some((dir, show)) = project {
        session
            .app_mut()
            .open_showing(dir, show)
            .map_err(|e| format!("cannot open {}: {e}", dir.display()))?;
    }
    Ok(session)
}

/// The session of a screenshot: the project and the person's state as given, the script run.
/// It only looks: the person's recent list is read, never written (`hub.md` section 11.3).
///
/// # Errors
/// The project cannot be opened or the script is not valid; the message names the cause.
pub fn screenshot_session(
    options: &ScreenshotOptions,
    text: TextBridge,
) -> Result<Session<Studio>, String> {
    let mut session = session_over(
        text,
        &options.session,
        options.project.as_deref().map(|dir| (dir, &Show::Last)),
        options.state.as_deref(),
        false,
    )?;
    if let Some(exe) = &options.runner {
        session
            .app_mut()
            .set_launcher(Box::new(crate::play::ProcessLauncher::new(exe.clone())));
    }
    session.sync_images();
    session.settle();
    session.settle();
    if let Some(script) = &options.script {
        session.run_script(script).map_err(|e| e.to_string())?;
    }
    Ok(session)
}

/// Builds the Studio session, runs the script and writes the PNG. No window is created.
///
/// # Errors
/// The project cannot be opened, the script is not valid, or the file cannot be written; the
/// message names the cause.
pub fn screenshot(options: &ScreenshotOptions, text: TextBridge) -> Result<(), String> {
    let session = screenshot_session(options, text)?;
    let (surface, problems) = composed_reporting(&session, None)?;
    // The picture still shows each refused item as a marker; the console says why.
    for line in &problems {
        eprintln!("{line}"); // api-style: allow(print) the documented --screenshot console output
    }
    let png = atlas_ui::paint::png::encode_rgba(surface.width, surface.height, &surface.data);
    std::fs::write(&options.path, png)
        .map_err(|e| format!("cannot write {}: {}", options.path.display(), e.kind()))
}

/// The session's surface as a PNG with the 3D view composited over the viewport: drawn on a
/// device with no window, or by `fake` (a function of the size) when given.
///
/// # Errors
/// No graphics adapter, or the 3D pass failed: the coded error and its fix line.
pub fn picture(
    session: &Session<Studio>,
    fake: Option<fn(u32, u32) -> Vec<u8>>,
) -> Result<Vec<u8>, String> {
    let surface = composed(session, fake)?;
    Ok(atlas_ui::paint::png::encode_rgba(
        surface.width,
        surface.height,
        &surface.data,
    ))
}

/// The pixels of [`picture`].
///
/// # Errors
/// As [`picture`].
pub fn composed(
    session: &Session<Studio>,
    fake: Option<fn(u32, u32) -> Vec<u8>>,
) -> Result<atlas_ui::paint::Surface, String> {
    composed_reporting(session, fake).map(|(surface, _)| surface)
}

/// As [`composed`], with one message for each item of the scene the device refused to draw
/// (each is drawn as a marker): the entity, the coded error and its fix line.
///
/// # Errors
/// As [`picture`].
pub fn composed_reporting(
    session: &Session<Studio>,
    fake: Option<fn(u32, u32) -> Vec<u8>>,
) -> Result<(atlas_ui::paint::Surface, Vec<String>), String> {
    use crate::viewport::{composite, render};
    let host = session.host();
    let Some(rect) = session.app().viewport_rect(host.tree()) else {
        // The Game panel in front: the run's last frame under its picture.
        let game = session.app().game_composed(host.surface(), host.tree());
        return Ok((game.unwrap_or_else(|| host.surface().clone()), Vec::new()));
    };
    let size = (
        u32::try_from(rect.w).unwrap_or(0),
        u32::try_from(rect.h).unwrap_or(0),
    );
    let (rgba, problems) = if let Some(f) = fake {
        (f(size.0, size.1), Vec::new())
    } else {
        let gpu = atlas_rhi::Gpu::headless().map_err(|e| render::coded_message(&e))?;
        let (rgba, problems) =
            render::render_offscreen_reporting(&gpu, &session.app().shared().view, size)
                .map_err(|e| render::coded_message(&e))?;
        (rgba, render::problem_lines(&problems))
    };
    let frame = session.app().play_frame();
    let mut surface = composite::ui_image_framed(host.surface(), host.tree(), rect, frame);
    composite::under(&mut surface, rect, &rgba, size.0, size.1);
    Ok((surface, problems))
}
