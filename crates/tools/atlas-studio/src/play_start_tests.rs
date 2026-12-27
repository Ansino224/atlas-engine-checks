//! Play from here, restart and the time scale in the Studio shell (studio-ux-v2 PT-5), over a
//! fake run process: the editor camera reaches the launcher, a restart is a stop and a play in
//! the run's own mode, and the time scale is a control line to the live run and the next ones.

use atlas_platform::Key as PKey;
use atlas_ui::commands::{Availability, CommandCatalog, Context};

use crate::commands::{PLAY_HERE, PLAY_RESTART, PLAY_SCALE, PLAY_STATE};
use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::play::{Exit, PlayMode, PlayState};
use crate::studio_support::{Rig, CTRL, SHIFT};

fn rig(name: &str) -> (Rig, FakeState) {
    let mut r = Rig::new(name);
    let fake = FakeState::default();
    r.s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    (r, fake)
}

fn state(r: &Rig) -> PlayState {
    r.studio().shared().play.state()
}

/// The run says it started.
fn started(r: &mut Rig, fake: &FakeState) {
    assert_eq!(state(r), PlayState::Starting);
    fake.borrow_mut()
        .pending
        .push("atlas run: started fixture scene scenes/main.atl entities 4".into());
    r.settle();
    assert_eq!(state(r), PlayState::Running);
}

fn available(r: &Rig, id: &str) -> bool {
    let mut ctx = Context::new();
    ctx.set_bool(crate::commands::PROJECT_OPEN, true);
    ctx.set_str(PLAY_STATE, state(r).key());
    r.studio().catalog_for_tests().availability(id, &ctx) == Availability::Enabled
}

#[test]
fn play_from_here_places_the_camera() {
    let (mut r, fake) = rig("play-here");
    assert!(available(&r, PLAY_HERE) && !available(&r, PLAY_RESTART));
    let camera = *r.studio().shared().view.camera();
    r.s.app_mut().play_from_here();
    started(&mut r, &fake);
    let at = fake.borrow().starts[0].expect("the editor camera");
    assert!((at.eye - camera.eye()).length() < 1e-12, "{at:?}");
    assert_eq!(at.target, camera.target);
    assert!(!available(&r, PLAY_HERE), "not while a run is live");
    // Play after it starts from the scene again.
    fake.borrow_mut().exit = Some(Exit::Code(0));
    r.settle();
    r.key(PKey::F(5), &[]);
    assert_eq!(fake.borrow().starts.len(), 2);
    assert_eq!(fake.borrow().starts[1], None);
}

#[test]
fn the_camera_reaches_the_runner_as_camera_at() {
    use atlas_math::Vec3;
    let at = atlas_runtime::camera::CameraAt::new(Vec3::new(1.0, 2.5, -3.0), Vec3::ZERO).unwrap();
    let words: Vec<String> = crate::play::camera_args(&at)
        .iter()
        .map(|w| w.to_string_lossy().into_owned())
        .collect();
    assert_eq!(words, ["--camera-at", "1,2.5,-3", "0,0,0"]);
    // The real launcher's whole command line, in a window and in the Game panel.
    let line = |view: Option<&crate::play::ViewAddress>, mode| -> Vec<String> {
        crate::play::process::launch_args(std::path::Path::new("copy"), mode, view, Some(&at))
            .iter()
            .map(|w| w.to_string_lossy().into_owned())
            .collect()
    };
    assert_eq!(
        line(None, PlayMode::Window),
        [
            "run",
            "copy",
            "--window",
            "--control",
            "--camera-at",
            "1,2.5,-3",
            "0,0,0"
        ]
    );
    let view = crate::play::ViewAddress::new("127.0.0.1:4000", "ab".repeat(16));
    let game = line(Some(&view), PlayMode::Game);
    assert_eq!(game[..3], ["run", "copy", "--control"]);
    assert_eq!(game[3..5], ["--view", "127.0.0.1:4000"]);
    assert_eq!(game[7..], ["--camera-at", "1,2.5,-3", "0,0,0"]);
}

#[test]
fn the_time_scales_read_as_numbers() {
    let labels: Vec<String> = crate::play::TIME_SCALES
        .iter()
        .map(|&s| crate::chrome::scale_label(s))
        .collect();
    assert_eq!(labels, ["0.25x", "0.5x", "1x", "2x", "4x"]);
    assert_eq!(crate::chrome::scale_label(10), "0.1x");
    assert_eq!(crate::chrome::scale_label(150), "1.5x");
}

#[test]
fn restart_is_stop_then_play_with_the_same_mode() {
    let (mut r, fake) = rig("play-restart");
    r.s.app_mut().set_play_mode(Some(PlayMode::Window));
    r.s.app_mut().play_from_here();
    started(&mut r, &fake);
    assert!(available(&r, PLAY_RESTART));
    // The mode chosen during the run is for the next Play, not for the restart.
    r.s.app_mut().set_play_mode(Some(PlayMode::Headless));
    r.key(PKey::F(5), &[CTRL, SHIFT]);
    assert!(fake.borrow().closed, "the run was asked to stop first");
    r.settle();
    assert_eq!(
        fake.borrow().launched.len(),
        1,
        "no second run before the first ends"
    );
    assert_eq!(state(&r), PlayState::Stopping);
    fake.borrow_mut().exit = Some(Exit::Code(0));
    r.settle();
    started(&mut r, &fake);
    let f = fake.borrow();
    assert_eq!(f.launched.len(), 2);
    assert_eq!(f.modes, [PlayMode::Window, PlayMode::Window]);
    assert_eq!(f.starts[0], f.starts[1], "from the same place");
    assert!(f.starts[1].is_some());
    drop(f);
    // A restart with no live run is Play in the next run's mode.
    fake.borrow_mut().exit = Some(Exit::Code(0));
    r.settle();
    assert_eq!(state(&r), PlayState::Stopped);
    r.s.app_mut().play_restart();
    assert_eq!(state(&r), PlayState::Starting);
    assert_eq!(fake.borrow().modes.last(), Some(&PlayMode::Headless));
}

#[test]
fn time_scale_is_a_line_to_the_run_and_stays_for_the_next() {
    let (mut r, fake) = rig("play-scale");
    assert_eq!(r.studio().shared().play.scale(), 100);
    assert!(available(&r, PLAY_SCALE));
    r.s.app_mut().set_play_scale(200);
    assert!(fake.borrow().sent.is_empty(), "no run to tell");
    r.key(PKey::F(5), &[]);
    assert_eq!(
        fake.borrow().sent,
        ["scale 200"],
        "a new run starts at the scale"
    );
    started(&mut r, &fake);
    r.s.app_mut().set_play_scale(25);
    r.s.app_mut().set_play_scale(25);
    r.s.app_mut().set_play_scale(0);
    r.s.app_mut().set_play_scale(1000);
    assert_eq!(fake.borrow().sent, ["scale 200", "scale 25"]);
    assert_eq!(r.studio().shared().play.scale(), 25);
    r.s.app_mut().set_play_scale(100);
    assert_eq!(
        fake.borrow().sent.last().map(String::as_str),
        Some("scale 100")
    );
    // At 1x a new run is told nothing.
    fake.borrow_mut().exit = Some(Exit::Code(0));
    r.settle();
    fake.borrow_mut().sent.clear();
    r.key(PKey::F(5), &[]);
    assert!(fake.borrow().sent.is_empty());
}
