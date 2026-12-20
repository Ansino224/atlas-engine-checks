//! The options of an export and what its report says about them: the licence notices (off by
//! default, owner decision 2026-12-02) and the real build profile of the executable it ships.

use std::path::{Path, PathBuf};

use atlas_mcp::Json;
use atlas_project::{BuildProfile, Preset};
use atlas_reflect::Value;

use crate::export::{
    allowed_files, command_preset, export_project_with, export_value, profile_of, Engine,
    NOTICES_FILE,
};
use crate::export_tests::{files_under, mcp_run, mcp_server, Rig};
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
        let preset = command_preset(&rig.project(), Some(name), out, option).unwrap();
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
