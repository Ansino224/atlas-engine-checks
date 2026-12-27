//! Tests of the log tail: the plain line format the Studio console copies, the level of a run
//! line, and the bounded tail a crash report and the in-game console read.

use std::sync::Arc;

use crate::tail::{line_code, LogLine, LogTail};
use crate::Severity;

fn line(level: Severity, code: &str, message: &str, source: &str) -> LogLine {
    LogLine {
        time_s: 3_723,
        level,
        category: String::new(),
        code: code.to_owned(),
        message: message.to_owned(),
        source: source.to_owned(),
    }
}

#[test]
fn the_plain_line_is_time_level_code_message_source() {
    let l = line(Severity::Error, "ATL-RUN-0004", "it broke", "ent_a");
    assert_eq!(l.plain(), "01:02:03 error ATL-RUN-0004 it broke ent_a");
    // An empty part is left out, not written as two spaces.
    let l = line(Severity::Info, "", "started", "run");
    assert_eq!(l.plain(), "01:02:03 info started run");
    // The clock wraps at midnight (UTC).
    let mut l = line(Severity::Warning, "", "late", "run");
    l.time_s = 86_400 + 59;
    assert_eq!(l.plain(), "00:00:59 warning late run");
    l.level = Severity::Fatal;
    l.time_s = 86_399;
    assert_eq!(l.plain(), "23:59:59 fatal late run");
    // The category follows the level.
    l.category = "game.ai".to_owned();
    l.level = Severity::Debug;
    assert_eq!(l.plain(), "23:59:59 debug game.ai late run");
}

#[test]
fn a_run_line_keeps_its_code_and_its_level() {
    let l = LogLine::run_line(0, "atlas run: tick 3 ATL-SIM-0002 system spin: failed");
    assert_eq!(l.code, "ATL-SIM-0002");
    assert_eq!(l.level, Severity::Info);
    assert_eq!(l.source, "run");
    assert_eq!(
        l.message,
        "atlas run: tick 3 ATL-SIM-0002 system spin: failed"
    );
    assert_eq!(
        LogLine::run_line(0, "error: ATL-RUN-0004: no").level,
        Severity::Error
    );
    assert_eq!(
        LogLine::run_line(0, "warning: slow").level,
        Severity::Warning
    );
    assert_eq!(
        LogLine::run_line(0, "atlas run: warning: no sound").level,
        Severity::Warning
    );
    let tick = "atlas run: warning: tick 3 ATL-SIM-0001 system spin: slow";
    let l = LogLine::run_line(0, tick);
    assert_eq!(
        (l.level, l.code.as_str()),
        (Severity::Warning, "ATL-SIM-0001")
    );
    assert_eq!(
        LogLine::run_line(0, "atlas run: error: gone").level,
        Severity::Error
    );
    assert_eq!(LogLine::run_line(0, "atlas run: started").code, "");
}

#[test]
fn line_code_finds_the_first_whole_code() {
    assert_eq!(
        line_code("x ATL-RUN-0004: y ATL-SIM-0001").as_deref(),
        Some("ATL-RUN-0004")
    );
    assert_eq!(line_code("ATL-RUN-004 short"), None);
    assert_eq!(line_code("ATL-RUN-00041 long"), None);
    assert_eq!(line_code("ATL-RUN-12a4"), None);
    assert_eq!(line_code("no code"), None);
    assert_eq!(line_code("ATL-UI-0001-").as_deref(), Some("ATL-UI-0001"));
}

#[test]
fn the_tail_keeps_the_newest_lines_oldest_first() {
    let tail = LogTail::new(3);
    assert!(tail.is_empty());
    for i in 0..5 {
        tail.push(LogLine::run_line(i, &format!("line {i}")));
    }
    assert_eq!(tail.len(), 3);
    let kept: Vec<String> = tail.lines().into_iter().map(|l| l.message).collect();
    assert_eq!(kept, ["line 2", "line 3", "line 4"]);
    let last: Vec<String> = tail.last(2).into_iter().map(|l| l.message).collect();
    assert_eq!(last, ["line 3", "line 4"]);
    assert_eq!(tail.last(10).len(), 3);
    assert_eq!(tail.pushed(), 5);
    assert_eq!(LogTail::new(0).capacity(), 1);
}

#[test]
fn the_tail_is_shared_between_threads() {
    let tail = Arc::new(LogTail::new(100));
    let handles: Vec<_> = (0..4)
        .map(|t| {
            let tail = Arc::clone(&tail);
            std::thread::spawn(move || {
                for i in 0..10 {
                    tail.push(LogLine::run_line(0, &format!("{t}-{i}")));
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(tail.len(), 40);
}
