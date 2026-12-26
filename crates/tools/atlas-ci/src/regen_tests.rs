use atlas_core::fuzz::mutations;

use crate::regen::{
    apply, changes, guard, is_current, parse_options, report_changes, Change, Doc, PAGES_DIR,
};
use crate::test_support::Fixture;

fn doc(path: &str, text: &str, exact: bool) -> Doc {
    Doc {
        path: path.to_string(),
        text: text.to_string(),
        exact,
    }
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn a_reference_ignores_line_endings_and_trailing_blank_lines_a_page_only_line_endings() {
    let reference = doc("r.md", "a\nb\n", false);
    assert!(is_current(Some("a\r\nb\n\n\n"), &reference));
    assert!(!is_current(Some("a\nc\n"), &reference));
    assert!(!is_current(None, &reference));
    let page = doc("p.md", "a\nb\n", true);
    assert!(is_current(Some("a\r\nb\r\n"), &page));
    assert!(
        !is_current(Some("a\nb\n\n"), &page),
        "a page is compared exactly"
    );
    assert!(!is_current(Some("a\nb"), &page));
}

#[test]
fn missing_stale_and_orphan_files_are_listed_sorted() {
    let fx = Fixture::new()
        .with("docs/reference/e.md", "old\n")
        .with("docs/reference/same.md", "same\n")
        .with(&format!("{PAGES_DIR}/ATL-A-0001.md"), "p\n")
        .with(&format!("{PAGES_DIR}/ATL-A-0002.md"), "orphan\n")
        .with(&format!("{PAGES_DIR}/README.md"), "kept\n");
    let docs = [
        doc("docs/reference/e.md", "new\n", false),
        doc("docs/reference/same.md", "same\n", false),
        doc("docs/reference/new.md", "n\n", false),
        doc(&format!("{PAGES_DIR}/ATL-A-0001.md"), "p\n", true),
    ];
    let list = changes(&fx.repo(), &docs, true);
    assert_eq!(
        list,
        vec![
            Change::Write("docs/reference/e.md".into()),
            Change::Write("docs/reference/new.md".into()),
            Change::Remove(format!("{PAGES_DIR}/ATL-A-0002.md")),
        ]
    );
    let without = changes(&fx.repo(), &docs, false);
    assert_eq!(
        without.len(),
        2,
        "pages are not pruned when the group is not regenerated"
    );
}

#[test]
fn check_mode_lists_stale_files_and_writes_nothing() {
    let fx = Fixture::new().with("docs/reference/e.md", "old\n");
    let docs = [doc("docs/reference/e.md", "new\n", false)];
    let report = report_changes(&fx.repo(), &docs, false, true).unwrap();
    assert!(report.failed());
    assert_eq!(report.lines(), ["stale: docs/reference/e.md"]);
    assert_eq!(fx.repo().read_text("docs/reference/e.md").unwrap(), "old\n");
}

#[test]
fn write_mode_prints_what_changed_and_a_second_run_changes_nothing() {
    let fx = Fixture::new()
        .with("docs/reference/e.md", "old\n")
        .with(&format!("{PAGES_DIR}/ATL-A-0009.md"), "gone\n");
    let docs = [
        doc("docs/reference/e.md", "new\n", false),
        doc(&format!("{PAGES_DIR}/ATL-A-0001.md"), "page\n", true),
    ];
    let first = report_changes(&fx.repo(), &docs, true, false).unwrap();
    assert!(!first.failed());
    assert_eq!(
        first.lines(),
        [
            format!("changed: {PAGES_DIR}/ATL-A-0001.md"),
            "changed: docs/reference/e.md".to_string(),
            format!("removed: {PAGES_DIR}/ATL-A-0009.md"),
        ]
    );
    assert_eq!(fx.repo().read_text("docs/reference/e.md").unwrap(), "new\n");
    assert!(!fx.repo().exists(&format!("{PAGES_DIR}/ATL-A-0009.md")));
    let second = report_changes(&fx.repo(), &docs, true, false).unwrap();
    assert!(second.lines().is_empty());
}

/// A small deterministic generator for the property test (no dependency).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13; // fixed: xorshift64 constants
        self.0 ^= self.0 >> 7; // fixed: xorshift64 constants
        self.0 ^= self.0 << 17; // fixed: xorshift64 constants
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[test]
fn regeneration_is_idempotent_for_any_starting_state() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15); // fixed: a seed
    for round in 0..40 {
        let fx = Fixture::new();
        let mut docs = Vec::new();
        for i in 0..rng.below(5) {
            let page = rng.below(2) == 0;
            let path = if page {
                format!("{PAGES_DIR}/ATL-T-{i:04}.md")
            } else {
                format!("docs/reference/r{i}.md")
            };
            let text = format!("doc {round} {i} {}\n", rng.below(3));
            match rng.below(4) {
                0 => {}
                1 => fx.write(&path, text.as_bytes()),
                2 => fx.write(&path, text.replace('\n', "\r\n").as_bytes()),
                _ => fx.write(&path, b"something else\n"),
            }
            docs.push(doc(&path, &text, page));
        }
        for orphan in 0..rng.below(3) {
            fx.write(&format!("{PAGES_DIR}/ATL-ORPHAN-{orphan:04}.md"), b"x\n");
        }
        let repo = fx.repo();
        let list = changes(&repo, &docs, true);
        apply(&repo, &docs, &list).unwrap();
        assert!(changes(&repo, &docs, true).is_empty(), "round {round}");
        let text_before: Vec<String> = docs
            .iter()
            .map(|d| repo.read_text(&d.path).unwrap())
            .collect();
        apply(&repo, &docs, &changes(&repo, &docs, true)).unwrap();
        let text_after: Vec<String> = docs
            .iter()
            .map(|d| repo.read_text(&d.path).unwrap())
            .collect();
        assert_eq!(text_before, text_after);
    }
}

#[test]
fn a_text_with_the_lock_wait_line_is_refused() {
    assert!(guard("a.md", "fine\n").is_ok());
    let err = guard(
        "a.md",
        "x\nwaiting for the Atlas build lock (another build is running)...\n",
    )
    .unwrap_err();
    assert!(err.contains("a.md"));
}

#[test]
fn options_are_parsed_and_unknown_ones_refused() {
    assert_eq!(
        parse_options(&[]).unwrap(),
        crate::regen::Options::default()
    );
    let o = parse_options(&args(&["--check"])).unwrap();
    assert!(o.check);
    assert!(parse_options(&args(&["--progress"])).is_err());
    assert!(parse_options(&args(&["--date", "2026-10-17"])).is_err());
    assert!(parse_options(&args(&["--bogus"])).is_err());
}

#[test]
fn damaged_option_lists_never_panic() {
    let base = "--check --x";
    for bytes in mutations(base.as_bytes(), 5_000) {
        let text = String::from_utf8_lossy(&bytes).to_string();
        let list: Vec<String> = text.split(' ').map(str::to_string).collect();
        let _ = parse_options(&list);
    }
}

#[test]
fn damaged_existing_files_never_panic_the_comparison() {
    let fx = Fixture::new();
    for (i, bytes) in mutations(b"# Title\r\nline\n\n", 300).enumerate() {
        fx.write("docs/reference/x.md", &bytes);
        let docs = [doc("docs/reference/x.md", "# Title\nline\n", i % 2 == 0)];
        let _ = changes(&fx.repo(), &docs, true);
    }
}

#[test]
fn the_summary_names_the_count_and_the_mode() {
    use crate::regen::summary_line;
    assert_eq!(
        summary_line(true, 0),
        "regen: every generated document is current"
    );
    assert_eq!(
        summary_line(false, 0),
        "regen: every generated document is current"
    );
    assert_eq!(
        summary_line(true, 2),
        "regen: 2 stale file(s); run 'atlas-ci regen'"
    );
    assert_eq!(summary_line(false, 3), "regen: 3 file(s) changed");
}
