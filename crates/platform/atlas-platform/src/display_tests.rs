//! Tests of the display API (slice D1): selection, the fallback ladder, the state machine and the
//! fake display in the scripted driver. No screen is involved.

use crate::{
    best_mode, fake_monitor, resolve, run_scripted_display, select_monitor, App, Applied,
    DisplayState, DisplaySupport, FakeDisplay, FallbackReason, Flow, FrameContext, InputState,
    ModeKind, Monitor, MonitorChoice, MonitorId, MonitorKey, ScriptedFrame, VideoMode,
    VideoModeChoice, WindowMode,
};

const fn vm(w: u32, h: u32, millihertz: u32) -> VideoMode {
    VideoMode {
        size: (w, h),
        refresh_millihertz: millihertz,
        bit_depth: 32,
    }
}

fn layout(name: &str) -> Vec<Monitor> {
    FakeDisplay::layouts()
        .into_iter()
        .find(|(n, _)| *n == name)
        .map(|(_, m)| m)
        .unwrap()
}

/// The modes every test layout is asked for: every kind, every choice, some that do not exist.
fn requests() -> Vec<WindowMode> {
    let monitors = [
        MonitorChoice::Current,
        MonitorChoice::Primary,
        MonitorChoice::Index(0),
        MonitorChoice::Index(1),
        MonitorChoice::Index(9),
        MonitorChoice::Id(MonitorId(1)),
        MonitorChoice::Id(MonitorId(2)),
        MonitorChoice::Id(MonitorId(99)),
        MonitorChoice::Remembered(MonitorKey { model: 2, path: 2 }),
        MonitorChoice::Remembered(MonitorKey { model: 99, path: 2 }),
    ];
    let videos = [
        VideoModeChoice::Desktop,
        VideoModeChoice::Best,
        VideoModeChoice::Specific(vm(1280, 720, 60_000)),
        VideoModeChoice::Specific(vm(1234, 567, 75_000)),
    ];
    let mut all = vec![WindowMode::Windowed, WindowMode::Maximized];
    for m in monitors {
        all.push(WindowMode::Borderless(m));
        for v in videos {
            all.push(WindowMode::Exclusive(m, v));
        }
    }
    all
}

/// Whether an applied mode can really be shown: concrete choices that exist, and a platform
/// that has the kind.
fn is_valid(applied: &WindowMode, monitors: &[Monitor], support: &DisplaySupport) -> bool {
    let on = |choice: &MonitorChoice| match choice {
        MonitorChoice::Id(id) => monitors.iter().find(|m| m.id == *id),
        _ => None,
    };
    let supported = support.supports(applied.kind()) && !support.refused.contains(&applied.kind());
    match applied {
        WindowMode::Windowed => true,
        WindowMode::Maximized => supported && !monitors.is_empty(),
        WindowMode::Borderless(c) => supported && on(c).is_some(),
        WindowMode::Exclusive(c, VideoModeChoice::Specific(v)) => {
            supported && on(c).is_some_and(|m| m.video_modes.contains(v) || *v == m.desktop_mode())
        }
        WindowMode::Exclusive(..) => false,
    }
}

fn kind_rank(kind: ModeKind) -> u8 {
    kind as u8
}

/// The laws every result obeys, whatever was asked.
fn check_applied(
    request: WindowMode,
    applied: &Applied,
    monitors: &[Monitor],
    support: &DisplaySupport,
) {
    assert!(
        is_valid(&applied.mode, monitors, support),
        "{request:?} gave the invalid {:?}",
        applied.mode
    );
    match &applied.fallback {
        None => assert_eq!(
            applied.mode.kind(),
            request.kind(),
            "{request:?} changed silently"
        ),
        Some(fallback) => {
            assert_eq!(fallback.requested, request);
            assert!(!fallback.steps.is_empty());
            assert_eq!(fallback.steps[0].from, request);
            for pair in fallback.steps.windows(2) {
                assert_eq!(pair[1].from, pair[0].to, "steps are not chained");
            }
            for step in &fallback.steps {
                assert!(kind_rank(step.to.kind()) <= kind_rank(step.from.kind()));
            }
            let last = fallback.steps.last().unwrap();
            assert_eq!(last.to.kind(), applied.mode.kind());
        }
    }
}

// ---- the monitor a setting remembers -----------------------------------------------------------

/// The monitors `of` (id, model, path), the first the primary.
fn remembered(of: &[(u64, u32, u64)]) -> Vec<Monitor> {
    let one = |&(id, model, path): &(u64, u32, u64)| Monitor {
        setting: MonitorKey { model, path }.to_string(),
        ..fake_monitor(id, (1920, 1080), id == 1, 1.0)
    };
    of.iter().map(one).collect()
}

/// The monitor the text of a setting picks, and why it is not the one named.
fn picked(monitors: &[Monitor], setting: &str) -> (u64, Option<FallbackReason>) {
    let choice = MonitorChoice::named(setting);
    let (monitor, reason) = select_monitor(monitors, choice, None).unwrap();
    (monitor.id.0, reason)
}

fn key(model: u32, path: u64) -> String {
    MonitorKey { model, path }.to_string()
}

const GONE: Option<FallbackReason> = Some(FallbackReason::MonitorNotFound);

#[test]
fn the_same_model_on_another_cable_is_found_when_it_is_alone() {
    let monitors = remembered(&[(1, 5, 10), (2, 7, 20)]);
    assert_eq!(picked(&monitors, &key(7, 20)), (2, None));
    assert_eq!(picked(&monitors, &key(7, 99)), (2, None), "another cable");
    assert_eq!(picked(&monitors, &key(8, 20)), (1, GONE), "another model");
}

#[test]
fn two_of_the_same_model_are_not_confused() {
    let monitors = remembered(&[(1, 5, 10), (2, 7, 20), (3, 7, 30)]);
    assert_eq!(picked(&monitors, &key(7, 20)), (2, None));
    assert_eq!(picked(&monitors, &key(7, 30)), (3, None));
    assert_eq!(picked(&monitors, &key(7, 99)), (1, GONE), "neither of them");
}

#[test]
fn an_old_device_name_is_still_accepted() {
    let mut monitors = remembered(&[(1, 5, 10), (2, 7, 20)]);
    monitors[1].id = MonitorId::named(r"\\.\DISPLAY2");
    let second = monitors[1].id.0;
    for name in ["DISPLAY2", "display2", r"\\.\DISPLAY2"] {
        assert_eq!(picked(&monitors, name), (second, None), "{name}");
    }
    assert_eq!(picked(&monitors, "DISPLAY3"), (1, GONE));
}

#[test]
fn what_is_remembered_is_read_back_and_nothing_else_is_taken_for_it() {
    let one = MonitorKey {
        model: 0x10AC_4098,
        path: 0xAB,
    };
    assert_eq!(one.to_string(), "10AC4098-00000000000000AB");
    assert_eq!(MonitorKey::parse(&one.to_string()), Some(one));
    assert_eq!(MonitorKey::parse("10ac4098-00000000000000ab"), Some(one));
    for text in [
        "",
        "-",
        "current",
        "DISPLAY1",
        "10AC4098",
        "10AC4098-AB",
        "+0AC4098-00000000000000AB",
        "10AC4098-+0000000000000AB",
        "10AC4098-00000000000000AB0",
        "10AC4098-00000000000000AB-",
        "10AC409é-00000000000000AB", // lang-ignore
    ] {
        assert_eq!(MonitorKey::parse(text), None, "{text}");
    }
}

// ---- layouts ----------------------------------------------------------------------------------

#[test]
fn every_mode_on_every_fake_monitor_layout_gives_a_valid_applied_mode() {
    for (_, monitors) in FakeDisplay::layouts() {
        for request in requests() {
            let support = DisplaySupport::all();
            let applied = resolve(request, &monitors, None, &support);
            check_applied(request, &applied, &monitors, &support);
        }
    }
}

#[test]
fn set_mode_then_mode_is_the_request_or_a_fallback_with_a_reason() {
    let all = requests();
    let layouts = FakeDisplay::layouts();
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = move || {
        // xorshift64: a seeded sequence so a failure repeats
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..2000 {
        let (_, monitors) = &layouts[(next() % 5) as usize];
        let bits = next();
        let support = DisplaySupport {
            exclusive: bits & 1 == 0,
            borderless: bits & 2 == 0,
            maximized: bits & 4 == 0,
            refused: [
                ModeKind::Exclusive,
                ModeKind::Borderless,
                ModeKind::Maximized,
            ]
            .into_iter()
            .enumerate()
            .filter(|(i, _)| (bits >> (3 + i)).trailing_zeros() >= 2)
            .map(|(_, k)| k)
            .collect(),
        };
        let mut state = DisplayState::new(monitors.clone());
        // Several requests in a row: the state carries the monitor the window is on.
        for _ in 0..4 {
            let request = all[(next() % all.len() as u64) as usize];
            let applied = state.request(request, &support);
            check_applied(request, &applied, monitors, &support);
            assert_eq!(state.mode(), applied.mode);
            assert_eq!(state.last_applied(), Some(&applied));
        }
    }
}

// ---- the ladder -------------------------------------------------------------------------------

#[test]
fn the_fallback_ladder_always_ends_in_a_valid_mode_and_reports_every_step() {
    let monitors = layout("two");
    let request = WindowMode::Exclusive(MonitorChoice::Id(MonitorId(2)), VideoModeChoice::Best);
    let support = DisplaySupport {
        exclusive: false,
        borderless: true,
        maximized: false,
        refused: vec![ModeKind::Borderless],
    };
    let applied = resolve(request, &monitors, None, &support);
    assert_eq!(applied.mode, WindowMode::Windowed);
    let steps = applied.fallback.unwrap().steps;
    let reasons: Vec<_> = steps
        .iter()
        .map(|s| (s.from.kind(), s.to.kind(), s.reason))
        .collect();
    assert_eq!(
        reasons,
        vec![
            (
                ModeKind::Exclusive,
                ModeKind::Borderless,
                FallbackReason::ModeUnavailable
            ),
            (
                ModeKind::Borderless,
                ModeKind::Maximized,
                FallbackReason::Refused
            ),
            (
                ModeKind::Maximized,
                ModeKind::Windowed,
                FallbackReason::ModeUnavailable
            ),
        ]
    );

    // Every combination of support ends in a valid mode.
    let kinds = [
        ModeKind::Exclusive,
        ModeKind::Borderless,
        ModeKind::Maximized,
    ];
    for bits in 0..(1_u32 << 6) {
        let support = DisplaySupport {
            exclusive: bits & 1 == 0,
            borderless: bits & 2 == 0,
            maximized: bits & 4 == 0,
            refused: (0..3)
                .filter(|i| bits >> (3 + i) & 1 == 1)
                .map(|i| kinds[i])
                .collect(),
        };
        for request in requests() {
            let applied = resolve(request, &monitors, None, &support);
            check_applied(request, &applied, &monitors, &support);
        }
    }
}

#[test]
fn exclusive_without_platform_support_falls_to_borderless_on_the_same_monitor() {
    let mut display = FakeDisplay::new(layout("two")).without_exclusive();
    let request = WindowMode::Exclusive(MonitorChoice::Id(MonitorId(2)), VideoModeChoice::Best);
    let applied = display.request(request);
    assert_eq!(
        applied.mode,
        WindowMode::Borderless(MonitorChoice::Id(MonitorId(2)))
    );
    let fallback = applied.fallback.unwrap();
    assert_eq!(fallback.reason(), Some(FallbackReason::ModeUnavailable));
    assert_eq!(fallback.steps.len(), 1);
}

#[test]
fn a_refused_exclusive_request_says_refused() {
    let mut display = FakeDisplay::new(layout("one")).refusing(ModeKind::Exclusive);
    let applied = display.request(WindowMode::Exclusive(
        MonitorChoice::Primary,
        VideoModeChoice::Best,
    ));
    assert_eq!(
        applied.mode,
        WindowMode::Borderless(MonitorChoice::Id(MonitorId(1)))
    );
    assert_eq!(
        applied.fallback.unwrap().reason(),
        Some(FallbackReason::Refused)
    );
}

#[test]
fn a_supported_exclusive_request_resolves_without_a_fallback() {
    let mut display = FakeDisplay::new(layout("two"));
    let applied = display.request(WindowMode::Exclusive(
        MonitorChoice::Index(1),
        VideoModeChoice::Best,
    ));
    assert_eq!(applied.fallback, None);
    assert_eq!(
        applied.mode,
        WindowMode::Exclusive(
            MonitorChoice::Id(MonitorId(2)),
            VideoModeChoice::Specific(vm(2560, 1440, 144_000))
        )
    );
}

// ---- monitor choice ---------------------------------------------------------------------------

#[test]
fn an_unknown_monitor_id_falls_back_to_the_primary_and_says_so() {
    let mut display = FakeDisplay::new(layout("two"));
    let applied = display.request(WindowMode::Borderless(MonitorChoice::Id(MonitorId(99))));
    assert_eq!(
        applied.mode,
        WindowMode::Borderless(MonitorChoice::Id(MonitorId(1)))
    );
    assert_eq!(
        applied.fallback.unwrap().reason(),
        Some(FallbackReason::MonitorNotFound)
    );
}

#[test]
fn the_fallback_monitor_is_the_flagged_primary_even_when_it_is_not_first() {
    let mut monitors = layout("two");
    monitors.reverse();
    let mut display = FakeDisplay::new(monitors);
    let applied = display.request(WindowMode::Borderless(MonitorChoice::Id(MonitorId(99))));
    assert_eq!(
        applied.mode,
        WindowMode::Borderless(MonitorChoice::Id(MonitorId(1)))
    );
}

#[test]
fn monitor_choice_index_out_of_range_is_a_fallback_not_a_panic() {
    let mut display = FakeDisplay::new(layout("one"));
    let applied = display.request(WindowMode::Borderless(MonitorChoice::Index(1)));
    assert_eq!(
        applied.mode,
        WindowMode::Borderless(MonitorChoice::Id(MonitorId(1)))
    );
    assert_eq!(
        applied.fallback.unwrap().reason(),
        Some(FallbackReason::MonitorNotFound)
    );
    let applied = display.request(WindowMode::Borderless(MonitorChoice::Index(usize::MAX)));
    assert!(applied.fallback.is_some());
    let applied = display.request(WindowMode::Borderless(MonitorChoice::Index(0)));
    assert_eq!(applied.fallback, None);
}

#[test]
fn the_primary_is_the_flagged_monitor_even_when_it_is_not_first() {
    let mut monitors = layout("two");
    monitors.reverse();
    let mut display = FakeDisplay::new(monitors);
    let applied = display.request(WindowMode::Borderless(MonitorChoice::Primary));
    assert_eq!(
        applied.mode,
        WindowMode::Borderless(MonitorChoice::Id(MonitorId(1)))
    );
    assert_eq!(applied.fallback, None);
}

#[test]
fn current_follows_the_monitor_of_the_last_fullscreen_mode() {
    let mut display = FakeDisplay::new(layout("two"));
    display.request(WindowMode::Borderless(MonitorChoice::Id(MonitorId(2))));
    display.request(WindowMode::Windowed);
    assert_eq!(display.state().current_monitor(), Some(MonitorId(2)));
    let applied = display.request(WindowMode::Borderless(MonitorChoice::Current));
    assert_eq!(
        applied.mode,
        WindowMode::Borderless(MonitorChoice::Id(MonitorId(2)))
    );
    assert_eq!(applied.fallback, None);
}

// ---- video modes ------------------------------------------------------------------------------

#[test]
fn best_video_mode_is_the_highest_resolution_then_the_highest_refresh_rate() {
    let modes = [
        vm(1920, 1080, 60_000),
        vm(1280, 720, 240_000),
        vm(2560, 1440, 60_000),
        vm(2560, 1440, 144_000),
        vm(1920, 1080, 165_000),
    ];
    assert_eq!(best_mode(&modes), Some(vm(2560, 1440, 144_000)));
    assert_eq!(best_mode(&modes[..2]), Some(vm(1920, 1080, 60_000)));
    assert_eq!(best_mode(&[]), None);
    // Same size and refresh: the deeper colour wins.
    let deep = VideoMode {
        bit_depth: 30,
        ..vm(1920, 1080, 60_000)
    };
    assert_eq!(
        best_mode(&[deep, vm(1920, 1080, 60_000)]),
        Some(vm(1920, 1080, 60_000))
    );
}

#[test]
fn specific_video_mode_not_offered_reports_the_closest() {
    let mut display = FakeDisplay::new(layout("one"));
    let wanted = vm(1920, 1080, 75_000);
    let applied = display.request(WindowMode::Exclusive(
        MonitorChoice::Primary,
        VideoModeChoice::Specific(wanted),
    ));
    assert_eq!(
        applied.mode,
        WindowMode::Borderless(MonitorChoice::Id(MonitorId(1)))
    );
    assert_eq!(
        applied.fallback.unwrap().reason(),
        Some(FallbackReason::VideoModeUnsupported {
            closest: Some(vm(1920, 1080, 60_000))
        })
    );
    // Nearer in pixels beats nearer in refresh rate.
    let wanted = vm(1900, 1000, 144_000);
    let applied = display.request(WindowMode::Exclusive(
        MonitorChoice::Primary,
        VideoModeChoice::Specific(wanted),
    ));
    assert_eq!(
        applied.fallback.unwrap().reason(),
        Some(FallbackReason::VideoModeUnsupported {
            closest: Some(vm(1920, 1080, 144_000))
        })
    );
}

#[test]
fn desktop_video_mode_is_the_mode_the_monitor_is_in() {
    let monitor = &layout("high-dpi")[0];
    assert_eq!(monitor.desktop_mode(), vm(3840, 2160, 60_000));
    let mut bare = monitor.clone();
    bare.video_modes.clear();
    bare.refresh_millihertz = None;
    assert_eq!(bare.desktop_mode(), vm(3840, 2160, 60_000));
    let mut display = FakeDisplay::new(vec![bare]);
    let applied = display.request(WindowMode::Exclusive(
        MonitorChoice::Primary,
        VideoModeChoice::Best,
    ));
    assert_eq!(
        applied.fallback, None,
        "the desktop mode is always acceptable"
    );
    assert_eq!(
        applied.mode,
        WindowMode::Exclusive(
            MonitorChoice::Id(MonitorId(1)),
            VideoModeChoice::Specific(vm(3840, 2160, 60_000))
        )
    );
}

// ---- hot-plug ---------------------------------------------------------------------------------

#[test]
fn a_vanished_monitor_moves_a_fullscreen_window_to_the_primary_monitor_and_reports_it() {
    for old in [
        WindowMode::Exclusive(MonitorChoice::Id(MonitorId(2)), VideoModeChoice::Best),
        WindowMode::Borderless(MonitorChoice::Id(MonitorId(2))),
    ] {
        let mut display = FakeDisplay::new(layout("two"));
        let before = display.request(old);
        let one = vec![fake_monitor(1, (1920, 1080), true, 1.0)];
        let forced = display.plug(one).unwrap();
        assert_eq!(
            forced.mode,
            WindowMode::Borderless(MonitorChoice::Id(MonitorId(1)))
        );
        let fallback = forced.fallback.as_ref().unwrap();
        assert_eq!(fallback.requested, before.mode);
        assert_eq!(fallback.reason(), Some(FallbackReason::MonitorNotFound));
        assert_eq!(display.state().mode(), forced.mode);
        assert_eq!(display.state().current_monitor(), Some(MonitorId(1)));
    }
}

#[test]
fn a_monitor_that_stays_changes_nothing_and_reports_nothing() {
    let mut display = FakeDisplay::new(layout("two"));
    display.request(WindowMode::Borderless(MonitorChoice::Id(MonitorId(2))));
    assert_eq!(display.plug(layout("two")), None);
    display.request(WindowMode::Windowed);
    assert_eq!(display.plug(layout("one")), None);
    assert_eq!(display.state().current_monitor(), Some(MonitorId(1)));
}

#[test]
fn an_exclusive_mode_the_monitor_no_longer_offers_falls_to_borderless_on_it() {
    let mut display = FakeDisplay::new(layout("one"));
    display.request(WindowMode::Exclusive(
        MonitorChoice::Primary,
        VideoModeChoice::Best,
    ));
    let mut changed = layout("one");
    changed[0]
        .video_modes
        .retain(|m| m.refresh_millihertz != 144_000);
    let forced = display.plug(changed).unwrap();
    assert_eq!(
        forced.mode,
        WindowMode::Borderless(MonitorChoice::Id(MonitorId(1)))
    );
    assert!(matches!(
        forced.fallback.unwrap().reason(),
        Some(FallbackReason::VideoModeUnsupported { .. })
    ));
}

#[test]
fn with_no_monitor_the_window_stays_windowed() {
    let mut display = FakeDisplay::new(Vec::new());
    for request in requests() {
        let applied = display.request(request);
        assert_eq!(applied.mode, WindowMode::Windowed);
        assert_eq!(applied.fallback.is_none(), request == WindowMode::Windowed);
        if let Some(fallback) = applied.fallback {
            assert_eq!(fallback.reason(), Some(FallbackReason::MonitorNotFound));
        }
    }
    // The last monitor vanishing under a fullscreen window leaves a window.
    let mut display = FakeDisplay::new(layout("one"));
    display.request(WindowMode::Borderless(MonitorChoice::Primary));
    let forced = display.plug(Vec::new()).unwrap();
    assert_eq!(forced.mode, WindowMode::Windowed);
    assert_eq!(display.state().current_monitor(), None);
}

struct Counter(u64);

impl App for Counter {
    fn frame(&mut self, _: &FrameContext<'_>, _: &InputState) -> Flow {
        self.0 += 1;
        if self.0 == 5 {
            Flow::Exit
        } else {
            Flow::Continue
        }
    }
}

#[test]
fn a_scripted_run_applies_requests_and_hot_plug_in_order() {
    let two = layout("two");
    let one = layout("one");
    let exclusive = WindowMode::Exclusive(MonitorChoice::Id(MonitorId(2)), VideoModeChoice::Best);
    let frames = vec![
        ScriptedFrame {
            request: Some(exclusive),
            ..ScriptedFrame::default()
        },
        ScriptedFrame::default(),
        ScriptedFrame {
            monitors: Some(one.clone()),
            ..ScriptedFrame::default()
        },
        ScriptedFrame {
            monitors: Some(two),
            request: Some(WindowMode::Maximized),
            ..ScriptedFrame::default()
        },
        ScriptedFrame::default(),
        ScriptedFrame {
            monitors: Some(one),
            ..ScriptedFrame::default()
        },
    ];
    let mut app = Counter(0);
    let run = run_scripted_display(
        (800, 600),
        FakeDisplay::new(layout("two")),
        frames,
        &mut app,
    );
    assert_eq!(run.frames, 5, "the app asked to exit on the fifth frame");
    assert_eq!(run.reports.len(), 3);
    assert!(run.reports[0].fallback.is_none());
    let forced = &run.reports[1];
    assert_eq!(
        forced.mode,
        WindowMode::Borderless(MonitorChoice::Id(MonitorId(1)))
    );
    assert_eq!(
        forced.fallback.as_ref().unwrap().reason(),
        Some(FallbackReason::MonitorNotFound)
    );
    assert_eq!(run.reports[2].mode, WindowMode::Maximized);
    assert_eq!(run.display.state().mode(), WindowMode::Maximized);
    assert_eq!(run.display.state().monitors().len(), 2);
}

#[test]
fn display_specs_are_valid_and_cover_the_design() {
    let specs = crate::display_specs();
    let config = atlas_config::Config::new(specs).unwrap();
    for key in [
        "display.mode",
        "display.monitor",
        "display.width",
        "display.height",
        "display.refresh",
        "display.vsync",
        "display.fps_cap",
        "display.background_fps_cap",
        "display.render_scale",
        "display.hdr",
        "display.pause_on_focus_loss",
    ] {
        assert!(config.spec(key).is_some(), "{key} is not declared");
    }
    assert_eq!(config.get_text("display.mode"), Some("windowed"));
    assert_eq!(config.get_bool("display.pause_on_focus_loss"), Some(false));
}

#[test]
fn display_settings_are_presentation_only_and_the_user_layer_overrides_the_project() {
    use atlas_config::{Layer, Scope, Value};
    let mut config = atlas_config::Config::new(crate::display_specs()).unwrap();
    assert!(config.specs().all(|s| s.scope_of() == Scope::Presentation));
    config
        .set(Layer::Project, "display.mode", Value::from("borderless"))
        .unwrap();
    config
        .set(Layer::User, "display.mode", Value::from("windowed"))
        .unwrap();
    assert_eq!(config.get_text("display.mode"), Some("windowed"));
}

#[test]
fn a_monitor_is_the_same_one_by_the_name_of_the_system_and_of_the_setting() {
    let second = MonitorId::named(r"\\.\DISPLAY2");
    assert_eq!(MonitorId::named("DISPLAY2"), second);
    assert_eq!(MonitorId::named("display2"), second);
    assert_ne!(MonitorId::named("DISPLAY1"), second);
    for (name, choice) in [
        ("current", MonitorChoice::Current),
        ("primary", MonitorChoice::Primary),
        ("DISPLAY2", MonitorChoice::Id(second)),
    ] {
        assert_eq!(MonitorChoice::named(name), choice);
    }
}

#[test]
fn a_mode_is_read_by_name_with_its_monitor() {
    let on = MonitorChoice::Primary;
    let exclusive = WindowMode::Exclusive(on, VideoModeChoice::Desktop);
    for (name, mode) in [
        ("windowed", WindowMode::Windowed),
        ("maximized", WindowMode::Maximized),
        ("borderless", WindowMode::Borderless(on)),
        ("exclusive", exclusive),
        ("other", WindowMode::Windowed),
    ] {
        assert_eq!(WindowMode::named(name, on), mode, "{name}");
    }
}
