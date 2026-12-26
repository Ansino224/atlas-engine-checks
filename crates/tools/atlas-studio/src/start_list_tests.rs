//! The recent list keeps every project the person opened until they remove it (owner's report of
//! 2026-12-05, "projects get lost"): two Studio instances merge their changes instead of the last
//! writer's list replacing the file, a missing folder stays listed as missing, a damaged list is
//! never overwritten, a write that fails or is interrupted leaves the old list, and the list has
//! no cap that drops older projects.

use std::path::Path;

use crate::start::recent::RecentProjects;
use crate::start::view;
use crate::start_tests::{project_in, row, start, text_of, three, Rig2, State, NOW};
use crate::strings::Lang;

/// Opens `dir` in `r` and closes it again, back to the start screen.
fn open_and_close(r: &mut Rig2, dir: &Path) {
    r.s.app_mut().open(dir).unwrap();
    r.settle();
    assert_eq!(r.opened().as_deref(), Some(dir));
    r.s.app_mut().close_project();
    r.settle();
}

/// The folders listed in the file of `state`.
fn on_disk(state: &State) -> Vec<String> {
    let mut paths: Vec<String> = state
        .list()
        .entries()
        .iter()
        .map(|e| e.path.clone())
        .collect();
    paths.sort();
    paths
}

fn sorted(paths: &[&Path]) -> Vec<String> {
    let mut out: Vec<String> = paths.iter().map(|p| text_of(p)).collect();
    out.sort();
    out
}

#[test]
fn two_instances_merge_their_changes() {
    let state = State::new("list_two");
    let [harbor, sandbox, physics] = three(&state);
    // Both start over the same list, as two Studio windows do.
    let mut a = start(&state, Lang::En);
    let mut b = start(&state, Lang::En);
    let mine = project_in(&state.0.join("home"), "mine");
    let theirs = project_in(&state.0.join("home"), "theirs");
    open_and_close(&mut a, &mine);
    open_and_close(&mut b, &theirs);
    // The second writer keeps what the first one added.
    assert_eq!(
        on_disk(&state),
        sorted(&[&harbor, &sandbox, &physics, &mine, &theirs])
    );
    // A removal in one instance is not undone by the other's next write.
    a.click(&[view::LIST, &row("physics")]);
    a.click(&[view::DETAIL, view::BLOCK, view::TITLE, view::MORE]);
    a.click(&[view::MORE_MENU, view::ITEM_REMOVE]);
    assert!(
        state.list().get(&text_of(&physics)).is_none(),
        "removed by a"
    );
    let again = project_in(&state.0.join("home"), "again");
    open_and_close(&mut b, &again);
    assert_eq!(
        on_disk(&state),
        sorted(&[&harbor, &sandbox, &mine, &theirs, &again])
    );
    // The instance that wrote last shows the other's projects too.
    let shown = |r: &Rig2| {
        r.studio()
            .start()
            .unwrap()
            .recent
            .get(&text_of(&mine))
            .is_some()
    };
    assert!(shown(&b), "b lists a's project after its write");
}

#[test]
fn a_missing_project_stays_listed() {
    let state = State::new("list_missing");
    let gone = state.0.join("unplugged").join("game");
    let mut list = RecentProjects::default();
    list.touch(&text_of(&gone), "game", NOW - 60);
    list.save(&state.file()).unwrap();
    let mut r = start(&state, Lang::En);
    let s = r.studio().start().unwrap();
    let e = s.recent.get(&text_of(&gone)).expect("listed while missing");
    assert!(!s.present(e), "shown as missing");
    let own = project_in(&state.0.join("home"), "own");
    open_and_close(&mut r, &own);
    assert_eq!(on_disk(&state), sorted(&[&gone, &own]));
}

#[test]
fn a_damaged_list_is_never_overwritten() {
    let state = State::new("list_damaged");
    // A list cut short by a writer that died mid-write.
    let cut = "//! atlas recent 1\n{\n  projects: [\n    {\n      path: \"C:/work/harbor\",\n";
    std::fs::write(state.file(), cut).unwrap();
    let mut r = start(&state, Lang::En);
    // The console names the problem at start.
    let named = |r: &Rig2| {
        r.studio()
            .shared()
            .diagnostics
            .iter()
            .any(|d| d.code.starts_with("ATL-FORMAT-") && d.message.contains("recent-projects"))
    };
    assert!(named(&r), "{:?}", r.studio().shared().diagnostics);
    let own = project_in(&state.0.join("home"), "own");
    open_and_close(&mut r, &own);
    assert_eq!(
        std::fs::read_to_string(state.file()).unwrap(),
        cut,
        "the damaged file is kept for the person to repair"
    );
}

#[test]
fn an_interrupted_write_leaves_the_old_list() {
    let state = State::new("list_cut");
    let dirs = three(&state);
    let before = std::fs::read_to_string(state.file()).unwrap();
    // A writer that died before its rename left its half temporary file beside the list.
    std::fs::write(state.0.join("recent-projects.atl.tmp"), "//! atlas rec").unwrap();
    let (list, problem) = RecentProjects::load(&state.file());
    assert!(problem.is_none());
    assert_eq!(list.entries().len(), dirs.len(), "the old list reads whole");
    assert_eq!(std::fs::read_to_string(state.file()).unwrap(), before);
    // The next write goes through and keeps every old entry.
    let mut r = start(&state, Lang::En);
    let own = project_in(&state.0.join("home"), "own");
    open_and_close(&mut r, &own);
    assert_eq!(
        on_disk(&state),
        sorted(&[&dirs[0], &dirs[1], &dirs[2], &own])
    );
}

/// Another instance in the middle of its write holds its temporary file: this one's write must
/// not need the same file.
#[cfg(windows)]
#[test]
fn a_write_does_not_share_another_writers_temporary_file() {
    use std::os::windows::fs::OpenOptionsExt;
    let state = State::new("list_tmp");
    let dirs = three(&state);
    let held = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .share_mode(0)
        .open(state.0.join("recent-projects.atl.tmp"))
        .unwrap();
    let mut r = start(&state, Lang::En);
    let own = project_in(&state.0.join("home"), "own");
    open_and_close(&mut r, &own);
    drop(held);
    assert_eq!(
        on_disk(&state),
        sorted(&[&dirs[0], &dirs[1], &dirs[2], &own])
    );
}

#[test]
fn rebase_merges_field_by_field() {
    let mut base = RecentProjects::default();
    base.touch("C:/a", "a", 10);
    base.touch("C:/b", "b", 20);
    // Here: a opened again and b removed; there: a pinned and renamed, c added.
    let mut here = base.clone();
    here.touch("C:/a", "a", 30);
    assert!(here.remove("C:/b"));
    let mut there = base.clone();
    there.toggle_pin("C:/a");
    there.touch("C:/a", "a2", 25);
    there.touch("C:/c", "c", 40);
    let merged = here.rebase(&base, &there);
    let a = merged.get("C:/a").unwrap();
    assert!(a.pinned, "the other's pin stays");
    assert_eq!(a.opened, 30, "the newest open wins");
    assert_eq!(a.name, "a2", "a name this instance did not change stays");
    assert!(merged.get("C:/b").is_none(), "removed here");
    assert!(merged.get("C:/c").is_some(), "added there");
    // Nothing changed here: the disk list as it is.
    assert_eq!(base.rebase(&base, &there), there);
}

#[test]
fn older_projects_stay_listed_past_twenty() {
    let state = State::new("list_many");
    let mut list = RecentProjects::default();
    for i in 0..30_u64 {
        list.touch(&text_of(&state.0.join(format!("p{i}"))), "p", NOW - 100 + i);
    }
    assert_eq!(list.entries().len(), 30, "a touch drops nothing");
    list.save(&state.file()).unwrap();
    let mut r = start(&state, Lang::En);
    assert_eq!(r.studio().start().unwrap().recent.entries().len(), 30);
    let own = project_in(&state.0.join("home"), "own");
    open_and_close(&mut r, &own);
    assert_eq!(state.list().entries().len(), 31);
}

/// L-format-07: a list a person edited keeps its comments and layout; a save changes only the
/// changed value.
#[test]
fn a_save_keeps_what_a_person_wrote_in_the_list() {
    let state = State::new("list_hand");
    let hand = "//! atlas recent 1\n// My projects.\n{\n  projects: [\n    // the main one\n    { path: \"C:/work/a\", name: \"a\", opened: 20, pinned: false },\n\n    { path: \"C:/work/b\", name: \"b\", opened: 10, pinned: false }, // old\n  ],\n}\n";
    std::fs::write(state.file(), hand).unwrap();
    let mut base = state.list();
    let mut list = base.clone();
    list.save_merged(&mut base, &state.file()).unwrap();
    assert_eq!(std::fs::read_to_string(state.file()).unwrap(), hand);
    list.touch("C:/work/a", "a", 30);
    list.save_merged(&mut base, &state.file()).unwrap();
    assert_eq!(
        std::fs::read_to_string(state.file()).unwrap(),
        hand.replace("opened: 20", "opened: 30")
    );
}
