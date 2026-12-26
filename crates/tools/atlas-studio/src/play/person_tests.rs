//! M6, the clause "from Studio Play": a person presses Play on `samples/third-person`, clicks the
//! Game panel and holds keys, and the character walks and jumps. Everything between the window's
//! events and the run's tick is the real path (the shell, the copy, the loopback view, the run's
//! view loop, the input map, the scripts, the controller); the run is on a thread of this process
//! instead of a child, so the test can read where the character is, and its frames are not drawn (the
//! GPU pass has its own tests), so it runs on a machine with no adapter.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_platform::{ButtonState, InputState, Key as PKey, MouseButton, PlatformEvent};
use atlas_runtime::camera::CameraAt;
use atlas_runtime::{
    run_view, Control, Controls, FrameRenderer, ProjectSource, TcpFrameChannel, View, ViewOptions,
    ViewPresenter, ViewSource, ViewTarget,
};

use super::copy_tests::sample;
use super::view::{FrameSource, LoopbackView, ViewAddress};
use super::{Exit, Launcher, PlayState, RunChild};
use crate::session::{Session, ThemeChoice};
use crate::shell::Studio;
use crate::strings::Lang;
use crate::studio_support::{components, key, options, SHIFT};

/// How long a test waits for the run before it calls it hung: a guard against a hang only,
/// never a speed claim (three agents' builds stretched short guards past, 2026-12-06).
const HANG: Duration = Duration::from_mins(5);

/// Where the character and the platform it starts on were after the last drawn frame.
type Place = Arc<Mutex<Option<[[f64; 3]; 2]>>>;

/// The run's source, which tells where the character is after each frame.
struct Probe(ProjectSource, String, Place);

impl ViewSource for Probe {
    fn next_view(&mut self, dt: Duration, input: &InputState) -> Result<Option<View>> {
        let view = self.0.next_view(dt, input)?;
        let places = self.0.run_mut().places()?;
        let of = |id: &str| places.iter().find(|(p, _)| p == id).map(|(_, at)| *at);
        let both = of(&self.1).zip(of("ent_platform1"));
        *self.2.lock().unwrap() = both.map(|(walker, platform)| [walker, platform]);
        Ok(view)
    }

    fn quit_at(&self) -> Option<u64> {
        self.0.quit_at()
    }
}

/// Frames of one colour.
struct Plain;

impl FrameRenderer for Plain {
    fn render(&mut self, _view: &View, (w, h): (u32, u32)) -> Result<Vec<u8>> {
        Ok(vec![90; w as usize * h as usize * 4])
    }
}

/// Runs the copy on a thread, as `atlas run --control --view` does in its process.
struct InProcess(String, Place);

struct Child {
    stop: Arc<AtomicBool>,
    lines: Arc<Mutex<Vec<String>>>,
    thread: Option<JoinHandle<Result<()>>>,
}

impl Launcher for InProcess {
    fn launch(&mut self, _folder: &Path) -> Result<Box<dyn RunChild>> {
        unreachable!("the test plays in the Game panel")
    }

    fn check(&mut self, _cancel: &crate::task::Cancel) -> Result<()> {
        Ok(())
    }

    fn open_view(&mut self) -> Result<(Box<dyn FrameSource>, ViewAddress)> {
        let (view, address) = LoopbackView::open()?;
        Ok((Box::new(view), address))
    }

    fn launch_view(
        &mut self,
        folder: &Path,
        view: &ViewAddress,
        _camera: Option<&CameraAt>,
    ) -> Result<Box<dyn RunChild>> {
        let target = ViewTarget::parse(&view.addr, &view.token)?;
        let (stop, lines) = (Arc::default(), Arc::default());
        let (folder, place) = (folder.to_path_buf(), Arc::clone(&self.1));
        let walker = self.0.clone();
        let (stopped, out): (Arc<AtomicBool>, Arc<Mutex<Vec<String>>>) =
            (Arc::clone(&stop), Arc::clone(&lines));
        let thread = std::thread::spawn(move || {
            let channel = TcpFrameChannel::connect(&target)?;
            let run = atlas_cli::run::load(&folder, |_| {})?;
            out.lock().unwrap().push(run.started_line());
            let source = Probe(ProjectSource::new(run)?, walker, place);
            let presenter = ViewPresenter::new(Plain, Box::new(channel));
            let view = ViewOptions {
                max_frames: None,
                fps: Some(60.0),
            };
            let mut poll = || stopped.load(Ordering::Relaxed).then_some(Control::Stop);
            let mut line = |l| out.lock().unwrap().push(l);
            let controls = Controls {
                poll: &mut poll,
                out: &mut line,
                errors: None,
            };
            run_view(source, presenter, view, Some(controls)).map(|_| ())
        });
        Ok(Box::new(Child {
            stop,
            lines,
            thread: Some(thread),
        }))
    }
}

impl RunChild for Child {
    fn send(&mut self, _line: &str) -> bool {
        true
    }
    fn close_input(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    fn lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines.lock().unwrap())
    }
    fn exit(&mut self) -> Option<Exit> {
        if !self.thread.as_ref()?.is_finished() {
            return None;
        }
        let ended = self.thread.take()?.join().expect("the run's thread ends");
        ended.expect("the run ends with no error");
        Some(Exit::Code(0))
    }
    fn kill(&mut self) {
        self.close_input();
    }
}

/// A Studio with the sample open, and the frames of a screen.
struct Person {
    s: Session<Studio>,
    place: Place,
}

impl Person {
    /// Frames with `events` first, until `done` gives a value; fails after a minute.
    fn until<T>(
        &mut self,
        what: &str,
        events: &[PlatformEvent],
        mut done: impl FnMut(&Self) -> Option<T>,
    ) -> T {
        let deadline = Instant::now() + HANG;
        self.s.frame(events, Duration::from_millis(4));
        loop {
            if let Some(v) = done(self) {
                return v;
            }
            assert!(
                Instant::now() < deadline,
                "never: {what}; {:?}, {:?}",
                self.s.app().shared().play.state(),
                self.place
            );
            std::thread::sleep(Duration::from_millis(4));
            self.s.frame(&[], Duration::from_millis(4));
        }
    }

    fn at(&self) -> [[f64; 3]; 2] {
        let place = *self.place.lock().unwrap();
        place.expect("the character is in the run")
    }

    /// How far the character has walked along -z since `from`: over the platform while it carries
    /// the character, over the ground otherwise (the smaller of the two).
    fn walked(&self, from: [[f64; 3]; 2]) -> f64 {
        let [walker, platform] = self.at();
        let ground = from[0][2] - walker[2];
        let carried = (from[0][2] - from[1][2]) - (walker[2] - platform[2]);
        if ground.abs() < carried.abs() {
            ground
        } else {
            carried
        }
    }

    fn tick(&self) -> u64 {
        let frame = self.s.app().shared().play.game().frame();
        frame.map_or(0, |f| f.tick)
    }

    /// Frames until a jump ends. A busy machine releases W late, so it may come down on the moving
    /// platform or on the block ahead: a landing is a height that rests for ten ticks under the
    /// highest seen, wherever it is.
    fn lands(&mut self, up: &[PlatformEvent]) {
        let mut rest = (self.tick(), self.height());
        let mut peak = self.height();
        self.until("it lands", up, |p| {
            peak = peak.max(p.height());
            if (p.height() - rest.1).abs() > 1e-3 {
                rest = (p.tick(), p.height());
            }
            let down = p.height() < peak - 0.1;
            (down && p.tick() > rest.0 + 10).then_some(())
        });
    }

    fn height(&self) -> f64 {
        self.at()[0][1]
    }
}

#[test]
fn play_from_the_studio_moves_and_jumps_the_character() {
    let dir = sample("play-person");
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_components(components());
    s.app_mut().open(dir.path()).unwrap();
    // The entity of the scene with the controller.
    let scene = s.app().shared().project.as_ref().and_then(|p| p.scene());
    let mut rows = scene.unwrap().entities().iter();
    let controlled = |f: &(String, atlas_reflect::Value)| f.0 == "CharacterController";
    let walker = rows.find(|e| e.fields.iter().any(controlled)).unwrap();
    let walker = walker.id.clone();
    let place = Place::default();
    s.app_mut()
        .set_launcher(Box::new(InProcess(walker, Arc::clone(&place))));
    // As in the window: the copy is made off the interface's thread.
    s.app_mut().shared_mut().play.set_background(true);
    s.settle();
    let mut p = Person { s, place };
    // Play, and the first frame of the run in the Game panel.
    let press = [key(PKey::F(5), true), key(PKey::F(5), false)];
    let rect = p.until("a frame in the Game panel", &press, |p| {
        let running = p.s.app().shared().play.state() == PlayState::Running;
        let picture = p.s.app().game_picture(p.s.host().tree());
        picture.filter(|_| running).map(|(rect, _)| rect)
    });
    let tick = Person::tick;
    let before = tick(&p);
    p.until("the ticks go on", &[], |p| {
        (tick(p) > before + 30).then_some(())
    });
    let start = p.at();
    // Nothing held: the keys before a click are the Studio's, and the character stands.
    p.s.frame(&[key(PKey::Char('W'), true)], Duration::from_millis(4));
    let now = tick(&p);
    p.until("half a second", &[], |p| (tick(p) > now + 30).then_some(()));
    let ground = p.height();
    assert!(p.walked(start).abs() < 0.05, "{start:?} {:?}", p.at());
    p.s.frame(&[key(PKey::Char('W'), false)], Duration::from_millis(4));
    // A click on the picture, then W: the character walks away from the camera (-z).
    let click = |state| PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    };
    let events = [
        PlatformEvent::MouseMove {
            x: f64::from(rect.x + rect.w / 2),
            y: f64::from(rect.y + rect.h / 2),
        },
        click(ButtonState::Pressed),
        click(ButtonState::Released),
    ];
    p.until("the game has the input", &events, |p| {
        p.s.app().game_has_input().then_some(())
    });
    let stands = p.at();
    let hold = [key(PKey::Char('W'), true)];
    p.until("W walks a metre", &hold, |p| {
        (p.walked(stands) > 1.0).then_some(())
    });
    // Released, it stands again.
    let release = [key(PKey::Char('W'), false)];
    let now = tick(&p);
    p.until("a second", &release, |p| (tick(p) > now + 60).then_some(()));
    let (a, now) = (p.at(), tick(&p));
    p.until("half a second", &[], |p| (tick(p) > now + 30).then_some(()));
    assert!(p.walked(a).abs() < 0.05, "{a:?} {:?}", p.at());
    // Space: it rises, and lands.
    let low = p.height();
    let jump = [key(PKey::Space, true)];
    p.until("Space jumps", &jump, |p| {
        (p.height() > low + 0.5).then_some(())
    });
    let up = [key(PKey::Space, false)];
    p.lands(&up);
    assert!(
        low <= ground + 0.05,
        "on the platform or the ground below it"
    );
    // The input comes back and Stop ends the run.
    p.until(
        "the Studio has the input",
        &[key(SHIFT, true), key(PKey::F(1), true)],
        |p| (!p.s.app().game_has_input()).then_some(()),
    );
    let stop = [
        key(PKey::F(1), false),
        key(PKey::F(5), true),
        key(PKey::F(5), false),
        key(SHIFT, false),
    ];
    p.until("stopped", &stop, |p| {
        (p.s.app().shared().play.state() == PlayState::Stopped).then_some(())
    });
}
