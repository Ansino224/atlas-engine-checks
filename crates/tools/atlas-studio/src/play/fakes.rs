//! The fake run process the play and shell tests share: what it saw, what it will do, and the
//! gates that make a start or a question to the runner take as long as a test wants.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_runtime::camera::CameraAt;

use super::process::{accept, Answer};
use super::view::{Frame, FrameSource, ViewAddress};
use super::{Exit, Launcher, Play, PlayMode, RunChild, GRACE};
use crate::task::Cancel;

/// What the fake process saw and what it will do.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of a test double"
)]
#[derive(Debug, Default)]
pub(crate) struct Fake {
    pub launched: Vec<PathBuf>,
    pub sent: Vec<String>,
    pub closed: bool,
    pub killed: bool,
    pub pending: Vec<String>,
    pub exit: Option<Exit>,
    pub alive: usize,
    pub fail: bool,
    /// The fake ends with code 0 when its input is closed (a runner that honours stop).
    pub stops_on_close: bool,
    /// What the runner answers to `--version`; `None` is a runner of this Studio.
    pub answer: Option<Answer>,
    /// How many times the runner was asked.
    pub checks: usize,
    /// The mode of each launch made through `launch_as` or `launch_view`.
    pub modes: Vec<PlayMode>,
    /// The frames the fake view gives out; a take gives the newest and drops the rest.
    pub frames: Vec<Frame>,
    /// The rate the fake view reads.
    pub fps: Option<u32>,
    /// The sizes the Studio asked the fake view for.
    pub sizes: Vec<(u32, u32)>,
    /// The input the Studio sent the fake view.
    pub inputs: Vec<atlas_runtime::ViewInput>,
    /// The view addresses runs were launched with.
    pub views: Vec<String>,
    /// The fake view cannot open (a refused listener).
    pub view_fails: bool,
    /// The camera each launch through `launch_as` or `launch_view` started at (Play from here).
    pub starts: Vec<Option<CameraAt>>,
    /// A start of the process takes as long as this is shut.
    pub start_gate: Gate,
    /// The question to the runner takes as long as this is shut.
    pub check_gate: Gate,
    /// The threads that started a process or asked the runner.
    pub threads: Vec<std::thread::ThreadId>,
}

/// How long a gate waits before it calls the test hung: a guard against a hang only, never a
/// speed claim.
pub(crate) const HANG: Duration = Duration::from_mins(5);

/// Something slow a test lets go on when it wants.
#[derive(Clone, Debug, Default)]
pub(crate) struct Gate(Arc<(AtomicBool, AtomicBool)>);

impl Gate {
    /// What passes waits from now on.
    pub(crate) fn shut(&self) {
        self.0 .0.store(true, Ordering::SeqCst);
        self.0 .1.store(false, Ordering::SeqCst);
    }
    /// What waits goes on.
    pub(crate) fn open(&self) {
        self.0 .0.store(false, Ordering::SeqCst);
    }
    /// Something waits, or waited, at the gate since it was shut.
    pub(crate) fn reached(&self) -> bool {
        self.0 .1.load(Ordering::SeqCst)
    }
    /// Waits while the gate is shut.
    pub(crate) fn pass(&self) {
        self.pass_until(&Cancel::default());
    }
    /// Waits while the gate is shut, until `cancel`: whether it was opened.
    pub(crate) fn pass_until(&self, cancel: &Cancel) -> bool {
        let deadline = Instant::now() + HANG;
        self.0 .1.store(true, Ordering::SeqCst);
        while self.0 .0.load(Ordering::SeqCst) {
            if cancel.cancelled() {
                return false;
            }
            assert!(Instant::now() < deadline, "the gate was never opened");
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }
}

/// The fake Game view: the frames the test pushes into [`Fake::frames`].
pub(crate) struct FakeView(pub Shared);

impl FrameSource for FakeView {
    fn take(&mut self) -> Option<Frame> {
        std::mem::take(&mut self.0.borrow_mut().frames).pop()
    }
    fn resize(&mut self, size: (u32, u32)) {
        self.0.borrow_mut().sizes.push(size);
    }
    fn input(&mut self, input: atlas_runtime::ViewInput) {
        self.0.borrow_mut().inputs.push(input);
    }
    fn fps(&self) -> Option<u32> {
        self.0.borrow().fps
    }
    fn wake_with(&mut self, _wake: crate::wake::Wake) {}
}

/// What the test and the fake, which starts runs on another thread, both hold.
#[derive(Clone, Debug, Default)]
pub(crate) struct Shared(Arc<RwLock<Fake>>);

impl Shared {
    pub(crate) fn borrow(&self) -> RwLockReadGuard<'_, Fake> {
        self.0.read().unwrap()
    }
    pub(crate) fn borrow_mut(&self) -> RwLockWriteGuard<'_, Fake> {
        self.0.write().unwrap()
    }
}

pub(crate) struct FakeLauncher(pub Shared);
/// A run and whether its end was seen.
struct FakeChild(Shared, bool);

impl FakeLauncher {
    /// A run that is there already.
    pub(crate) fn child(&self) -> Box<dyn RunChild> {
        self.0.borrow_mut().alive += 1;
        Box::new(FakeChild(self.0.clone(), false))
    }
}

impl Launcher for FakeLauncher {
    fn launch(&mut self, folder: &Path) -> Result<Box<dyn RunChild>> {
        let gate = self.0.borrow().start_gate.clone();
        gate.pass();
        let mut f = self.0.borrow_mut();
        f.threads.push(std::thread::current().id());
        if f.fail {
            return Err(atlas_core::err!(
                atlas_cli::errors::RUN_START,
                reason = "fake refused"
            ));
        }
        f.launched.push(folder.to_path_buf());
        f.alive += 1;
        f.closed = false;
        f.killed = false;
        f.exit = None;
        Ok(Box::new(FakeChild(self.0.clone(), false)))
    }

    fn launch_as(
        &mut self,
        folder: &Path,
        mode: PlayMode,
        camera: Option<&CameraAt>,
    ) -> Result<Box<dyn RunChild>> {
        {
            let mut f = self.0.borrow_mut();
            f.modes.push(mode);
            f.starts.push(camera.copied());
        }
        self.launch(folder)
    }

    fn open_view(&mut self) -> Result<(Box<dyn FrameSource>, ViewAddress)> {
        if self.0.borrow().view_fails {
            return Err(atlas_core::AtlasError::Io(
                std::io::ErrorKind::AddrInUse.into(),
            ));
        }
        let address = ViewAddress::new("127.0.0.1:4000", "ab".repeat(16));
        Ok((Box::new(FakeView(self.0.clone())), address))
    }

    fn launch_view(
        &mut self,
        folder: &Path,
        view: &ViewAddress,
        camera: Option<&CameraAt>,
    ) -> Result<Box<dyn RunChild>> {
        {
            let mut f = self.0.borrow_mut();
            f.modes.push(PlayMode::Game);
            f.starts.push(camera.copied());
            f.views.push(view.addr.clone());
        }
        self.launch(folder)
    }

    fn check(&mut self, cancel: &Cancel) -> Result<()> {
        let gate = self.0.borrow().check_gate.clone();
        if !gate.pass_until(cancel) {
            return accept(Path::new("fake-atlas"), &Answer::Silent).map(|_| ());
        }
        let mut f = self.0.borrow_mut();
        f.checks += 1;
        f.threads.push(std::thread::current().id());
        match &f.answer {
            Some(answer) => accept(Path::new("fake-atlas"), answer).map(|_| ()),
            None => Ok(()),
        }
    }
}

impl RunChild for FakeChild {
    fn send(&mut self, line: &str) -> bool {
        self.0.borrow_mut().sent.push(line.to_owned());
        true
    }
    fn close_input(&mut self) {
        let mut f = self.0.borrow_mut();
        f.closed = true;
        if f.stops_on_close {
            f.exit = Some(Exit::Code(0));
        }
    }
    fn lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.0.borrow_mut().pending)
    }
    fn exit(&mut self) -> Option<Exit> {
        let mut f = self.0.borrow_mut();
        let exit = f.exit;
        if exit.is_some() && !std::mem::replace(&mut self.1, true) {
            f.alive -= 1;
        }
        exit
    }
    fn kill(&mut self) {
        let mut f = self.0.borrow_mut();
        f.killed = true;
        f.exit = Some(Exit::Killed);
    }
}

impl Drop for FakeChild {
    /// A run never outlives its controller.
    fn drop(&mut self) {
        if !self.1 {
            let mut f = self.0.borrow_mut();
            f.alive -= 1;
            f.killed = true;
        }
    }
}

pub(crate) fn fake() -> (Play, Shared) {
    let shared = Shared::default();
    let mut play = Play::new(GRACE);
    play.set_launcher(Box::new(FakeLauncher(shared.clone())));
    (play, shared)
}
