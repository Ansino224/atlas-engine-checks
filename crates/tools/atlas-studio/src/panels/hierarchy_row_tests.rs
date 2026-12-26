//! The row of the hierarchy (HO-4, hierarchy-organisation section 4): indent guides, the count of
//! a folded row, the problem badge with its roll-up, component marks, the eye and the lock at
//! rest and the ellipsis of a long name.

use atlas_core::Severity;
use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_ui::UiNode;
use atlas_ui_style::{ColorRole, Rgba};

use super::{console, hierarchy};
use crate::panel::Diagnostic;
use crate::project::obj;
use crate::session::{Session, SessionOptions, ThemeChoice};
use crate::strings::Lang;
use crate::studio_support::{components, Folder, Rig};

/// The scene of the sketch of hierarchy-organisation section 9.
fn sketch() -> String {
    let mut entities = Vec::new();
    let mut relations = Vec::new();
    let mut add = |id: &str, name: &str, fields: &str, parent: &str| {
        entities.push(format!("    {{ id: \"{id}\", name: \"{name}\"{fields} }},"));
        if !parent.is_empty() {
            let line = format!("    {{ kind: \"parent\", from: \"{id}\", to: \"{parent}\" }},");
            relations.push(line);
        }
    };
    let cube = ", Look: { shape: \"cuboid\" }";
    add("ent_world", "World", ", Folder: {}", "");
    add(
        "ent_stairs",
        "Stairs and slopes",
        ", Group: {}",
        "ent_world",
    );
    add("ent_steps", "Steps", ", Group: {}", "ent_stairs");
    for i in 1..=5 {
        add(
            &format!("ent_step{i}"),
            &format!("Step {i}"),
            cube,
            "ent_steps",
        );
    }
    add("ent_ramp40", "Ramp 40", cube, "ent_stairs");
    add("ent_ramp25", "Ramp 25", cube, "ent_stairs");
    add("ent_sign1", "Sign: stairs and slopes", cube, "ent_stairs");
    add("ent_materials", "Materials", ", Group: {}", "ent_world");
    add("ent_blocks", "Blocks", ", Group: {}", "ent_materials");
    for i in 1..=12 {
        let body = if i % 2 == 0 {
            ", RigidBody: { kind: \"dynamic\" }"
        } else {
            ""
        };
        let fields = format!("{cube}{body}");
        add(
            &format!("ent_block{i}"),
            &format!("Block {i}"),
            &fields,
            "ent_blocks",
        );
    }
    add(
        "ent_icy01",
        "Ice ramp",
        ", RigidBody: { kind: \"dynamic\" }",
        "ent_materials",
    );
    add("ent_platforms", "Platforms", ", Group: {}", "ent_world");
    for i in 1..=6 {
        add(
            &format!("ent_plat{i}"),
            &format!("Platform {i}"),
            cube,
            "ent_platforms",
        );
    }
    let walker = ", CharacterBody: { speed: 4.0 }, AudioSource: { volume: 1.0 }, RigidBody: { kind: \"kinematic\" }, Look: { shape: \"capsule\" }, Collider: { radius: 0.5 }, Health: { hp: 5, regen: 0.5 }";
    add("ent_walker", "Walker", walker, "ent_world");
    add("ent_lighting", "Lighting", ", Folder: {}", "");
    add(
        "ent_sunlight",
        "Sun",
        ", Light: { kind: \"point\" }",
        "ent_lighting",
    );
    add("ent_cameras", "Cameras", ", Folder: {}", "");
    add(
        "ent_follow",
        "Follow camera",
        ", Camera: { priority: 1 }",
        "ent_cameras",
    );
    add("ent_interface", "Interface", ", Folder: {}", "");
    add(
        "ent_panel",
        "Panel",
        ", UiRoot: { order: 1 }",
        "ent_interface",
    );
    format!(
        "//! atlas scene 1\n{{\n  entities: [\n{}\n  ],\n  relations: [\n{}\n  ],\n}}\n",
        entities.join("\n"),
        relations.join("\n")
    )
}

fn rig(test: &str) -> Rig {
    Rig::with(test, &sketch(), (1280, 1400), Lang::En, ThemeChoice::Dark)
}

fn part(r: &Rig, id: &str, name: &str) -> Option<UiNode> {
    r.under(r.row(id), &[name])
}

fn text(r: &Rig, id: &str, name: &str) -> Option<String> {
    let node = part(r, id, name)?;
    r.tree().text(node).map(str::to_owned)
}

fn twisty(r: &mut Rig, id: &str, held: &[PKey]) {
    let node = part(r, id, hierarchy::TWISTY).expect("a chevron");
    r.click_node(node, held);
}

fn color(r: &Rig, role: ColorRole) -> Rgba {
    r.tree().style_context().theme().color(role)
}

/// The colours of the guides of a row, from the left.
fn guides(r: &Rig, id: &str) -> Vec<Rgba> {
    (0..)
        .map_while(|i| part(r, id, &format!("{}{i}", hierarchy::GUIDE)))
        .map(|n| r.tree().style(n).expect("a style").bg)
        .collect()
}

/// Reports a problem of an entity, as a refused command does.
fn problem(r: &mut Rig, id: &str, level: Severity, message: &str) {
    let mut d = Diagnostic::run_line("ATL-SCENE-0001".to_owned(), message.to_owned());
    (d.entity, d.level) = (Some(id.to_owned()), level);
    r.s.app_mut().shared_mut().report(d);
    r.settle();
}

fn command(r: &mut Rig, id: &str) {
    let sent = r.s.app_mut().shared_mut().run(id, obj(&[]));
    sent.expect("a Studio command");
    r.settle();
}

#[test]
fn indent_guides_mark_the_selected_branch() {
    let mut r = rig("ho4-guides");
    twisty(&mut r, "ent_stairs", &[]);
    let (plain, strong) = (
        color(&r, ColorRole::Border),
        color(&r, ColorRole::BorderStrong),
    );
    assert_ne!(plain, strong);
    assert_eq!(guides(&r, "ent_world"), [], "none at the root");
    assert_eq!(guides(&r, "ent_ramp40"), [plain, plain], "one per level");
    r.click_row("ent_ramp40", &[]);
    assert_eq!(guides(&r, "ent_ramp40"), [strong, strong]);
    assert_eq!(guides(&r, "ent_ramp25"), [strong, strong], "beside it");
    assert_eq!(guides(&r, "ent_walker"), [strong], "the line of World");
    assert_eq!(guides(&r, "ent_follow"), [plain], "another branch");
    r.click_row("ent_stairs", &[]);
    assert_eq!(
        guides(&r, "ent_ramp40"),
        [strong, plain],
        "the line of the selected row itself is not its ancestor's"
    );
    // A guide is one pixel wide, at the centre of the chevron of the row it comes from.
    let guide = part(&r, "ent_ramp40", "guide1").expect("a guide");
    let guide = r.tree().layout_abs_rect(guide).expect("laid out");
    assert_eq!((guide.w, guide.h), (1.0, 28.0));
    let chevron = part(&r, "ent_stairs", hierarchy::TWISTY).expect("a chevron");
    assert!((guide.x - r.centre(chevron).0).abs() <= 1.0);
}

#[test]
fn count_shows_on_folded_rows_only() {
    let mut r = rig("ho4-count");
    let shown = |r: &Rig, id: &str| text(r, id, hierarchy::COUNT);
    assert_eq!(shown(&r, "ent_platforms").as_deref(), Some("6"));
    assert_eq!(shown(&r, "ent_world"), None, "open");
    assert_eq!(shown(&r, "ent_walker"), None, "no children");
    twisty(&mut r, "ent_platforms", &[]);
    assert_eq!(shown(&r, "ent_platforms"), None, "open now");
    twisty(&mut r, "ent_lighting", &[]);
    assert_eq!(shown(&r, "ent_lighting").as_deref(), Some("1"));
    let count = part(&r, "ent_lighting", hierarchy::COUNT).expect("a count");
    let style = r.tree().style(count).expect("a style");
    assert_eq!(style.fg, color(&r, ColorRole::TextTertiary));
}

#[test]
fn count_is_every_descendant() {
    let mut r = rig("ho4-count-deep");
    // Blocks and its twelve, and the ramp.
    assert_eq!(
        text(&r, "ent_materials", hierarchy::COUNT).as_deref(),
        Some("14")
    );
    twisty(&mut r, "ent_world", &[]);
    assert_eq!(
        text(&r, "ent_world", hierarchy::COUNT).as_deref(),
        Some("33")
    );
}

#[test]
fn problem_badge_shows_the_worse_level() {
    let mut r = rig("ho4-badge");
    let badge = |r: &Rig, id: &str| text(r, id, hierarchy::BADGE);
    assert_eq!(badge(&r, "ent_walker"), None);
    problem(&mut r, "ent_walker", Severity::Info, "a note");
    assert_eq!(badge(&r, "ent_walker"), None, "a message is not a problem");
    problem(&mut r, "ent_walker", Severity::Warning, "slow");
    assert_eq!(badge(&r, "ent_walker").as_deref(), Some("warning"));
    let node = part(&r, "ent_walker", hierarchy::BADGE).expect("a badge");
    assert_eq!(
        r.tree().style(node).expect("a style").fg,
        color(&r, ColorRole::Warning)
    );
    problem(&mut r, "ent_walker", Severity::Error, "broken");
    assert_eq!(badge(&r, "ent_walker").as_deref(), Some("error"));
    let node = part(&r, "ent_walker", hierarchy::BADGE).expect("a badge");
    assert_eq!(
        r.tree().style(node).expect("a style").fg,
        color(&r, ColorRole::Danger)
    );
    assert_eq!(
        badge(&r, "ent_world"),
        None,
        "an open row shows its own only"
    );
    // It goes when the diagnostics do.
    r.s.app_mut().shared_mut().diagnostics.clear();
    r.settle();
    assert_eq!(badge(&r, "ent_walker"), None);
}

#[test]
fn folded_row_rolls_up_the_worst_problem() {
    let mut r = rig("ho4-rollup");
    problem(&mut r, "ent_block3", Severity::Warning, "no look");
    assert_eq!(
        text(&r, "ent_materials", hierarchy::BADGE).as_deref(),
        Some("warning")
    );
    problem(&mut r, "ent_icy01", Severity::Error, "no shape");
    assert_eq!(
        text(&r, "ent_materials", hierarchy::BADGE).as_deref(),
        Some("error")
    );
    twisty(&mut r, "ent_materials", &[]);
    assert_eq!(text(&r, "ent_materials", hierarchy::BADGE), None, "open");
    assert_eq!(
        text(&r, "ent_blocks", hierarchy::BADGE).as_deref(),
        Some("warning")
    );
    assert_eq!(
        text(&r, "ent_icy01", hierarchy::BADGE).as_deref(),
        Some("error")
    );
}

#[test]
fn badge_click_opens_problems_on_the_entity() {
    let mut r = rig("ho4-badge-click");
    problem(&mut r, "ent_block3", Severity::Warning, "no look");
    problem(&mut r, "ent_block3", Severity::Warning, "no body");
    problem(&mut r, "ent_walker", Severity::Error, "broken");
    r.click_row("ent_stairs", &[]);
    let badge = part(&r, "ent_materials", hierarchy::BADGE).expect("a badge");
    r.click_node(badge, &[]);
    r.settle();
    assert_eq!(r.selected(), ["ent_stairs"], "the selection stays");
    let list = |r: &Rig| -> usize {
        let c = r.panel(console::ID).expect("the console");
        let list = r.under(c, &[console::PROBLEMS]).expect("the problems");
        r.tree().children(list).count()
    };
    assert_eq!(list(&r), 2, "only the part's problems");
    let c = r.panel(console::ID).expect("the console");
    let chip = r.under(c, &[console::ONLY_ENTITY, "chip"]).expect("a chip");
    let name = r.under(chip, &["value"]).expect("its text");
    assert_eq!(r.tree().text(name), Some("Block 3"));
    // The chip's close button shows every problem again.
    let close = r.under(chip, &["remove"]).expect("a close button");
    r.click_node(close, &[]);
    r.settle();
    assert_eq!(list(&r), 3, "every problem again");
    let c = r.panel(console::ID).expect("the console");
    assert!(r.under(c, &[console::ONLY_ENTITY]).is_none());
}

/// The marks after the name of a row.
fn marks(r: &Rig, id: &str) -> Vec<String> {
    let name = |i: i32| format!("{}{i}", hierarchy::MARK);
    (0..).map_while(|i| text(r, id, &name(i))).collect()
}

#[test]
fn component_marks_are_off_by_default() {
    let mut r = rig("ho4-marks");
    assert!(marks(&r, "ent_walker").is_empty());
    command(&mut r, hierarchy::SHOW_MARKS);
    assert!(!marks(&r, "ent_walker").is_empty());
    // It is the person's: it comes back with the project, and not in the scene.
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().open(&dir).expect("opens again");
    r.settle();
    assert!(!marks(&r, "ent_walker").is_empty());
    command(&mut r, hierarchy::SHOW_MARKS);
    assert!(marks(&r, "ent_walker").is_empty());
}

#[test]
fn component_marks_follow_the_kind_order() {
    let mut r = rig("ho4-marks-order");
    command(&mut r, hierarchy::SHOW_MARKS);
    // The row's own icon is the character's; the collider is the fourth and stays out.
    assert_eq!(text(&r, "ent_walker", "icon").as_deref(), Some("character"));
    assert_eq!(marks(&r, "ent_walker"), ["entity", "audio", "rigid_body"]);
    twisty(&mut r, "ent_stairs", &[]);
    assert!(marks(&r, "ent_sign1").is_empty(), "a cube alone");
    let mark = part(&r, "ent_walker", "mark0").expect("a mark");
    let style = r.tree().style(mark).expect("a style");
    assert_eq!(style.fg, color(&r, ColorRole::TextTertiary));
    let name = part(&r, "ent_walker", hierarchy::NAME).expect("a name");
    assert!(r.centre(name).0 < r.centre(mark).0);
}

#[test]
fn eye_and_lock_show_on_hover_or_when_set() {
    let mut r = rig("ho4-eye");
    let shown = |r: &Rig, id: &str| {
        [hierarchy::EYE, hierarchy::LOCK].map(|p| text(r, id, p).unwrap_or_default())
    };
    let over = |r: &mut Rig, id: &str| {
        let (x, y) = r.centre(r.row(id));
        r.events(&[PlatformEvent::MouseMove {
            x: f64::from(x),
            y: f64::from(y),
        }]);
    };
    over(&mut r, "ent_cameras");
    assert_eq!(shown(&r, "ent_walker"), ["", ""], "nothing at rest");
    over(&mut r, "ent_walker");
    assert_eq!(shown(&r, "ent_walker"), ["visible", "unlock"]);
    let eye = part(&r, "ent_walker", hierarchy::EYE).expect("an eye");
    let lock = part(&r, "ent_walker", hierarchy::LOCK).expect("a lock");
    assert!(
        r.centre(eye).0 < r.centre(lock).0,
        "count, badge, eye, lock"
    );
    r.click_node(eye, &[]);
    over(&mut r, "ent_cameras");
    assert_eq!(shown(&r, "ent_walker"), ["hidden", ""], "always when set");
}

#[test]
fn long_name_ends_in_an_ellipsis() {
    let long = "A platform with a name that says far more than its row has room for";
    let scene = sketch().replace("\"Walker\"", &format!("\"{long}\""));
    let mut r = Rig::with(
        "ho4-ellipsis",
        &scene,
        (1280, 1400),
        Lang::En,
        ThemeChoice::Dark,
    );
    let name = text(&r, "ent_walker", hierarchy::NAME).expect("a name");
    assert!(
        name.ends_with(crate::panel::ELLIPSIS) && name.len() > 12,
        "{name}"
    );
    assert!(long.starts_with(name.trim_end_matches(crate::panel::ELLIPSIS).trim_end()));
    let right = |r: &Rig, part_name: &str| {
        let n = part(r, "ent_walker", part_name).expect("a part");
        let rect = r.tree().layout_abs_rect(n).expect("laid out");
        (rect.x, rect.x + rect.w)
    };
    assert!(right(&r, hierarchy::NAME).1 <= right(&r, hierarchy::EYE).0);
    assert_eq!(
        text(&r, "ent_platforms", hierarchy::NAME).as_deref(),
        Some("Platforms")
    );
    // A badge takes room of the name, not of the row.
    problem(&mut r, "ent_walker", Severity::Error, "broken");
    let less = text(&r, "ent_walker", hierarchy::NAME).expect("a name");
    assert!(less.chars().count() < name.chars().count(), "{less}");
    assert!(right(&r, hierarchy::NAME).1 <= right(&r, hierarchy::BADGE).0);
}

#[test]
fn alt_click_on_a_chevron_opens_the_branch() {
    let mut r = rig("ho4-alt");
    twisty(&mut r, "ent_materials", &[PKey::Alt]);
    let names = r.names();
    assert!(names.iter().any(|n| n == "Block 12"), "{names:?}");
    twisty(&mut r, "ent_materials", &[PKey::Alt]);
    twisty(&mut r, "ent_materials", &[]);
    let names = r.names();
    assert!(names.iter().any(|n| n == "Blocks"), "{names:?}");
    assert!(
        !names.iter().any(|n| n == "Block 1"),
        "its branch folded too"
    );
}

#[test]
fn hierarchy_row_golden_1x_and_1_5x() {
    for (tag, scale) in [("100", 1.0), ("150", 1.5)] {
        let dir = Folder::project(&format!("ho4-golden-{tag}"), &sketch());
        let side = |v: f64| (v * scale).round() as u32;
        let options = SessionOptions {
            size: (side(1280.0), side(720.0)),
            scale,
            lang: Lang::En,
            theme: ThemeChoice::Dark,
        };
        let mut s = Session::studio(crate::tests::bridge(), &options);
        s.app_mut().set_components(components());
        s.app_mut().open(dir.path()).expect("opens");
        let mut r = Rig { s, dir };
        r.settle();
        // Platform events are physical pixels.
        let click = |r: &mut Rig, node: UiNode| {
            let (x, y) = r.centre(node);
            let button = |state| PlatformEvent::MouseButton {
                button: MouseButton::Left,
                state,
            };
            r.events(&[
                PlatformEvent::MouseMove {
                    x: f64::from(x) * scale,
                    y: f64::from(y) * scale,
                },
                button(ButtonState::Pressed),
                button(ButtonState::Released),
            ]);
        };
        for id in ["ent_stairs", "ent_lighting", "ent_interface"] {
            let chevron = part(&r, id, hierarchy::TWISTY).expect("a chevron");
            click(&mut r, chevron);
        }
        problem(&mut r, "ent_block3", Severity::Warning, "no look");
        let name = part(&r, "ent_ramp40", hierarchy::NAME).expect("a name");
        click(&mut r, name);
        let names = r.names();
        assert_eq!(names.len(), 14, "{names:?}");
        crate::tests::golden(&format!("hierarchy_row_en_dark_{tag}"), &r.s.png());
    }
}
