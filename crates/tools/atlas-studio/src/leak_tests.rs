//! A Studio that stays open keeps nothing per frame, gesture, run, line, file or project
//! (`atlas_memtrack_alloc::flat`). The long forms are ignored: the phase close runs them.

use std::time::Duration;

use atlas_memtrack_alloc::{flat, flat_after};
use atlas_platform::{Key as PKey, PlatformEvent};

use crate::panel::Diagnostic;
use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::play::PlayState;
use crate::project::{obj, text};
use crate::shell::Studio;
use crate::studio_support::{Rig, CTRL, FRAME, SHIFT};

/// Repeats `cycle` over the open fixture, which keeps a short past: a full history and a leak
/// would grow alike until the history is full. The caches of text are emptied before a reading
/// for the same reason: the revision in the status bar is a new text after every edit, and they
/// have room for thousands (`atlas-ui-text` tests their bounds).
fn studio(name: &str, cycles: u32, cycle: impl FnMut(&mut Rig, u32)) {
    open(name, cycles, Studio::keep_little, cycle);
}

fn open(
    name: &str,
    cycles: u32,
    first: impl FnOnce(&mut Studio),
    mut cycle: impl FnMut(&mut Rig, u32),
) {
    let mut n = 0;
    let rig = || {
        let mut r = Rig::new(&format!("leak-{name}"));
        first(r.s.app_mut());
        r.settle();
        r
    };
    let step = |r: &mut Rig| {
        n += 1;
        cycle(r, n);
    };
    let measured = flat_after(cycles, rig, step, |r| r.s.trim()).unwrap();
    println!("{name}: {measured}");
}

#[test]
fn frames_with_nothing_to_do_leave_nothing() {
    studio("idle", 300, |r, _| {
        r.s.frame(&[], FRAME);
    });
}

#[test]
fn the_pointer_over_the_panels_leaves_nothing() {
    studio("hover", 200, |r, n| {
        let (x, y) = (f64::from(n * 37 % 1280), f64::from(n * 53 % 720));
        r.events(&[PlatformEvent::MouseMove { x, y }]);
    });
}

#[test]
fn selecting_leaves_nothing() {
    studio("select", 60, |r, _| {
        r.click_row("ent_alpha", &[]);
        r.click_row("ent_bravo", &[CTRL]);
        r.click_row("ent_gamma", &[]);
    });
}

#[test]
fn a_search_in_the_palette_leaves_nothing() {
    studio("palette", 40, |r, n| {
        r.key(PKey::Char('K'), &[CTRL]);
        r.type_text(["play", "dup", "zzz", "grid"][n as usize % 4]);
        r.settle();
        r.key(PKey::Escape, &[]);
    });
}

#[test]
fn an_edit_undone_and_done_again_leaves_nothing() {
    studio("undo", 60, |r, _| {
        r.click_row("ent_gamma", &[]);
        r.key(PKey::Delete, &[]);
        r.key(PKey::Char('Z'), &[CTRL]);
        r.key(PKey::Char('Y'), &[CTRL]);
        r.key(PKey::Char('Z'), &[CTRL]);
    });
}

#[test]
fn entities_that_come_and_go_leave_nothing() {
    // Each is a row and an id the panels never saw before.
    studio("rows", 60, |r, n| {
        let id = format!("ent_made{}", letters(n % 20));
        for command in ["scene.entity.create", "scene.entity.delete"] {
            let shared = r.s.app_mut().shared_mut();
            let mut args = vec![("id", text(&id))];
            if command == "scene.entity.create" {
                args.push(("name", text(&id)));
            }
            shared
                .project
                .as_mut()
                .unwrap()
                .run(command, obj(&args))
                .unwrap();
            shared.changed = true;
            r.settle();
        }
        assert_eq!(r.entity_count(), 4);
    });
}

/// `n` in five letters, for an id.
fn letters(mut n: u32) -> String {
    let mut out = String::new();
    for _ in 0..5 {
        out.push(char::from(b'a' + (n % 26) as u8));
        n /= 26;
    }
    out
}

#[test]
fn lines_of_the_console_leave_nothing() {
    // More different lines than the panel keeps (200), so none is folded into another.
    studio("console", 20, |r, n| {
        for i in 0..25 {
            let line = (n * 25 + i) % 250;
            let line = format!("atlas run: warning: tick {line} ATL-SIM-0001 system: line {line}");
            let shared = r.s.app_mut().shared_mut();
            shared.report(Diagnostic::run_line(String::new(), line));
        }
        r.s.frame(&[], FRAME);
        r.s.frame(&[], FRAME);
    });
}

#[test]
fn a_run_started_and_stopped_leaves_nothing() {
    let fake = FakeState::default();
    studio("play", 25, |r, n| {
        if n == 1 {
            fake.borrow_mut().stops_on_close = true;
            r.s.app_mut()
                .set_launcher(Box::new(FakeLauncher(fake.clone())));
        }
        r.key(PKey::F(5), &[]);
        fake.borrow_mut()
            .pending
            .push("atlas run: started fixture scene scenes/main.atl entities 4".into());
        r.settle();
        assert_eq!(r.studio().shared().play.state(), PlayState::Running);
        r.key(PKey::F(5), &[SHIFT]);
        r.settle();
        assert_eq!(r.studio().shared().play.state(), PlayState::Stopped);
        // What the double wrote down is not the Studio's.
        let mut fake = fake.borrow_mut();
        fake.launched.clear();
        fake.sent.clear();
        fake.modes.clear();
        fake.starts.clear();
        fake.views.clear();
        fake.sizes.clear();
        fake.inputs.clear();
        fake.threads.clear();
    });
}

#[test]
fn a_project_closed_and_opened_leaves_nothing() {
    studio("reopen", 25, |r, _| {
        r.s.app_mut().close_project();
        r.settle();
        let dir = r.dir.path().to_path_buf();
        r.s.app_mut().open(&dir).unwrap();
        r.settle();
    });
}

#[test]
fn a_studio_closed_and_opened_leaves_nothing() {
    let measured = flat(10, || (), |()| drop(Rig::new("leak-whole"))).unwrap();
    println!("whole studio: {measured}");
}

#[test]
fn files_that_come_and_go_leave_nothing() {
    studio("files", 40, |r, n| {
        let file = r.dir.path().join(format!("notes-{}.txt", n % 10));
        std::fs::write(&file, "x").unwrap();
        for _ in 0..3 {
            r.s.frame(&[], Duration::from_millis(700));
        }
        std::fs::remove_file(&file).unwrap();
        for _ in 0..3 {
            r.s.frame(&[], Duration::from_millis(700));
        }
    });
}

#[test]
fn unsaved_work_photographed_again_and_again_leaves_nothing() {
    studio("autosave", 60, |r, _| {
        r.click_row("ent_gamma", &[]);
        r.key(PKey::Delete, &[]);
        r.key(PKey::Char('Z'), &[CTRL]);
        r.s.frame(&[], Duration::from_secs(6));
        r.s.frame(&[], FRAME);
    });
}

#[test]
fn a_window_that_changes_size_leaves_nothing() {
    studio("size", 40, |r, n| {
        r.events(&[PlatformEvent::Resized {
            width: 1100 + n % 90 * 2,
            height: 700 + n % 40,
        }]);
    });
}

/// More edits than every list of the past keeps (the change stream keeps 16 384).
#[test]
#[ignore = "minutes: run at the phase close"]
fn the_past_of_a_long_session_is_bounded() {
    open(
        "long edits",
        18_000,
        |_| {},
        |r, n| {
            let project = r.s.app_mut().shared_mut().project.as_mut().unwrap();
            let name = if n % 2 == 0 { "Gamma" } else { "Delta" };
            project
                .run(
                    "scene.entity.rename",
                    obj(&[("id", text("ent_gamma")), ("name", text(name))]),
                )
                .unwrap();
            if n % 100 == 0 {
                r.s.app_mut().shared_mut().changed = true;
                r.s.frame(&[], Duration::from_secs(6));
            }
        },
    );
}
