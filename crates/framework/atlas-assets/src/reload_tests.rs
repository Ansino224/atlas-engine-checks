//! The reload queue and the keep-the-old-version diagnostic.

use atlas_core::{AtlasError, Diagnostic, Location};

use super::{kept_old, ReloadQueue};
use crate::errors::{IO, RELOAD_KEPT_OLD};
use crate::ProjectPath;

/// How long a test waits for the reload thread before it calls it hung: a guard against a hang
/// only, never a speed claim (three agents' builds stretched short guards past, 2026-12-06).
const HANG: std::time::Duration = std::time::Duration::from_mins(5);

fn path(text: &str) -> ProjectPath {
    ProjectPath::new(text).unwrap()
}

#[test]
fn a_queue_starts_no_thread_until_a_reload() {
    let mut queue: ReloadQueue<u32> = ReloadQueue::new();
    assert!(!queue.started());
    assert!(queue.ready().is_empty());
    assert!(queue.wait().is_empty());
    assert!(
        !queue.started(),
        "taking from an empty queue starts nothing"
    );
    queue.submit(path("a.as"), || 1).unwrap();
    assert!(queue.started());
}

#[test]
fn reloads_come_back_in_submission_order() {
    let mut queue = ReloadQueue::new();
    for (i, name) in ["b.png", "a.as", "c.atl"].into_iter().enumerate() {
        queue.submit(path(name), move || i).unwrap();
    }
    assert_eq!(queue.pending(), 3);
    let done = queue.wait();
    assert_eq!(queue.pending(), 0);
    let order: Vec<(&str, usize)> = done
        .iter()
        .map(|(p, r)| (p.as_str(), *r.as_ref().unwrap()))
        .collect();
    assert_eq!(order, [("b.png", 0), ("a.as", 1), ("c.atl", 2)]);
}

#[test]
fn ready_never_waits_and_keeps_the_running_ones() {
    let mut queue = ReloadQueue::new();
    let (go, gate) = std::sync::mpsc::channel::<()>();
    queue
        .submit(path("slow.as"), move || gate.recv().is_ok())
        .unwrap();
    queue.submit(path("fast.as"), || true).unwrap();
    // The slow one blocks the only worker: nothing is ready, and `ready` returns at once.
    assert!(queue.ready().is_empty());
    assert_eq!(queue.pending(), 2);
    go.send(()).unwrap();
    let mut taken = Vec::new();
    let deadline = std::time::Instant::now() + HANG;
    while taken.len() < 2 && std::time::Instant::now() < deadline {
        taken.extend(queue.ready().into_iter().map(|(p, _)| p));
        std::thread::yield_now();
    }
    let names: Vec<&str> = taken.iter().map(ProjectPath::as_str).collect();
    assert_eq!(names, ["slow.as", "fast.as"]);
}

#[test]
fn kept_old_names_the_file_and_the_cause_code() {
    let cause = AtlasError::coded(Diagnostic::new(
        &IO,
        &[
            ("path", "tex/rock.png".to_owned()),
            ("reason", "not a PNG".to_owned()),
        ],
    ));
    let d = kept_old("tex/rock.png", None, &cause).to_diagnostic();
    assert_eq!(d.code, RELOAD_KEPT_OLD.code);
    assert!(
        d.message.starts_with("Reloading `tex/rock.png` failed"),
        "{}",
        d.message
    );
    assert!(d.message.contains("ATL-ASSET-0005"), "{}", d.message);
    assert_eq!(
        d.location.as_ref().map(|l| l.file.as_str()),
        Some("tex/rock.png")
    );
    // The engine's own source place (the `err!` macro's) is not a line of the user's file.
    let engine = AtlasError::coded(
        Diagnostic::new(&IO, &[("path", "p".to_owned()), ("reason", "r".to_owned())])
            .at(Location::new("crates/x/src/lib.rs", 138, 9)),
    );
    let d = kept_old("tex/rock.png", None, &engine).to_diagnostic();
    assert!(
        d.message.starts_with("Reloading `tex/rock.png` failed"),
        "{}",
        d.message
    );
}

#[test]
fn a_cause_with_a_line_names_it() {
    let cause = AtlasError::coded(
        Diagnostic::new(&IO, &[("path", "p".to_owned()), ("reason", "r".to_owned())])
            .at(Location::new("scripts/mover.as", 7, 3)),
    );
    let d = kept_old("scripts/mover.as", None, &cause).to_diagnostic();
    assert!(d.message.contains("`scripts/mover.as:7`"), "{}", d.message);
    let at = d.location.unwrap();
    assert_eq!((at.line, at.column), (7, 3));
    // A `line` argument works too.
    let cause = AtlasError::coded(
        Diagnostic::new(&IO, &[("path", "p".to_owned()), ("reason", "r".to_owned())])
            .with_context("line", "12"),
    );
    let d = kept_old("ui/hud.atl", None, &cause).to_diagnostic();
    assert!(d.message.contains("`ui/hud.atl:12`"), "{}", d.message);
    // A span is a line of the refused text; without the text there is no line.
    let cause = AtlasError::coded(
        Diagnostic::new(&IO, &[("path", "p".to_owned()), ("reason", "r".to_owned())])
            .with_span(atlas_core::Span::new("a.lua", 9, 10)),
    );
    let d = kept_old("a.lua", Some("one\ntwo\nthree\n"), &cause).to_diagnostic();
    assert!(d.message.contains("`a.lua:3`"), "{}", d.message);
    assert_eq!(d.location.map(|l| (l.line, l.column)), Some((3, 2)));
    let d = kept_old("a.lua", None, &cause).to_diagnostic();
    assert!(
        d.message.starts_with("Reloading `a.lua` failed"),
        "{}",
        d.message
    );
}

#[test]
fn a_cause_in_another_file_does_not_give_its_line_to_the_reloaded_one() {
    let cause = |file: &str| {
        let args = [
            ("file", file.to_owned()),
            ("line", "7".to_owned()),
            ("reason", "no such function".to_owned()),
        ];
        AtlasError::coded(Diagnostic::new(&IO, &args).at(Location::new(file, 7, 3)))
    };
    let place = |file: &str| {
        let error = kept_old("stone.atl", None, &cause(file)).to_diagnostic();
        let place = error.args.iter().find(|(k, _)| k == "place");
        place.unwrap().1.clone()
    };
    assert_eq!(place("shaders/face.wgsl"), "stone.atl");
    assert_eq!(place("stone.atl"), "stone.atl:7");
}
