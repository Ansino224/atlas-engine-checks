//! Live reload in the Studio: the open scene changed on disk reloads silently when there is
//! nothing unsaved and shows the bar with Reload and Keep mine when there is; a picture changed
//! on disk is drawn again by the viewport, a broken one keeps the old picture with a coded line.
//! Time is the frames' (16 ms each), so the watcher's interval passes without sleeping.

use crate::chrome::STATUS;
use crate::project::{obj, text};
use crate::studio_support::{Rig, SCENE};

/// Frames until `done` holds, at most a few seconds of frame time.
fn frames_until(r: &mut Rig, done: impl Fn(&Rig) -> bool) -> bool {
    for _ in 0..120 {
        if done(r) {
            return true;
        }
        r.s.frame(&[], crate::studio_support::FRAME);
    }
    done(r)
}

fn bar_button(r: &Rig, name: &str) -> Option<atlas_ui::UiNode> {
    let status = r.s.node(&["studio", STATUS])?;
    r.under(status, &[name])
}

fn dirty(r: &Rig) -> bool {
    r.studio()
        .shared()
        .project
        .as_ref()
        .is_some_and(crate::project::Project::is_dirty)
}

#[test]
fn scene_changed_on_disk_bar_offers_reload_and_keep() {
    let mut r = Rig::new("disk_bar");
    let file = r.dir.path().join("scenes/main.atl");
    // Nothing unsaved: the file is taken as it is, with no bar.
    std::fs::write(&file, SCENE.replace("\"Gamma\"", "\"Delta\"")).unwrap();
    assert!(frames_until(&mut r, |r| {
        r.entity_name("ent_gamma").as_deref() == Some("Delta")
    }));
    assert!(bar_button(&r, "disk_reload").is_none(), "no bar");
    assert!(!dirty(&r));
    // An unsaved edit, then a change on disk: the bar asks.
    r.s.app_mut()
        .shared_mut()
        .run(
            "scene.entity.rename",
            obj(&[("id", text("ent_alpha")), ("name", text("Mine"))]),
        )
        .unwrap();
    r.settle();
    assert!(dirty(&r));
    std::fs::write(&file, SCENE.replace("\"Beta\"", "\"Theirs\"")).unwrap();
    assert!(frames_until(&mut r, |r| bar_button(r, "disk_reload").is_some()));
    assert!(bar_button(&r, "disk_keep").is_some());
    assert_eq!(
        r.entity_name("ent_alpha").as_deref(),
        Some("Mine"),
        "nothing changed yet"
    );
    // Keep mine: the bar goes, the edit stays.
    let keep = bar_button(&r, "disk_keep").unwrap();
    r.click_node(keep, &[]);
    r.settle();
    assert!(bar_button(&r, "disk_reload").is_none());
    assert_eq!(r.entity_name("ent_alpha").as_deref(), Some("Mine"));
    assert!(dirty(&r));
    // Changed again: Reload takes the file and drops the edit.
    std::fs::write(&file, SCENE.replace("\"Beta\"", "\"Again\"")).unwrap();
    assert!(frames_until(&mut r, |r| bar_button(r, "disk_reload").is_some()));
    let reload = bar_button(&r, "disk_reload").unwrap();
    r.click_node(reload, &[]);
    r.settle();
    assert!(bar_button(&r, "disk_reload").is_none());
    assert_eq!(r.entity_name("ent_bravo").as_deref(), Some("Again"));
    assert_eq!(r.entity_name("ent_alpha").as_deref(), Some("Alpha"));
    assert!(!dirty(&r));
}

#[test]
fn keep_mine_then_save_writes_mine() {
    let mut r = Rig::new("disk_keep_save");
    let file = r.dir.path().join("scenes/main.atl");
    r.s.app_mut()
        .shared_mut()
        .run(
            "scene.entity.rename",
            obj(&[("id", text("ent_alpha")), ("name", text("Mine"))]),
        )
        .unwrap();
    r.settle();
    std::fs::write(&file, SCENE.replace("\"Beta\"", "\"Theirs\"")).unwrap();
    assert!(frames_until(&mut r, |r| bar_button(r, "disk_keep").is_some()));
    let keep = bar_button(&r, "disk_keep").unwrap();
    r.click_node(keep, &[]);
    r.settle();
    // L-studio-25: the save after Keep mine was refused (`ATL-PROJECT-0009`).
    r.s.app_mut()
        .shared_mut()
        .run("project.save", obj(&[]))
        .unwrap();
    r.settle();
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.contains("\"Mine\""), "{saved}");
    assert!(
        !saved.contains("\"Theirs\""),
        "mine replaces theirs: {saved}"
    );
    assert!(!dirty(&r));
    for _ in 0..60 {
        r.s.frame(&[], crate::studio_support::FRAME);
    }
    assert!(bar_button(&r, "disk_reload").is_none(), "our own save");
}

#[test]
fn a_save_of_the_studio_is_not_a_change_on_disk() {
    let mut r = Rig::new("disk_own_save");
    r.s.app_mut()
        .shared_mut()
        .run(
            "scene.entity.rename",
            obj(&[("id", text("ent_alpha")), ("name", text("Saved"))]),
        )
        .unwrap();
    r.settle();
    r.key(
        atlas_platform::Key::Char('S'),
        &[crate::studio_support::CTRL],
    );
    for _ in 0..60 {
        r.s.frame(&[], crate::studio_support::FRAME);
    }
    assert!(bar_button(&r, "disk_reload").is_none());
    assert_eq!(r.entity_name("ent_alpha").as_deref(), Some("Saved"));
}

#[test]
fn a_folder_that_cannot_be_listed_is_told_once() {
    let dir = crate::studio_support::Folder::project("live-once", SCENE);
    let mut worker = super::Worker::new(dir.path()).unwrap();
    let first = worker.look(std::time::Duration::ZERO).expect("the walk");
    assert!(first.walked.is_some_and(|(at, w)| at == 0 && w.is_ok()));
    let mut now = std::time::Duration::ZERO;
    let mut told = |worker: &mut super::Worker| {
        let mut errors = 0;
        for _ in 0..200 {
            now += std::time::Duration::from_millis(50);
            let look = worker.look(now);
            errors += look.map_or(0, |l| usize::from(l.error.is_some()));
        }
        errors
    };
    assert_eq!(told(&mut worker), 0, "an unchanged folder tells nothing");
    std::fs::remove_dir_all(dir.path()).unwrap();
    assert_eq!(told(&mut worker), 1);
}
