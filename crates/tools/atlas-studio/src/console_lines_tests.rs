//! The console's lines (SA-8): a run's lines keep their level, the status bar counts errors and
//! warnings and opens Problems, a selected line shows all of itself and opens its source, the
//! search filters and counts, equal lines fold and a flood stays bounded.

use atlas_core::Severity;
use atlas_platform::{Key as PKey, PlatformEvent};
use atlas_ui::{LocalKey, UiNode};

use crate::chrome::STATUS;
use crate::docking_tests::{rect, to};
use crate::panel::Diagnostic;
use crate::panels::{console, files};
use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, CTRL, SCENE};

fn rig(test: &str, lang: Lang) -> Rig {
    Rig::with(test, SCENE, (1600, 900), lang, ThemeChoice::Dark)
}

fn running(test: &str, lang: Lang) -> (Rig, FakeState) {
    let mut r = rig(test, lang);
    let fake = FakeState::default();
    r.s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    r.key(PKey::F(5), &[]);
    say(
        &mut r,
        &fake,
        &["atlas run: started fixture scene scenes/main.atl: 4 entities"],
    );
    (r, fake)
}

fn say(r: &mut Rig, fake: &FakeState, lines: &[&str]) {
    let lines = lines.iter().map(|l| (*l).to_owned());
    fake.borrow_mut().pending.extend(lines);
    r.settle();
}

fn report(r: &mut Rig, lines: &[&str]) {
    let shared = r.s.app_mut().shared_mut();
    for l in lines {
        shared.report(Diagnostic::run_line(String::new(), (*l).to_owned()));
    }
    r.settle();
}

fn content(r: &Rig) -> UiNode {
    r.panel(console::ID).expect("the console")
}

fn find(r: &Rig, from: UiNode, name: &str) -> Option<UiNode> {
    let tree = r.tree();
    let mut stack = vec![from];
    while let Some(n) = stack.pop() {
        if tree.local_key(n) == Some(LocalKey::named(name)) && tree.is_visible(n) == Some(true) {
            return Some(n);
        }
        stack.extend(tree.children(n));
    }
    None
}

fn text(r: &Rig, node: UiNode) -> String {
    r.tree().text(node).unwrap_or("").to_owned()
}

/// Every text under `node`, joined.
fn said(r: &Rig, node: UiNode) -> String {
    // A line break is only for the width: the text is all there without it.
    let mut out = text(r, node).replace('\n', "");
    for c in r.tree().children(node) {
        out.push(' ');
        out.push_str(&said(r, c));
    }
    out
}

fn rows(r: &Rig) -> Vec<UiNode> {
    match r.under(content(r), &[console::LIST]) {
        Some(list) => r.tree().children(list).collect(),
        None => Vec::new(),
    }
}

/// The text of the status bar's count.
fn issues(r: &Rig) -> Option<String> {
    let status = r.s.node(&["studio", STATUS])?;
    find(r, status, "diagnostics").map(|n| said(r, n).trim().to_owned())
}

#[test]
fn run_lines_keep_their_level() {
    let (mut r, fake) = running("lines-level", Lang::En);
    say(
        &mut r,
        &fake,
        &[
            "atlas run: warning: ATL-DRAW-0001: the mesh is missing",
            "atlas run: warning: tick 0 ATL-ASSET-0005: the texture is missing",
            "atlas run: error: tick 3 ATL-SIM-0002 system fail: broken",
            "atlas run: tick 3 result 00ff",
            "error: ATL-RUN-0004: gone",
        ],
    );
    let level = |code: &str| {
        let d = &r.studio().shared().diagnostics;
        d.iter().find(|d| d.code == code).expect(code).level
    };
    assert_eq!(level("ATL-DRAW-0001"), Severity::Warning);
    assert_eq!(level("ATL-ASSET-0005"), Severity::Warning);
    assert_eq!(level("ATL-SIM-0002"), Severity::Error);
    assert_eq!(level("ATL-RUN-0004"), Severity::Error);
    // They show with the messages hidden, and the chips count them.
    assert_eq!(rows(&r).len(), 4);
    let count = |chip: &str| {
        let chip = r
            .under(content(&r), &[console::FILTER, chip])
            .expect("chip");
        text(&r, r.under(chip, &["count"]).unwrap())
    };
    assert_eq!(
        (count("errors"), count("warnings")),
        ("2".into(), "2".into())
    );
}

#[test]
fn the_issue_count_is_errors_and_warnings() {
    for (lang, words) in [
        (Lang::En, ["1 issue", "2 issues", "No problems"]),
        (Lang::Es, ["1 problema", "2 problemas", "Sin problemas"]),
    ] {
        let mut r = rig("lines-count", lang);
        report(&mut r, &["atlas run: started", "loaded"]);
        assert_eq!(issues(&r), None, "information is no issue");
        // With nothing wrong Problems says so.
        let tab = r
            .under(content(&r), &[console::FILTER, console::PROBLEMS_TAB])
            .unwrap();
        r.click_node(tab, &[]);
        assert!(
            said(&r, content(&r)).contains(words[2]),
            "{}",
            said(&r, content(&r))
        );
        r.click_node(tab, &[]);
        report(&mut r, &["warning: slow"]);
        assert_eq!(issues(&r).as_deref(), Some(words[0]));
        report(&mut r, &["error: broken"]);
        assert_eq!(issues(&r).as_deref(), Some(words[1]));
        // A click opens Problems, with the issues in it, even with the console closed.
        crate::docking_tests::run(&mut r, "studio.panel.toggle", &[("panel", console::ID)]);
        assert!(!r.studio().panels().is_open(console::ID));
        let status = r.s.node(&["studio", STATUS]).unwrap();
        let n = find(&r, status, "diagnostics").unwrap();
        r.click_node(n, &[]);
        r.settle();
        let list = r
            .under(content(&r), &[console::PROBLEMS])
            .expect("the problems show");
        let shown = said(&r, list);
        assert!(
            shown.contains("slow") && shown.contains("broken"),
            "{shown}"
        );
        assert!(!shown.contains("loaded"), "{shown}");
        // Again: they stay.
        r.click_node(n, &[]);
        r.settle();
        assert!(r.under(content(&r), &[console::PROBLEMS]).is_some());
    }
}

#[test]
fn a_console_line_wraps_and_shows_all_of_itself_when_selected() {
    let mut r = Rig::with(
        "lines-wrap",
        SCENE,
        (1024, 640),
        Lang::En,
        ThemeChoice::Dark,
    );
    let e = atlas_core::err!(
        atlas_project::errors::UNKNOWN_COMPONENT,
        component = "Wheel".repeat(30),
        known = "none"
    );
    r.s.app_mut().shared_mut().report(Diagnostic::of(&e, None));
    r.settle();
    let row = rows(&r)[0];
    let line = find(&r, row, "text").expect("its text");
    assert!(
        rect(&r, line).h > 30.0,
        "several lines: {:?}",
        rect(&r, line)
    );
    assert!(rect(&r, line).x + rect(&r, line).w <= rect(&r, row).x + rect(&r, row).w + 0.6);
    // The painter breaks lines only where the text has a break: each one fits.
    assert!(text(&r, line).contains('\n'), "{}", text(&r, line));
    let fits = |r: &Rig, n: UiNode| {
        let style = *r.tree().style(n).unwrap();
        for piece in text(r, n).lines() {
            let call = atlas_ui::layout::MeasureCall {
                node: n,
                kind: atlas_ui::NodeKind::Label,
                text: piece,
                constraint: atlas_ui::layout::Constraint {
                    known_w: None,
                    known_h: None,
                    avail_w: atlas_ui::layout::Avail::MaxContent,
                    avail_h: atlas_ui::layout::Avail::MaxContent,
                },
            };
            let style = atlas_ui_text::NodeText::of(&style);
            let wide = crate::tests::bridge().measure_node(&call, style).w;
            assert!(
                wide <= rect(r, n).w + 0.6,
                "{piece:?}: {wide} in {:?}",
                rect(r, n)
            );
        }
    };
    fits(&r, line);
    r.click_node(line, &[]);
    r.settle();
    let row = rows(&r)[0];
    let d = r.studio().shared().diagnostics[0].clone();
    let shown = said(&r, row);
    for part in [&d.code, &d.message, d.fix.as_ref().expect("a fix")] {
        assert!(shown.contains(part.as_str()), "{part} in {shown}");
    }
    for part in ["text", "fix"] {
        let node = find(&r, row, part).unwrap_or_else(|| panic!("no {part}"));
        fits(&r, node);
        let (n, row) = (rect(&r, node), rect(&r, row));
        assert!(
            n.x + n.w <= row.x + row.w + 0.6 && n.y + n.h <= row.y + row.h + 0.6,
            "{part} {n:?} in {row:?}"
        );
    }
}

#[test]
fn a_console_line_opens_its_source() {
    let (mut r, fake) = running("lines-source", Lang::En);
    std::fs::create_dir_all(r.dir.path().join("scripts")).unwrap();
    std::fs::write(
        r.dir.path().join("scripts/spin.as"),
        "void tick(LocalTransform& t) {}\n",
    )
    .unwrap();
    std::fs::write(r.dir.path().join("scenes/other.atl"), SCENE).unwrap();
    say(
        &mut r,
        &fake,
        &[
            "atlas run: error: tick 1 ATL-SIM-0002 system fail entity ent_gamma: broken",
            "atlas run: error: tick 2 ATL-SCR-0002 system script:scripts/spin.as: scripts/spin.as:1:3: divided by zero",
            "atlas run: warning: scenes/other.atl: ATL-DRAW-0001: a mesh is missing",
            "atlas run: error: tick 9 ATL-SIM-0003 system fail: scripts/none.as is gone",
        ],
    );
    let open = |r: &mut Rig, shown: usize| -> Option<UiNode> {
        let line = find(r, rows(r)[shown], "text").unwrap();
        r.click_node(line, &[]);
        r.settle();
        find(r, rows(r)[shown], console::OPEN)
    };
    // No file of the project and no entity: nothing to open.
    assert!(open(&mut r, 0).is_none());
    // An entity: selected.
    let link = open(&mut r, 3).expect("a link to the entity");
    assert!(said(&r, link).contains("Gamma"), "{}", said(&r, link));
    r.s.app_mut().shared_mut().selection.clear();
    r.settle();
    let link = find(&r, rows(&r)[3], console::OPEN).unwrap();
    r.click_node(link, &[]);
    assert_eq!(r.selected(), ["ent_gamma"]);
    // A script: shown in Files, the panel opened for it.
    crate::docking_tests::run(&mut r, "studio.panel.toggle", &[("panel", files::ID)]);
    assert!(!r.studio().panels().is_open(files::ID));
    let link = open(&mut r, 2).expect("a link to the file");
    assert!(
        said(&r, link).contains("scripts/spin.as:1:3"),
        "{}",
        said(&r, link)
    );
    r.click_node(link, &[]);
    r.settle();
    assert!(r.studio().panels().is_open(files::ID));
    assert_eq!(
        r.studio()
            .shared()
            .reveal_file
            .as_ref()
            .map(|f| f.1.as_str()),
        Some("scripts/spin.as")
    );
    // A scene: opened.
    let link = open(&mut r, 1).expect("a link to the scene");
    r.click_node(link, &[]);
    r.settle();
    let scene = |r: &Rig| {
        let p = r.studio().shared().project.as_ref().unwrap();
        p.scene().unwrap().path().to_owned()
    };
    assert_eq!(scene(&r), "scenes/other.atl");
}

#[test]
fn console_search_filters_and_counts() {
    let mut r = rig("lines-search", Lang::En);
    report(
        &mut r,
        &[
            "error: alpha broke",
            "warning: beta slow",
            "error: ALPHA again",
        ],
    );
    let field = r
        .under(content(&r), &[console::FILTER, console::SEARCH])
        .expect("the search field");
    r.click_node(field, &[]);
    r.type_text("alpha");
    r.settle();
    assert_eq!(rows(&r).len(), 2);
    assert!(rows(&r)
        .iter()
        .all(|n| said(&r, *n).to_lowercase().contains("alpha")));
    let found = r
        .under(content(&r), &[console::FILTER, console::FOUND])
        .expect("the count");
    assert_eq!(text(&r, found), "2");
    r.type_text("zzz");
    r.settle();
    assert!(rows(&r).is_empty());
    let found = r
        .under(content(&r), &[console::FILTER, console::FOUND])
        .unwrap();
    assert_eq!(text(&r, found), "0");
    r.key(PKey::Char('A'), &[CTRL]);
    r.key(PKey::Backspace, &[]);
    r.settle();
    assert_eq!(rows(&r).len(), 3);
    // In a narrow console the bar drops the field: the command brings it.
    r.events(&[PlatformEvent::Resized {
        width: 1024,
        height: 640,
    }]);
    r.settle();
    assert!(find(&r, content(&r), console::SEARCH).is_none(), "no room");
    crate::docking_tests::run(&mut r, "console.search", &[]);
    r.settle();
    assert!(
        find(&r, content(&r), console::SEARCH).is_some(),
        "asked for"
    );
    r.type_text("beta");
    r.settle();
    assert_eq!(rows(&r).len(), 1);
}

#[test]
fn repeated_lines_fold_with_a_count() {
    let (mut r, fake) = running("lines-fold", Lang::En);
    for tick in 0..20 {
        say(&mut r, &fake, &["warning: the same", "error: other"]);
        let _ = tick;
    }
    let shown = rows(&r);
    assert_eq!(shown.len(), 2, "each line once");
    for row in shown {
        let times = find(&r, row, "times").expect("how often");
        assert_eq!(text(&r, times), "20");
    }
    // The bar's count is of what happened.
    assert_eq!(issues(&r).as_deref(), Some("40 issues"));
}

#[test]
fn a_flood_of_lines_is_bounded() {
    let (mut r, fake) = running("lines-flood", Lang::En);
    let before = r.studio().shared().lines_taken();
    // The first frame of a flood, then a second of one line repeated.
    let flood: Vec<String> = (0..60_000)
        .map(|i| format!("atlas run: warning: tick {i} ATL-SIM-0001 system flood: line {i}"))
        .collect();
    fake.borrow_mut().pending.extend(flood);
    r.settle();
    let taken = r.studio().shared().lines_taken() - before;
    assert!(taken <= 1_000, "{taken} lines taken in one frame");
    let d = &r.studio().shared().diagnostics;
    assert!(d.len() <= 200, "{} lines kept", d.len());
    assert!(
        d.iter().any(|d| d.message.contains("line 59999")),
        "the newest are there"
    );
    assert!(
        d.iter().any(|d| d.message.contains("59000")),
        "and it says how many are not"
    );
    let list = rows(&r).len();
    assert!(list <= 200, "{list} rows");
    let same: Vec<String> = vec!["error: again".to_owned(); 900];
    fake.borrow_mut().pending.extend(same);
    r.settle();
    let d = &r.studio().shared().diagnostics;
    let line = d.iter().find(|d| d.message == "error: again").unwrap();
    assert_eq!(line.count, 900, "folded");
    // An error outlives a flood of information.
    let info: Vec<String> = (0..900).map(|i| format!("note {i}")).collect();
    fake.borrow_mut().pending.extend(info);
    r.settle();
    let d = &r.studio().shared().diagnostics;
    assert!(d.iter().any(|d| d.message == "error: again"));
    // The selection is of the line, not of a place: more lines leave it.
    let row = rows(&r)
        .into_iter()
        .find(|n| said(&r, *n).contains("again"))
        .expect("the error's row");
    let line = find(&r, row, "text").unwrap();
    r.click_node(line, &[]);
    say(&mut r, &fake, &["note: one", "note: two"]);
    r.key(PKey::Char('C'), &[CTRL]);
    let copied = r.s.app_mut().clipboard_for_tests().unwrap_or_default();
    assert!(copied.contains("error: again"), "{copied}");
    r.events(&[to(5.0, 5.0)]);
}

/// A run that cannot start says so in the language of the Studio, with a stop between what
/// happened and what to do; an installed engine and one that is being built have their own way.
#[test]
fn a_run_error_speaks_the_language_of_the_studio() {
    use crate::play::process::Answer;
    let said_in = |lang: Lang| {
        let mut r = rig("console-run-lang", lang);
        let fake = FakeState::default();
        fake.borrow_mut().answer = Some(Answer::Missing);
        r.s.app_mut().set_launcher(Box::new(FakeLauncher(fake)));
        r.settle();
        let shared = r.studio().shared();
        let d = shared.diagnostics.last().expect("a line").clone();
        assert_eq!(d.code, "ATL-RUN-0005");
        let row = said(&r, rows(&r)[0]);
        (d.message, d.fix.expect("what to do"), row)
    };
    let (en, advice, row) = said_in(Lang::En);
    assert!(en.contains("does not exist"), "{en}");
    assert!(
        advice.contains("cargo studio"),
        "a development build: {advice}"
    );
    assert!(row.contains(&format!("{en}. {advice}")), "{row}");
    let (es, consejo, row) = said_in(Lang::Es);
    assert!(
        es.contains("no existe") && es.contains("fake-atlas"),
        "{es}"
    );
    assert_ne!(consejo, advice);
    assert!(row.contains(&format!("{es}. {consejo}")), "{row}");
}
