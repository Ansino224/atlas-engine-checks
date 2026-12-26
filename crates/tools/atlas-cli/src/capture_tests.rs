//! The picture of a run at a tick from the command line (`atlas run --capture`) and from the
//! registry (`project.capture`), and how the options reach a project's own binary and tests. The
//! pictures are small and drawn on the software adapter; a machine without one is refused with
//! the adapter's code, which the tests accept after saying so.

use std::ffi::OsString;
use std::path::PathBuf;

use atlas_command::{Actor, Dispatcher, Grants, HostKind, Registry, Request, Tier};
use atlas_core::Result;
use atlas_image::Image;
use atlas_mcp::server::Server;
use atlas_mcp::{CmdTools, Json};
use atlas_project::ProjectHost;
use atlas_reflect::Value;

use crate::cli::{execute, parse_args, Command};
use crate::export_tests::mcp_run;
use crate::native::{cargo_invocation, NativeRun};
use crate::project_test::{native_invocation, NativeTest};
use crate::register_project_commands;
use crate::testutil::Scratch;

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn text(s: &str) -> Value {
    Value::Str(s.to_owned())
}

/// A data project whose block `scripts/move.as` moves along x while the action `go` is held.
fn project() -> Scratch {
    let scratch = Scratch::new();
    assert_eq!(execute(&args(&["new", "game"]), scratch.path()).code, 0);
    scratch.write(
        "game/scenes/main.atl",
        "//! atlas scene 1\n{ entities: [\n\
         { id: \"ent_block1\", transform: { position: [0.0, 0.0, 0.0] }, Look: { r: 0.9, g: 0.1, b: 0.1 } },\n\
         { id: \"ent_camera\", transform: { position: [0.0, 0.5, 3.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 0.0 } },\n\
         ] }\n",
    );
    scratch.write(
        "game/scripts/move.as",
        "void tick(LocalTransform& t) { if (t.translation.z < 1.0 && action_down(\"go\")) { t.translation.x += 0.1; } }\n",
    );
    scratch.write(
        "game/tests/go.scenario.atl",
        "//! atlas scenario 1\n{ steps: [ { input: { action: \"go\", value: 1.0 } }, { wait: { ticks: 9 } } ] }\n",
    );
    scratch
}

/// Whether `error` says that the machine has no software adapter (said, and the test stops).
fn no_adapter(error: &str) -> bool {
    let none = error.contains("ATL-RHI-0001");
    if none {
        eprintln!("skipping the GPU half: {error}"); // api-style: allow(print) a skipped test says so
    }
    none
}

fn image(scratch: &Scratch, file: &str) -> Image {
    Image::from_png(&std::fs::read(scratch.path().join(file)).unwrap()).unwrap()
}

#[test]
fn atlas_run_writes_the_pictures_of_its_ticks() {
    let scratch = project();
    let run = |extra: &[&str]| {
        let mut all = vec!["run", "game", "--capture-size", "48x27"];
        all.extend_from_slice(extra);
        execute(&args(&all), scratch.path())
    };
    // The input of a scenario, as of a recording: two pictures of one run, of nine ticks.
    let out = run(&[
        "--replay",
        "game/tests/go.scenario.atl",
        "--capture",
        "0:shots/rest.png",
        "--capture",
        "9:shots/moved.png",
    ]);
    if no_adapter(&out.stderr.join("\n")) {
        return;
    }
    assert_eq!(out.code, 0, "{:?} {:?}", out.stdout, out.stderr);
    let captured: Vec<&String> = out
        .stdout
        .iter()
        .filter(|l| l.starts_with("atlas run: captured tick "))
        .collect();
    assert_eq!(captured.len(), 2, "{:?}", out.stdout);
    assert!(captured[1].contains("tick 9 to") && captured[1].contains("(48x27, software-"));
    assert!(
        out.stdout.last().unwrap().starts_with("atlas run: 9 ticks"),
        "{:?}",
        out.stdout
    );
    let (rest, moved) = (
        image(&scratch, "shots/rest.png"),
        image(&scratch, "shots/moved.png"),
    );
    assert_eq!((rest.width(), rest.height()), (48, 27));
    assert!(rest != moved, "the input moved the block");
}

#[test]
fn atlas_run_refuses_bad_captures() {
    for bad in [
        &["run", "--capture"][..],
        &["run", "--capture", "jump.png"],
        &["run", "--capture", "3:jump.txt"],
        &["run", "--capture-size", "0x9"],
        &["run", "--capture-adapter", "fast"],
        &["run", "--capture", "3:a.png", "--window"],
        &["run", "--capture", "3:a.png", "--control"],
        &["run", "--capture", "3:a.png", "--frames", "2"],
        &[
            "run",
            "--capture",
            "3:a.png",
            "--view",
            "127.0.0.1:9",
            "--view-token",
            "00112233445566778899aabbccddeeff",
        ],
        &["run", "--captures", "3:a.png"],
        &["test", "--adapter"],
        &["test", "--adapter", "fast"],
    ] {
        let error = parse_args(&args(bad)).unwrap_err().to_string();
        assert!(error.contains("ATL-CLI-0001"), "{bad:?}: {error}");
    }
    // A scenario that does not read is the error of the run.
    let scratch = project();
    scratch.write("bad.scenario.atl", "//! atlas scenario 1\n{ steps: 3 }\n");
    let out = execute(
        &args(&["run", "game", "--replay", "bad.scenario.atl"]),
        scratch.path(),
    );
    assert_eq!(out.code, 1);
    assert!(out.stderr[0].contains("ATL-TEST-0001"), "{:?}", out.stderr);
    // A project's own binary reads recordings: it is given no scenario.
    scratch.write("game/Cargo.toml", "[package]\n");
    let out = execute(
        &args(&["run", "game", "--replay", "game/tests/go.scenario.atl"]),
        scratch.path(),
    );
    assert_eq!(out.code, 2);
    assert!(out.stderr[0].contains("ATL-CLI-0001"), "{:?}", out.stderr);
}

#[test]
fn a_native_project_is_given_the_options_of_its_pictures() {
    let line = [
        "run",
        "game",
        "--capture",
        "3:a.png",
        "--capture-size",
        "64x36",
        "--capture-adapter",
        "card",
    ];
    let Command::RunProject { options, .. } = parse_args(&args(&line)).unwrap() else {
        panic!("a run");
    };
    let (_, cargo) = cargo_invocation(
        std::path::Path::new("game"),
        &NativeRun::default(),
        &options,
    );
    let cargo: Vec<String> = cargo
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(cargo[cargo.len() - 6..], line[2..], "{cargo:?}");
    let Command::ProjectTest { args } = parse_args(&args(&[
        "test",
        "--adapter",
        "card",
        "--json",
        "out/r.json",
    ]))
    .unwrap() else {
        panic!("a test");
    };
    let run = NativeTest {
        cargo: OsString::from("cargo"),
        bless: false,
        filter: None,
        reason: None,
        adapter: args.adapter,
        images: Some(PathBuf::from("out")),
    };
    let (_, _, env) = native_invocation(&run);
    assert!(
        env.contains(&("ATLAS_TEST_ADAPTER".into(), "card".into())),
        "{env:?}"
    );
    assert!(
        env.contains(&("ATLAS_TEST_IMAGES".into(), "out".into())),
        "{env:?}"
    );
}

#[test]
fn a_missing_reference_is_drawn_beside_the_report() {
    let scratch = project();
    scratch.write(
        "game/tests/look.scenario.atl",
        "//! atlas scenario 1\n{ steps: [ { capture: { name: \"look\", tick: 0, size: [32, 18] } } ] }\n",
    );
    let out = execute(
        &args(&["test", "game", "--filter", "look", "--json", "out/r.json"]),
        scratch.path(),
    );
    assert_eq!(out.code, 0, "{:?}", out.stdout);
    assert!(
        out.stdout[0].starts_with("SKIP look: ATL-TEST-001"),
        "{:?}",
        out.stdout
    );
    if out.stdout[0].contains("ATL-TEST-0011") {
        return;
    }
    let drawn = std::fs::read_dir(scratch.path().join("out"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .find(|n| n.starts_with("look.software-") && n.ends_with(".actual.png"));
    assert!(drawn.is_some());
}

/// `project.capture` on the project in `dir`.
fn capture(dir: &std::path::Path, args: Value) -> Result<Value> {
    let mut registry = Registry::new();
    atlas_project::register(&mut registry).unwrap();
    register_project_commands(&mut registry).unwrap();
    let mut dispatcher = Dispatcher::new(registry, HostKind::Headless);
    dispatcher.set_default_grants(Grants::all());
    assert_eq!(dispatcher.spec("project.capture").unwrap().tier, Tier::Run);
    let ana = Actor::person("ana").unwrap();
    let mut host = ProjectHost::default();
    let path = Value::Struct(vec![("path".into(), text(&dir.to_string_lossy()))]);
    dispatcher.run(&mut host, &ana, &Request::new("project.open", path))?;
    let done = dispatcher.run(&mut host, &ana, &Request::new("project.capture", args))?;
    Ok(done.value)
}

#[test]
fn the_capture_command_takes_one_picture() {
    let scratch = project();
    let dir = scratch.path().join("game");
    let fields = |extra: &[(&str, Value)]| {
        let mut all = vec![
            ("tick".to_owned(), Value::Int(9)),
            ("out".to_owned(), text("shots/nine.png")),
            ("width".to_owned(), Value::Int(48)),
            ("height".to_owned(), Value::Int(27)),
        ];
        for (name, value) in extra {
            all.retain(|(n, _)| n != name);
            all.push(((*name).to_owned(), value.clone()));
        }
        Value::Struct(all)
    };
    // What it refuses, before it runs anything.
    for (name, value) in [
        ("out", text("shots/nine.atl")),
        ("out", text("project.atl")),
        ("tick", Value::Int(-1)),
        ("tick", Value::Int(400_000)),
        ("width", Value::Int(0)),
        ("height", Value::Int(5000)),
        ("adapter", text("fast")),
        ("input", text("tests/none.scenario.atl")),
    ] {
        let refused = capture(&dir, fields(&[(name, value.clone())]));
        assert!(refused.is_err(), "{name} {value:?}");
        assert!(!dir.join("shots").exists(), "{name}");
    }
    let done = match capture(&dir, fields(&[("input", text("tests/go.scenario.atl"))])) {
        Ok(done) => done,
        Err(e) if no_adapter(&e.to_string()) => return,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(done.field("tick"), Some(&Value::Int(9)));
    assert_eq!(done.field("width"), Some(&Value::Int(48)));
    let Some(Value::Str(adapter)) = done.field("adapter") else {
        panic!("{done:?}");
    };
    assert!(adapter.starts_with("software-"), "{adapter}");
    let Some(Value::Str(path)) = done.field("path") else {
        panic!("{done:?}");
    };
    assert_eq!(PathBuf::from(path), dir.join("shots/nine.png"));
    let picture = image(&scratch, "game/shots/nine.png");
    assert_eq!((picture.width(), picture.height()), (48, 27));
    // A project with its own crate is run by its own binary.
    scratch.write("game/Cargo.toml", "[package]\n");
    let error = capture(&dir, fields(&[])).unwrap_err().to_string();
    assert!(error.contains("ATL-CLI-0001"), "{error}");
}

#[test]
fn a_capture_of_a_recording_reads_the_slot_the_recording_kept() {
    let scratch = project();
    let dir = scratch.path().join("game");
    scratch.write(
        "game/scripts/open.as",
        "int runs = 0;\nvoid tick() { runs += 1; if (runs == 3) { load_slot(\"old\"); } }\n",
    );
    let open = || crate::run::load(&dir, |_| {}).unwrap();
    // The person holds the action for nine ticks and saves, then plays a recorded run.
    let walked = atlas_test::Scenario::from_atl(
        "go",
        &std::fs::read_to_string(dir.join("tests/go.scenario.atl")).unwrap(),
    )
    .unwrap();
    let mut person = open();
    person.replay(&walked.recording().unwrap()).unwrap();
    for _ in 0..9 {
        person.step().unwrap();
    }
    let state = person.capture_state().unwrap();
    let mut saver = open();
    saver.restore_state(&state).unwrap();
    saver.save_slot("old").unwrap();
    let mut run = open();
    run.record();
    for _ in 0..4 {
        run.step().unwrap();
    }
    let places = run.places().unwrap();
    run.write_recording(&dir.join("play.atl")).unwrap();
    assert!(dir.join("play.atl.slots/old.atlsave").is_file());
    // The slot is gone: the replay behind the capture still loads what the run loaded.
    assert!(saver.delete_slot("old").unwrap());
    let mut replay = open();
    crate::cli_run::replay(&mut replay, &dir.join("play.atl")).unwrap();
    for _ in 0..4 {
        replay.step().unwrap();
    }
    assert_eq!(replay.places().unwrap(), places);
    assert!(places.iter().any(|(_, at)| at[0] > 0.5), "{places:?}");
    let args = Value::Struct(vec![
        ("tick".to_owned(), Value::Int(4)),
        ("out".to_owned(), text("shots/old.png")),
        ("input".to_owned(), text("play.atl")),
    ]);
    match capture(&dir, args) {
        Ok(done) => assert_eq!(done.field("tick"), Some(&Value::Int(4))),
        Err(e) => assert!(no_adapter(&e.to_string()), "{e}"),
    }
}

#[test]
fn an_mcp_client_captures_below_the_served_folder_only() {
    let scratch = project();
    let dir = scratch.path().join("game");
    scratch.write(
        "secret.scenario.atl",
        "//! atlas scenario 1
{ steps: [] }
",
    );
    let mut registry = Registry::new();
    atlas_project::register(&mut registry).unwrap();
    register_project_commands(&mut registry).unwrap();
    let tools = CmdTools::with_registry(&dir, registry, Grants::all()).unwrap();
    let mut server = Server::new(tools);
    let init = r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#;
    server.handle_line(init).unwrap();
    mcp_run(&mut server, "project.open", r#"{"path":"."}"#);
    let outside = scratch.path().join("out.png");
    let secret = scratch.path().join("secret.scenario.atl");
    let json = |path: &str| atlas_mcp::write(&Json::Str(path.to_owned())).unwrap();
    for (out, input) in [
        ("../out.png", "tests/go.scenario.atl"),
        (&*outside.to_string_lossy(), "tests/go.scenario.atl"),
        ("a.png", "../secret.scenario.atl"),
        ("a.png", &*secret.to_string_lossy()),
    ] {
        let args = format!(
            r#"{{"tick":0,"out":{},"input":{}}}"#,
            json(out),
            json(input)
        );
        let result = mcp_run(&mut server, "project.capture", &args);
        assert_eq!(
            result.get("code"),
            Some(&Json::Str("ATL-MCP-0007".to_owned())),
            "{out} {input}: {result:?}"
        );
    }
    assert!(!outside.exists() && !dir.join("a.png").exists());
}
