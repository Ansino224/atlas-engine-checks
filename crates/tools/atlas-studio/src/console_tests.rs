//! The console's lines can be selected and copied (owner, 2026-11-28): a copy button on the line
//! under the pointer, a copy-all button, and Ctrl+C for the selected lines. The text is plain
//! "time level code message source", through the clipboard of the platform layer (a fake here).

use atlas_platform::Key as PKey;
use atlas_ui::UiNode;

use crate::panel::Diagnostic;
use crate::panels::console;
use crate::studio_support::{Rig, CTRL};

fn report(r: &mut Rig) {
    r.s.app_mut().set_clock(3_725);
    let first = atlas_core::err!(
        atlas_project::errors::UNKNOWN_COMPONENT,
        component = "Wheel",
        known = "none"
    );
    r.s.app_mut()
        .shared_mut()
        .report(Diagnostic::of(&first, Some("ent_alpha")));
    r.s.app_mut().set_clock(3_726);
    let second = atlas_core::err!(
        atlas_project::errors::UNKNOWN_COMPONENT,
        component = "Gear",
        known = "none"
    );
    r.s.app_mut()
        .shared_mut()
        .report(Diagnostic::of(&second, None));
    r.settle();
}

fn line(r: &Rig, index: usize) -> UiNode {
    let c = r.panel(console::ID).expect("console");
    r.under(c, &[console::LIST, &format!("d{index}")])
        .unwrap_or_else(|| panic!("no line {index}"))
}

fn hover(r: &mut Rig, node: UiNode) {
    let (x, y) = r.centre(node);
    r.events(&[atlas_platform::PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    }]);
}

fn expected(r: &Rig) -> [String; 2] {
    let d = &r.studio().shared().diagnostics;
    [
        format!("01:02:05 error {} {} ent_alpha", d[0].code, d[0].message),
        format!("01:02:06 error {} {} studio", d[1].code, d[1].message),
    ]
}

#[test]
fn console_copy_line_and_copy_all_text() {
    let mut r = Rig::new("console_copy");
    report(&mut r);
    let [old, new] = expected(&r);
    assert!(old.contains("ATL-PROJECT-0021"), "{old}");
    // The newest line is first; the copy button shows on the line under the pointer.
    let top = line(&r, 0);
    assert!(r.under(top, &[console::COPY]).is_none());
    hover(&mut r, top);
    let copy = r
        .under(line(&r, 0), &[console::COPY])
        .expect("copy on hover");
    r.click_node(copy, &[]);
    assert_eq!(
        r.s.app_mut().clipboard_for_tests().as_deref(),
        Some(new.as_str())
    );
    // Copy all: every line, oldest first.
    let c = r.panel(console::ID).unwrap();
    let all = r.under(c, &["bar", console::COPY_ALL]).expect("copy all");
    r.click_node(all, &[]);
    assert_eq!(
        r.s.app_mut().clipboard_for_tests(),
        Some(format!("{old}\n{new}"))
    );
}

#[test]
fn ctrl_c_copies_selected_console_lines() {
    let mut r = Rig::new("console_ctrl_c");
    report(&mut r);
    let [old, new] = expected(&r);
    let top = line(&r, 0);
    r.click_node(top, &[]);
    let below = line(&r, 1);
    r.click_node(below, &[CTRL]);
    r.key(PKey::Char('C'), &[CTRL]);
    assert_eq!(
        r.s.app_mut().clipboard_for_tests(),
        Some(format!("{old}\n{new}"))
    );
    // One line selected copies that line.
    let below = line(&r, 1);
    r.click_node(below, &[]);
    r.key(PKey::Char('C'), &[CTRL]);
    assert_eq!(r.s.app_mut().clipboard_for_tests(), Some(old));
}

fn abs(r: &Rig, node: UiNode) -> atlas_ui::layout::Rect {
    r.tree().layout_abs_rect(node).expect("laid out")
}

fn bar(r: &Rig, name: &str) -> Option<UiNode> {
    let c = r.panel(console::ID).expect("console");
    r.under(c, &[console::FILTER, name])
}

#[test]
fn chips_sit_in_the_header_row() {
    // CG-6 (studio-ux-v2 section 6, row 11): the level chips, copy-all and clear sit in the
    // panel's header row, after its tabs and before its menu button, not on a row of their own.
    let mut r = Rig::new("cg6-chips");
    report(&mut r);
    let slot = r.slot(console::ID).expect("console slot");
    let header = r.under(slot, &[crate::look::HEADER]).expect("header");
    let tab = r
        .under(
            slot,
            &[crate::look::HEADER, &crate::look::tab_name(console::ID)],
        )
        .expect("console tab");
    let more = r
        .under(slot, &[crate::look::HEADER, crate::look::MORE])
        .expect("menu button");
    let (head, tab, menu) = (abs(&r, header), abs(&r, tab), abs(&r, more));
    for name in [
        console::ERRORS,
        console::WARNINGS,
        console::MESSAGES,
        console::COPY_ALL,
        console::CLEAR,
        console::PROBLEMS_TAB,
    ] {
        let node = bar(&r, name).unwrap_or_else(|| panic!("no {name} in the bar"));
        let part = abs(&r, node);
        assert!(
            part.y >= head.y && part.y + part.h <= head.y + head.h + 0.5,
            "{name} {part:?} is not in the header row {head:?}"
        );
        assert!(
            part.x >= tab.x + tab.w,
            "{name} {part:?} overlaps the tab {tab:?}"
        );
        assert!(
            part.x + part.w <= menu.x + 0.5,
            "{name} {part:?} overlaps the menu {menu:?}"
        );
    }
    // The first line starts right under the header: no second row for the chips.
    let first = abs(&r, line(&r, 0));
    assert!(
        first.y < head.y + head.h + 12.0,
        "a row sits between the header {head:?} and the first line {first:?}"
    );
    // A chip still switches its level: hiding the errors hides both lines.
    let errors = bar(&r, console::ERRORS).unwrap();
    r.click_node(errors, &[]);
    let content = r.panel(console::ID).unwrap();
    assert!(
        r.under(content, &[console::LIST, "d0"]).is_none(),
        "errors hidden"
    );
}

#[test]
fn clear_empties_the_console() {
    let mut r = Rig::new("cg6-clear");
    report(&mut r);
    assert_eq!(r.studio().shared().diagnostics.len(), 2);
    let clear = bar(&r, console::CLEAR).expect("clear button");
    r.click_node(clear, &[]);
    assert!(r.studio().shared().diagnostics.is_empty(), "the lines go");
    let c = r.panel(console::ID).unwrap();
    assert!(r.under(c, &[console::LIST, "d0"]).is_none());
    // New lines show again after a clear.
    report(&mut r);
    let c = r.panel(console::ID).unwrap();
    assert!(r.under(c, &[console::LIST, "d0"]).is_some());
}

#[test]
fn problems_tab_lists_check_problems() {
    let mut r = Rig::new("cg6-problems");
    std::fs::write(r.dir.path().join("scenes/broken.atl"), "{ entities: [ ").unwrap();
    let tab = bar(&r, console::PROBLEMS_TAB).expect("the Problems tab");
    r.click_node(tab, &[]);
    let c = r.panel(console::ID).unwrap();
    let row = r
        .under(c, &[console::PROBLEMS, "p0"])
        .expect("a problem of the check");
    let text = |name: &str| {
        r.under(row, &["body", "head", name])
            .and_then(|n| r.tree().text(n))
            .unwrap_or_default()
            .to_owned()
    };
    assert!(text("code").starts_with("ATL-"), "{}", text("code"));
    assert_eq!(text("path"), "scenes/broken.atl");
    // The tab shows as selected, and the log's chips leave the header while it does.
    let tab = bar(&r, console::PROBLEMS_TAB).unwrap();
    assert!(
        r.tree()
            .flags(tab)
            .is_some_and(|f| f.contains(atlas_ui_style::StateFlags::SELECTED)),
        "the Problems tab is selected"
    );
    assert!(bar(&r, console::ERRORS).is_none());
    // The tab again goes back to the log.
    r.click_node(tab, &[]);
    let c = r.panel(console::ID).unwrap();
    assert!(r.under(c, &[console::PROBLEMS]).is_none());
    assert!(bar(&r, console::ERRORS).is_some());
}

/// A level that is shown is a grey step, not a blue edge; its icon has the colour of the level
/// only when there is something of it to see.
#[test]
fn a_filter_has_no_colour_while_there_is_nothing_wrong() {
    use atlas_ui_style::ColorRole;
    let mut r = Rig::new("uns2-chips");
    let theme = *r.tree().style_context().theme();
    let look = |r: &Rig, name: &str| {
        let chip = bar(r, name).unwrap_or_else(|| panic!("no {name}"));
        let icon = r.under(chip, &["icon"]).expect("an icon");
        let style = *r.tree().style(chip).unwrap();
        (style.bg, style.border, r.tree().style(icon).unwrap().fg)
    };
    let step = theme.color(ColorRole::BgPressed);
    let edge = theme.color(ColorRole::BorderStrong);
    let quiet = theme.color(ColorRole::TextMuted);
    for name in [console::ERRORS, console::WARNINGS] {
        assert_eq!(look(&r, name), (step, edge, quiet), "{name}");
    }
    // Messages are hidden at first.
    let (bg, _, fg) = look(&r, console::MESSAGES);
    assert!(bg != step && fg == quiet, "{bg:?} {fg:?}");
    report(&mut r);
    let danger = theme.color(ColorRole::Danger);
    assert_eq!(look(&r, console::ERRORS), (step, edge, danger));
    assert_eq!(look(&r, console::WARNINGS), (step, edge, quiet));
    // Off: no fill of its own, and the count still says there are errors.
    let errors = bar(&r, console::ERRORS).unwrap();
    r.click_node(errors, &[]);
    r.events(&[atlas_platform::PlatformEvent::MouseMove { x: 2.0, y: 2.0 }]);
    let (fill, _, icon) = look(&r, console::ERRORS);
    assert_ne!(fill, step);
    assert_eq!(icon, danger);
}
