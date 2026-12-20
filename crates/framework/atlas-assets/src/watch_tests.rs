//! The poll watcher: driven by a fake clock (the `now` of each poll), never by sleeps.

use std::time::Duration;

use super::{FileWatcher, PollWatcher, WatchOptions};
use crate::testutil::{make_dir_link, Scratch};
use crate::{Project, ProjectPath};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn options() -> WatchOptions {
    WatchOptions {
        interval: ms(250),
        debounce: ms(100),
    }
}

fn names(paths: &[ProjectPath]) -> Vec<&str> {
    paths.iter().map(ProjectPath::as_str).collect()
}

#[test]
fn watcher_reports_a_changed_file_once_after_debounce() {
    let dir = Scratch::new();
    dir.write("tex/rock.png", "one");
    dir.write("scripts/mover.as", "two");
    let mut w = PollWatcher::new(Project::open(dir.path()).unwrap(), options()).unwrap();
    assert!(
        w.poll(ms(0)).unwrap().is_empty(),
        "the baseline is not a change"
    );
    dir.write("tex/rock.png", "one, longer");
    assert!(w.poll(ms(100)).unwrap().is_empty(), "no listing is due yet");
    assert!(w.poll(ms(250)).unwrap().is_empty(), "seen, settling");
    assert!(w.poll(ms(349)).unwrap().is_empty(), "one millisecond short");
    assert_eq!(names(&w.poll(ms(350)).unwrap()), ["tex/rock.png"]);
    assert!(w.poll(ms(500)).unwrap().is_empty(), "reported once");
    assert!(w.poll(ms(800)).unwrap().is_empty());
    // A write during the window starts it again.
    dir.write("scripts/mover.as", "two, longer");
    assert!(w.poll(ms(1000)).unwrap().is_empty());
    dir.write("scripts/mover.as", "two, longer still");
    assert!(
        w.poll(ms(1099)).unwrap().is_empty(),
        "stamp moved: settling again"
    );
    assert!(w.poll(ms(1150)).unwrap().is_empty());
    assert_eq!(names(&w.poll(ms(1199)).unwrap()), ["scripts/mover.as"]);
    // The same bytes written again (a new time) are not a change.
    dir.write("scripts/mover.as", "two, longer still");
    std::fs::File::options()
        .append(true)
        .open(dir.path().join("scripts/mover.as"))
        .unwrap()
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(5))
        .unwrap();
    assert!(w.poll(ms(1500)).unwrap().is_empty());
    assert!(
        w.poll(ms(1600)).unwrap().is_empty(),
        "same bytes: no report"
    );
    // Created and removed files are reported.
    dir.write("ui/hud.atl", "new");
    std::fs::remove_file(dir.path().join("tex/rock.png")).unwrap();
    assert!(w.poll(ms(2000)).unwrap().is_empty());
    assert_eq!(
        names(&w.poll(ms(2100)).unwrap()),
        ["tex/rock.png", "ui/hud.atl"]
    );
    assert!(w.poll(ms(3000)).unwrap().is_empty());
    assert!(w.listings() >= 6, "{}", w.listings());
}

#[test]
fn a_same_length_write_within_one_clock_tick_is_seen() {
    let dir = Scratch::new();
    dir.write("tex/a.png", "red!");
    let file = dir.path().join("tex/a.png");
    let at = std::fs::metadata(&file).unwrap().modified().unwrap();
    let mut w = PollWatcher::new(Project::open(dir.path()).unwrap(), options()).unwrap();
    w.poll(ms(0)).unwrap();
    // Other bytes, the same length and the same time: the stamp did not move.
    dir.write("tex/a.png", "blue");
    std::fs::File::options()
        .append(true)
        .open(&file)
        .unwrap()
        .set_modified(at)
        .unwrap();
    assert!(w.poll(ms(250)).unwrap().is_empty());
    assert_eq!(names(&w.poll(ms(350)).unwrap()), ["tex/a.png"]);
    // An old file is not read at a listing: its stamp decides.
    let old = std::time::SystemTime::now() - Duration::from_mins(1);
    std::fs::File::options()
        .append(true)
        .open(&file)
        .unwrap()
        .set_modified(old)
        .unwrap();
    assert_eq!(names(&w.poll(ms(600)).unwrap()), Vec::<&str>::new());
    assert_eq!(
        names(&w.poll(ms(700)).unwrap()),
        Vec::<&str>::new(),
        "same bytes"
    );
}

#[test]
fn a_write_inside_the_quiet_window_starts_it_again() {
    let dir = Scratch::new();
    dir.write("a.as", "a");
    let mut w = PollWatcher::new(Project::open(dir.path()).unwrap(), options()).unwrap();
    w.poll(ms(0)).unwrap();
    dir.write("a.as", "ab");
    assert!(w.poll(ms(250)).unwrap().is_empty(), "seen at the listing");
    // Written again after the listing: the check at the end of the window sees it moved.
    dir.write("a.as", "abc");
    assert!(w.poll(ms(350)).unwrap().is_empty(), "still being written");
    assert!(w.poll(ms(449)).unwrap().is_empty());
    assert_eq!(names(&w.poll(ms(450)).unwrap()), ["a.as"]);
}

#[test]
fn a_poll_before_the_next_listing_reads_no_folder() {
    let dir = Scratch::new();
    dir.write("a.txt", "a");
    let mut w = PollWatcher::new(Project::open(dir.path()).unwrap(), options()).unwrap();
    w.poll(ms(0)).unwrap();
    let after_first = w.listings();
    for t in 1..250 {
        w.poll(ms(t)).unwrap();
    }
    assert_eq!(w.listings(), after_first, "no listing between intervals");
    w.poll(ms(250)).unwrap();
    assert_eq!(w.listings(), after_first + 1);
}

#[test]
fn watcher_ignores_files_outside_the_project() {
    let outer = Scratch::new();
    outer.write("game/scripts/a.as", "a");
    outer.write("game/.atlas/reports/r.txt", "r");
    outer.write("game/.git/HEAD", "h");
    outer.write("elsewhere/b.as", "b");
    let project = Project::open(outer.path().join("game")).unwrap();
    let mut w = PollWatcher::new(project, options()).unwrap();
    w.poll(ms(0)).unwrap();
    outer.write("elsewhere/b.as", "b, changed");
    outer.write("elsewhere/new.as", "new");
    outer.write("game/.atlas/reports/r.txt", "r, changed");
    outer.write("game/.git/HEAD", "h, changed");
    // A link out of the project (skipped where the system refuses to make one).
    let link = outer.path().join("game/out");
    let linked = make_dir_link(&link, &outer.path().join("elsewhere"));
    if linked {
        outer.write("elsewhere/b.as", "b, changed again");
    }
    assert!(w.poll(ms(250)).unwrap().is_empty());
    assert!(
        w.poll(ms(400)).unwrap().is_empty(),
        "nothing outside is seen"
    );
    // The control: a change inside is.
    outer.write("game/scripts/a.as", "a, changed");
    assert!(w.poll(ms(500)).unwrap().is_empty());
    assert_eq!(names(&w.poll(ms(600)).unwrap()), ["scripts/a.as"]);
}
