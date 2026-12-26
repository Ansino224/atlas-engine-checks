//! The options of an export and what its report says about them: the licence notices (off by
//! default, owner decision 2026-12-02) and the real build profile of the executable it ships.

use std::path::{Path, PathBuf};

use atlas_mcp::Json;
use atlas_project::{BuildProfile, ExportTarget, Preset};
use atlas_reflect::Value;

use crate::export::{
    allowed_files, command_preset, export_project_with, export_value, profile_of, Engine,
    NOTICES_FILE,
};
use crate::export_tests::{args, files_under, mcp_run, mcp_server, Rig};
use crate::shipped::{host, target};
use crate::{parse_args, Command};

/// The preset of `rig` into `out` with the notices.
fn with_notices(rig: &Rig, out: &str) -> Preset {
    Preset {
        notices: true,
        ..rig.preset(out)
    }
}

/// The line about the missing notices.
fn is_notices_line(line: &str) -> bool {
    line.contains("third-party notices not included")
        && line.contains("distributed")
        && line.contains("--notices")
}

#[test]
fn an_export_writes_no_notices_by_default() {
    let rig = Rig::new();
    let report = export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    let names = ["fall.atlaspack", "fall.exe"];
    assert_eq!(files_under(&rig.out("dist")), names);
    assert_eq!(allowed_files("fall", false), names);
    assert!(!report.notices);
    let lines = report.lines();
    assert_eq!(
        lines.iter().filter(|l| is_notices_line(l)).count(),
        1,
        "one line says a distributed game needs them: {lines:?}"
    );
    assert_eq!(
        export_value(&report).field("notices"),
        Some(&Value::Bool(false))
    );
}

#[test]
fn a_preset_of_export_atl_without_the_field_writes_no_notices() {
    let rig = Rig::new();
    rig.scratch.write(
        "game/export.atl",
        "//! atlas export 1\n{ presets: [ { name: \"Ship\", target: \"windows-x64\", out: \"../dist\" }, { name: \"Full\", target: \"windows-x64\", out: \"../full\", notices: true } ] }\n",
    );
    for (name, notices) in [("Ship", false), ("Full", true)] {
        let preset = atlas_project::export_preset(&rig.project(), Some(name)).unwrap();
        let report = export_project_with(&rig.project(), &preset, &rig.engine()).unwrap();
        assert_eq!(report.notices, notices, "{name}");
        assert_eq!(report.out.join(NOTICES_FILE).exists(), notices, "{name}");
    }
}

#[test]
fn the_notices_option_writes_them() {
    let rig = Rig::new();
    let preset = with_notices(&rig, "dist");
    let report = export_project_with(&rig.project(), &preset, &rig.engine()).unwrap();
    assert_eq!(
        files_under(&rig.out("dist")),
        [NOTICES_FILE, "fall.atlaspack", "fall.exe"]
    );
    assert!(report.notices);
    let lines = report.lines();
    assert!(!lines.iter().any(|l| is_notices_line(l)), "{lines:?}");
    assert_eq!(
        export_value(&report).field("notices"),
        Some(&Value::Bool(true))
    );
    let notices = std::fs::read_to_string(rig.out(&format!("dist/{NOTICES_FILE}"))).unwrap();
    assert!(
        notices.contains("SIL Open Font License"),
        "the default font"
    );
    assert!(notices.contains("wgpu"), "a crate of the runner");
    assert!(
        !notices.contains("The Inter Project Authors"),
        "the Studio's fonts are not in a game"
    );
    // An export with the notices over one without them adds the file.
    export_project_with(&rig.project(), &rig.preset("again"), &rig.engine()).unwrap();
    export_project_with(&rig.project(), &with_notices(&rig, "again"), &rig.engine()).unwrap();
    assert!(rig.out("again").join(NOTICES_FILE).is_file());
}

#[test]
fn the_notices_option_is_read_on_the_command_line() {
    let read = |items: &[&str]| {
        let args: Vec<String> = items.iter().map(|s| (*s).to_owned()).collect();
        parse_args(&args).unwrap()
    };
    for items in [
        &["export", "--notices"][..],
        &["export", "game", "--notices", "--out", "dist"],
    ] {
        assert!(
            matches!(read(items), Command::Export { notices: true, .. }),
            "{items:?}"
        );
    }
    assert!(matches!(
        read(&["export", "game"]),
        Command::Export { notices: false, .. }
    ));
    // It turns the preset's on and never off.
    let rig = Rig::new();
    rig.scratch.write(
        "game/export.atl",
        "//! atlas export 1\n{ presets: [ { name: \"Ship\", target: \"windows-x64\", out: \"a\" }, { name: \"Full\", target: \"windows-x64\", out: \"a\", notices: true } ] }\n",
    );
    for (name, option, notices) in [
        ("Ship", false, false),
        ("Ship", true, true),
        ("Full", false, true),
    ] {
        let out = Some(PathBuf::from("b"));
        let preset = command_preset(&rig.project(), Some(name), out, option, None).unwrap();
        assert_eq!(preset.notices, notices, "{name} {option}");
        assert_eq!(preset.out.as_deref(), Some("b"));
    }
}

/// The notices of an earlier export with the option are a file this export does not write: the
/// export is refused and nothing is deleted.
#[test]
fn stale_notices_are_refused_and_stay() {
    let rig = Rig::new();
    export_project_with(&rig.project(), &with_notices(&rig, "dist"), &rig.engine()).unwrap();
    let before = std::fs::read(rig.out("dist").join(NOTICES_FILE)).unwrap();
    let error =
        export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0004", "{error}");
    assert!(error.to_string().contains(NOTICES_FILE), "{error}");
    assert_eq!(
        std::fs::read(rig.out("dist").join(NOTICES_FILE)).unwrap(),
        before
    );
}

#[test]
fn project_export_over_mcp_says_whether_the_notices_are_included() {
    let rig = Rig::new();
    let mut server = mcp_server(&rig);
    for (args, notices) in [
        (r#"{"out":"plain"}"#, false),
        (r#"{"out":"none","notices":false}"#, false),
        (r#"{"out":"full","notices":true}"#, true),
    ] {
        let result = mcp_run(&mut server, "project.export", args);
        let value = result.get("value").unwrap_or(&Json::Null);
        assert_eq!(value.get("notices"), Some(&Json::Bool(notices)), "{args}");
        let Some(Json::Array(notes)) = value.get("notes") else {
            panic!("{result:?}")
        };
        let said = notes
            .iter()
            .any(|n| matches!(n, Json::Str(line) if is_notices_line(line)));
        assert_eq!(said, !notices, "{args}: {notes:?}");
    }
    let folder = rig.project().join("full");
    assert!(folder.join(NOTICES_FILE).is_file());
}

/// MF-4 (MCP audit 2026-12-04): `project.export` over MCP takes `verify` as `--verify` does; the
/// stand-in runner cannot be played, so only the argument is checked here (the mapping to the
/// export's options is `export_options_of`, below; `atlas-runner` verifies real exports).
#[test]
fn project_export_over_mcp_takes_verify() {
    let rig = Rig::new();
    let mut server = mcp_server(&rig);
    let done = mcp_run(
        &mut server,
        "project.export",
        r#"{"out":"plain","verify":false}"#,
    );
    assert!(done.get("value").is_some(), "{done:?}");
}

/// The arguments of `project.export` give the export's checks as the options of the command line.
#[test]
fn export_options_of_reads_strict_and_verify() {
    use crate::project_commands::export_options_of;
    let args = |fields: &[(&str, bool)]| {
        Value::Struct(
            fields
                .iter()
                .map(|(name, on)| ((*name).to_owned(), Value::Bool(*on)))
                .collect(),
        )
    };
    let options = |strict, verify| crate::export::ExportOptions { strict, verify };
    assert_eq!(export_options_of(&args(&[])), options(false, false));
    assert_eq!(
        export_options_of(&args(&[("strict", true)])),
        options(true, false)
    );
    assert_eq!(
        export_options_of(&args(&[("verify", true)])),
        options(false, true)
    );
    assert_eq!(
        export_options_of(&args(&[("strict", false), ("verify", true)])),
        options(false, true)
    );
    assert_eq!(
        export_options_of(&args(&[("strict", true), ("verify", false)])),
        options(true, false)
    );
}

/// The profile a runner's folder names is the one of the layouts the engine builds.
#[test]
fn the_profile_of_a_runner_is_the_one_of_its_folder() {
    for (path, profile) in [
        ("target/debug/atlas-runner.exe", Some(BuildProfile::Debug)),
        (
            "target/release/atlas-runner.exe",
            Some(BuildProfile::Release),
        ),
        (
            "target/profiling/atlas-runner.exe",
            Some(BuildProfile::Profiling),
        ),
        ("target/ci-release/atlas-runner.exe", None),
        ("engine/bin/atlas-runner.exe", None),
        ("release/bin/atlas-runner.exe", None),
        ("atlas-runner.exe", None),
    ] {
        assert_eq!(profile_of(Path::new(path)), profile, "{path}");
    }
}

#[test]
fn the_report_names_the_runners_real_profile() {
    let rig = Rig::new();
    let runner = |folder: &str| -> PathBuf {
        let dir = rig.scratch.path().join("engine").join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("atlas-runner.exe"),
            crate::pe::tests::image("a.dll"),
        )
        .unwrap();
        dir.join("atlas-runner.exe")
    };
    for (folder, wanted, profile, said, warned) in [
        (
            "debug",
            BuildProfile::Release,
            Some(BuildProfile::Debug),
            "windows-x64 debug,",
            true,
        ),
        (
            "release",
            BuildProfile::Release,
            Some(BuildProfile::Release),
            "windows-x64 release,",
            false,
        ),
        (
            "release",
            BuildProfile::Debug,
            Some(BuildProfile::Release),
            "windows-x64 release,",
            true,
        ),
        (
            "debug",
            BuildProfile::Debug,
            Some(BuildProfile::Debug),
            "windows-x64 debug,",
            false,
        ),
        (
            "bin",
            BuildProfile::Release,
            None,
            "windows-x64 unknown,",
            true,
        ),
    ] {
        let engine = Engine::new(runner(folder), rig.scratch.path().join("cache"));
        let preset = Preset {
            profile: wanted,
            ..rig.preset("dist")
        };
        let report = export_project_with(&rig.project(), &preset, &engine).unwrap();
        assert_eq!(report.profile, profile, "{folder}");
        assert_eq!(report.preset_profile, wanted);
        let lines = report.lines();
        assert!(lines[0].contains(said), "{folder}: {lines:?}");
        let warning = lines.iter().find(|l| l.contains("warning:"));
        assert_eq!(warning.is_some(), warned, "{folder}: {lines:?}");
        if let Some(line) = warning {
            let asked = format!("the preset asks for {}", wanted.key());
            assert!(line.contains(&asked), "{line}");
        }
        let key = profile.map_or("unknown", BuildProfile::key);
        let value = export_value(&report);
        assert_eq!(value.field("profile"), Some(&Value::Str(key.to_owned())));
        assert_eq!(
            value.field("preset_profile"),
            Some(&Value::Str(wanted.key().to_owned()))
        );
    }
}

/// The runner of another target is in `runners/<target>/` beside the engine's own, and its
/// profile is the one of the engine's folder.
#[test]
fn a_runner_of_another_target_is_found_in_its_folder() {
    assert_eq!(
        profile_of(Path::new(
            "target/release/runners/windows-arm64/atlas-runner.exe"
        )),
        Some(BuildProfile::Release)
    );
    assert_eq!(
        profile_of(Path::new("engine/runners/windows-arm64/atlas-runner.exe")),
        None
    );
    let rig = Rig::new();
    let engine = rig.engine();
    let arm64 = target(ExportTarget::WindowsArm64).unwrap();
    assert_eq!(engine.runner_of(host()), engine.runner);
    assert_eq!(
        engine.runner_of(arm64),
        rig.scratch
            .path()
            .join("engine/runners/windows-arm64/atlas-runner.exe")
    );
}

#[test]
fn a_missing_runner_names_its_target() {
    let rig = Rig::new();
    let preset = Preset {
        target: ExportTarget::WindowsArm64,
        ..rig.preset("dist")
    };
    let error = export_project_with(&rig.project(), &preset, &rig.engine()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0002", "{error}");
    let text = error.to_string();
    assert!(text.contains("windows-arm64"), "{text}");
    assert!(!rig.out("dist").exists(), "nothing is written");
    // A runner of another machine (32-bit x86) in its place is refused, before anything is written.
    let place = rig.scratch.path().join("engine/runners/windows-arm64");
    std::fs::create_dir_all(&place).unwrap();
    std::fs::write(
        place.join("atlas-runner.exe"),
        crate::pe::tests::image32("KERNEL32.dll"),
    )
    .unwrap();
    let error = export_project_with(&rig.project(), &preset, &rig.engine()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0002", "{error}");
    let text = error.to_string();
    assert!(text.contains("0x14c") && text.contains("0xaa64"), "{text}");
    assert!(!rig.out("dist").exists(), "nothing is written");
    // The arm64 runner in its place gives an arm64 game with the identity of the game.
    std::fs::write(
        place.join("atlas-runner.exe"),
        crate::export_target_tests::arm64_image(),
    )
    .unwrap();
    let report = export_project_with(&rig.project(), &preset, &rig.engine()).unwrap();
    assert_eq!(report.target, ExportTarget::WindowsArm64);
    let game = std::fs::read(rig.out("dist/fall.exe")).unwrap();
    let read = crate::pe::read(&game).unwrap();
    assert_eq!(read.machine, 0xaa64);
    assert_eq!(read.subsystem, 2, "a program with windows");
    assert!(
        !crate::pe_resources::read(&game).unwrap().is_empty(),
        "icon, version and manifest"
    );
    assert!(
        report.lines()[0].contains("windows-arm64"),
        "{:?}",
        report.lines()
    );
}

#[test]
fn export_target_option_overrides_the_preset() {
    match parse_args(&args(&["export", "game", "--target", "windows-arm64"])).unwrap() {
        Command::Export { target, .. } => assert_eq!(target.as_deref(), Some("windows-arm64")),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        parse_args(&args(&["export", "game"])).unwrap(),
        Command::Export { target: None, .. }
    ));
    let error = parse_args(&args(&["export", "--target"])).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-CLI-0001", "{error}");
    let rig = Rig::new();
    rig.scratch.write(
        "game/export.atl",
        "//! atlas export 1\n{ presets: [ { name: \"Ship\", target: \"windows-x64\", out: \"a\" } ] }\n",
    );
    let preset = command_preset(&rig.project(), None, None, false, Some("windows-arm64")).unwrap();
    assert_eq!(preset.target, ExportTarget::WindowsArm64);
    assert_eq!(preset.name, "Ship", "the rest of the preset stays");
    let preset = command_preset(&rig.project(), None, None, false, None).unwrap();
    assert_eq!(preset.target, ExportTarget::WindowsX64);
    assert!(crate::help::HELP.contains("--target <name>"));
    let known: Vec<&str> = crate::shipped::TARGETS
        .iter()
        .map(|t| t.export.key())
        .collect();
    let line = format!(
        "target: {}
",
        known.join(", ")
    );
    assert!(
        crate::help::HELP.contains(&line),
        "the help names every target"
    );
}

/// 32-bit Windows is told apart from a name nobody knows: the error says what to use instead.
#[test]
fn the_32_bit_target_is_refused_with_what_to_use_instead() {
    let rig = Rig::new();
    let error = command_preset(&rig.project(), None, None, false, Some("windows-x86")).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0052", "{error}");
    assert!(error.to_string().contains("--target"), "{error}");
    assert!(error.to_string().contains("use windows-x64"), "{error}");
    // `--target` does not replace the target of a preset that names it either.
    rig.scratch.write(
        "game/export.atl",
        "//! atlas export 2\n{ presets: [ { name: \"Old\", target: \"windows-x86\" }, { name: \"Ship\", target: \"windows-x64\" } ] }\n",
    );
    for target in [None, Some("windows-x64")] {
        let error = command_preset(&rig.project(), None, None, false, target).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0052", "{error}");
    }
    let ship = command_preset(&rig.project(), Some("Ship"), None, false, None).unwrap();
    assert_eq!(ship.name, "Ship");
}

#[test]
fn an_unknown_export_target_is_a_coded_error() {
    let rig = Rig::new();
    for name in ["linux-x64", "web", ""] {
        let error = command_preset(&rig.project(), None, None, false, Some(name)).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-EXPORT-0001", "{error}");
        let text = error.to_string();
        assert!(text.contains("windows-x64, windows-arm64"), "{text}");
    }
}

/// A project with its own crate is built for the triple of the export's target: the command the
/// error names carries it.
#[test]
fn a_native_project_is_built_for_the_target() {
    let rig = Rig::new();
    rig.scratch.write(
        "game/Cargo.toml",
        "[package]\nname = \"fall\"\nversion = \"0.1.0\"\n",
    );
    let mut engine = rig.engine();
    engine.cargo = "atlas-test-no-such-cargo".into();
    for (export, triple) in [
        (ExportTarget::WindowsX64, "x86_64-pc-windows-msvc"),
        (ExportTarget::WindowsArm64, "aarch64-pc-windows-msvc"),
    ] {
        let preset = Preset {
            target: export,
            ..rig.preset("dist")
        };
        let error = export_project_with(&rig.project(), &preset, &engine).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-EXPORT-0005", "{error}");
        let text = error.to_string();
        assert!(text.contains(&format!("--target {triple}")), "{text}");
        assert!(!rig.out("dist").exists(), "nothing is written");
    }
}

/// L-runner-11: a game without an id could lose a person's saves to another of its name, so it is
/// not exported, and the refusal has the lines to write.
#[test]
fn a_project_without_an_id_is_not_exported() {
    let rig = Rig::new();
    let path = rig.project().join("project.atl");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("id: \"fall-1\", ", "")).unwrap();
    let export = || export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine());
    let error = export().unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0055", "{error}");
    assert_eq!(
        crate::export::exit_code(&error),
        1,
        "the project is at fault"
    );
    assert!(!rig.out("dist").exists(), "nothing is written");
    assert!(!rig.out("cache").exists(), "nothing is built");
    let told = error.to_string();
    assert!(told.contains("`project.atl`"), "{told}");
    // What it says to write is taken as it is, with the line of the old saves and without it.
    let lines: Vec<&str> = told.split('`').filter(|part| part.ends_with(',')).collect();
    let [id, old] = lines.as_slice() else {
        panic!("two lines: {told}");
    };
    assert!(id.starts_with("id: \"fall-"), "{id}");
    assert_eq!(*old, "old_name: \"fall\",");
    for fields in [(*id).to_owned(), format!("{id} {old}")] {
        let fixed = text.replace("id: \"fall-1\",", &fields);
        std::fs::write(&path, fixed).unwrap();
        export().unwrap();
    }
}

/// The samples a person may export: each has an id, and no two the same.
#[test]
fn every_sample_has_an_id_of_its_own() {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.ends_with("target") || path.ends_with(".atlas") {
                continue;
            }
            if path.is_dir() {
                walk(&path, found);
            } else if path.file_name().is_some_and(|name| name == "project.atl") {
                found.push(path);
            }
        }
    }
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples");
    let mut found = Vec::new();
    walk(&samples, &mut found);
    assert!(found.len() >= 8, "{found:?}");
    let mut ids = std::collections::BTreeSet::new();
    for path in found {
        let text = std::fs::read_to_string(&path).unwrap();
        let manifest = atlas_project::Manifest::parse("project.atl", &text).unwrap();
        let id = manifest.id.unwrap_or_default();
        assert!(!id.is_empty(), "no id: {}", path.display());
        assert!(ids.insert(id), "an id twice: {}", path.display());
    }
}
