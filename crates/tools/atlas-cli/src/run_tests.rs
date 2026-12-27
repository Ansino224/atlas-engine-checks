//! `atlas run`: the headless runner of a project.

use crate::run::{load, parse_control, run_controlled, run_project, Control};
use crate::testutil::Scratch;
use crate::{execute, parse_args, Command};

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn a_controlled_window_run_is_one_command_of_protocol_2() {
    match parse_args(&args(&["run", "copy", "--window", "--control"])).unwrap() {
        Command::RunProject {
            control, options, ..
        } => assert!(control && options.window),
        other => panic!("{other:?}"),
    }
    const {
        assert!(
            crate::RUN_PROTOCOL >= 2,
            "the Studio needs the window control"
        );
    };
    let out = execute(&args(&["capabilities"]), &std::env::temp_dir());
    assert!(
        out.stdout.iter().any(|l| l == "run --window --control"),
        "{:?}",
        out.stdout
    );
}

/// A scene with a root, a child placed in its frame, a loose entity, a name and a component the
/// runner does not interpret.
fn scene(x: f64) -> String {
    format!(
        "//! atlas scene 1
{{
  entities: [
    {{ id: \"ent_base1\", name: \"Root\", transform: {{ position: [{x}, 0.0, 0.0] }} }},
    {{ id: \"ent_child\", name: \"Child\", transform: {{ position: [0.0, 2.0, 0.0] }}, Health: {{ hp: 5 }} }},
    {{ id: \"ent_loose\" }},
  ],
  relations: [
    {{ kind: \"parent\", from: \"ent_child\", to: \"ent_base1\" }},
  ],
}}
"
    )
}

fn project(x: f64) -> Scratch {
    let scratch = Scratch::new();
    atlas_project::create_project(scratch.path()).unwrap();
    scratch.write("scenes/main.atl", &scene(x));
    scratch
}

#[test]
fn a_run_loads_the_entry_scene_and_counts_ticks_and_entities() {
    let p = project(1.0);
    let report = run_project(p.path(), 10).unwrap();
    assert_eq!(report.entities, 3);
    assert_eq!(report.ticks, 10);
    assert_eq!(report.scene, "scenes/main.atl");
}

#[test]
fn a_run_is_deterministic_and_its_hash_follows_the_ticks_and_the_places() {
    let p = project(1.0);
    let a = run_project(p.path(), 10).unwrap();
    let b = run_project(p.path(), 10).unwrap();
    assert_eq!(a.hash, b.hash);
    assert_ne!(a.hash, run_project(p.path(), 11).unwrap().hash);
    let moved = project(1.5);
    assert_ne!(a.hash, run_project(moved.path(), 10).unwrap().hash);
}

#[test]
#[expect(clippy::float_cmp, reason = "the sums of whole metres are exact")]
fn a_child_is_placed_in_its_parents_frame() {
    let p = project(3.0);
    let mut runner = load(p.path(), |_| {}).unwrap();
    runner.step().unwrap();
    let places = runner.places().unwrap();
    let child = places.iter().find(|(id, _)| id == "ent_child").unwrap();
    assert_eq!(child.1, [3.0, 2.0, 0.0]);
    let loose = places.iter().find(|(id, _)| id == "ent_loose").unwrap();
    assert_eq!(loose.1, [0.0, 0.0, 0.0]);
}

#[test]
fn the_runner_never_writes_into_the_project() {
    let p = project(1.0);
    let before = p.snapshot();
    run_project(p.path(), 5).unwrap();
    assert_eq!(before, p.snapshot());
    assert!(!p.path().join(".atlas").exists());
}

#[test]
fn a_scene_that_cannot_run_is_a_coded_error() {
    let p = project(1.0);
    p.write(
        "scenes/main.atl",
        "//! atlas scene 1\n{ instances: [ { id: \"ins_a\", prefab: \"missing\" } ] }\n",
    );
    let error = run_project(p.path(), 1).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-RUN-0004", "{error}");
    let empty = Scratch::new();
    let error = run_project(empty.path(), 1).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-RUN-0004", "{error}");
}

#[test]
fn atlas_run_prints_the_report_line_and_exits_zero() {
    let p = project(1.0);
    let out = execute(
        &args(&["run", &p.path().to_string_lossy(), "--frames", "5"]),
        p.path(),
    );
    assert_eq!(out.code, 0, "{:?} {:?}", out.stdout, out.stderr);
    let hash = run_project(p.path(), 5).unwrap().hash;
    assert_eq!(
        out.stdout.last().unwrap(),
        &format!("atlas run: 5 ticks, 3 entities, result {hash}")
    );
    assert!(
        out.stdout[0].starts_with("atlas run: started "),
        "{:?}",
        out.stdout
    );
    let bad = execute(&args(&["run", "nowhere"]), p.path());
    assert_eq!(bad.code, 1);
    assert!(bad.stderr[0].contains("ATL-RUN-0004"), "{:?}", bad.stderr);
}

#[test]
fn run_options_are_read_and_bad_ones_are_usage_errors() {
    match parse_args(&args(&["run", "p", "--frames", "7"])).unwrap() {
        Command::RunProject {
            frames, control, ..
        } => {
            assert_eq!(frames, Some(7));
            assert!(!control);
        }
        other => panic!("{other:?}"),
    }
    match parse_args(&args(&["run", "--control"])).unwrap() {
        Command::RunProject {
            frames,
            control,
            folder,
            ..
        } => {
            assert_eq!(frames, None);
            assert!(control);
            assert_eq!(folder, std::path::PathBuf::from("."));
        }
        other => panic!("{other:?}"),
    }
    for bad in [
        &["run", "--frames"][..],
        &["run", "--frames", "x"],
        &["run", "--frames", "-1"],
        &["run", "a", "b"],
        &["run", "--bogus"],
    ] {
        assert!(parse_args(&args(bad)).is_err(), "{bad:?}");
    }
    let p = Scratch::new();
    let out = execute(&args(&["run", "--control"]), p.path());
    assert_eq!(out.code, 2, "--control needs the binary's standard input");
}

#[test]
fn control_lines_are_read_exactly() {
    assert_eq!(parse_control("pause"), Some(Control::Pause));
    assert_eq!(parse_control("resume\r"), Some(Control::Resume));
    assert_eq!(parse_control(" step "), Some(Control::Step));
    assert_eq!(parse_control("stop"), Some(Control::Stop));
    assert_eq!(parse_control("Stop"), None);
    assert_eq!(parse_control(""), None);
    assert_eq!(parse_control("scale 50"), Some(Control::Scale(50)));
}

#[test]
fn camera_at_is_read_passed_to_a_native_run_and_needs_protocol_4() {
    const {
        assert!(
            crate::RUN_PROTOCOL >= 4,
            "the Studio needs `--camera-at` and the `scale` line"
        );
    };
    let options = match parse_args(&args(&["run", "p", "--camera-at", "1,2,3", "0,0.5,0"])).unwrap()
    {
        Command::RunProject { options, .. } => options,
        other => panic!("{other:?}"),
    };
    let at = options.camera_at.unwrap();
    assert_eq!(at.args(), ["1,2,3".to_owned(), "0,0.5,0".to_owned()]);
    let (_, list) = crate::native::cargo_invocation(
        std::path::Path::new("p"),
        &crate::native::NativeRun::default(),
        &options,
    );
    let words: Vec<String> = list
        .iter()
        .map(|w| w.to_string_lossy().into_owned())
        .collect();
    assert!(
        words.ends_with(&["--camera-at".into(), "1,2,3".into(), "0,0.5,0".into()]),
        "{words:?}"
    );
    for bad in [
        &["run", "--camera-at"][..],
        &["run", "--camera-at", "1,2,3"],
        &["run", "--camera-at", "1,2,3", "--window"],
        &["run", "--camera-at", "1,2", "0,0,0"],
        &["run", "--camera-at", "0,0,0", "0,0,0"],
    ] {
        let error = parse_args(&args(bad)).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-CLI-0001", "{bad:?}");
    }
    // A scene with no camera runs, with a warning.
    let p = project(1.0);
    let dir = p.path().to_string_lossy().into_owned();
    let out = execute(
        &args(&[
            "run",
            &dir,
            "--frames",
            "2",
            "--camera-at",
            "1,1,1",
            "0,0,0",
        ]),
        p.path(),
    );
    assert_eq!(out.code, 0, "{:?} {:?}", out.stdout, out.stderr);
    assert!(
        out.stdout
            .iter()
            .any(|l| l.starts_with("atlas run: warning: ") && l.contains("camera")),
        "{:?}",
        out.stdout
    );
}

/// Runs a controlled run with a script of control lines, one offered before each tick or wait.
fn scripted(limit: Option<u64>, script: &[Option<Control>]) -> (u64, Vec<String>, u32) {
    let p = project(1.0);
    let runner = load(p.path(), |_| {}).unwrap();
    let mut queue: std::collections::VecDeque<Option<Control>> = script.iter().copied().collect();
    let mut lines = Vec::new();
    let mut waits = 0;
    let report = run_controlled(
        runner,
        limit,
        &mut || queue.pop_front().flatten(),
        &mut |_| waits += 1,
        &mut |line| lines.push(line),
    )
    .unwrap();
    (report.ticks, lines, waits)
}

#[test]
fn a_controlled_run_pauses_steps_resumes_and_stops() {
    use Control::{Pause, Resume, Step, Stop};
    // Two ticks, pause, two waits, one step, resume (and its tick), stop.
    let (ticks, lines, _) = scripted(
        None,
        &[
            None,
            None,
            Some(Pause),
            None,
            None,
            Some(Step),
            Some(Resume),
            Some(Stop),
        ],
    );
    assert_eq!(ticks, 4);
    assert!(lines[0].starts_with("atlas run: started "), "{lines:?}");
    assert!(
        lines.iter().any(|l| l == "atlas run: paused at tick 2"),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l == "atlas run: resumed at tick 3"),
        "{lines:?}"
    );
    // The stop is answered as it is taken, before the report the run then writes.
    let n = lines.len();
    assert_eq!(lines[n - 2], "atlas run: stopped at tick 4", "{lines:?}");
    assert!(lines
        .last()
        .unwrap()
        .starts_with("atlas run: 4 ticks, 3 entities, result "));
}

#[test]
fn a_controlled_run_ends_at_its_limit_or_at_a_stop_while_paused() {
    let (ticks, _, waits) = scripted(Some(3), &[]);
    assert_eq!(ticks, 3);
    assert_eq!(waits, 3, "one wait per tick");
    let (ticks, _, _) = scripted(None, &[Some(Control::Pause), None, Some(Control::Stop)]);
    assert_eq!(ticks, 0);
}

#[test]
fn step_while_running_is_ignored_and_resume_while_running_says_nothing() {
    use Control::{Resume, Step, Stop};
    let (ticks, lines, _) = scripted(None, &[None, Some(Step), Some(Resume), Some(Stop)]);
    assert_eq!(ticks, 3, "one tick per loop, the step adds none");
    assert!(!lines.iter().any(|l| l.contains("resumed")), "{lines:?}");
}

#[test]
fn atlas_run_prints_the_report_path() {
    use atlas_runtime::project::{FailurePolicy, System};
    let p = project(1.0);
    let runner = load(p.path(), |project| {
        project.add(
            System::new("broken", |_| {
                Err(atlas_core::AtlasError::InvalidArgument("lost".into()))
            })
            .policy(FailurePolicy::FailFast),
        );
    })
    .unwrap();
    let args = atlas_runtime::RunArgs {
        folder: p.path().to_path_buf(),
        frames: Some(2),
        ..atlas_runtime::RunArgs::default()
    };
    let mut lines = Vec::new();
    let error = crate::run::run_loaded(runner, &args, &mut || None, &mut |_| {}, &mut |l| {
        lines.push(l);
    })
    .unwrap_err();
    let reports = p.path().join(atlas_runtime::REPORTS_FOLDER);
    let folders: Vec<_> = std::fs::read_dir(&reports).unwrap().collect();
    assert_eq!(folders.len(), 1);
    let folder = folders[0].as_ref().unwrap().path();
    assert_eq!(
        lines.last().unwrap(),
        &format!("atlas run: report {}", folder.display())
    );
    assert!(folder.join("report.txt").is_file());
    assert!(folder.join("log.txt").is_file());
    assert!(error.to_string().contains("lost"), "{error}");
}

const HEX: &str = "00112233445566778899aabbccddeeff";

#[test]
fn run_view_options_are_read_and_checked() {
    let view = args(&[
        "run",
        "p",
        "--control",
        "--view",
        "127.0.0.1:4000",
        "--view-token",
        HEX,
    ]);
    match parse_args(&view).unwrap() {
        Command::RunProject {
            control,
            view: Some(target),
            ..
        } => {
            assert!(control);
            assert_eq!(target.addr.to_string(), "127.0.0.1:4000");
            assert_eq!(target.token.to_hex(), HEX);
        }
        other => panic!("{other:?}"),
    }
    match parse_args(&args(&["run", "p"])).unwrap() {
        Command::RunProject { view, .. } => assert!(view.is_none()),
        other => panic!("{other:?}"),
    }
    for bad in [
        &["run", "--view", "127.0.0.1:4000"][..],
        &["run", "--view-token", HEX],
        &["run", "--view", "10.0.0.1:4000", "--view-token", HEX],
        &["run", "--view", "127.0.0.1:4000", "--view-token", "beef"],
        &["run", "--view", "--view-token", HEX],
        &["run", "--view", "127.0.0.1:4000", "--view-token"],
    ] {
        assert!(parse_args(&args(bad)).is_err(), "{bad:?}");
    }
    const {
        assert!(
            crate::RUN_PROTOCOL >= 3,
            "the Studio refuses a runner without the view"
        );
    };
    let out = execute(&args(&["capabilities"]), &std::env::temp_dir());
    assert!(
        out.stdout.iter().any(|l| l == "run --control --view"),
        "{:?}",
        out.stdout
    );
}

/// `atlas run --control --view` of `p` with `token` and `frames`, with no control line.
fn viewed(p: &Scratch, addr: std::net::SocketAddr, token: &str, frames: &str) -> crate::Outcome {
    let line = args(&[
        "run",
        ".",
        "--control",
        "--frames",
        frames,
        "--view",
        &addr.to_string(),
        "--view-token",
        token,
    ]);
    let mut output = Vec::new();
    let outcome =
        crate::run_controlled_command(&line, p.path(), &mut || None, &mut |_| {}, &mut output);
    let text = String::from_utf8(output).unwrap();
    crate::Outcome {
        stdout: text.lines().map(str::to_owned).collect(),
        ..outcome
    }
}

#[test]
fn a_view_with_a_wrong_token_is_refused() {
    use atlas_runtime::{ViewListener, ViewToken};
    let p = project(1.0);
    let listener = ViewListener::bind(ViewToken::from_bytes(vec![9; 16]).unwrap()).unwrap();
    let addr = listener.addr().unwrap();
    let studio = std::thread::spawn(move || listener.accept(std::time::Duration::from_secs(30)));
    let out = viewed(&p, addr, HEX, "3");
    assert_eq!(out.code, 1, "{out:?}");
    assert!(out.stderr[0].contains("ATL-RUN-0008"), "{:?}", out.stderr);
    assert!(out.stdout.is_empty(), "nothing ran: {:?}", out.stdout);
    assert!(studio.join().unwrap().is_err());
}

#[test]
fn atlas_run_with_a_view_sends_its_frames() {
    use atlas_runtime::{ViewListener, ViewToken};
    if !crate::run::WINDOW {
        return;
    }
    let p = project(1.0);
    let listener = ViewListener::bind(ViewToken::parse_hex(HEX).unwrap()).unwrap();
    let addr = listener.addr().unwrap();
    let studio = std::thread::spawn(move || {
        let mut view = listener.accept(std::time::Duration::from_mins(1)).unwrap();
        let mut frames = Vec::new();
        while let Some((header, pixels)) = view.read_frame().unwrap() {
            frames.push((header, pixels.len()));
        }
        frames
    });
    let out = viewed(&p, addr, HEX, "3");
    let frames = studio.join().unwrap();
    if out.stderr.iter().any(|l| l.contains("ATL-RHI-0001")) {
        return; // no graphics adapter on this machine, not even a software one
    }
    assert_eq!(out.code, 0, "{out:?}");
    assert!(out.stdout[0].starts_with("atlas run: started "), "{out:?}");
    // A loaded machine may add the hang watchdog's line after it.
    let closed = "atlas run: view closed after 3 frames, 3 frames sent";
    assert!(out.stdout.iter().any(|l| l == closed), "{out:?}");
    assert!((1..=3).contains(&frames.len()), "{frames:?}");
    for (header, len) in &frames {
        assert_eq!((header.width, header.height), (1280, 720));
        assert_eq!(*len, 1280 * 720 * 4);
    }
}
