//! `atlas new`.

use crate::testutil::Scratch;
use crate::{execute, parse_args, Command};

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn atlas_new_then_check_passes() {
    let scratch = Scratch::new();
    let made = execute(&args(&["new", "My Game"]), scratch.path());
    assert_eq!(made.code, 0, "{:?} {:?}", made.stdout, made.stderr);
    let checked = execute(&args(&["check", "My Game"]), scratch.path());
    assert_eq!(checked.code, 0, "{:?} {:?}", checked.stdout, checked.stderr);
    assert!(checked.stdout.last().unwrap().contains("all ok"));
    let built = execute(&args(&["build", "My Game"]), scratch.path());
    assert_eq!(built.code, 0, "{:?} {:?}", built.stdout, built.stderr);
}

#[test]
fn atlas_new_refuses_an_existing_project_and_bad_lines() {
    let scratch = Scratch::new();
    assert_eq!(execute(&args(&["new", "p"]), scratch.path()).code, 0);
    let again = execute(&args(&["new", "p"]), scratch.path());
    assert_eq!(again.code, 2);
    assert!(
        again.stderr[0].contains("ATL-PROJECT-0008"),
        "{:?}",
        again.stderr
    );
    for bad in [
        &["new"][..],
        &["new", "a", "b"],
        &["new", "-x"],
        &["new", "a", "--id"],
    ] {
        assert!(parse_args(&args(bad)).is_err(), "{bad:?}");
    }
    assert!(matches!(
        parse_args(&args(&["new", "p"])).unwrap(),
        Command::New { .. }
    ));
}

/// The first point of L-studio-113: a new project places by kind whoever makes it, the Studio,
/// `atlas new` or an agent (`project.create` gives the same files: `project_commands_tests`).
#[test]
fn atlas_new_turns_on_the_hierarchy_sections() {
    let scratch = Scratch::new();
    for (name, flags) in [("data", &[][..]), ("native", &["--template", "native"][..])] {
        let mut line = vec!["new", name];
        line.extend_from_slice(flags);
        let made = execute(&args(&line), scratch.path());
        assert_eq!(made.code, 0, "{:?}", made.stderr);
        let file = scratch.path().join(name).join("studio.config.atl");
        assert_eq!(
            std::fs::read_to_string(file).unwrap(),
            "//! atlas config 1\n{ studio: { hierarchy: { sections: true } } }\n",
            "{name}"
        );
    }
}
