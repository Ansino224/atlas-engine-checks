//! Tests of the windowless parts: events, coalescing, input state, pacing and the frame driver.

use std::time::Duration;

use crate::{
    ButtonState, Capabilities, Clock, EventQueue, Flow, FrameDriver, FramePacer, InputState, Key,
    MouseButton, PlatformEvent,
};

fn key(key: Key, state: ButtonState) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state,
        repeat: false,
    }
}

fn mouse_move(x: f64, y: f64) -> PlatformEvent {
    PlatformEvent::MouseMove { x, y }
}

fn click(state: ButtonState) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    }
}

// ---- coalescing -------------------------------------------------------------------------

#[test]
fn consecutive_mouse_moves_collapse_to_the_last_position() {
    let mut queue = EventQueue::default();
    queue.push(mouse_move(1.0, 1.0));
    queue.push(mouse_move(2.0, 3.0));
    assert_eq!(queue.take(), vec![mouse_move(2.0, 3.0)]);
}

#[test]
fn a_move_before_a_click_stays_before_the_click() {
    let mut queue = EventQueue::default();
    queue.push(mouse_move(1.0, 1.0));
    queue.push(click(ButtonState::Pressed));
    queue.push(mouse_move(5.0, 5.0));
    queue.push(mouse_move(6.0, 6.0));
    assert_eq!(
        queue.take(),
        vec![
            mouse_move(1.0, 1.0),
            click(ButtonState::Pressed),
            mouse_move(6.0, 6.0)
        ]
    );
}

#[test]
fn raw_deltas_and_scrolls_add_up() {
    let mut queue = EventQueue::default();
    queue.push(PlatformEvent::MouseDelta { dx: 1.0, dy: 2.0 });
    queue.push(PlatformEvent::MouseDelta { dx: 3.0, dy: -1.0 });
    queue.push(PlatformEvent::Scroll { dx: 0.0, dy: 1.0 });
    queue.push(PlatformEvent::Scroll { dx: 0.0, dy: 2.0 });
    assert_eq!(
        queue.take(),
        vec![
            PlatformEvent::MouseDelta { dx: 4.0, dy: 1.0 },
            PlatformEvent::Scroll { dx: 0.0, dy: 3.0 }
        ]
    );
}

#[test]
fn discrete_events_are_never_dropped_or_merged() {
    let mut queue = EventQueue::default();
    let events = vec![
        key(Key::Char('A'), ButtonState::Pressed),
        PlatformEvent::Text("a".into()),
        PlatformEvent::Text("b".into()),
        key(Key::Char('A'), ButtonState::Pressed),
        key(Key::Char('A'), ButtonState::Released),
    ];
    for event in events.clone() {
        queue.push(event);
    }
    assert_eq!(queue.take(), events);
    assert!(queue.take().is_empty(), "take drains the queue");
}

// ---- input state ------------------------------------------------------------------------

#[test]
fn a_key_is_down_after_press_and_just_pressed_only_for_one_frame() {
    let mut input = InputState::default();
    input.begin_frame();
    input.apply(&key(Key::Space, ButtonState::Pressed));
    assert!(input.key_down(Key::Space) && input.key_just_pressed(Key::Space));
    input.begin_frame();
    assert!(input.key_down(Key::Space) && !input.key_just_pressed(Key::Space));
    input.apply(&key(Key::Space, ButtonState::Released));
    assert!(!input.key_down(Key::Space) && input.key_just_released(Key::Space));
    input.begin_frame();
    assert!(!input.key_just_released(Key::Space));
}

#[test]
fn active_keys_are_the_held_ones_and_the_taps_of_the_frame() {
    let sorted = |input: &InputState| {
        let mut keys: Vec<String> = input.active_keys().map(|k| format!("{k:?}")).collect();
        keys.sort();
        keys
    };
    let mut input = InputState::default();
    assert!(sorted(&input).is_empty());
    input.apply(&key(Key::Char('W'), ButtonState::Pressed));
    // A tap inside one frame counts, as the action map reads it.
    input.apply(&key(Key::Space, ButtonState::Pressed));
    input.apply(&key(Key::Space, ButtonState::Released));
    assert_eq!(sorted(&input), ["Char('W')", "Space"]);
    input.begin_frame();
    assert_eq!(sorted(&input), ["Char('W')"]);
    input.apply(&key(Key::Char('W'), ButtonState::Released));
    assert!(sorted(&input).is_empty(), "a release is not active");
}

#[test]
fn key_repeat_is_not_a_new_press() {
    let mut input = InputState::default();
    input.apply(&key(Key::Char('W'), ButtonState::Pressed));
    input.begin_frame();
    input.apply(&PlatformEvent::Key {
        key: Key::Char('W'),
        state: ButtonState::Pressed,
        repeat: true,
    });
    assert!(input.key_down(Key::Char('W')) && !input.key_just_pressed(Key::Char('W')));
}

#[test]
fn losing_focus_releases_everything_that_was_held() {
    let mut input = InputState::default();
    input.apply(&key(Key::Char('W'), ButtonState::Pressed));
    input.apply(&click(ButtonState::Pressed));
    input.begin_frame();
    input.apply(&PlatformEvent::FocusLost);
    assert!(!input.key_down(Key::Char('W')) && input.key_just_released(Key::Char('W')));
    assert!(!input.mouse_down(MouseButton::Left) && input.mouse_just_released(MouseButton::Left));
}

#[test]
fn mouse_position_persists_while_deltas_and_scroll_reset_each_frame() {
    let mut input = InputState::default();
    input.apply(&mouse_move(10.0, 20.0));
    input.apply(&PlatformEvent::MouseDelta { dx: 2.0, dy: 3.0 });
    input.apply(&PlatformEvent::Scroll { dx: 0.0, dy: 1.0 });
    assert_eq!(input.mouse_position(), (10.0, 20.0));
    assert_eq!(input.mouse_delta(), (2.0, 3.0));
    assert_eq!(input.scroll(), (0.0, 1.0));
    input.begin_frame();
    assert_eq!(input.mouse_position(), (10.0, 20.0));
    assert_eq!(input.mouse_delta(), (0.0, 0.0));
    assert_eq!(input.scroll(), (0.0, 0.0));
}

#[test]
fn a_state_seen_from_a_point_moves_the_pointer_alone() {
    let mut input = InputState::default();
    input.apply(&mouse_move(10.0, 20.0));
    input.apply(&PlatformEvent::MouseDelta { dx: 2.0, dy: 3.0 });
    input.apply(&PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state: ButtonState::Pressed,
    });
    let seen = input.seen_from(4.0, 25.0);
    assert_eq!(seen.mouse_position(), (6.0, -5.0));
    assert_eq!(seen.mouse_delta(), (2.0, 3.0));
    assert!(seen.mouse_just_pressed(MouseButton::Left));
    assert_eq!(input.mouse_position(), (10.0, 20.0));
}

#[test]
fn typed_text_is_collected_per_frame_in_order() {
    let mut input = InputState::default();
    input.apply(&PlatformEvent::Text("n".into()));
    input.apply(&PlatformEvent::Text("\u{303}".into()));
    assert_eq!(input.text(), "n\u{303}");
    input.begin_frame();
    assert_eq!(input.text(), "");
}

// ---- pacing -----------------------------------------------------------------------------

/// A clock that only moves when told to: sleeping rounds up to a coarse granularity, as real
/// operating system timers do, and spinning advances by a small fixed step.
struct FakeClock {
    now: Duration,
    granularity: Duration,
    spin: Duration,
    slept: Duration,
    sleeps: u32,
    spins: u32,
}

impl FakeClock {
    fn new(granularity_us: u64) -> Self {
        Self {
            now: Duration::ZERO,
            granularity: Duration::from_micros(granularity_us),
            spin: Duration::from_micros(10),
            slept: Duration::ZERO,
            sleeps: 0,
            spins: 0,
        }
    }

    fn work(&mut self, d: Duration) {
        self.now += d;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Duration {
        self.now
    }

    fn sleep(&mut self, d: Duration) {
        let step = self.granularity.as_nanos().max(1);
        let rounded = d.as_nanos().div_ceil(step) * step;
        let rounded = Duration::from_nanos(u64::try_from(rounded).unwrap_or(u64::MAX));
        self.now += rounded;
        self.slept += rounded;
        self.sleeps += 1;
    }

    fn spin(&mut self) {
        self.now += self.spin;
        self.spins += 1;
    }
}

#[test]
fn a_capped_loop_runs_at_the_target_rate_without_overshooting() {
    let mut pacer = FramePacer::new(FakeClock::new(1_000), Some(60.0));
    pacer.wait();
    let start = pacer.clock().now();
    for _ in 0..120 {
        pacer.clock_mut().work(Duration::from_millis(5));
        pacer.wait();
    }
    let elapsed = pacer.clock().now().saturating_sub(start);
    let ideal = Duration::from_secs_f64(120.0 / 60.0);
    let error = elapsed.abs_diff(ideal);
    assert!(
        error < Duration::from_millis(2),
        "elapsed {elapsed:?}, error {error:?}"
    );
}

#[test]
fn most_of_the_wait_is_a_sleep_and_only_the_tail_is_a_spin() {
    let mut pacer = FramePacer::new(FakeClock::new(1_000), Some(60.0));
    pacer.wait();
    for _ in 0..30 {
        pacer.clock_mut().work(Duration::from_millis(2));
        pacer.wait();
    }
    // 30 frames of about 14.7 ms of waiting; sleeping must cover almost all of it.
    assert!(
        pacer.clock().slept > Duration::from_millis(300),
        "slept {:?}",
        pacer.clock().slept
    );
}

#[test]
fn a_sleeping_pacer_sleeps_to_its_deadline_and_never_spins() {
    let mut pacer = FramePacer::sleeping(FakeClock::new(1), Some(60.0));
    for _ in 0..60 {
        pacer.clock_mut().work(Duration::from_millis(5));
        pacer.wait();
    }
    let clock = pacer.clock();
    assert_eq!(clock.spins, 0);
    assert_eq!(clock.sleeps, 60);
    assert!(clock.now().abs_diff(Duration::from_secs(1)) < Duration::from_micros(100));
    // A wait whose deadline is now sleeps not at all.
    let mut pacer = FramePacer::sleeping(FakeClock::new(1), Some(50.0));
    pacer.clock_mut().work(Duration::from_millis(20));
    pacer.wait();
    assert_eq!(pacer.clock().sleeps, 0);
    // The frame pacer keeps its spin for the last stretch, and sleeps not at all inside it.
    let mut pacer = FramePacer::new(FakeClock::new(1), Some(50.0));
    pacer.clock_mut().work(Duration::from_millis(18));
    pacer.wait();
    assert_eq!(pacer.clock().sleeps, 0);
    assert!(pacer.clock().spins > 0);
}

#[test]
fn a_slow_frame_is_not_followed_by_a_burst_of_catch_up_frames() {
    let mut pacer = FramePacer::new(FakeClock::new(1_000), Some(60.0));
    pacer.wait();
    pacer.clock_mut().work(Duration::from_millis(200));
    pacer.wait();
    let before = pacer.clock().now();
    pacer.clock_mut().work(Duration::from_millis(1));
    pacer.wait();
    let interval = pacer.clock().now().saturating_sub(before);
    assert!(
        interval >= Duration::from_millis(16),
        "next frame came after {interval:?}"
    );
}

#[test]
fn without_a_cap_the_pacer_only_reports_the_delta() {
    let mut pacer = FramePacer::new(FakeClock::new(1_000), None);
    pacer.wait();
    pacer.clock_mut().work(Duration::from_millis(7));
    assert_eq!(pacer.wait(), Duration::from_millis(7));
    assert_eq!(pacer.clock().slept, Duration::ZERO);
}

/// The frame of a window resize: it is drawn at once whatever the cap, and the next one counts
/// from it.
#[test]
fn a_frame_that_cannot_wait_skips_the_cap_and_the_next_one_counts_from_it() {
    let mut pacer = FramePacer::new(FakeClock::new(1), Some(10.0));
    pacer.wait();
    pacer.clock_mut().work(Duration::from_millis(7));
    let before = pacer.clock().now();
    assert_eq!(pacer.skip(), Duration::from_millis(7));
    assert_eq!(pacer.clock().now(), before, "it never waited");
    pacer.wait();
    let after = pacer.clock().now().saturating_sub(before);
    assert!(
        after.abs_diff(Duration::from_millis(100)) < Duration::from_micros(100),
        "{after:?}"
    );
    // Without a cap it only measures.
    let mut pacer = FramePacer::new(FakeClock::new(1), None);
    pacer.clock_mut().work(Duration::from_millis(3));
    assert_eq!(pacer.skip(), Duration::from_millis(3));
}

#[test]
fn a_changed_cap_counts_from_now_and_the_same_one_changes_nothing() {
    let mut pacer = FramePacer::new(FakeClock::new(1), None);
    pacer.clock_mut().work(Duration::from_secs(5));
    pacer.wait();
    pacer.set_target(Some(50.0));
    let frame = |pacer: &mut FramePacer<FakeClock>| {
        pacer.clock_mut().work(Duration::from_millis(3));
        pacer.wait()
    };
    let near = |delta: Duration, ms: u64| {
        delta.abs_diff(Duration::from_millis(ms)) < Duration::from_micros(100)
    };
    let first = frame(&mut pacer);
    assert!(near(first, 20), "{first:?}");
    pacer.clock_mut().work(Duration::from_millis(5));
    pacer.set_target(Some(50.0));
    let same = frame(&mut pacer);
    assert!(near(same, 20), "{same:?}");
    pacer.set_target(None);
    let free = frame(&mut pacer);
    assert!(near(free, 3), "{free:?}");
}

#[test]
fn the_reported_delta_is_the_real_frame_time() {
    let mut pacer = FramePacer::new(FakeClock::new(1_000), Some(60.0));
    pacer.wait();
    pacer.clock_mut().work(Duration::from_millis(3));
    let delta = pacer.wait();
    assert!(
        delta.abs_diff(Duration::from_secs_f64(1.0 / 60.0)) < Duration::from_micros(100),
        "{delta:?}"
    );
}

// ---- capabilities -----------------------------------------------------------------------

#[test]
fn capabilities_combine_and_are_queried() {
    let caps = Capabilities::WINDOWS | Capabilities::CLIPBOARD;
    assert!(caps.contains(Capabilities::WINDOWS));
    assert!(caps.contains(Capabilities::CLIPBOARD));
    assert!(!caps.contains(Capabilities::TOUCH));
    assert!(Capabilities::NONE.is_empty() && !caps.is_empty());
}

// ---- frame driver -----------------------------------------------------------------------

struct Recorder {
    seen: Vec<(u64, bool, usize)>,
    exit_on_frame: u64,
}

impl crate::App for Recorder {
    fn frame(&mut self, ctx: &crate::FrameContext<'_>, input: &InputState) -> Flow {
        self.seen.push((
            ctx.frame,
            input.key_just_pressed(Key::Space),
            ctx.events.len(),
        ));
        if ctx.frame >= self.exit_on_frame {
            Flow::Exit
        } else {
            Flow::Continue
        }
    }
}

#[test]
fn the_driver_feeds_events_and_input_state_to_the_app_each_frame() {
    let mut driver = FrameDriver::new((800, 600), 1.0);
    let mut app = Recorder {
        seen: Vec::new(),
        exit_on_frame: 2,
    };
    driver.push(key(Key::Space, ButtonState::Pressed));
    driver.push(mouse_move(1.0, 1.0));
    driver.push(mouse_move(2.0, 2.0));
    assert_eq!(
        driver.step(&mut app, Duration::from_millis(16)),
        Flow::Continue
    );
    assert_eq!(
        driver.step(&mut app, Duration::from_millis(16)),
        Flow::Continue
    );
    assert_eq!(driver.step(&mut app, Duration::from_millis(16)), Flow::Exit);
    assert_eq!(
        app.seen,
        vec![(0, true, 2), (1, false, 0), (2, false, 0)],
        "frame 0 sees the press and two events after coalescing"
    );
}

#[test]
fn resize_and_scale_events_update_the_context_before_the_app_runs() {
    struct Check;
    impl crate::App for Check {
        fn frame(&mut self, ctx: &crate::FrameContext<'_>, _: &InputState) -> Flow {
            assert_eq!(ctx.size, (1024, 768));
            assert!((ctx.scale_factor - 2.0).abs() < f64::EPSILON);
            Flow::Exit
        }
    }
    let mut driver = FrameDriver::new((800, 600), 1.0);
    driver.push(PlatformEvent::Resized {
        width: 1024,
        height: 768,
    });
    driver.push(PlatformEvent::ScaleChanged(2.0));
    assert_eq!(driver.step(&mut Check, Duration::ZERO), Flow::Exit);
}

#[test]
fn run_scripted_replays_frames_of_events_and_stops_when_the_app_exits() {
    let mut app = Recorder {
        seen: Vec::new(),
        exit_on_frame: 1,
    };
    let frames = vec![
        vec![key(Key::Space, ButtonState::Pressed)],
        vec![],
        vec![PlatformEvent::CloseRequested],
    ];
    let ran = crate::run_scripted((800, 600), frames, &mut app);
    assert_eq!(ran, 2, "stops after the app asked to exit on frame 1");
    assert_eq!(app.seen[0], (0, true, 1));
}
