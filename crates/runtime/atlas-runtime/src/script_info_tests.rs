//! What a project's scripts are to an editor: one call reads the behaviours of every language, and
//! a script that does not load is there with its error.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_reflect::{FieldRange, FieldSchema, Value};

use crate::script_info;

/// A new project with these files, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("atlas-script-info-{}-{n}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        atlas_project::create_project(&dir).unwrap();
        for (path, text) in files {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const MOVER: &str = "/// Metres per second.
[export, range(0, 20), step(0.1), unit(\"m/s\"), group(\"Movement\")]
double speed = 2.0;
[export, advanced, group(\"\")] bool shown = false;
[behaviour]
void tick(LocalTransform& t) { if (shown) { t.translation.z += speed; } }
";

/// The fields of [`MOVER`], the second component of a file whose name is no component's.
const RUNNER: &str = "#! atlas script 1

component Other:
    pass

component Runner:
    ## Metres per second.
    @range(0, 20) @step(0.1) @unit(\"m/s\") @group(\"Movement\")
    export var speed = 2.0
    @advanced @group(\"\")
    export var shown = false
    var hidden = 0

    on tick:
        if shown:
            entity.position.z += speed
";

#[cfg(feature = "lua")]
const GLIDE: &str = "access = { writes = { 'LocalTransform' } }
--- Metres per second.
---@range 0 20
---@step 0.1
---@unit m/s
---@group Movement
export.speed = 2.0
---@advanced
---@group
export.shown = false
---@behaviour
function tick(e) end
";

const SYSTEM: &str = "void tick(LocalTransform& t) { t.translation.z += 1.0; }";

#[test]
#[cfg(feature = "lua")]
fn one_call_reads_the_behaviours_of_every_language() {
    let folder = Folder::new(&[
        ("scripts/Mover.as", MOVER),
        ("scripts/more/Glide.lua", GLIDE),
        ("scripts/system.as", SYSTEM),
        ("scripts/units.ats", RUNNER),
    ]);
    let mut found = script_info(folder.path()).unwrap();
    let other = found.remove("Other").unwrap();
    assert_eq!(
        (other.file(), other.fields().len()),
        ("scripts/units.ats", 0)
    );
    let names: Vec<(&str, &str)> = found.iter().map(|(n, s)| (&**n, s.file())).collect();
    let all = [
        ("Glide", "scripts/more/Glide.lua"),
        ("Mover", "scripts/Mover.as"),
        ("Runner", "scripts/units.ats"),
    ];
    assert_eq!(names, all, "a system is no component");
    let speed = FieldSchema {
        doc: Some("Metres per second.".into()),
        default: Some(Value::Float(2.0)),
        range: Some(FieldRange {
            min: 0.0,
            max: 20.0,
        }),
        step: Some(0.1),
        unit: Some("m/s".into()),
        group: Some("Movement".into()),
        ..FieldSchema::new("speed", "f64")
    };
    let shown = FieldSchema {
        default: Some(Value::Bool(false)),
        advanced: true,
        ..FieldSchema::new("shown", "bool")
    };
    for script in found.values() {
        assert_eq!(script.error(), None);
        assert_eq!(script.fields(), [speed.clone(), shown.clone()]);
        let stored = [
            ("speed".to_owned(), Value::Str("fast".into())),
            ("shown".to_owned(), Value::Bool(true)),
            ("gone".to_owned(), Value::Int(1)),
        ];
        let refused: Vec<String> = script.refused(&stored).into_iter().map(|r| r.0).collect();
        assert_eq!(refused, ["speed", "gone"]);
    }
}

/// The run refuses the project at the first script that does not load; an editor goes on with the
/// others and says of each what is wrong.
#[test]
fn a_script_that_does_not_load_is_there_with_its_error() {
    let folder = Folder::new(&[
        ("scripts/Broken.as", "[behaviour] void tick("),
        ("scripts/Camera.as", MOVER),
        ("scripts/Mover.as", MOVER),
        ("scripts/more/Mover.as", MOVER),
        ("scripts/Slide.as", MOVER),
    ]);
    let found = script_info(folder.path()).unwrap();
    let code = |name: &str| found[name].error().map(|e| e.code.to_string());
    let broken = code("Broken").unwrap();
    assert!(broken.starts_with("ATL-LANG-"), "{broken}");
    assert_eq!(code("Camera").as_deref(), Some("ATL-PROJECT-0058"));
    assert_eq!(code("Mover").as_deref(), Some("ATL-PROJECT-0057"));
    assert_eq!(code("Slide"), None);
    assert!(found["Mover"].fields().is_empty(), "nobody says whose");
}

/// The components of an `.ats` file with an error are known by their names, not by the file's.
#[test]
fn a_broken_ats_file_says_which_components_it_has() {
    let folder = Folder::new(&[
        ("scripts/units.ats", &RUNNER.replace("+= speed", "+= sped")),
        (
            "scripts/more/again.ats",
            "#! atlas script 1\ncomponent Again:\n    pass\n",
        ),
        (
            "scripts/again.ats",
            "#! atlas script 1\ncomponent Again:\n    pass\n",
        ),
        ("scripts/loose.ats", "#! atlas script 1\nfunc f(:\n"),
    ]);
    let found = script_info(folder.path()).unwrap();
    let codes: Vec<(&str, String)> = found
        .iter()
        .map(|(n, s)| {
            (
                &**n,
                s.error().map(|e| e.code.to_string()).unwrap_or_default(),
            )
        })
        .collect();
    let code = |name: &'static str, code: &str| (name, code.to_owned());
    assert_eq!(
        codes,
        [
            code("Again", "ATL-PROJECT-0057"),
            code("Other", "ATL-ATS-0034"),
            code("Runner", "ATL-ATS-0034"),
            code("loose", "ATL-ATS-0016"),
        ]
    );
}

#[test]
fn a_list_of_scripts_that_cannot_be_read_is_an_error() {
    let folder = Folder::new(&[("scripts/Mover.as", MOVER)]);
    std::fs::write(
        folder.path().join("settings.atl"),
        "//! atlas settings 1\n{ scripts: { files: 3 } }\n",
    )
    .unwrap();
    let error = script_info(folder.path()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0026");
    assert!(script_info(Path::new("no such folder")).is_err());
}

#[test]
fn a_project_without_scripts_has_none() {
    let folder = Folder::new(&[]);
    assert!(script_info(folder.path()).unwrap().is_empty());
}
