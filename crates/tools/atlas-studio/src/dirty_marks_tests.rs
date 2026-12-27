//! The dirty, saving and saved marks (IC-2 of studio-ux-v2, section 5.2): an edit puts a dot on
//! the scene tab (the viewport's tab, CG-2), `*` in the window title and the unsaved chip in the status bar, from the person
//! or from an agent; a save shows the saving state for the frame before it writes, then clears
//! the marks and shows the save time for 3 s; undoing back to the saved text clears them; an
//! autosave shows the saving state briefly.

use std::time::Duration;

use atlas_command::Actor;
use atlas_platform::Key as PKey;
use atlas_ui::UiNode;

use crate::chrome::STATUS;
use crate::project::{obj, text};
use crate::studio_support::{key, Rig, CTRL, FRAME};

/// 13:07 (UTC) of some day: the time the saved mark shows.
const CLOCK: u64 = 86_400 * 20_000 + 13 * 3600 + 7 * 60;

fn at(r: &Rig, path: &[&str]) -> Option<UiNode> {
    let root = r.tree().root()?;
    r.under(root, path)
}

fn text_at(r: &Rig, path: &[&str]) -> Option<String> {
    at(r, path).and_then(|n| r.tree().text(n).map(str::to_owned))
}

/// The node at `path` under the viewport's tab, the open scene's.
fn scene_tab(r: &Rig, path: &[&str]) -> Option<UiNode> {
    let slot = r.slot(crate::viewport::panel::ID)?;
    let mut full = vec!["header", "tab:atlas.viewport"];
    full.extend_from_slice(path);
    r.under(slot, &full)
}

/// The dot on the scene tab, `*` in the title, the unsaved chip: all three or none.
fn marked(r: &Rig) -> bool {
    let dot = scene_tab(r, &["dot"]).is_some();
    let star = r.studio().window_title().contains('*');
    let chip = at(r, &[STATUS, "unsaved"]).is_some();
    assert_eq!(
        (dot, star),
        (chip, chip),
        "dot {dot}, title {:?}, chip {chip}",
        r.studio().window_title()
    );
    chip
}

fn on_disk(r: &Rig) -> String {
    std::fs::read_to_string(r.dir.path().join("scenes/main.atl")).unwrap()
}

#[test]
fn dirty_marks_follow_edit_and_save() {
    let mut r = Rig::new("marks-edit");
    r.s.app_mut().set_clock(CLOCK);
    assert!(!marked(&r));
    assert_eq!(
        scene_tab(&r, &["name"])
            .and_then(|n| r.tree().text(n).map(str::to_owned))
            .as_deref(),
        Some("main.atl")
    );
    assert_eq!(
        r.studio().window_title(),
        "main.atl - fixture - Atlas Studio"
    );

    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    assert!(marked(&r));
    assert_eq!(
        r.studio().window_title(),
        "main.atl* - fixture - Atlas Studio"
    );

    // Ctrl+S: the frame of the key shows the saving state and has not written yet.
    r.s.frame(
        &[
            key(CTRL, true),
            key(PKey::Char('S'), true),
            key(PKey::Char('S'), false),
            key(CTRL, false),
        ],
        FRAME,
    );
    assert!(at(&r, &[STATUS, "saving"]).is_some(), "the saving state");
    assert!(at(&r, &[STATUS, "unsaved"]).is_none());
    assert!(on_disk(&r).contains("Gamma"), "not written yet");

    // The next frame writes: the marks clear and the save time shows.
    r.s.frame(&[], FRAME);
    assert!(!on_disk(&r).contains("Gamma"), "written");
    assert!(!marked(&r));
    assert!(at(&r, &[STATUS, "saving"]).is_none());
    assert_eq!(
        text_at(&r, &[STATUS, "saved"]).as_deref(),
        Some("Saved 13:07")
    );

    // For 3 s, then it leaves by itself.
    r.s.frame(&[], Duration::from_millis(2_900));
    assert!(at(&r, &[STATUS, "saved"]).is_some(), "still within 3 s");
    r.s.frame(&[], Duration::from_millis(200));
    assert!(at(&r, &[STATUS, "saved"]).is_none(), "gone after 3 s");

    // The next edit marks again.
    r.click_row("ent_alpha", &[]);
    r.key(PKey::Delete, &[]);
    assert!(marked(&r));
}

#[test]
fn agent_edit_marks_dirty_too() {
    let mut r = Rig::new("marks-agent");
    assert!(!marked(&r));
    let agent = Actor::agent("helper").unwrap();
    {
        let p = r.s.app_mut().shared_mut().project.as_mut().unwrap();
        p.grant_edit(&agent);
        p.run_as(
            &agent,
            "scene.entity.rename",
            obj(&[("id", text("ent_gamma")), ("name", text("Delta"))]),
        )
        .unwrap();
    }
    r.s.frame(&[], FRAME);
    assert!(marked(&r), "an agent's edit is unsaved work too");
}

#[test]
fn undo_to_saved_clears_the_mark() {
    let mut r = Rig::new("marks-undo");
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    assert!(marked(&r));
    r.key(PKey::Char('Z'), &[CTRL]);
    assert!(!marked(&r), "back at the opened text");
    r.key(PKey::Char('Y'), &[CTRL]);
    assert!(marked(&r));

    // After a save, undoing an edit back to the saved text clears the mark as well.
    r.key(PKey::Char('S'), &[CTRL]);
    assert!(!marked(&r));
    r.click_row("ent_alpha", &[]);
    r.key(PKey::Delete, &[]);
    assert!(marked(&r));
    r.key(PKey::Char('Z'), &[CTRL]);
    assert!(!marked(&r), "back at the saved text");
}

#[test]
fn autosave_shows_the_saving_state_briefly() {
    let mut r = Rig::new("marks-autosave");
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    assert!(at(&r, &[STATUS, "saving"]).is_none());
    // Idle past the autosave delay: the snapshot is taken and the saving state shows.
    r.s.frame(&[], Duration::from_secs(6));
    assert!(
        at(&r, &[STATUS, "saving"]).is_some(),
        "autosave in progress"
    );
    // An autosave keeps the work unsaved: the files did not change.
    r.s.frame(&[], Duration::from_secs(1));
    assert!(at(&r, &[STATUS, "saving"]).is_none(), "the mark leaves");
    assert!(marked(&r), "an autosave is not a save");
}

#[test]
fn saving_shows_the_spinner() {
    // ICN-2 (L-studio-40): the saving state is the spinner icon and its word, both.
    let mut r = Rig::new("marks-spinner");
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    r.s.frame(&[], Duration::from_secs(6));
    assert_eq!(
        text_at(&r, &[STATUS, "saving", "icon"]).as_deref(),
        Some("spinner")
    );
    assert_eq!(
        text_at(&r, &[STATUS, "saving", "label"]).as_deref(),
        Some("Saving")
    );
}

#[test]
fn spinner_is_still_with_reduced_motion() {
    // The Studio has no motion setting yet and the spinner does not turn: the same drawing in
    // every frame of the saving state, which the word also names (icons-and-logo section 6).
    let mut r = Rig::new("marks-spinner-still");
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    r.s.frame(&[], Duration::from_secs(6));
    let place = |r: &Rig| {
        let n = at(r, &[STATUS, "saving", "icon"]).expect("the spinner");
        let rect = r.tree().layout_abs_rect(n).map(|b| [b.x, b.y, b.w, b.h]);
        (r.tree().text(n).map(str::to_owned), rect)
    };
    let first = place(&r);
    r.s.frame(&[], Duration::from_millis(100));
    assert_eq!(place(&r), first);
}

/// The status bar names the open scene, with the unsaved mark after it while there is something
/// to save; the revision of the engine is not there.
#[test]
fn the_status_bar_names_the_scene_and_whether_it_is_saved() {
    let mut r = Rig::new("marks-scene");
    let shown = |r: &Rig| {
        let bar = at(r, &[STATUS]).expect("the status bar");
        let texts = r.tree().children(bar).filter_map(|n| r.tree().text(n));
        texts
            .filter(|t| !t.is_empty())
            .take(3)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let before = shown(&r);
    assert_eq!(before[..2], ["fixture", "main.atl"]);
    assert!(!before.iter().any(|t| t == "Unsaved"), "{before:?}");
    assert!(at(&r, &[STATUS, "revision"]).is_none());
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    assert_eq!(shown(&r), ["fixture", "main.atl", "Unsaved"]);
}
