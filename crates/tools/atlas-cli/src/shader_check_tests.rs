use crate::testutil::Scratch;
use crate::{execute, Outcome};

fn run(dir: &Scratch, args: &[&str]) -> Outcome {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    execute(&args, dir.path())
}

const GOOD: &str = "import project::noise;\n@fragment\nfn fs() -> @location(0) vec4<f32> {\n    return vec4<f32>(noise(1.0));\n}\n";
const NOISE: &str = "fn noise(x: f32) -> f32 {\n    return fract(x * 43.5);\n}\n";

fn project() -> Scratch {
    let dir = Scratch::new();
    atlas_project::create_project(&dir.path().join("game")).unwrap();
    dir
}

/// The lines `error: ...` of an outcome.
fn errors(outcome: &Outcome) -> Vec<&str> {
    outcome
        .stdout
        .iter()
        .filter_map(|l| l.strip_prefix("error: "))
        .collect()
}

#[test]
fn the_engine_shaders_are_checked_without_a_project() {
    let dir = Scratch::new();
    let outcome = run(&dir, &["shader", "check"]);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    // Twelve modules of the renderer and the two presenter shaders, one of them in two forms.
    assert_eq!(
        outcome.stdout,
        ["atlas shader check: 16 engine and 0 project shaders, all ok"]
    );
    assert!(dir.snapshot().is_empty() && !dir.path().join(".atlas").exists());
}

#[test]
fn a_project_shader_imports_its_own_modules_and_the_engine_s() {
    let dir = project();
    dir.write("game/shaders/rock.wgsl", GOOD);
    dir.write("game/shaders/noise.wgsl", NOISE);
    dir.write(
        "game/shaders/post/glow.wgsl",
        "import atlas::lit_common;\nimport project::post::curve;\nconst G: f32 = CURVE;\n",
    );
    dir.write("game/shaders/post/curve.wgsl", "const CURVE: f32 = 2.0;\n");
    let outcome = run(&dir, &["shader", "check", "game"]);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert!(outcome.stdout[0].contains(" 4 project shaders, all ok"));
    // Without a folder the project of the current one is checked too.
    let here = execute(
        &["shader".to_owned(), "check".to_owned()],
        &dir.path().join("game"),
    );
    assert_eq!(here, outcome);
}

#[test]
fn shader_check_reports_every_error_with_file_and_line() {
    let dir = project();
    dir.write("game/shaders/noise.wgsl", NOISE);
    dir.write("game/shaders/rock.wgsl", GOOD);
    dir.write(
        "game/shaders/a.wgsl",
        "// one\nfn a() -> f32 {\n    return nowhere;\n}\n",
    );
    dir.write("game/shaders/b.wgsl", "\n\nimport project::missing;\n");
    dir.write(
        "game/shaders/broken.wgsl",
        "const X: f32 = 1.0;\nconst Y f32;\n",
    );
    // A shader outside `shaders/` is checked too, and one that imports the broken module adds
    // no second line for the same mistake.
    dir.write("game/extra/c.wgsl", "import project::broken;\n");
    let outcome = run(&dir, &["shader", "check", "game"]);
    assert_eq!(outcome.code, 1, "{outcome:?}");
    let lines = errors(&outcome);
    assert_eq!(lines.len(), 3, "{lines:?}");
    for (line, (file, code, place)) in lines.iter().zip([
        ("shaders/a.wgsl", "ATL-SHADER-0002", "shaders/a.wgsl:3:"),
        ("shaders/b.wgsl", "ATL-SHADER-0001", "shaders/b.wgsl:3"),
        (
            "shaders/broken.wgsl",
            "ATL-SHADER-0002",
            "shaders/broken.wgsl:2:",
        ),
    ]) {
        assert!(line.starts_with(&format!("{file}: {code}")), "{line}");
        assert!(line.contains(place), "{line}");
    }
    assert_eq!(
        outcome
            .stdout
            .iter()
            .filter(|l| l.starts_with("  fix: "))
            .count(),
        3
    );
    assert_eq!(
        outcome.stdout.last().unwrap(),
        "atlas shader check: 16 engine and 6 project shaders, 3 errors"
    );
}

const TYPE: &str = "//! atlas material_type 1\n{ template: \"project::rock\", params: [ { id: \"p_moss\", name: \"moss\", kind: \"f32\" } ] }\n";
const SURFACE: &str = "import project::noise;\nfn surface(input: SurfaceInput) -> SurfaceOutput {\n    var out = surface_defaults(input);\n    out.roughness = noise(params_moss());\n    return out;\n}\n";

#[test]
fn a_material_type_is_checked_with_its_surface() {
    let dir = project();
    dir.write("game/shaders/noise.wgsl", NOISE);
    dir.write("game/shaders/rock.wgsl", SURFACE);
    // Without a type there is nothing to hold the surface against.
    let outcome = run(&dir, &["shader", "check", "game"]);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert_eq!(
        outcome.stdout,
        [
            "note: shaders/rock.wgsl: not checked, no material type names it",
            "atlas shader check: 16 engine and 2 project shaders, all ok"
        ]
    );
    dir.write("game/materials/rock.material-type.atl", TYPE);
    let outcome = run(&dir, &["shader", "check", "game"]);
    assert_eq!(
        outcome.stdout,
        ["atlas shader check: 16 engine and 2 project shaders and 1 material type, all ok"]
    );
    // A parameter the type does not declare is an error of the surface, at its line.
    let broken = SURFACE.replace("params_moss", "params_snow");
    dir.write("game/shaders/rock.wgsl", &broken);
    dir.write(
        "game/materials/bad.material-type.atl",
        "//! atlas material_type 1\n{}\n",
    );
    let outcome = run(&dir, &["shader", "check", "game"]);
    assert_eq!(outcome.code, 1, "{outcome:?}");
    let lines = errors(&outcome);
    assert_eq!(lines.len(), 2, "{lines:?}");
    for (line, start) in lines.iter().zip([
        "materials/bad.material-type.atl: ATL-MATERIAL-0001",
        "shaders/rock.wgsl: ATL-SHADER-0002",
    ]) {
        assert!(line.starts_with(start), "{lines:?}");
    }
    assert!(lines[1].contains("shaders/rock.wgsl:4:"), "{lines:?}");
}

#[test]
fn a_shader_that_cannot_be_read_is_an_error_of_its_file() {
    let dir = project();
    dir.write("game/shaders/a.wgsl", "");
    std::fs::write(dir.path().join("game/shaders/a.wgsl"), [0xff, 0xfe, 0x00]).unwrap();
    let outcome = run(&dir, &["shader", "check", "game"]);
    assert_eq!(outcome.code, 1, "{outcome:?}");
    assert!(errors(&outcome)[0].starts_with("shaders/a.wgsl: ATL-ASSET-0005"));
}

#[cfg(windows)]
#[test]
fn a_folder_linked_out_of_the_project_is_not_read() {
    let dir = project();
    dir.write("outside/secret.wgsl", "const S f32;\n");
    // A junction needs no privilege, unlike a symbolic link.
    let link = dir.path().join("game").join("shaders");
    let made = std::process::Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(&link)
        .arg(dir.path().join("outside"))
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let outcome = run(&dir, &["shader", "check", "game"]);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert!(
        outcome
            .stdout
            .iter()
            .any(|l| l.starts_with("note: shaders: ")),
        "{outcome:?}"
    );
}

#[test]
fn a_folder_that_is_no_project_is_refused() {
    let dir = Scratch::new();
    dir.write("plain/a.wgsl", NOISE);
    let outcome = run(&dir, &["shader", "check", "plain"]);
    assert_eq!(outcome.code, 2, "{outcome:?}");
    assert!(
        outcome.stderr[0].contains("ATL-PROJECT-0004"),
        "{outcome:?}"
    );
}

#[test]
fn the_command_takes_check_and_one_folder() {
    let dir = Scratch::new();
    for bad in [
        &["shader"][..],
        &["shader", "fix"],
        &["shader", "check", "--all"],
        &["shader", "check", "a", "b"],
    ] {
        let outcome = run(&dir, bad);
        assert_eq!(outcome.code, 2, "{bad:?}");
        assert!(outcome.stderr[0].contains("atlas shader check [project] [--accept]"));
    }
    let help = run(&dir, &["help"]);
    assert!(help
        .stdout
        .iter()
        .any(|l| l.starts_with("  shader check [project] [--accept]")));
    let caps = run(&dir, &["capabilities"]);
    assert!(caps.stdout.iter().any(|l| l == "shader check"));
}
