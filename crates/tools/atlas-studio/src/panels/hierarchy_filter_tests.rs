//! The filter of the hierarchy (HO-5, hierarchy-organisation section 5): the field with its
//! count and buttons, the chips of the finished terms, the filter menu, the rows above a match
//! and the folds while filtering.

use atlas_core::Severity;
use atlas_platform::Key as PKey;
use atlas_ui::commands::{BindingTable, Context, Layer, When};
use atlas_ui::widgets::MenuEntry;
use atlas_ui::UiNode;
use atlas_ui_style::ColorRole;

use super::{BAR, CHIPS, FILTER, FILTERS, FILTER_ADD, FILTER_MENU, FOUND};
use crate::commands::{bindings, studio_dispatcher};
use crate::panel::{Diagnostic, PanelHost};
use crate::panels::{builtin, hierarchy};
use crate::project::{obj, text};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, CTRL};

const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_world\", name: \"World\", Folder: {} },
    { id: \"ent_stack1\", name: \"Stack\", Folder: {} },
    { id: \"ent_crate1\", name: \"Crate 1\", Look: { shape: \"cuboid\" }, RigidBody: { kind: \"dynamic\" } },
    { id: \"ent_crate2\", name: \"Crate 2\", RigidBody: { kind: \"dynamic\" } },
    { id: \"ent_floor1\", name: \"Floor\", Collider: { radius: 1.0 } },
    { id: \"ent_lights\", name: \"Lighting\", Folder: {} },
    { id: \"ent_lamp01\", name: \"Lamp\", Light: { kind: \"point\" } },
    { id: \"ent_lamp02\", name: \"Lamp 2\", Light: { kind: \"spot\" } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_stack1\", to: \"ent_world\" },
    { kind: \"parent\", from: \"ent_crate1\", to: \"ent_stack1\" },
    { kind: \"parent\", from: \"ent_crate2\", to: \"ent_stack1\" },
    { kind: \"parent\", from: \"ent_floor1\", to: \"ent_world\" },
    { kind: \"parent\", from: \"ent_lamp01\", to: \"ent_lights\" },
    { kind: \"parent\", from: \"ent_lamp02\", to: \"ent_lights\" },
  ],
}
";

const ALL: [&str; 8] = [
    "World", "Stack", "Crate 1", "Crate 2", "Floor", "Lighting", "Lamp", "Lamp 2",
];

fn rig(test: &str) -> Rig {
    Rig::with(test, SCENE, (1280, 1000), Lang::En, ThemeChoice::Dark)
}

fn part(r: &Rig, path: &[&str]) -> Option<UiNode> {
    r.under(r.panel(hierarchy::ID).expect("the hierarchy"), path)
}

/// Types `t` in the filter.
fn filter(r: &mut Rig, t: &str) {
    let field = part(r, &[BAR, FILTER]).expect("the field");
    r.click_node(field, &[]);
    r.type_text(t);
    r.settle();
}

fn field_text(r: &Rig) -> String {
    let field = part(r, &[BAR, FILTER]).expect("the field");
    let text = r.studio().fields_text_for_tests(r.tree(), field);
    text.expect("a field")
}

fn chips(r: &Rig) -> Vec<String> {
    let chip = |i: usize| part(r, &[CHIPS, &format!("chip{i}"), "value"]);
    let nodes = (0..).map_while(chip);
    nodes
        .filter_map(|n| r.tree().text(n).map(str::to_owned))
        .collect()
}

fn count(r: &Rig) -> Option<String> {
    let node = part(r, &[BAR, FILTER, FOUND])?;
    r.tree().text(node).map(str::to_owned)
}

fn twisty(r: &mut Rig, id: &str) {
    let node = r.under(r.row(id), &[hierarchy::TWISTY]).expect("a chevron");
    r.click_node(node, &[]);
}

fn focused(r: &Rig, node: Option<UiNode>) -> bool {
    let key = node.and_then(|n| r.tree().key(n));
    key.is_some() && r.s.host().router().focused() == key
}

#[test]
fn finished_key_term_becomes_a_chip() {
    let mut r = rig("ho5-chip");
    filter(&mut r, "t:light");
    assert_eq!(r.names(), ["Lighting", "Lamp", "Lamp 2"], "while typed");
    assert!(chips(&r).is_empty());
    r.type_text(" ");
    r.settle();
    assert_eq!(chips(&r), ["Light"]);
    assert_eq!(field_text(&r), "", "the chip has the term now");
    assert!(focused(&r, part(&r, &[BAR, FILTER])), "typing goes on");
    r.type_text("2");
    r.settle();
    assert_eq!(field_text(&r), "2", "a free word stays in the field");
    assert_eq!(r.names(), ["Lighting", "Lamp 2"]);
    // The words of each kind of chip.
    r.type_text(" -c:Look is:problem in:World foo:bar ");
    r.settle();
    assert_eq!(
        chips(&r),
        ["Light", "not Look", "has problems", "in World", "foo:bar"]
    );
    let warn = part(&r, &[CHIPS, "chip4", "mark"]).expect("the warning icon");
    assert_eq!(r.tree().text(warn), Some("warning"));
    // Its close button, whose icon is in line with the words, takes the term away.
    let close = part(&r, &[CHIPS, "chip2", "remove"]).expect("a close button");
    let chip = r.centre(part(&r, &[CHIPS, "chip2"]).expect("a chip"));
    let icon = r.centre(part(&r, &[CHIPS, "chip2", "remove", "icon"]).expect("an icon"));
    assert!((chip.1 - icon.1).abs() < 0.6, "{chip:?} {icon:?}");
    assert!((r.centre(close).0 - icon.0).abs() < 0.6);
    r.click_node(close, &[]);
    r.settle();
    assert_eq!(chips(&r), ["Light", "not Look", "in World", "foo:bar"]);
    assert_eq!(field_text(&r).trim(), "2");
}

#[test]
fn chip_row_exists_only_with_chips() {
    let mut r = rig("ho5-row");
    assert!(part(&r, &[CHIPS]).is_none());
    filter(&mut r, "lamp");
    assert!(part(&r, &[CHIPS]).is_none(), "a word is no chip");
    r.type_text(" t:light ");
    r.settle();
    assert!(part(&r, &[CHIPS]).is_some());
    let close = part(&r, &[CHIPS, "chip0", "remove"]).expect("a close button");
    r.click_node(close, &[]);
    r.settle();
    assert!(part(&r, &[CHIPS]).is_none());
    assert_eq!(r.names(), ["Lighting", "Lamp", "Lamp 2"]);
}

#[test]
fn menu_lists_kinds_and_components_present() {
    let mut r = rig("ho5-menu");
    let shared = r.studio().shared();
    let mut panel = hierarchy::Hierarchy::default();
    panel.refresh(shared);
    let mut lists = Vec::new();
    for entry in panel.filter_entries(shared) {
        let MenuEntry::Submenu {
            title_key, entries, ..
        } = entry
        else {
            panic!("three lists")
        };
        let items = entries.into_iter().filter_map(|e| match e {
            MenuEntry::Item(i) => Some((i.title_key, i.shortcut.unwrap_or_default())),
            _ => None,
        });
        lists.push((title_key, items.collect::<Vec<_>>()));
    }
    let said = |list: &[(&str, &str)]| -> Vec<(String, String)> {
        let of = |(a, b): &(&str, &str)| ((*a).to_owned(), (*b).to_owned());
        list.iter().map(of).collect()
    };
    assert_eq!(lists[0].0, "Kinds");
    assert_eq!(
        lists[0].1,
        said(&[
            ("Light", "2"),
            ("Drawn", "1"),
            ("Physics", "2"),
            ("Folder", "3")
        ])
    );
    assert_eq!(lists[1].0, "Components");
    assert_eq!(
        lists[1].1,
        said(&[
            ("Collider", "1"),
            ("Folder", "3"),
            ("Light", "2"),
            ("Look", "1"),
            ("RigidBody", "2")
        ])
    );
    assert_eq!(lists[2].0, "State");
    assert_eq!(
        lists[2].1,
        said(&[("Hidden", ""), ("Locked", ""), ("Has problems", "")])
    );
    // The button opens it, and a choice is a chip.
    let button = part(&r, &[BAR, FILTERS]).expect("the filter button");
    r.click_node(button, &[]);
    r.settle();
    let menu = part(&r, &[FILTER_MENU]).expect("the menu");
    assert_eq!(r.tree().is_visible(menu), Some(true));
    r.key(PKey::Escape, &[]);
    for _ in 0..2 {
        let args = obj(&[("term", text("t:physics"))]);
        let sent = r.s.app_mut().shared_mut().run(FILTER_ADD, args);
        sent.expect("a Studio command");
        r.settle();
    }
    assert_eq!(chips(&r), ["Physics"], "the same term once");
    assert_eq!(r.names(), ["World", "Stack", "Crate 2", "Floor"]);
}

#[test]
fn match_count_is_shown() {
    let mut r = rig("ho5-count");
    assert_eq!(count(&r), None);
    filter(&mut r, "crate");
    assert_eq!(count(&r).as_deref(), Some("2"), "the matches, not the rows");
    let node = part(&r, &[BAR, FILTER, FOUND]).expect("a count");
    let style = r.tree().style(node).expect("a style");
    let theme = r.tree().style_context().theme();
    assert_eq!(style.fg, theme.color(ColorRole::TextTertiary));
    // The text ends before the count.
    let rect = |n: UiNode| r.tree().layout_abs_rect(n).expect("laid out");
    let typed = part(&r, &[BAR, FILTER, "text"]).expect("the text");
    assert!(rect(typed).x + rect(typed).w <= rect(node).x + 0.5);
    r.type_text("zz");
    r.settle();
    assert_eq!(count(&r).as_deref(), Some("0"));
    assert!(r.names().is_empty());
}

#[test]
fn ancestors_of_matches_are_tertiary_and_selectable() {
    let mut r = rig("ho5-above");
    filter(&mut r, "rate 1");
    assert_eq!(r.names(), ["World", "Stack", "Crate 1"]);
    let tone = |r: &Rig, path: &[&str]| {
        let node = r.under(r.row("ent_world"), path).expect("a name");
        r.tree().style(node).expect("a style").fg
    };
    let tertiary = r
        .tree()
        .style_context()
        .theme()
        .color(ColorRole::TextTertiary);
    assert_eq!(tone(&r, &[hierarchy::NAME]), tertiary);
    // The letters found are heavier, in the colour of the name.
    let name = r
        .under(r.row("ent_crate1"), &[hierarchy::NAME])
        .expect("a name");
    let parts: Vec<(String, u16)> = r
        .tree()
        .children(name)
        .map(|n| {
            let style = r.tree().style(n).expect("a style");
            assert_ne!(style.fg, tertiary);
            (r.tree().text(n).unwrap_or("").to_owned(), style.font_weight)
        })
        .collect();
    // The runs read as one name: the letters of one end where those of the next begin.
    let ends: Vec<[f32; 2]> = r
        .tree()
        .children(name)
        .map(|n| {
            let rect = r.tree().layout_abs_rect(n).expect("laid out");
            let pad = f32::from(r.tree().style(n).expect("a style").pad_x);
            [rect.x + pad, rect.x + rect.w - pad]
        })
        .collect();
    for two in ends.windows(2) {
        assert!((two[0][1] - two[1][0]).abs() < 1.5, "{ends:?}");
    }
    let texts: Vec<&str> = parts.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(texts, ["C", "rate", " ", "1"]);
    let weights: Vec<u16> = parts.iter().map(|(_, w)| *w).collect();
    assert!(
        weights[1] > weights[0] && weights[3] == weights[1],
        "{weights:?}"
    );
    r.click_row("ent_world", &[]);
    assert_eq!(r.selected(), ["ent_world"]);
    // A match whose children do not match has nothing to unfold.
    let clear = part(&r, &[BAR, super::CLEAR]).expect("the clear button");
    r.click_node(clear, &[]);
    filter(&mut r, "stack");
    assert_eq!(r.names(), ["World", "Stack"]);
    let chevron = |r: &Rig, id: &str| {
        let node = r.under(r.row(id), &[hierarchy::TWISTY]).expect("a slot");
        r.tree().text(node).unwrap_or("").to_owned()
    };
    assert_eq!(chevron(&r, "ent_world"), "chevron_down");
    assert_eq!(chevron(&r, "ent_stack1"), "");
}

#[test]
fn filtered_folding_leaves_the_person_folds() {
    let mut r = rig("ho5-folds");
    twisty(&mut r, "ent_lights");
    let before = r.names();
    assert_eq!(
        before,
        ["World", "Stack", "Crate 1", "Crate 2", "Floor", "Lighting"]
    );
    filter(&mut r, "a");
    assert!(
        r.names().iter().any(|n| n == "Lamp"),
        "unfolded while filtering"
    );
    twisty(&mut r, "ent_stack1");
    assert_eq!(r.names(), ["World", "Stack", "Lighting", "Lamp", "Lamp 2"]);
    r.click_row("ent_lamp01", &[]);
    let clear = part(&r, &[BAR, super::CLEAR]).expect("the clear button");
    r.click_node(clear, &[]);
    r.settle();
    assert_eq!(field_text(&r), "");
    assert_eq!(r.names(), before, "the person's folds are as they were");
    assert!(part(&r, &[BAR, super::CLEAR]).is_none());
    filter(&mut r, "a");
    assert!(
        r.names().iter().any(|n| n == "Crate 1"),
        "a new filter starts open"
    );
}

#[test]
fn ctrl_f_focuses_the_filter_and_has_no_conflict() {
    let mut r = rig("ho5-keys");
    r.click_row("ent_lamp01", &[]);
    r.key(PKey::Char('F'), &[CTRL]);
    r.settle();
    assert!(focused(&r, part(&r, &[BAR, FILTER])));
    r.type_text("crate t:physics ");
    r.settle();
    assert_eq!(r.names(), ["World", "Stack", "Crate 2"]);
    // Down goes to the first row; Escape clears the field, and again leaves it.
    r.key(PKey::Down, &[]);
    r.settle();
    assert_eq!(r.selected(), ["ent_world"]);
    assert!(focused(&r, part(&r, &[hierarchy::LIST])));
    r.key(PKey::Char('F'), &[CTRL]);
    r.settle();
    r.key(PKey::Escape, &[]);
    r.settle();
    assert_eq!((field_text(&r), chips(&r)), (String::new(), Vec::new()));
    assert_eq!(r.names(), ALL);
    assert!(focused(&r, part(&r, &[BAR, FILTER])), "still in the field");
    r.key(PKey::Escape, &[]);
    r.settle();
    assert!(focused(&r, part(&r, &[hierarchy::LIST])));
    assert_eq!(r.names(), ALL);
    // One command has the key while the hierarchy has the focus.
    let studio = studio_dispatcher(&PanelHost::new(builtin())).expect("registers");
    let project = r.studio().shared().project.as_ref().expect("a project");
    let (table, bad): (BindingTable, _) =
        bindings(project.dispatcher().specs().chain(studio.specs()));
    assert_eq!(bad, Vec::<String>::new());
    let mut here = Context::new();
    here.set_str("panel.focused", hierarchy::ID);
    let on_it = |b: &&atlas_ui::commands::Binding| {
        let when = b.when.as_ref().is_none_or(|w: &When| w.eval(&here));
        b.layer == Layer::Default && b.sequence.to_string() == "Ctrl+F" && when
    };
    let found: Vec<&str> = table
        .entries()
        .iter()
        .filter(on_it)
        .map(|b| b.command.as_str())
        .collect();
    assert_eq!(found, [super::FIND]);
}

#[test]
fn a_state_term_follows_the_view() {
    let mut r = rig("ho5-state");
    filter(&mut r, "is:hidden ");
    assert!(r.names().is_empty());
    r.s.app_mut().shared_mut().toggle_hidden("ent_floor1");
    r.settle();
    assert_eq!(r.names(), ["World", "Floor"]);
    r.s.app_mut().shared_mut().toggle_hidden("ent_floor1");
    r.settle();
    assert!(r.names().is_empty());
}

#[test]
fn problems_filter_follows_the_problems() {
    let mut r = rig("ho5-problem");
    filter(&mut r, "is:problem ");
    assert!(r.names().is_empty());
    let mut d = Diagnostic::run_line("ATL-SCENE-0001".to_owned(), "no shape".to_owned());
    (d.entity, d.level) = (Some("ent_crate2".to_owned()), Severity::Warning);
    r.s.app_mut().shared_mut().report(d);
    r.settle();
    assert_eq!(r.names(), ["World", "Stack", "Crate 2"]);
    assert_eq!(count(&r).as_deref(), Some("1"));
}

#[test]
fn hierarchy_filter_golden() {
    let mut r = rig("ho5-golden");
    filter(&mut r, "c:Rigid -t:light foo:bar cr");
    r.click_row("ent_crate1", &[]);
    assert_eq!(chips(&r), ["Rigid", "not Light", "foo:bar"]);
    crate::tests::golden("hierarchy_filter_en_dark", &r.s.png());
}

#[test]
fn a_state_filter_makes_the_rows_again_only_when_it_finds_others() {
    let mut r = rig("ho9-state");
    r.s.app_mut().shared_mut().toggle_hidden("ent_crate1");
    r.settle();
    assert!(!r.studio().shared().changed);
    let mut panel = hierarchy::Hierarchy {
        filter: "is:hidden".to_owned(),
        ..Default::default()
    };
    panel.rebuild = true;
    panel.refresh(r.studio().shared());
    let shown = |p: &hierarchy::Hierarchy| p.rows.ids().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(shown(&panel), ["ent_world", "ent_stack1", "ent_crate1"]);
    // Nothing changed: the list is not made again.
    panel.list = None;
    panel.refresh(r.studio().shared());
    assert!(panel.list.is_none());
    // Another hidden entity is found with no change of the scene.
    r.s.app_mut().shared_mut().toggle_hidden("ent_floor1");
    r.settle();
    panel.refresh(r.studio().shared());
    let want = ["ent_world", "ent_stack1", "ent_crate1", "ent_floor1"];
    assert_eq!(shown(&panel), want);
    assert!(panel.list.is_some());
    // A filter with no state is not asked again.
    panel.filter = "crate".to_owned();
    panel.list = None;
    panel.refresh(r.studio().shared());
    assert!(panel.list.is_none());
    panel.filter = "is:selected".to_owned();
    r.s.app_mut().shared_mut().selection.set("ent_lamp02");
    r.settle();
    panel.refresh(r.studio().shared());
    assert_eq!(shown(&panel), ["ent_lights", "ent_lamp02"]);
}
