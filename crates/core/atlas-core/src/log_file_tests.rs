//! Tests of the log file: it holds its lines, stays under its limit with the newest lines, keeps
//! the last logs only, and never stops its run.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::{LogFile, LogLine, LogTail};

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("atlas-log-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read(folder: &Path, name: &str) -> String {
    std::fs::read_to_string(folder.join(name)).unwrap()
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_tail_with_a_file_writes_its_plain_lines_at_once() {
    let temp = Temp::new();
    let folder = temp.0.join("made/logs");
    let file = LogFile::create(&folder, "run", "game 1", 10_000).unwrap();
    assert_eq!(file.path(), folder.join("run.log"));
    let tail = LogTail::with_file(1, file);
    tail.push(LogLine::run_line(
        3_723,
        "error: ATL-RUN-0004 it broke\nbadly",
    ));
    tail.push(LogLine::run_line(3_724, "more"));
    // The ring keeps one line, the file every line.
    assert_eq!(tail.len(), 1);
    assert_eq!(
        read(&folder, "run.log"),
        "game 1\n01:02:03 error run ATL-RUN-0004 error: ATL-RUN-0004 it broke badly run\n\
         01:02:04 info more run\n"
    );
    assert_eq!(tail.log_path(), Some(folder.join("run.log")));
    assert_eq!(LogTail::new(1).log_path(), None);
}

#[test]
fn a_log_stays_under_its_limit_and_keeps_the_newest_lines() {
    let temp = Temp::new();
    let limit = 1_000;
    let mut log = LogFile::create(&temp.0, "run", "head", limit).unwrap();
    for n in 0..500 {
        log.line(&format!("line {n:04}"));
        let bytes: u64 = std::fs::read_dir(&temp.0)
            .unwrap()
            .map(|e| e.unwrap().metadata().unwrap().len())
            .sum();
        assert!(bytes <= limit, "{bytes} after line {n}");
    }
    assert_eq!(names(&temp.0), ["run.1.log", "run.log"]);
    let (older, newer) = (read(&temp.0, "run.1.log"), read(&temp.0, "run.log"));
    assert!(older.starts_with("head\nline "), "{older}");
    assert!(newer.starts_with("head\nline "), "{newer}");
    assert!(newer.ends_with("line 0499\n"));
    // No line is lost between the halves.
    let number = |text: &str| text[text.len() - 5..text.len() - 1].parse::<u32>().unwrap();
    let first: u32 = newer[10..14].parse().unwrap();
    assert_eq!(number(&older) + 1, first);
    // A half that is exactly full is not rotated: 5 bytes of header, 45 lines of 11 bytes.
    let mut exact = LogFile::create(&temp.0, "exact", "head", 1_000).unwrap();
    for _ in 0..45 {
        exact.line("0123456789");
    }
    assert_eq!(read(&temp.0, "exact.log").len(), 500);
    assert!(!temp.0.join("exact.1.log").exists());
    exact.line("x");
    assert_eq!(read(&temp.0, "exact.log"), "head\nx\n");
}

#[test]
fn a_log_opened_again_goes_on_under_the_same_limit() {
    let temp = Temp::new();
    for _ in 0..200 {
        LogFile::create(&temp.0, "run", "head", 1_000)
            .unwrap()
            .line("a line of a run");
    }
    let text = read(&temp.0, "run.log");
    assert!(text.ends_with("head\na line of a run\n"));
    assert!(text.len() <= 520, "{}", text.len());
}

#[test]
fn a_long_line_is_cut_at_a_character() {
    let temp = Temp::new();
    let mut log = LogFile::create(&temp.0, "run", "head", 1_000_000).unwrap();
    // 4095 bytes, then one character of 3 bytes over the cut.
    log.line(&format!("{}\u{20ac}end", "a".repeat(4_095)));
    log.line("after");
    assert_eq!(
        read(&temp.0, "run.log"),
        format!("head\n{}\nafter\n", "a".repeat(4_095))
    );
}

#[test]
fn only_the_last_logs_are_kept_and_nothing_else_is_removed() {
    let temp = Temp::new();
    let put = |name: &str| std::fs::write(temp.0.join(name), "x").unwrap();
    for n in 1..=4 {
        put(&format!("run{n}.log"));
        put(&format!("run{n}.1.log"));
    }
    for other in ["notes.log", "run1.txt", "run2", "other.1.log"] {
        put(other);
    }
    LogFile::keep_last(&temp.0, 2, &|stem| stem.starts_with("run")).unwrap();
    assert_eq!(
        names(&temp.0),
        [
            "notes.log",
            "other.1.log",
            "run1.txt",
            "run2",
            "run3.1.log",
            "run3.log",
            "run4.1.log",
            "run4.log"
        ]
    );
    // Fewer than are kept: nothing goes.
    LogFile::keep_last(&temp.0, 9, &|stem| stem.starts_with("run")).unwrap();
    assert_eq!(names(&temp.0).len(), 8);
    assert!(LogFile::keep_last(&temp.0.join("none"), 2, &|_| true).is_err());
}

#[test]
fn a_log_that_can_no_longer_be_written_drops_its_lines() {
    let temp = Temp::new();
    std::fs::write(temp.0.join("file"), "x").unwrap();
    assert!(LogFile::create(&temp.0.join("file"), "run", "head", 1_000).is_err());
    let mut log = LogFile::create(&temp.0, "run", "head", 200).unwrap();
    // The rename at half of the limit fails: a folder is in the way.
    std::fs::create_dir_all(temp.0.join("run.1.log/full")).unwrap();
    for _ in 0..50 {
        log.line("a line of a run");
    }
    assert!(read(&temp.0, "run.log").len() <= 100);
}

/// RR-26: the file of a run that had nothing to tell goes, with its older half and the folder it
/// left empty; one with an error stays.
#[test]
fn the_file_of_a_quiet_run_can_be_dropped() {
    let temp = Temp::new();
    let folder = temp.0.join("logs");
    let tail = |stem: &str, limit| {
        LogTail::with_file(4, LogFile::create(&folder, stem, "game", limit).unwrap())
    };
    let quiet = tail("quiet", 200);
    for n in 0..20 {
        quiet.push(LogLine::run_line(n, "atlas run: warning: slow"));
    }
    assert_eq!(names(&folder), ["quiet.1.log", "quiet.log"]);
    let failed = tail("failed", 10_000);
    failed.push(LogLine::run_line(1, "error: ATL-RUN-0004 it broke"));
    failed.push(LogLine::run_line(2, "atlas run: over"));
    assert!(!failed.drop_quiet_file());
    assert!(quiet.drop_quiet_file());
    assert_eq!(names(&folder), ["failed.log"]);
    assert_eq!((quiet.log_path(), quiet.len()), (None, 4));
    // A line after it writes no file.
    quiet.push(LogLine::run_line(3, "late"));
    assert!(!quiet.drop_quiet_file());
    assert_eq!(names(&folder), ["failed.log"]);
    std::fs::remove_file(folder.join("failed.log")).unwrap();
    assert!(tail("last", 200).drop_quiet_file());
    assert!(!folder.exists(), "no empty folder is left");
    assert!(!LogTail::new(1).drop_quiet_file());
}
