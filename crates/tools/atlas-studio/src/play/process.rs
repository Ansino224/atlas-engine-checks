//! The run process behind a trait: [`Launcher`] starts a run on a project folder and gives a
//! [`RunChild`]; [`ProcessLauncher`] is the real one (`atlas run <folder> --control` in a child
//! process, never the Studio's own), the tests use a fake. Reading the child never blocks: two
//! threads read its output and error lines into a channel.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use atlas_cli::errors::{RUN_PROTOCOL, RUN_START};
use atlas_core::{err, Result};
use atlas_runtime::camera::CameraAt;

use super::state::Exit;
use super::view::{FrameSource, LoopbackView, ViewAddress};
use super::PlayMode;

/// The arguments of `atlas` for a run of `folder` shown as `mode`: always `run <folder>
/// --control` (the Studio's control lines), with `--window` for the run's own window; a Game
/// panel run adds [`view_args`].
#[must_use]
pub fn run_args(folder: &Path, mode: PlayMode) -> Vec<std::ffi::OsString> {
    let mut args = vec!["run".into(), folder.into()];
    if mode == PlayMode::Window {
        args.push("--window".into());
    }
    args.push("--control".into());
    args
}

/// The arguments that send a run's frames to the Studio's view at `view`:
/// `--view <address> --view-token <hex>` (run protocol 3).
#[must_use]
pub fn view_args(view: &ViewAddress) -> Vec<std::ffi::OsString> {
    vec![
        "--view".into(),
        view.addr.as_str().into(),
        "--view-token".into(),
        view.token.as_str().into(),
    ]
}

/// The arguments of *Play from here* (run protocol 4): `--camera-at <eye> <target>`, the
/// scene's first camera placed at the editor camera.
#[must_use]
pub fn camera_args(at: &CameraAt) -> Vec<std::ffi::OsString> {
    let [eye, target] = at.args();
    vec!["--camera-at".into(), eye.into(), target.into()]
}

/// Every argument of `atlas` for a run [`ProcessLauncher`] starts: [`run_args`], then
/// [`view_args`] for a Game panel run, then [`camera_args`] for *Play from here*.
#[must_use]
pub fn launch_args(
    folder: &Path,
    mode: PlayMode,
    view: Option<&ViewAddress>,
    camera: Option<&CameraAt>,
) -> Vec<std::ffi::OsString> {
    let mut args = run_args(folder, mode);
    args.extend(view.map(view_args).unwrap_or_default());
    args.extend(camera.map(camera_args).unwrap_or_default());
    args
}

/// A run process seen from the Studio.
pub trait RunChild: Send {
    /// Writes one control line (`pause`, `resume`, `step`); `false` when the input is closed.
    fn send(&mut self, line: &str) -> bool;
    /// Closes the input: the runner stops at the end of its input.
    fn close_input(&mut self);
    /// The lines the run printed since the last call (output and errors, in arrival order).
    fn lines(&mut self) -> Vec<String>;
    /// How it ended, once it has; every line it printed is in [`RunChild::lines`] by then.
    fn exit(&mut self) -> Option<Exit>;
    /// Ends the process now.
    fn kill(&mut self);
}

/// Starts runs, on the thread of a launch in the window.
pub trait Launcher: Send {
    /// Starts a run of the project copy in `folder`.
    ///
    /// # Errors
    /// `ATL-RUN-0001` when the process cannot start.
    fn launch(&mut self, folder: &Path) -> Result<Box<dyn RunChild>>;

    /// Starts a run of the project copy in `folder` shown as `mode`, with the scene's first
    /// camera at `camera` when given (*Play from here*). The default is [`Launcher::launch`]: a
    /// launcher with one way to run.
    ///
    /// # Errors
    /// As [`Launcher::launch`].
    fn launch_as(
        &mut self,
        folder: &Path,
        mode: PlayMode,
        camera: Option<&CameraAt>,
    ) -> Result<Box<dyn RunChild>> {
        let _ = (mode, camera);
        self.launch(folder)
    }

    /// Asks the runner whether it can run projects for this Studio: when it is set and before
    /// every run.
    ///
    /// # Errors
    /// `ATL-RUN-0005` when the runner is missing, does not answer, or speaks an older run
    /// protocol.
    fn check(&mut self) -> Result<()> {
        Ok(())
    }

    /// Opens the Studio's view a run in [`PlayMode::Game`] sends its frames to: a loopback
    /// listener with a random token.
    ///
    /// # Errors
    /// The listener cannot be opened.
    fn open_view(&mut self) -> Result<(Box<dyn FrameSource>, ViewAddress)> {
        let (view, address) = LoopbackView::open()?;
        Ok((Box::new(view), address))
    }

    /// Starts a run of the project copy in `folder` that sends its frames to `view`, with the
    /// scene's first camera at `camera` when given. The default is [`Launcher::launch_as`] in
    /// [`PlayMode::Game`].
    ///
    /// # Errors
    /// As [`Launcher::launch`].
    fn launch_view(
        &mut self,
        folder: &Path,
        view: &ViewAddress,
        camera: Option<&CameraAt>,
    ) -> Result<Box<dyn RunChild>> {
        let _ = view;
        self.launch_as(folder, PlayMode::Game, camera)
    }
}

/// How long a runner may take to answer `--version`. Only a runner that hangs waits this long;
/// a good one answers as soon as its process ends.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(1); // fixed: a cold start under a virus scan stays well inside it

/// What a runner answered to `atlas --version`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Its first line of output (the exit code is not read: an older runner refuses the
    /// option with an error and no line).
    Line(String),
    /// The executable is not there.
    Missing,
    /// It printed nothing within the timeout.
    Silent,
    /// It could not be started: the system's reason.
    Failed(String),
}

/// Whether `answer` comes from a runner that can run projects for this Studio: its run protocol
/// when it is at least [`atlas_cli::RUN_PROTOCOL`].
///
/// # Errors
/// `ATL-RUN-0005` naming `exe` and why.
pub fn accept(exe: &Path, answer: &Answer) -> Result<u32> {
    let refuse = |reason: String| err!(RUN_PROTOCOL, exe = exe.display(), reason = reason);
    let line = match answer {
        Answer::Line(line) => line,
        Answer::Missing => return Err(refuse("the file does not exist".to_owned())),
        Answer::Silent => {
            return Err(refuse(format!(
                "it did not answer `--version` within {} ms",
                PROBE_TIMEOUT.as_millis()
            )))
        }
        Answer::Failed(why) => return Err(refuse(format!("it cannot start: {why}"))),
    };
    let Some(protocol) = atlas_cli::run_protocol_of(line) else {
        return Err(refuse(
            "it does not print a run protocol for `--version` (a build older than this Studio)"
                .to_owned(),
        ));
    };
    if protocol < atlas_cli::RUN_PROTOCOL {
        return Err(refuse(format!(
            "it speaks run protocol {protocol} and this Studio needs {}",
            atlas_cli::RUN_PROTOCOL
        )));
    }
    Ok(protocol)
}

/// Runs `exe --version` and reads its first line, waiting at most `timeout`; a runner that does
/// not answer in time is killed.
#[must_use]
pub fn probe(exe: &Path, timeout: Duration) -> Answer {
    if !exe.is_file() {
        return Answer::Missing;
    }
    let mut child = match crate::child::command(exe)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => return Answer::Failed(e.kind().to_string()),
    };
    let (send, receive) = mpsc::channel();
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut line = String::new();
            let read = BufReader::new(out).read_line(&mut line).unwrap_or(0);
            let _ = send.send((read > 0).then(|| line.trim_end().to_owned()));
        });
    }
    let answer = match receive.recv_timeout(timeout) {
        Ok(Some(line)) => Answer::Line(line),
        Ok(None) => Answer::Line(String::new()),
        Err(_) => Answer::Silent,
    };
    if matches!(child.try_wait(), Ok(None)) {
        let _ = child.kill();
    }
    let _ = child.wait();
    answer
}

/// The real launcher: the `atlas` executable given at construction, run with [`run_args`]
/// (`atlas run <folder> [--window] --control`; [`Launcher::launch`] is the headless run).
#[derive(Clone, Debug)]
pub struct ProcessLauncher {
    exe: PathBuf,
    /// How the runner is asked its version ([`probe`]; a test's answers in tests).
    probe: fn(&Path, Duration) -> Answer,
    /// The runner's file (length and time) when it last answered well: the same file is not
    /// asked again, so a Play does not wait for a process that answers it.
    accepted: Option<Stamp>,
}

/// The length and modification time of a file.
type Stamp = (u64, std::time::SystemTime);

fn stamp(exe: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(exe).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

impl ProcessLauncher {
    /// A launcher of this `atlas` executable.
    #[must_use]
    pub fn new(exe: PathBuf) -> Self {
        Self {
            exe,
            probe,
            accepted: None,
        }
    }

    /// A launcher whose runner is asked its version by `probe` instead of a process.
    #[cfg(test)]
    pub(crate) fn with_probe(exe: PathBuf, probe: fn(&Path, Duration) -> Answer) -> Self {
        Self {
            exe,
            probe,
            accepted: None,
        }
    }

    /// The executable.
    #[must_use]
    pub fn exe(&self) -> &Path {
        &self.exe
    }
}

/// How long the end of a run waits for its last lines: a process it started may hold its output
/// open after it.
const LAST_LINES: Duration = Duration::from_millis(500); // fixed: far above reading what a pipe holds
/// How long closing waits for a killed run to be gone.
const KILL_WAIT: Duration = Duration::from_secs(2); // fixed: a killed process ends at once; one held by a driver is not waited for
/// One look at a killed run.
const KILL_STEP: Duration = Duration::from_millis(5); // fixed: closing feels instant

struct ProcessChild {
    child: Child,
    /// The control lines to write; `None` once the input is closed.
    input: Option<mpsc::Sender<String>>,
    lines: Receiver<String>,
    readers: Vec<JoinHandle<()>>,
    /// When the process was first seen to have ended.
    ended: Option<Instant>,
}

/// Writes the control lines on a thread of its own, so a run that reads none never holds the
/// interface; its end closes the input.
fn writer(mut input: ChildStdin) -> mpsc::Sender<String> {
    let (send, lines) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in lines {
            if writeln!(input, "{line}")
                .and_then(|()| input.flush())
                .is_err()
            {
                return;
            }
        }
    });
    send
}

fn reader<R: std::io::Read + Send + 'static>(
    source: R,
    send: mpsc::Sender<String>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        for line in BufReader::new(source).lines() {
            let Ok(line) = line else { break };
            if send.send(line).is_err() {
                break;
            }
        }
    })
}

impl Launcher for ProcessLauncher {
    fn launch(&mut self, folder: &Path) -> Result<Box<dyn RunChild>> {
        self.launch_as(folder, PlayMode::Headless, None)
    }

    fn launch_as(
        &mut self,
        folder: &Path,
        mode: PlayMode,
        camera: Option<&CameraAt>,
    ) -> Result<Box<dyn RunChild>> {
        self.spawn(launch_args(folder, mode, None, camera))
    }

    fn launch_view(
        &mut self,
        folder: &Path,
        view: &ViewAddress,
        camera: Option<&CameraAt>,
    ) -> Result<Box<dyn RunChild>> {
        self.spawn(launch_args(folder, PlayMode::Game, Some(view), camera))
    }

    fn check(&mut self) -> Result<()> {
        // A replaced runner has another length or time: it is asked again.
        let now = stamp(&self.exe);
        if now.is_some() && now == self.accepted {
            return Ok(());
        }
        let answer = accept(&self.exe, &(self.probe)(&self.exe, PROBE_TIMEOUT)).map(|_| ());
        self.accepted = now.filter(|_| answer.is_ok());
        answer
    }
}

impl ProcessLauncher {
    fn spawn(&self, args: Vec<std::ffi::OsString>) -> Result<Box<dyn RunChild>> {
        let mut command = crate::child::command(&self.exe);
        command.args(args);
        start(command)
    }
}

/// Starts `command` as a run: its input is the control lines, its output and errors are read by
/// two threads.
pub(super) fn start(mut command: Command) -> Result<Box<dyn RunChild>> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            let exe = Path::new(command.get_program());
            err!(
                RUN_START,
                reason = format!("{}: {}", exe.display(), e.kind())
            )
        })?;
    let (send, lines) = mpsc::channel();
    let mut readers = Vec::new();
    if let Some(out) = child.stdout.take() {
        readers.push(reader(out, send.clone()));
    }
    if let Some(out) = child.stderr.take() {
        readers.push(reader(out, send));
    }
    let input = child.stdin.take().map(writer);
    Ok(Box::new(ProcessChild {
        child,
        input,
        lines,
        readers,
        ended: None,
    }))
}

impl RunChild for ProcessChild {
    fn send(&mut self, line: &str) -> bool {
        let input = self.input.as_ref();
        input.is_some_and(|i| i.send(line.to_owned()).is_ok())
    }

    fn close_input(&mut self) {
        self.input = None;
    }

    fn lines(&mut self) -> Vec<String> {
        self.lines.try_iter().collect()
    }

    fn exit(&mut self) -> Option<Exit> {
        let status = self.child.try_wait().ok().flatten()?;
        // The process is gone: its pipes end, so the readers finish with every line sent, unless
        // a process it started holds them open (they end with it then).
        let ended = *self.ended.get_or_insert_with(Instant::now);
        let reading = self.readers.iter().any(|r| !r.is_finished());
        if reading && ended.elapsed() < LAST_LINES {
            return None;
        }
        Some(status.code().map_or(Exit::Killed, Exit::Code))
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
    }
}

impl Drop for ProcessChild {
    fn drop(&mut self) {
        // A run never outlives its controller.
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let deadline = Instant::now() + KILL_WAIT;
            while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < deadline {
                std::thread::sleep(KILL_STEP);
            }
        }
    }
}
