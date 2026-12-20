//! The Game panel (studio-ux-v2 PT-3): Play opens it beside the viewport and shows the run's
//! frames under the interface, with the play frame, the title-bar chip and the stats bar; Stop
//! gives the scene's tab back; the person's edits during a run go to the edit state; Maximise on play gives
//! the layout back on Stop. Over a fake launcher and a fake view, and one loopback round trip.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use atlas_command::Actor;
use atlas_platform::Key as PKey;
use atlas_ui::commands::{Availability, CommandCatalog, Context};
use atlas_ui::layout::PhysRect;
use atlas_ui::{LocalKey, NodeKind, UiNode};
use atlas_ui_style::ColorRole;

use super::game::{self, STATS};
use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::play::view::{Frame, FrameSource, LatestSlot, LoopbackView};
use crate::play::{PlayMode, PlayState};
use crate::project::{obj, text};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, CTRL, SCENE, SHIFT};
use crate::viewport::composite::fake_view;

/// How long a test waits for the other side before it calls it hung: a guard against a hang only,
/// never a speed claim (three agents' builds stretched short guards past, 2026-12-06).
const HANG: Duration = Duration::from_mins(5);

/// The colour of the fake run's frames: far from the panel, the interface and the play frame.
const RUN: [u8; 4] = [200, 40, 90, 255];

fn rig_with(name: &str, lang: Lang) -> (Rig, FakeState) {
    let mut r = Rig::with(name, SCENE, (1280, 720), lang, ThemeChoice::Dark);
    let fake = FakeState::default();
    r.s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    (r, fake)
}

fn rig(name: &str) -> (Rig, FakeState) {
    rig_with(name, Lang::En)
}

fn state(r: &Rig) -> PlayState {
    r.studio().shared().play.state()
}

fn solid(size: (u32, u32), tick: u64) -> Frame {
    let pixels = RUN.repeat(usize::try_from(size.0 * size.1).unwrap());
    Frame {
        width: size.0,
        height: size.1,
        tick,
        pixels,
        pointer: false,
    }
}

/// Play, the run's first line, and one frame of the size the Studio asked for.
fn play_with_frame(r: &mut Rig, fake: &FakeState) {
    r.key(PKey::F(5), &[]);
    fake.borrow_mut()
        .pending
        .push("atlas run: started fixture scene scenes/main.atl entities 4".into());
    r.settle();
    assert_eq!(state(r), PlayState::Running);
    let size = *fake
        .borrow()
        .sizes
        .last()
        .expect("the Studio asks for a size");
    fake.borrow_mut().frames.push(solid(size, 7));
    r.settle();
}

fn game_rect(r: &Rig) -> PhysRect {
    r.studio()
        .game_rect(r.tree())
        .expect("the Game panel shows")
}

fn px(v: i32) -> u32 {
    u32::try_from(v).unwrap()
}

fn label(r: &Rig, name: &str) -> Option<String> {
    let content = r.panel(game::ID)?;
    let node = r.under(content, &[STATS, name])?;
    r.tree().text(node).map(str::to_owned)
}

#[test]
fn play_opens_game_panel_and_shows_frames() {
    let (mut r, fake) = rig("game-open");
    assert!(!r.studio().panels().is_open(game::ID), "closed until a run");
    assert_eq!(r.studio().shared().play.mode(), PlayMode::Game);
    play_with_frame(&mut r, &fake);
    // The run was launched with the Studio's view, in the Game mode.
    assert_eq!(fake.borrow().modes, [PlayMode::Game]);
    assert_eq!(fake.borrow().views, ["127.0.0.1:4000"]);
    // The Game tab is in front, in the viewport's place.
    assert!(r.studio().panels().is_open(game::ID));
    assert!(r.studio().viewport_rect(r.tree()).is_none());
    let rect = game_rect(&r);
    assert_eq!(
        fake.borrow().sizes.last().copied(),
        Some((px(rect.w), px(rect.h))),
        "the run draws at the panel's size"
    );
    // The frame is under the interface at the panel's picture.
    let shown = crate::cli::composed(&r.s, Some(fake_view)).unwrap();
    let (cx, cy) = (rect.x + rect.w / 2, rect.y + rect.h / 2);
    assert_eq!(shown.pixel(px(cx), px(cy)), RUN);
    // The stats bar and the chip show the run.
    assert_eq!(label(&r, "tick").as_deref(), Some("tick 7"));
    let chip = r.s.node(&[
        "studio",
        crate::chrome::HEADER,
        crate::chrome::RUN_BAR,
        crate::chrome::CHIP,
    ]);
    assert!(chip.is_some(), "the title-bar chip shows while running");
    // Stop closes the run and the tab it opened (SA-8).
    fake.borrow_mut().stops_on_close = true;
    r.key(PKey::F(5), &[SHIFT]);
    r.settle();
    assert_eq!(state(&r), PlayState::Stopped);
    assert!(fake.borrow().closed);
    assert!(!r.studio().panels().is_open(game::ID));
    assert!(r
        .s
        .node(&[
            "studio",
            crate::chrome::HEADER,
            crate::chrome::RUN_BAR,
            crate::chrome::CHIP
        ])
        .is_none());
}

#[test]
fn before_the_first_frame_the_panel_shows_its_background() {
    // Found on the real screenshot: the hole showed through (white) until a frame came.
    let (mut r, fake) = rig("game-empty");
    r.key(PKey::F(5), &[]);
    fake.borrow_mut()
        .pending
        .push("atlas run: started fixture scene scenes/main.atl entities 4".into());
    r.settle();
    let rect = game_rect(&r);
    let (cx, cy) = (px(rect.x + rect.w / 2), px(rect.y + rect.h / 2));
    let shown = crate::cli::composed(&r.s, Some(fake_view)).unwrap();
    assert_eq!(shown.pixel(cx, cy), r.s.host().surface().pixel(cx, cy));
    assert_eq!(shown.pixel(cx, cy)[3], 255);
}

#[test]
fn a_view_that_cannot_open_falls_back_to_the_separate_window() {
    let (mut r, fake) = rig("game-fallback");
    fake.borrow_mut().view_fails = true;
    r.key(PKey::F(5), &[]);
    assert_eq!(state(&r), PlayState::Starting);
    assert_eq!(fake.borrow().modes, [PlayMode::Window]);
    let console: Vec<String> = r
        .studio()
        .shared()
        .diagnostics
        .iter()
        .map(|d| d.code.clone())
        .collect();
    assert!(
        console.iter().any(|c| c == "ATL-STUDIO-0009"),
        "{console:?}"
    );
    assert!(!r.studio().panels().is_open(game::ID));
}

#[test]
fn menus_draw_over_the_game_frame() {
    let (mut r, fake) = rig("game-menu");
    play_with_frame(&mut r, &fake);
    let title = r.s.node(&["studio", "header", "menubar", "run"]).unwrap();
    r.click_node(title, &[]);
    let rect = game_rect(&r);
    let menu = shown_popup(&r, "run_menu");
    let both = overlap(rect, menu).expect("the Run menu crosses the Game picture");
    let ui = r.s.host().surface();
    let shown = crate::cli::composed(&r.s, Some(fake_view)).unwrap();
    for y in both.y..both.y + both.h {
        for x in both.x..both.x + both.w {
            let mine = ui.pixel(px(x), px(y));
            if mine[3] == 255 {
                assert_eq!(shown.pixel(px(x), px(y)), mine, "{x} {y}");
            } else {
                // Only a rounded corner of the menu lets the frame through.
                let corner =
                    crate::polish_tests::in_corner(menu, x, y, crate::polish_tests::CORNER);
                assert!(corner, "a hole in the menu at {x} {y}");
            }
        }
    }
    // Outside the menu the frame shows.
    let (x, y) = (rect.x + rect.w - 8, rect.y + rect.h - 40);
    assert_eq!(shown.pixel(px(x), px(y)), RUN);
}

#[test]
fn latest_frame_wins_when_behind() {
    let slot = LatestSlot::default();
    for tick in 1..=3 {
        slot.put(solid((2, 2), tick), Instant::now());
    }
    assert_eq!(slot.take().map(|f| f.tick), Some(3));
    assert!(slot.take().is_none(), "the older frames were dropped");
}

/// A slot read at a time the test moves.
struct Timed(LatestSlot, Clock);

/// The time the test moves.
#[derive(Clone)]
struct Clock(Arc<Mutex<Instant>>);

impl Clock {
    fn get(&self) -> Instant {
        *self.0.lock().unwrap()
    }
    fn set(&self, at: Instant) {
        *self.0.lock().unwrap() = at;
    }
}

impl FrameSource for Timed {
    fn take(&mut self) -> Option<Frame> {
        self.0.take()
    }
    fn resize(&mut self, _size: (u32, u32)) {}
    fn input(&mut self, _input: atlas_runtime::ViewInput) {}
    fn fps(&self) -> Option<u32> {
        self.0.fps(self.1.get())
    }
    fn wake_with(&mut self, _wake: crate::wake::Wake) {}
}

/// SA-15: a script moves the interface's clock in jumps (a screenshot showed `2 fps, 500.0 ms`),
/// and an interface that takes one frame of many still shows the run's rate.
#[test]
fn fps_counts_real_frames_not_interface_time() {
    let start = Instant::now();
    let now = Clock(Arc::new(Mutex::new(start)));
    let slot = LatestSlot::default();
    let mut play = crate::play::Play::default();
    play.game_mut()
        .attach(Box::new(Timed(slot.clone(), now.clone())));
    slot.put(solid((2, 2), 1), start);
    for _ in 0..4 {
        play.pump_view(Duration::from_millis(500));
        assert_eq!(
            play.game().fps(),
            None,
            "two frames of interface time, one real frame"
        );
    }
    // Sixty frames a second, of which the interface takes one in four.
    for n in 1..=90_u32 {
        let at = start + Duration::from_secs(1) * n / 60;
        now.set(at);
        slot.put(solid((2, 2), u64::from(n)), at);
        if n % 4 == 0 {
            let changed = play.pump_view(Duration::from_millis(500));
            assert_eq!(changed, n == 60, "{n}");
        }
        assert_eq!(play.game().fps(), (n >= 60).then_some(60), "{n}");
    }
    // Half the rate reads half; a run whose frames stop reads none.
    let half = now.get();
    for n in 1..=90_u32 {
        let at = half + Duration::from_secs(1) * n / 30;
        now.set(at);
        slot.put(solid((2, 2), 1), at);
    }
    play.pump_view(Duration::ZERO);
    assert_eq!(play.game().fps(), Some(30));
    now.set(now.get() + Duration::from_millis(1_999));
    play.pump_view(Duration::ZERO);
    assert_eq!(play.game().fps(), Some(30));
    now.set(now.get() + Duration::from_millis(1));
    play.pump_view(Duration::ZERO);
    assert_eq!(play.game().fps(), Some(0));
    // The panel: nothing before a reading, however the interface's clock jumps.
    let (mut r, fake) = rig("game-fps");
    play_with_frame(&mut r, &fake);
    for _ in 0..4 {
        r.s.frame(&[], Duration::from_millis(500));
    }
    assert_eq!((label(&r, "fps"), label(&r, "ms")), (None, None));
    fake.borrow_mut().fps = Some(50);
    r.settle();
    assert_eq!(label(&r, "fps").as_deref(), Some("50 fps"));
    assert_eq!(label(&r, "ms").as_deref(), Some("20.0 ms"));
}

/// Owner bug (2026-12-06): the fps and ms badges grew and shrank with their digits, so the stats
/// bar moved at every reading. Each keeps one width from 1 to 9999 frames a second, and the tick
/// badge after them keeps its place.
#[test]
fn the_rate_badges_keep_their_width_whatever_the_digits() {
    let (mut r, fake) = rig("game-badges");
    play_with_frame(&mut r, &fake);
    let rects = |r: &Rig| -> Vec<(f32, f32)> {
        let content = r.panel(game::ID).unwrap();
        ["fps", "ms", "tick"]
            .iter()
            .map(|name| {
                let node = r.under(content, &[STATS, name]).unwrap();
                let rect = r.tree().layout_rect(node).unwrap();
                (rect.x, rect.w)
            })
            .collect()
    };
    fake.borrow_mut().fps = Some(9);
    r.settle();
    assert_eq!(label(&r, "fps").as_deref(), Some("9 fps"));
    let nine = rects(&r);
    for fps in [144, 60, 1, 9999] {
        fake.borrow_mut().fps = Some(fps);
        r.settle();
        assert_eq!(rects(&r), nine, "{fps} fps against 9");
    }
    assert_eq!(label(&r, "ms").as_deref(), Some("0.1 ms"));
}

#[test]
fn loopback_view_receives_frames_and_sends_its_size() {
    use atlas_runtime::{FrameChannel, FrameHeader, TcpFrameChannel, ViewMessage, ViewTarget};
    let (mut view, address) = LoopbackView::open().unwrap();
    view.resize((64, 32));
    let target = ViewTarget::parse(&address.addr, &address.token).unwrap();
    let mut channel = TcpFrameChannel::connect(&target).unwrap();
    let deadline = Instant::now() + HANG;
    let mut asked = None;
    let mut shown = None;
    let mut tick = 0;
    while (asked.is_none() || shown.is_none()) && Instant::now() < deadline {
        if let Some(ViewMessage::Size(w, h)) = channel.poll() {
            asked = Some((w, h));
        }
        tick += 1;
        let header = FrameHeader {
            width: 4,
            height: 2,
            tick,
            pointer: false,
        };
        channel.send(header, RUN.repeat(8)).unwrap();
        if let Some(frame) = view.take() {
            shown = Some(frame);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(asked, Some((64, 32)));
    let frame = shown.expect("a frame arrives");
    assert_eq!((frame.width, frame.height), (4, 2));
    assert_eq!(frame.pixels, RUN.repeat(8));
    // A run that shows another token is refused and sends nothing.
    let (_other, address) = LoopbackView::open().unwrap();
    let wrong = ViewTarget::parse(&address.addr, &"cd".repeat(16)).unwrap();
    assert!(TcpFrameChannel::connect(&wrong).is_err());
}

#[test]
fn play_frame_shows_while_running_and_dashed_while_paused() {
    let (mut r, fake) = rig("game-frame");
    let frame_colour = {
        let c = r.studio().theme().theme().color(ColorRole::PlayFrame);
        [c.r, c.g, c.b, 255]
    };
    assert!(r.studio().play_frame().is_none(), "stopped: no frame");
    play_with_frame(&mut r, &fake);
    let top_edge = |r: &Rig| {
        let rect = game_rect(r);
        let shown = crate::cli::composed(&r.s, Some(fake_view)).unwrap();
        (rect.x..rect.x + rect.w)
            .filter(|x| shown.pixel(px(*x), px(rect.y)) == frame_colour)
            .count() as f64
            / f64::from(rect.w)
    };
    assert!(
        (top_edge(&r) - 1.0).abs() < f64::EPSILON,
        "running: a solid frame"
    );
    r.s.app_mut().play_control(crate::play::PlayEvent::Pause);
    r.settle();
    let dashed = top_edge(&r);
    assert!(dashed > 0.4 && dashed < 0.8, "paused: dashed, {dashed}");
    assert_eq!(label(&r, "tick").as_deref(), Some("tick 7"));
    fake.borrow_mut().stops_on_close = true;
    r.key(PKey::F(5), &[SHIFT]);
    r.settle();
    assert!(r.studio().play_frame().is_none());
    assert!(
        r.studio().game_rect(r.tree()).is_none(),
        "stopped: the scene's tab is back"
    );
    let scene = r.studio().viewport_rect(r.tree()).expect("the scene");
    let shown = crate::cli::composed(&r.s, Some(fake_view)).unwrap();
    let framed =
        (scene.x..scene.x + scene.w).any(|x| shown.pixel(px(x), px(scene.y)) == frame_colour);
    assert!(!framed, "stopped: no frame");
}

#[test]
fn edits_during_play_reach_the_edit_state() {
    let (mut r, fake) = rig("game-edit");
    play_with_frame(&mut r, &fake);
    let copy = r.dir.path().join(".atlas/play/scenes/main.atl");
    let run_copy = std::fs::read_to_string(&copy).unwrap();
    let mut ctx = Context::new();
    ctx.set_bool(crate::commands::PROJECT_OPEN, true);
    ctx.set_str(crate::commands::PLAY_STATE, state(&r).key());
    // Delete acts on the selection: with an entity selected, the run does not disable it.
    ctx.set_bool(crate::commands::SELECTION_ANY, true);
    assert_eq!(
        r.studio()
            .catalog_for_tests()
            .availability("scene.entity.delete", &ctx),
        Availability::Enabled,
        "edits stay enabled in the menus"
    );
    r.s.app_mut()
        .shared_mut()
        .run(
            "scene.entity.rename",
            obj(&[("id", text("ent_gamma")), ("name", text("Gamma2"))]),
        )
        .unwrap();
    r.settle();
    assert_eq!(r.names(), ["World", "Alpha", "Beta", "Gamma2"]);
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(
        r.names(),
        ["World", "Alpha", "Beta", "Gamma"],
        "undo works too"
    );
    let agent = Actor::agent("helper").unwrap();
    {
        let p = r.s.app_mut().shared_mut().project.as_mut().unwrap();
        p.grant_edit(&agent);
        p.run_as(
            &agent,
            "scene.entity.rename",
            obj(&[("id", text("ent_gamma")), ("name", text("Delta"))]),
        )
        .unwrap();
    }
    r.settle();
    assert_eq!(r.names(), ["World", "Alpha", "Beta", "Delta"]);
    assert_eq!(state(&r), PlayState::Running, "the run goes on");
    assert_eq!(
        std::fs::read_to_string(&copy).unwrap(),
        run_copy,
        "nothing reaches the running copy"
    );
}

#[test]
fn maximise_on_play_restores_the_layout() {
    // The layout after a plain Play and Stop: the Game tab beside the viewport.
    let (mut plain, fake) = rig("game-plain");
    play_with_frame(&mut plain, &fake);
    fake.borrow_mut().stops_on_close = true;
    plain.key(PKey::F(5), &[SHIFT]);
    plain.settle();
    let kept = plain.studio().panels().layout_text();

    let (mut r, fake) = rig("game-max");
    r.s.app_mut().set_play_maximise(Some(true));
    assert!(
        crate::play::load_maximise(r.dir.path()),
        "saved per project"
    );
    play_with_frame(&mut r, &fake);
    assert_eq!(r.studio().panels().dock().panels(), [game::ID]);
    assert!(game_rect(&r).w > 1200, "the Game panel fills the dock");
    fake.borrow_mut().stops_on_close = true;
    r.key(PKey::F(5), &[SHIFT]);
    r.settle();
    assert_eq!(state(&r), PlayState::Stopped);
    assert_eq!(r.studio().panels().layout_text(), kept);
}

#[test]
fn run_bar_restart_uses_the_restart_icon() {
    // ICN-3 (L-studio-41): while a run is live the run bar has Restart, drawn with its own
    // arrow, not the rotate tool's; a stopped run has none.
    let (mut r, fake) = rig("icn3-restart");
    let restart = |r: &Rig| {
        r.s.node(&[
            "studio",
            crate::chrome::HEADER,
            crate::chrome::RUN_BAR,
            "restart",
        ])
    };
    assert!(restart(&r).is_none(), "nothing to restart");
    play_with_frame(&mut r, &fake);
    let button = restart(&r).expect("Restart in the run bar");
    let icon = r.under(button, &["icon"]).expect("an icon");
    assert_eq!(r.tree().text(icon), Some("restart"));
    // It runs the Restart command: the live run is stopped first.
    r.click_node(button, &[]);
    r.settle();
    assert_ne!(
        state(&r),
        PlayState::Running,
        "the live run is stopped first"
    );
}

#[test]
fn the_game_panel_matches_its_goldens() {
    use crate::tests::golden;
    let (mut r, fake) = rig_with("game-golden-en", Lang::En);
    play_with_frame(&mut r, &fake);
    golden(
        "studio_game_running_en_dark",
        &crate::cli::picture(&r.s, Some(fake_view)).unwrap(),
    );
    let (mut r, fake) = rig_with("game-golden-es", Lang::Es);
    play_with_frame(&mut r, &fake);
    r.s.app_mut().play_control(crate::play::PlayEvent::Pause);
    r.settle();
    golden(
        "studio_game_paused_es_dark",
        &crate::cli::picture(&r.s, Some(fake_view)).unwrap(),
    );
}

/// The rectangle of the shown popup `name`.
fn shown_popup(r: &Rig, name: &str) -> PhysRect {
    let tree = r.tree();
    let mut stack: Vec<UiNode> = tree.root().into_iter().collect();
    while let Some(n) = stack.pop() {
        if tree.kind(n) == Some(NodeKind::Popup)
            && tree.local_key(n) == Some(LocalKey::named(name))
            && tree.is_visible(n) == Some(true)
        {
            return tree.physical_rect(n).unwrap();
        }
        stack.extend(tree.children(n));
    }
    panic!("no shown popup {name}")
}

fn overlap(a: PhysRect, b: PhysRect) -> Option<PhysRect> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    (x1 > x0 && y1 > y0).then_some(PhysRect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    })
}
