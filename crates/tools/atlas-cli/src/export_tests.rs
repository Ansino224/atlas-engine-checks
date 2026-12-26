//! `atlas export` and `atlas clean` (build-system design, sections 6.1 and 6.2, EX-4) with a
//! stand-in runner: the method, the refusals that write nothing, the cache outside the project,
//! the MCP command and the command line. The real runner is exported and run by the tests of
//! `atlas-runner` (`tests/export.rs`).

use std::path::{Path, PathBuf};

use atlas_command::{Actor, Dispatcher, Grants, HostKind, Registry, Request};
use atlas_mcp::server::Server;
use atlas_mcp::{CmdTools, Json};
use atlas_project::{BuildProfile, ExportTarget, Preset, ProjectHost};
use atlas_reflect::Value;

use crate::export::{
    allowed_files, clean_project, export_project_with, export_value, Engine, ExportOptions, Method,
};
use crate::pe::{self, tests::image};
use crate::shipped::{faults, process_places};
use crate::testutil::Scratch;
use crate::{parse_args, register_project_commands_with, Command};

pub(crate) fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// A data project named `fall` with one scene, a stand-in runner and a cache folder, all in
/// their own scratch folder.
pub(crate) struct Rig {
    pub(crate) scratch: Scratch,
}

impl Rig {
    pub(crate) fn new() -> Self {
        let scratch = Scratch::new();
        scratch.write(
            "game/project.atl",
            "//! atlas project 1\n{ name: \"fall\", id: \"fall-1\", engine_api: \"0.1..0.2\", trust: \"full\", entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        );
        scratch.write("game/settings.atl", "//! atlas settings 1\n{}\n");
        scratch.write(
            "game/scenes/main.atl",
            "//! atlas scene 1\n{ entities: [ { id: \"ent_alone\", transform: { position: [1.0, 0.0, 0.0] } } ] }\n",
        );
        std::fs::create_dir_all(scratch.path().join("engine")).unwrap();
        std::fs::write(
            scratch.path().join("engine/atlas-runner.exe"),
            image("KERNEL32.dll"),
        )
        .unwrap();
        Self { scratch }
    }

    pub(crate) fn project(&self) -> PathBuf {
        self.scratch.path().join("game")
    }

    pub(crate) fn engine(&self) -> Engine {
        Engine::new(
            self.scratch.path().join("engine/atlas-runner.exe"),
            self.scratch.path().join("cache"),
        )
    }

    pub(crate) fn out(&self, name: &str) -> PathBuf {
        self.scratch.path().join(name)
    }

    pub(crate) fn preset(&self, out: &str) -> Preset {
        Preset {
            out: Some(self.out(out).to_string_lossy().into_owned()),
            ..Preset::default()
        }
    }
}

/// Every file under `dir`, relative with `/`, sorted.
pub(crate) fn files_under(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), base, out);
            } else {
                let relative = entry.path().strip_prefix(base).unwrap().to_owned();
                out.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn export_of_a_data_project_writes_the_runner_renamed_and_its_pack() {
    let rig = Rig::new();
    let report = export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    assert_eq!(report.method, Method::Prebuilt);
    assert_eq!(
        files_under(&rig.out("dist")),
        vec!["fall.atlaspack".to_owned(), "fall.exe".to_owned()]
    );
    assert_eq!(allowed_files("fall", false), files_under(&rig.out("dist")));
    // The runner with the identity of the game: what it loads is the same.
    let game = std::fs::read(rig.out("dist/fall.exe")).unwrap();
    assert_eq!(
        pe::read(&game).unwrap().libraries,
        pe::read(&image("KERNEL32.dll")).unwrap().libraries
    );
    let names: Vec<&str> = report.files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, vec!["fall.atlaspack", "fall.exe"]);
    let exe = report.files.iter().find(|(n, _)| n == "fall.exe").unwrap();
    assert_eq!(exe.1, game.len() as u64);
    // The pack holds what the manifest reaches: the manifest, the settings and the scene.
    let packed: Vec<&str> = report.entries.iter().map(|(p, _, _)| p.as_str()).collect();
    assert_eq!(
        packed,
        vec![
            "project.atl",
            "scenes/main.atl",
            "scenes/main.atl.cooked",
            "settings.atl"
        ]
    );
    let lines = report.lines();
    assert!(
        lines.iter().any(|l| l.contains("prebuilt runner")),
        "{lines:?}"
    );
    assert!(
        lines.last().unwrap().starts_with("atlas export: 2 files, "),
        "{lines:?}"
    );
}

#[test]
fn export_with_symbols_adds_the_runner_symbols_only() {
    let rig = Rig::new();
    std::fs::write(rig.scratch.path().join("engine/atlas_runner.pdb"), b"pdb").unwrap();
    let plain = export_project_with(&rig.project(), &rig.preset("plain"), &rig.engine()).unwrap();
    assert!(!plain
        .files
        .iter()
        .any(|(n, _)| Path::new(n).extension().is_some_and(|e| e == "pdb")));
    let preset = Preset {
        symbols: true,
        ..rig.preset("symbols")
    };
    export_project_with(&rig.project(), &preset, &rig.engine()).unwrap();
    assert_eq!(
        files_under(&rig.out("symbols")),
        allowed_files("fall", true)
    );
    assert!(files_under(&rig.out("symbols")).contains(&"atlas_runner.pdb".to_owned()));
}

#[test]
fn export_stops_on_a_missing_reference() {
    let rig = Rig::new();
    rig.scratch.write(
        "game/scenes/main.atl",
        "//! atlas scene 1\n{ entities: [ { id: \"ent_alone\", transform: { position: [1.0, 0.0, 0.0] }, Mesh: { path: \"models/gone.gltf\", texture: \"\", colour: [1.0, 1.0, 1.0, 1.0] } } ] }\n",
    );
    let before = rig.scratch.snapshot();
    let error =
        export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap_err();
    assert!(
        error.to_string().contains("models/gone.gltf"),
        "the message names the missing file: {error}"
    );
    assert!(!rig.out("dist").exists(), "nothing is written");
    let after: Vec<_> = rig
        .scratch
        .snapshot()
        .into_iter()
        .filter(|(p, _)| !p.starts_with("cache/"))
        .collect();
    assert_eq!(after, before);
}

#[test]
fn export_refuses_a_target_this_engine_does_not_build_and_a_missing_runner() {
    let rig = Rig::new();
    let web = Preset {
        target: ExportTarget::Web,
        ..rig.preset("web")
    };
    let error = export_project_with(&rig.project(), &web, &rig.engine()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0001", "{error}");
    let engine = Engine::new(rig.scratch.path().join("no-runner.exe"), rig.out("cache"));
    let error = export_project_with(&rig.project(), &rig.preset("dist"), &engine).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0002", "{error}");
    assert!(!rig.out("dist").exists());
    let no_out = Preset::default();
    let error = export_project_with(&rig.project(), &no_out, &rig.engine()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0003", "{error}");
}

#[test]
fn export_into_a_folder_with_other_files_is_refused_and_touches_nothing() {
    let rig = Rig::new();
    rig.scratch.write("dist/notes.txt", "mine");
    let error =
        export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0004", "{error}");
    assert!(error.to_string().contains("notes.txt"), "{error}");
    assert_eq!(files_under(&rig.out("dist")), vec!["notes.txt".to_owned()]);
    // A previous export of the same files is replaced.
    let rig = Rig::new();
    export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    assert_eq!(files_under(&rig.out("dist")), allowed_files("fall", false));
}

#[test]
fn export_includes_files_by_glob_and_reports_the_unused() {
    let rig = Rig::new();
    rig.scratch.write("game/extra/a.txt", "a");
    rig.scratch.write("game/extra/skip/b.txt", "b");
    rig.scratch.write("game/other/c.txt", "c");
    let preset = Preset {
        include: vec!["extra/**".to_owned()],
        exclude: vec!["extra/skip/*".to_owned()],
        ..rig.preset("dist")
    };
    let report = export_project_with(&rig.project(), &preset, &rig.engine()).unwrap();
    let packed: Vec<&str> = report.entries.iter().map(|(p, _, _)| p.as_str()).collect();
    assert!(packed.contains(&"extra/a.txt"), "{packed:?}");
    assert!(!packed.contains(&"extra/skip/b.txt"), "{packed:?}");
    assert!(
        report.unused.contains(&"other/c.txt".to_owned()),
        "{:?}",
        report.unused
    );
    assert!(report.unused.contains(&"extra/skip/b.txt".to_owned()));
    assert!(
        !report.unused.iter().any(|u| u == "export.atl"),
        "the presets are not content"
    );
}

#[test]
fn the_build_of_an_export_lives_in_the_cache_outside_the_project() {
    let rig = Rig::new();
    let report = export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    assert!(report.cache.starts_with(rig.scratch.path().join("cache")));
    assert!(
        report.cache.ends_with("release"),
        "{}",
        report.cache.display()
    );
    assert!(
        report.cache.join("build/manifest.txt").is_file(),
        "the build manifest is in the cache"
    );
    assert!(
        !rig.project().join(".atlas").exists(),
        "nothing in the project"
    );
    let debug = Preset {
        profile: BuildProfile::Debug,
        ..rig.preset("debug")
    };
    let report = export_project_with(&rig.project(), &debug, &rig.engine()).unwrap();
    assert!(report.cache.ends_with("debug"));
}

#[test]
fn atlas_clean_empties_the_cache() {
    let rig = Rig::new();
    let report = export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    // Another project's cache and the project's own notes stay.
    let other = rig
        .scratch
        .path()
        .join("cache/other-0123456789abcdef/release/keep.txt");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    std::fs::write(&other, "keep").unwrap();
    rig.scratch.write("game/.atlas/cache/stat.txt", "x");
    rig.scratch.write("game/.atlas/build/manifest.txt", "x");
    rig.scratch.write("game/.atlas/feedback/note.atl", "keep");
    let cleaned = clean_project(&rig.project(), &rig.scratch.path().join("cache")).unwrap();
    assert!(cleaned.files >= 3, "{cleaned:?}");
    assert!(cleaned.bytes > 0, "{cleaned:?}");
    assert!(!report.cache.exists(), "the project's cache is gone");
    assert!(!report.cache.parent().unwrap().exists());
    assert!(other.is_file(), "another project's cache stays");
    assert!(!rig.project().join(".atlas/cache").exists());
    assert!(!rig.project().join(".atlas/build").exists());
    assert!(rig.project().join(".atlas/feedback/note.atl").is_file());
    // Cleaning again finds nothing.
    let again = clean_project(&rig.project(), &rig.scratch.path().join("cache")).unwrap();
    assert_eq!((again.files, again.bytes), (0, 0));
    // The export is untouched and a new export rebuilds the cache.
    assert_eq!(files_under(&rig.out("dist")), allowed_files("fall", false));
    export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    assert!(report.cache.join("build/manifest.txt").is_file());
}

#[test]
fn project_export_over_mcp_equals_the_command() {
    let rig = Rig::new();
    let by_command =
        export_project_with(&rig.project(), &rig.preset("by-command"), &rig.engine()).unwrap();
    let mut registry = Registry::new();
    atlas_project::register(&mut registry).unwrap();
    register_project_commands_with(&mut registry, Some(rig.engine())).unwrap();
    let mut d = Dispatcher::new(registry, HostKind::Headless);
    d.set_default_grants(Grants::all());
    let mut host = ProjectHost::default();
    let ana = Actor::person("ana").unwrap();
    let text = |s: &str| Value::Str(s.to_owned());
    let open = Value::Struct(vec![(
        "path".into(),
        text(&rig.project().to_string_lossy()),
    )]);
    d.run(&mut host, &ana, &Request::new("project.open", open))
        .unwrap();
    let out = rig.out("by-mcp").to_string_lossy().into_owned();
    let call = Value::Struct(vec![
        ("preset".into(), text("Windows x64")),
        ("out".into(), text(&out)),
    ]);
    let value = d
        .run(&mut host, &ana, &Request::new("project.export", call))
        .unwrap()
        .value;
    let mut expected = by_command.clone();
    expected.out = rig.out("by-mcp");
    assert_eq!(value, export_value(&expected));
    for name in allowed_files("fall", false) {
        assert_eq!(
            std::fs::read(rig.out("by-command").join(&name)).unwrap(),
            std::fs::read(rig.out("by-mcp").join(&name)).unwrap(),
            "{name}"
        );
    }
    // An unknown preset is the coded refusal of the library.
    let call = Value::Struct(vec![
        ("preset".into(), text("Nope")),
        ("out".into(), text(&out)),
    ]);
    let error = d
        .run(&mut host, &ana, &Request::new("project.export", call))
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0032", "{error}");
}

#[test]
fn atlas_export_and_clean_read_their_arguments() {
    match parse_args(&args(&[
        "export", "game", "--preset", "Ship", "--out", "dist",
    ]))
    .unwrap()
    {
        Command::Export {
            folder,
            preset,
            out,
            notices,
            options,
            target,
        } => {
            assert_eq!(target, None);
            assert!(!notices);
            assert_eq!(options, ExportOptions::default());
            assert_eq!(folder, PathBuf::from("game"));
            assert_eq!(preset.as_deref(), Some("Ship"));
            assert_eq!(out, Some(PathBuf::from("dist")));
        }
        other => panic!("{other:?}"),
    }
    match parse_args(&args(&["export"])).unwrap() {
        Command::Export {
            folder,
            preset,
            out,
            notices,
            options,
            target,
        } => {
            assert_eq!(target, None);
            assert!(!notices);
            assert_eq!(options, ExportOptions::default());
            assert_eq!(folder, PathBuf::from("."));
            assert_eq!((preset, out), (None, None));
        }
        other => panic!("{other:?}"),
    }
    match parse_args(&args(&["clean", "game"])).unwrap() {
        Command::Clean { folder } => assert_eq!(folder, PathBuf::from("game")),
        other => panic!("{other:?}"),
    }
    for bad in [
        &["export", "--preset"][..],
        &["export", "--out"],
        &["export", "--zip"],
        &["export", "a", "b"],
        &["clean", "a", "b"],
        &["clean", "--all"],
    ] {
        let error = parse_args(&args(bad)).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-CLI-0001", "{bad:?}");
    }
}

/// Whether `cargo` runs on this machine.
fn cargo_available() -> bool {
    std::process::Command::new("cargo")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

#[test]
#[ignore = "a whole nested cargo build; the CI step `native project build` runs it"]
fn export_of_a_native_project_says_compiler_needed_and_builds_its_binary() {
    let scratch = Scratch::new();
    let dir = scratch.path().join("native");
    let engine_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .to_path_buf();
    atlas_project::create_native_project(&dir, &engine_root).unwrap();
    let name = atlas_project::Manifest::parse(
        "project.atl",
        &std::fs::read_to_string(dir.join("project.atl")).unwrap(),
    )
    .unwrap()
    .name;
    let preset = Preset {
        out: Some(scratch.path().join("dist").to_string_lossy().into_owned()),
        ..Preset::default()
    };
    // Without a compiler: the coded error says one is needed and names the command.
    let mut engine = Engine::new(
        scratch.path().join("unused-runner.exe"),
        scratch.path().join("cache"),
    );
    engine.cargo = "atlas-test-no-such-cargo".into();
    let error = export_project_with(&dir, &preset, &engine).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0005", "{error}");
    let message = error.to_string();
    assert!(message.contains("Rust compiler"), "{message}");
    assert!(message.contains("cargo build --release"), "{message}");
    assert!(!scratch.path().join("dist").exists(), "nothing is written");
    if !cargo_available() {
        eprintln!("SKIPPED the native build of the export: no cargo on this machine");
        return;
    }
    // With cargo: the project's own binary, built in release, renamed, beside its pack. The
    // engine's own target folder keeps the build of the engine crates between runs.
    let mut engine = Engine::new(
        scratch.path().join("unused-runner.exe"),
        scratch.path().join("cache"),
    );
    engine.native_target = Some(engine_root.join("target").join("native-template-test"));
    engine.places = process_places();
    engine.cargo_env = vec![("CARGO_NET_OFFLINE".into(), "true".into())];
    let report = export_project_with(&dir, &preset, &engine).unwrap();
    assert_eq!(report.method, Method::Native);
    assert!(
        report
            .lines()
            .iter()
            .any(|l| l.contains("native build (needs a Rust compiler)")),
        "{:?}",
        report.lines()
    );
    assert_eq!(
        files_under(&scratch.path().join("dist")),
        allowed_files(&name, false)
    );
    // It needs no VC++ runtime, names no folder of this machine and holds no build time.
    let bytes = std::fs::read(scratch.path().join(format!("dist/{name}.exe"))).unwrap();
    let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
    assert_eq!(
        faults(&bytes, &[home.as_path(), engine_root.as_path()]),
        Vec::<String>::new()
    );
    let stamp = u64::from(crate::pe::read(&bytes).unwrap().time_stamp);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    assert!(now.abs_diff(stamp) > 86_400, "the build time: {stamp}");
    // The exported binary plays its pack: nothing of the project folder is read.
    let user = scratch.path().join("user");
    std::fs::create_dir_all(&user).unwrap();
    let output = std::process::Command::new(scratch.path().join(format!("dist/{name}.exe")))
        .args(["--frames", "3"])
        .current_dir(&user)
        .env("APPDATA", &user)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    // Its folder run still works (`--verify`), and without its pack it says so as a runner does.
    crate::export_verify::verify_export(&dir, &report).unwrap();
    std::fs::remove_file(scratch.path().join(format!("dist/{name}.atlaspack"))).unwrap();
    let output = std::process::Command::new(scratch.path().join(format!("dist/{name}.exe")))
        .args(["--headless", "--frames", "3"])
        .current_dir(&user)
        .env("APPDATA", &user)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{said}");
    assert!(
        said.contains("ATL-PROJECT-0005") && said.contains(&format!("{name}.atlaspack")),
        "{said}"
    );
}

#[test]
fn the_pack_names_the_features_its_content_needs() {
    let features = |files: &[(&str, &str)]| {
        let rig = Rig::new();
        for (path, text) in files {
            rig.scratch.write(&format!("game/{path}"), text);
        }
        export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
        let bytes = std::fs::read(rig.out("dist/fall.atlaspack")).unwrap();
        let pack = atlas_assets::PackReader::open("fall.atlaspack", &bytes).unwrap();
        pack.manifest().features.clone()
    };
    assert!(features(&[]).is_empty());
    assert_eq!(
        features(&[("scripts/a.as", "void tick() {}\n")]),
        vec!["scripts".to_owned()]
    );
    assert_eq!(
        features(&[("scripts/a.lua", "-- nothing\n")]),
        vec!["lua".to_owned()]
    );
    assert_eq!(
        features(&[("scripts/a.ats", "#! atlas script 1\n")]),
        vec!["ats".to_owned()]
    );
    assert_eq!(
        features(&[
            ("scripts/a.lua", "-- nothing\n"),
            ("scripts/b.as", "void tick() {}\n"),
            ("scripts/c.as", "void tick() {}\n"),
        ]),
        vec!["lua".to_owned(), "scripts".to_owned()]
    );
}

#[test]
fn the_cache_base_follows_the_environment_in_order() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |key: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| std::ffi::OsString::from(v))
        }
    };
    let all = env(&[
        ("LOCALAPPDATA", "L"),
        ("XDG_CACHE_HOME", "X"),
        ("HOME", "H"),
    ]);
    assert_eq!(
        crate::export::cache_base_from(all).unwrap(),
        Path::new("L").join("Atlas Engine").join("cache")
    );
    let xdg = env(&[("LOCALAPPDATA", ""), ("XDG_CACHE_HOME", "X"), ("HOME", "H")]);
    assert_eq!(
        crate::export::cache_base_from(xdg).unwrap(),
        Path::new("X").join("atlas/cache")
    );
    let home = env(&[("HOME", "H")]);
    assert_eq!(
        crate::export::cache_base_from(home).unwrap(),
        Path::new("H").join(".cache").join("atlas/cache")
    );
    let error = crate::export::cache_base_from(env(&[])).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0009");
}

/// An MCP server on the project of `rig` (every grant, the stand-in engine), project open.
pub(crate) fn mcp_server(rig: &Rig) -> Server<CmdTools> {
    let mut registry = Registry::new();
    atlas_project::register(&mut registry).unwrap();
    register_project_commands_with(&mut registry, Some(rig.engine())).unwrap();
    let tools = CmdTools::with_registry(&rig.project(), registry, Grants::all()).unwrap();
    let mut server = Server::new(tools);
    let init = r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#;
    server.handle_line(init).unwrap();
    let open = mcp_run(&mut server, "project.open", r#"{"path":"."}"#);
    assert!(open.get("value").is_some(), "{open:?}");
    server
}

/// The `structuredContent` of `cmd.run` with `command` and the JSON object `args`.
pub(crate) fn mcp_run(server: &mut Server<CmdTools>, command: &str, args: &str) -> Json {
    let line = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"cmd.run","arguments":{{"command":"{command}","args":{args}}}}}}}"#
    );
    let reply = atlas_mcp::parse(&server.handle_line(&line).unwrap()).unwrap();
    reply
        .get("result")
        .and_then(|r| r.get("structuredContent"))
        .cloned()
        .unwrap_or(Json::Null)
}

/// `project.export` over MCP into `out`.
fn mcp_export(server: &mut Server<CmdTools>, out: &str) -> Json {
    let out = atlas_mcp::write(&Json::Str(out.to_owned())).unwrap();
    mcp_run(
        server,
        "project.export",
        &format!(r#"{{"preset":"Windows x64","out":{out}}}"#),
    )
}

/// The coded refusal of a path argument outside the served folder; nothing was built.
fn assert_refused_before_writing(rig: &Rig, result: &Json) {
    assert_eq!(
        result.get("code"),
        Some(&Json::Str("ATL-MCP-0007".to_owned())),
        "{result:?}"
    );
    assert!(!rig.scratch.path().join("cache").exists(), "{result:?}");
}

#[test]
fn project_export_over_mcp_refuses_an_out_path_outside_the_served_folder() {
    let rig = Rig::new();
    let mut server = mcp_server(&rig);
    for out in [rig.out("stolen"), rig.out("deep/stolen")] {
        let result = mcp_export(&mut server, &out.to_string_lossy());
        assert_refused_before_writing(&rig, &result);
        assert!(!out.exists(), "{}", out.display());
    }
    // The served folder itself is not a folder inside it.
    for out in [rig.project(), PathBuf::from("."), PathBuf::new()] {
        let result = mcp_export(&mut server, &out.to_string_lossy());
        assert_refused_before_writing(&rig, &result);
    }
}

#[test]
fn project_export_over_mcp_refuses_dot_dot_escape() {
    let rig = Rig::new();
    let mut server = mcp_server(&rig);
    let escapes = [
        "../escaped".to_owned(),
        "..".to_owned(),
        "dist/../../escaped".to_owned(),
        "./dist/sub/../../../escaped".to_owned(),
        rig.project()
            .join("../escaped")
            .to_string_lossy()
            .into_owned(),
        rig.project()
            .join("dist/../../escaped")
            .to_string_lossy()
            .into_owned(),
    ];
    for out in &escapes {
        let result = mcp_export(&mut server, out);
        assert_refused_before_writing(&rig, &result);
    }
    assert!(!rig.out("escaped").exists());
}

#[test]
fn project_export_over_mcp_accepts_a_folder_inside() {
    let rig = Rig::new();
    let mut server = mcp_server(&rig);
    let result = mcp_export(&mut server, "dist");
    assert!(result.get("value").is_some(), "{result:?}");
    assert_eq!(
        files_under(&rig.project().join("dist")),
        allowed_files("fall", false)
    );
    // A `..` that stays inside, and an absolute folder inside, are the same folder rules.
    let result = mcp_export(&mut server, "builds/../win");
    assert!(result.get("value").is_some(), "{result:?}");
    assert!(rig.project().join("win/fall.exe").is_file());
    let inside = rig.project().join("abs/win");
    let result = mcp_export(&mut server, &inside.to_string_lossy());
    assert!(result.get("value").is_some(), "{result:?}");
    assert!(inside.join("fall.exe").is_file());
}

/// Makes the junction `link` to the folder `target` (no privilege needed, unlike a symbolic link).
#[cfg(windows)]
fn junction(link: &Path, target: &Path) {
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
}

/// A junction inside the served folder that points outside it is followed before the check:
/// neither an export nor a new project goes through it, nor through a junction whose target is
/// gone.
#[cfg(windows)]
#[test]
fn mcp_paths_through_a_junction_out_of_the_served_folder_are_refused() {
    let rig = Rig::new();
    let elsewhere = rig.out("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let link = rig.project().join("link");
    junction(&link, &elsewhere);
    let gone = rig.out("gone");
    std::fs::create_dir_all(&gone).unwrap();
    let dangling = rig.project().join("dangling");
    junction(&dangling, &gone);
    std::fs::remove_dir(&gone).unwrap();
    let mut server = mcp_server(&rig);
    let result = mcp_export(&mut server, "dangling/dist");
    assert_refused_before_writing(&rig, &result);
    assert!(!gone.exists());
    std::fs::remove_dir(&dangling).unwrap();
    let result = mcp_export(&mut server, "link/dist");
    assert_refused_before_writing(&rig, &result);
    let result = mcp_run(
        &mut server,
        "project.create",
        r#"{"path":"link/made","template":"data"}"#,
    );
    assert_refused_before_writing(&rig, &result);
    assert_eq!(files_under(&elsewhere), Vec::<String>::new());
    std::fs::remove_dir(&link).unwrap();
}

/// Every text argument of a remote command whose name says "file system path" is listed here
/// with how it is held to the served folder; a new one fails this test until it is pinned in
/// atlas-mcp `served_paths` (or shown to be no file path) and added.
#[test]
fn every_remote_path_argument_is_held_to_the_served_folder() {
    let mut registry = Registry::new();
    atlas_project::register(&mut registry).unwrap();
    register_project_commands_with(&mut registry, None).unwrap();
    let names = [
        "path", "out", "dir", "folder", "file", "dest", "to", "from", "target", "root", "input",
    ];
    let mut found = Vec::new();
    for spec in registry.specs().filter(|s| s.remote) {
        let atlas_command::Schema::Object(fields) = &spec.args else {
            continue;
        };
        for field in fields {
            if names.contains(&field.name.as_str())
                && matches!(field.schema, atlas_command::Schema::Str)
            {
                found.push(format!("{} {}", spec.id, field.name));
            }
        }
    }
    found.sort();
    assert_eq!(
        found,
        [
            "project.capture input", // served_paths::below
            "project.capture out",   // served_paths::below
            "project.create path",   // served_paths::new_project_path: plain parts, below
            "project.export out",    // served_paths::below
            "project.open path",     // served_paths::open_path: the served folder only
            "scene.entity.set path", // a property path such as stats.armor, no file
            "scene.open path",       // atlas-project valid_path: relative, no `..`, ends in .atl
        ]
    );
}
