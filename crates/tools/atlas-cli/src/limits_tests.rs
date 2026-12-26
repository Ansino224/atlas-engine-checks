//! `atlas check` reads a project's documents with the project's limits
//! (`atlas_project::format_limits`): `Limits::project()` by default, `format.max_values` when the
//! settings set it.

use crate::execute;
use crate::testutil::Scratch;

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// A scene with one entity that holds a list of `n` numbers: about `n` values.
fn scene_of(n: usize) -> String {
    let mut text = String::from("//! atlas scene 1\n{ entities: [ { id: \"ent_big\", data: [");
    text.push_str(&"0,".repeat(n));
    text.push_str("] } ] }\n");
    text
}

#[test]
fn atlas_check_uses_project_limits() {
    let p = Scratch::new();
    atlas_project::create_project(p.path()).unwrap();
    // More values than the strict engine default (1 << 20), far fewer than a project allows.
    p.write("scenes/main.atl", &scene_of(1_100_000));
    let out = execute(&args(&["check", "."]), p.path());
    assert_eq!(out.code, 0, "{:?} {:?}", out.stdout, out.stderr);
    // The project lowers its own limit: the same scene is refused, naming the format limit.
    p.write(
        "settings.atl",
        "//! atlas settings 1\n{ format: { max_values: 1000 } }\n",
    );
    let out = execute(&args(&["check", "."]), p.path());
    assert_eq!(out.code, 1, "{:?} {:?}", out.stdout, out.stderr);
    assert!(
        out.stdout
            .iter()
            .any(|l| l.contains("scenes/main.atl") && l.contains("ATL-FORMAT-")),
        "{:?}",
        out.stdout
    );
    // A bad setting stops the check with its own code.
    p.write(
        "settings.atl",
        "//! atlas settings 1\n{ format: { max_values: \"many\" } }\n",
    );
    let out = execute(&args(&["check", "."]), p.path());
    assert_eq!(out.code, 2, "{:?} {:?}", out.stdout, out.stderr);
    assert!(
        out.stderr.iter().any(|l| l.contains("ATL-PROJECT-0022")),
        "{:?}",
        out.stderr
    );
}
