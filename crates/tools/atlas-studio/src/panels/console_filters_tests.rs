//! The console's levels, hides and counts (LOG-4, log levels section 5.1): `debug` and `trace`
//! lines wait for their menu items, a row hides its code or its category, the chips count what
//! is left, the status bar counts every error, the search words filter by category, code and
//! source, and the filters are the person's, kept beside the play mode and never in the
//! project's settings.

use std::path::PathBuf;

use atlas_core::Severity;
use atlas_ui::UiNode;

use super::console;
use super::console_filters::{ConsoleFilters, Part, FILTERS_FILE};
use crate::chrome::STATUS;
use crate::docking_tests::run;
use crate::panel::Diagnostic;
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, SCENE};

fn rig(test: &str) -> Rig {
    Rig::with(test, SCENE, (1600, 900), Lang::En, ThemeChoice::Dark)
}

fn report(r: &mut Rig, lines: &[&str]) {
    let shared = r.s.app_mut().shared_mut();
    for l in lines {
        let code = atlas_core::line_code(l).unwrap_or_default();
        shared.report(Diagnostic::run_line(code, (*l).to_owned()));
    }
    r.settle();
}

fn content(r: &Rig) -> UiNode {
    r.panel(console::ID).expect("the console")
}

/// The messages of the rows shown, newest first.
fn shown(r: &Rig) -> Vec<String> {
    let Some(list) = r.under(content(r), &[console::LIST]) else {
        return Vec::new();
    };
    let tree = r.tree();
    let rows: Vec<UiNode> = tree.children(list).collect();
    rows.into_iter()
        .map(|row| {
            let mut out = String::new();
            let mut stack = vec![row];
            while let Some(n) = stack.pop() {
                out.push_str(tree.text(n).unwrap_or(""));
                stack.extend(tree.children(n));
            }
            out.replace('\n', "")
        })
        .collect()
}

fn count(r: &Rig, chip: &str) -> String {
    let chip = r.under(content(r), &[console::FILTER, chip]).expect("chip");
    r.tree()
        .text(r.under(chip, &["count"]).expect("count"))
        .unwrap_or("")
        .to_owned()
}

fn root(r: &Rig) -> PathBuf {
    let shared = r.studio().shared();
    let project = shared.project.as_ref().expect("a project");
    project.root().expect("a folder").to_path_buf()
}

fn show_messages(r: &mut Rig) {
    run(r, "console.show.messages", &[]);
}

#[test]
fn debug_and_trace_lines_are_hidden_at_first() {
    let mut r = rig("log-debug");
    show_messages(&mut r);
    report(
        &mut r,
        &[
            "atlas run: info[run]: loaded",
            "atlas run: debug[game.ai]: path found",
            "atlas run: trace[render]: pass 3",
        ],
    );
    let lines = shown(&r);
    assert!(lines.iter().any(|l| l.contains("loaded")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("path found")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("pass 3")), "{lines:?}");
    assert_eq!(count(&r, console::MESSAGES), "1");
    run(&mut r, "console.show.debug", &[]);
    let lines = shown(&r);
    assert!(lines.iter().any(|l| l.contains("path found")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("pass 3")), "{lines:?}");
    run(&mut r, "console.show.trace", &[]);
    assert!(shown(&r).iter().any(|l| l.contains("pass 3")));
    assert_eq!(count(&r, console::MESSAGES), "3");
}

#[test]
fn hide_code_from_a_row_hides_every_line_of_that_code() {
    let mut r = rig("log-hide-code");
    report(
        &mut r,
        &[
            "atlas run: warning: tick 3 ATL-PROJECT-0036 entity ent_a: gone",
            "atlas run: warning: tick 9 ATL-PHYS-0012 entity ent_b: slow",
            "atlas run: warning: tick 5 ATL-PROJECT-0036 entity ent_c: gone",
        ],
    );
    assert_eq!(shown(&r).len(), 3);
    run(
        &mut r,
        "console.row.hide_code",
        &[("code", "ATL-PROJECT-0036")],
    );
    let lines = shown(&r);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("ATL-PHYS-0012"), "{lines:?}");
    // The hide is an applied chip; its close mark takes it away.
    let chip = r.under(content(&r), &[console::FILTER, "hide0"]);
    assert!(chip.is_some(), "the applied chip");
    run(
        &mut r,
        "console.filter.remove",
        &[("part", "code"), ("value", "ATL-PROJECT-0036")],
    );
    assert_eq!(shown(&r).len(), 3);
    // A category hides the categories under it; only-this-category keeps one.
    run(
        &mut r,
        "console.row.hide_category",
        &[("category", "project")],
    );
    assert_eq!(shown(&r).len(), 1);
    run(
        &mut r,
        "console.filter.remove",
        &[("part", "cat"), ("value", "project")],
    );
    run(
        &mut r,
        "console.row.only_category",
        &[("category", "project")],
    );
    assert_eq!(shown(&r).len(), 2);
}

#[test]
fn a_hidden_warning_code_leaves_the_warning_count() {
    let mut r = rig("log-count");
    report(
        &mut r,
        &[
            "atlas run: warning: tick 3 ATL-PROJECT-0036 entity ent_a: gone",
            "atlas run: warning: tick 5 ATL-PROJECT-0036 entity ent_c: gone",
            "atlas run: warning: tick 9 ATL-PHYS-0012 entity ent_b: slow",
        ],
    );
    assert_eq!(count(&r, console::WARNINGS), "3");
    run(
        &mut r,
        "console.row.hide_code",
        &[("code", "ATL-PROJECT-0036")],
    );
    assert_eq!(count(&r, console::WARNINGS), "1");
}

#[test]
fn a_hidden_error_still_counts_in_the_status_bar() {
    let mut r = rig("log-status");
    report(
        &mut r,
        &["atlas run: error: tick 3 ATL-RUN-0004 system spin: broke"],
    );
    run(&mut r, "console.row.hide_code", &[("code", "ATL-RUN-0004")]);
    assert_eq!(count(&r, console::ERRORS), "0");
    assert!(shown(&r).is_empty());
    let status = r.s.node(&["studio", STATUS]).expect("the status bar");
    let tree = r.tree();
    let mut said = String::new();
    let mut stack = vec![status];
    while let Some(n) = stack.pop() {
        said.push_str(tree.text(n).unwrap_or(""));
        said.push(' ');
        stack.extend(tree.children(n));
    }
    assert!(said.contains("1 issue"), "{said}");
}

#[test]
fn search_words_filter_by_category_code_and_source() {
    let at = |level: Severity, category: &str, code: &str, origin: &'static str| Diagnostic {
        code: code.to_owned(),
        message: format!("{category} {code}"),
        fix: None,
        entity: None,
        level,
        category: category.to_owned(),
        origin,
        time_s: 0,
        count: 1,
        id: 0,
    };
    let lines = [
        at(Severity::Warning, "phys", "ATL-PHYS-0012", "run"),
        at(Severity::Warning, "project", "ATL-PROJECT-0036", "run"),
        at(Severity::Error, "game.ai", "", "script"),
        at(Severity::Error, "studio", "ATL-STUDIO-0001", "studio"),
    ];
    let kept = |search: &str| -> Vec<usize> {
        let filters = ConsoleFilters {
            search: search.to_owned(),
            ..ConsoleFilters::default()
        };
        (0..lines.len())
            .filter(|i| !filters.hides(&lines[*i]) && filters.finds(&lines[*i]))
            .collect()
    };
    assert_eq!(kept(""), [0, 1, 2, 3]);
    assert_eq!(kept("cat:phys"), [0]);
    assert_eq!(kept("-cat:phys"), [1, 2, 3]);
    assert_eq!(kept("cat:game"), [2], "a category holds the ones under it");
    assert_eq!(kept("code:ATL-PROJECT-0036"), [1]);
    assert_eq!(kept("-code:atl-project-0036"), [0, 2, 3]);
    assert_eq!(kept("src:script"), [2]);
    assert_eq!(kept("-src:run studio"), [3], "words and text together");
    assert_eq!(kept("cat:"), Vec::<usize>::new(), "an empty word is text");
}

#[test]
fn console_filters_are_kept_per_person_not_in_settings() {
    let mut r = rig("log-kept");
    let folder = root(&r);
    let settings = std::fs::read(folder.join("settings.atl")).ok();
    run(&mut r, "console.show.debug", &[]);
    run(
        &mut r,
        "console.row.hide_code",
        &[("code", "ATL-PROJECT-0036")],
    );
    let kept = ConsoleFilters::load(&folder);
    assert!(kept.debug);
    assert!(kept
        .hidden
        .contains(&(Part::Code, "ATL-PROJECT-0036".to_owned())));
    assert!(folder.join(FILTERS_FILE).exists());
    assert_eq!(
        std::fs::read(folder.join("settings.atl")).ok(),
        settings,
        "the project's settings are unchanged"
    );
    // The file reads back the same, and a damaged one is the defaults.
    assert_eq!(ConsoleFilters::parse(&kept.text()), kept);
    assert_eq!(
        ConsoleFilters::parse("other 2\nshow debug\n"),
        ConsoleFilters::default()
    );
    let mut all = ConsoleFilters {
        debug: true,
        trace: true,
        only: Some("game".to_owned()),
        search: "cat:phys slow  thing".to_owned(),
        ..ConsoleFilters::default()
    };
    all.hide(Part::Source, "run");
    all.hide(Part::Category, "render");
    assert_eq!(ConsoleFilters::parse(&all.text()), all);
}

#[test]
fn hide_in_project_is_one_undo_step() {
    let mut r = rig("log-mute");
    let folder = root(&r);
    let file = folder.join("settings.atl");
    let before = std::fs::read(&file).ok();
    run(
        &mut r,
        super::console_filters::MUTE_IN_PROJECT,
        &[("code", "ATL-PROJECT-0036")],
    );
    let written = std::fs::read_to_string(&file).unwrap_or_default();
    let muted = atlas_project::log_settings_of("settings.atl", &written).unwrap();
    assert_eq!(
        muted
            .mute
            .map(|m| m.iter().map(ToString::to_string).collect::<Vec<_>>()),
        Some(vec!["ATL-PROJECT-0036".to_owned()])
    );
    run(&mut r, crate::commands::UNDO, &[]);
    assert_eq!(std::fs::read(&file).ok(), before, "one undo step");
    // The person's own hides are not the project's.
    run(
        &mut r,
        "console.row.hide_code",
        &[("code", "ATL-PHYS-0012")],
    );
    assert_eq!(std::fs::read(&file).ok(), before);
}

#[test]
fn a_newer_filters_file_is_kept_aside_before_a_save() {
    let r = rig("console-kept");
    let folder = r.dir.path().to_path_buf();
    let file = folder.join(FILTERS_FILE);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "atlas-console 9\nhide code X\n").unwrap();
    ConsoleFilters::default().save(&folder).unwrap();
    let kept = PathBuf::from(format!("{}.bad", file.display()));
    let kept = std::fs::read_to_string(kept).ok();
    assert_eq!(kept.as_deref(), Some("atlas-console 9\nhide code X\n"));
}
