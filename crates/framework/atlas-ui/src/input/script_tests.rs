//! The script harness: the text format reads back to itself and drives scenarios.

use crate::input::harness::{parse, to_text, Runner, Step};
use crate::input::test_support::{boxed, button, key, lay, names, put, scene};
use crate::input::{Button, Key, Modifiers, NodeProps};
use crate::{InputRouter, UiTree};

const PATHS: [&str; 4] = ["root", "root/a", "root/b", "root/dialog"]; // fixed: the nodes of the scene

fn tree() -> UiTree {
    let decl = boxed("root")
        .child(button("a"))
        .child(button("b"))
        .child(boxed("dialog"));
    let mut tree = scene(&decl);
    put(&mut tree, "root/a", [0.0, 0.0, 100.0, 100.0]);
    put(&mut tree, "root/b", [200.0, 0.0, 100.0, 100.0]);
    put(&mut tree, "root/dialog", [0.0, 300.0, 100.0, 100.0]);
    lay(&mut tree);
    tree
}

#[test]
fn a_script_reads_back_to_the_same_steps() {
    let text = "move 10 20.5; down left; move 30 20; up right\nkey shift+Tab; keyup ctrl+alt+a; wheel 0 -30; cancel; text hello world; wait 600; time 5; focus a; push dialog; pop; key F5; down other3";
    let steps = parse(text).unwrap();
    assert_eq!(steps.len(), 16);
    let canonical = to_text(&steps);
    assert_eq!(parse(&canonical).unwrap(), steps);
    assert_eq!(to_text(&parse(&canonical).unwrap()), canonical);
    assert_eq!(
        steps[4],
        Step::Key {
            key: Key::Tab,
            modifiers: Modifiers::SHIFT,
            pressed: true
        }
    );
    assert_eq!(steps[1], Step::Down(Button::Left));
    assert_eq!(steps[3], Step::Up(Button::Right));
}

#[test]
fn a_script_with_a_mistake_names_the_statement() {
    for bad in [
        "move 1",
        "jump 1 2",
        "key Hyper",
        "down purple",
        "wait x",
        "focus",
        "key bogus+Tab",
    ] {
        let err = parse(bad).unwrap_err();
        assert!(
            err.to_string().contains(bad.split(';').next().unwrap()),
            "{err}"
        );
    }
    assert!(parse("").unwrap().is_empty());
}

#[test]
fn a_scenario_reads_like_the_interaction() {
    let mut tree = tree();
    let mut router = InputRouter::new();
    router.set_props(key(&tree, "root/a"), NodeProps::new().command("file.save"));
    let mut run = Runner::new(router, names(&tree, &PATHS));
    run.run(
        &mut tree,
        "move 20 20; down left; wait 10; up left; wait 100; key Tab; key Enter; key Escape",
    )
    .unwrap();
    assert_eq!(
        run.log,
        [
            "enter root",
            "enter a",
            "move root/a",
            "down root/a",
            "focus - -> a pointer hidden",
            "up root/a",
            "click root/a",
            "command file.save",
            "key Tab root/a",
            "focus a -> b keyboard visible",
            "key Enter root/b",
            "activate root/b",
            "key Escape root/b",
        ]
    );
    assert_eq!(run.time(), 110);
}

#[test]
fn double_click_in_a_script_uses_wait() {
    let mut tree = tree();
    let mut run = Runner::new(InputRouter::new(), names(&tree, &PATHS));
    run.run(&mut tree, "move 20 20; down; up; wait 200; down; up")
        .unwrap();
    assert_eq!(
        run.log.iter().filter(|l| l.starts_with("dblclick")).count(),
        1
    );
    run.log.clear();
    run.run(&mut tree, "wait 900; down; up").unwrap();
    assert!(!run.log.iter().any(|l| l.starts_with("dblclick")));
}

#[test]
fn scopes_and_focus_are_script_statements() {
    let mut tree = tree();
    let mut run = Runner::new(InputRouter::new(), names(&tree, &PATHS));
    run.run(&mut tree, "focus b; push dialog; pop").unwrap();
    assert_eq!(
        run.log.first().map(String::as_str),
        Some("focus - -> b program visible")
    );
    assert!(run.run(&mut tree, "focus nowhere").is_err());
}

#[test]
fn the_same_script_gives_the_same_log() {
    let go = || {
        let mut t = tree();
        let mut run = Runner::new(InputRouter::new(), names(&t, &PATHS));
        run.run(
            &mut t,
            "move 20 20; down; move 90 20; up; key Tab; key Tab; wheel 0 10",
        )
        .unwrap();
        run.log
    };
    assert_eq!(go(), go());
}
