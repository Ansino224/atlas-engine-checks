//! The polish sweep SA-14 on the inspector, the catalogues and the light theme: the everyday view,
//! the references, the colour of a look, the spans of the sliders, the choices, the undo of a
//! committed field; every engine name is translated and every word of the light theme is readable.

use atlas_platform::Key as PKey;
use atlas_reflect::{Describe, Value};
use atlas_ui::{NodeKind, UiNode};
use atlas_ui_style::{ColorRole, Rgba, Theme};

use crate::menus_tests::{all, course, disabled, fg, header, part, rect, COURSE};
use crate::panels::inspector;
use crate::panels::number::to_linear;
use crate::session::ThemeChoice;
use crate::shared::name_key;
use crate::strings::{Lang, CATALOGUES};
use crate::studio_support::{Rig, SCENE};

const CTRL: PKey = PKey::Control;

fn insp(r: &Rig, path: &[&str]) -> Option<UiNode> {
    r.under(r.panel(inspector::ID)?, path)
}

fn grid_row(r: &Rig, key: &str) -> Option<UiNode> {
    insp(r, &[inspector::GRID, key])
}

fn field_of(r: &Rig, id: &str, component: &str, name: &str) -> Value {
    let p = r.studio().shared().project.as_ref().unwrap();
    let e = p.scene().unwrap().entity(id).unwrap();
    let c = e.fields.iter().find(|(n, _)| n == component).unwrap();
    c.1.field(name).unwrap().clone()
}

fn float(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

#[test]
fn simple_leaves_out_what_complete_shows() {
    let mut r = course("modes", Lang::En);
    for (id, key) in [
        ("ent_hero1", "f:CharacterController.skin"),
        ("ent_hero1", "f:Animator.pose_hash"),
        ("ent_eye01", "f:Camera.near"),
        ("ent_mass1", "f:RigidBody.ccd"),
    ] {
        r.click_row(id, &[]);
        for (mode, complete) in [(inspector::COMPLETE, true), (inspector::SIMPLE, false)] {
            let button = insp(&r, &[inspector::HEAD, inspector::MODE, mode]).unwrap();
            r.click_node(button, &[]);
            assert_eq!(grid_row(&r, key).is_some(), complete, "{key}");
            let id = insp(&r, &[inspector::HEAD, inspector::ENTITY_ID]);
            assert_eq!(id.is_some(), complete);
        }
    }
}

#[test]
fn a_reference_shows_the_name_and_picks_another_entity() {
    let mut r = course("reference", Lang::En);
    r.click_row("ent_eye01", &[]);
    let key = "f:CameraFollow.target";
    let button = insp(&r, &[inspector::GRID, key, key]).unwrap();
    let value = part(&r, button, "value").unwrap();
    assert_eq!(r.tree().text(value), Some("Hero"));
    r.click_node(button, &[]);
    let list = insp(&r, &["assets", "box", "picks"]).unwrap();
    assert!(part(&r, list, "ent_eye01").is_none(), "not itself");
    r.type_text("lam");
    assert_eq!(r.tree().children(list).count(), 2, "None and the one found");
    let item = part(&r, list, "ent_lamp1").unwrap();
    r.click_node(item, &[]);
    let now = field_of(&r, "ent_eye01", "CameraFollow", "target");
    assert_eq!(now, Value::Str("ent_lamp1".into()));
}

#[test]
fn a_looks_colour_is_one_swatch_whose_text_is_what_the_screen_shows() {
    let mut r = course("look-colour", Lang::En);
    r.click_row("ent_floor1", &[]);
    for channel in ["r", "g", "b"] {
        assert!(grid_row(&r, &format!("f:Look.{channel}")).is_none());
    }
    let row = grid_row(&r, "f:Look.color").expect("a colour row");
    let swatch = part(&r, row, "swatch").unwrap();
    // Linear 0.5 is byte 188 on a screen.
    let bg = r.tree().style(swatch).unwrap().bg;
    assert_eq!((bg.r, bg.g, bg.b), (188, 188, 0));
    let hex = part(&r, row, "f:Look.color").unwrap();
    let said = r.studio().fields_text_for_tests(r.tree(), hex);
    assert_eq!(said.as_deref(), Some("#bcbc00"));
    let before = r.scene_text();
    r.click_node(hex, &[]);
    r.key(PKey::Enter, &[]);
    assert_eq!(r.scene_text(), before, "the same text writes nothing");
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text("#ff8000");
    r.key(PKey::Enter, &[]);
    let c = |name: &str| float(&field_of(&r, "ent_floor1", "Look", name)).unwrap();
    for (name, want) in [("r", 1.0), ("g", 0.215_861), ("b", 0.0)] {
        assert!((c(name) - want).abs() < 1e-5, "{name}: {}", c(name));
    }
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(r.scene_text(), before, "one step");
}

#[test]
fn the_screens_colour_of_every_byte_comes_back() {
    for byte in 0..=255_u8 {
        let typed = f64::from(byte) / 255.0;
        let text = crate::panels::number::hex(&crate::panels::number::to_srgb(&to_linear(&[
            typed, typed, typed, 0.5,
        ])));
        assert_eq!(text, format!("#{byte:02x}{byte:02x}{byte:02x}80"));
    }
}

#[test]
fn a_slider_spans_the_everyday_values_of_its_field() {
    let mut r = course("spans", Lang::En);
    r.click_row("ent_hero1", &[]);
    for key in [
        "f:CharacterController.radius",
        "f:CharacterController.half_height",
    ] {
        let row = grid_row(&r, key).unwrap();
        let track = part(&r, row, inspector::SLIDER).expect("a slider");
        let fill = part(&r, track, "fill").unwrap();
        let share = rect(&r, fill).w / rect(&r, track).w;
        assert!(share > 0.08 && share < 0.6, "{key}: {share}");
    }
    // Every default is inside its span, and no span is past the range the field allows.
    let mut defaults = atlas_scene::ComponentDefaults::default();
    atlas_scene::engine_components(&mut defaults);
    let mut spans = 0;
    for (component, value) in &defaults.0 {
        let Value::Struct(fields) = value else {
            continue;
        };
        for (name, v) in fields {
            if let Some([min, max]) = atlas_scene::field_span(component, name) {
                spans += 1;
                let v = float(v).expect("a number");
                assert!(v >= min && v <= max, "{component}.{name}");
            }
        }
    }
    assert!(spans >= 15, "{spans}");
}

#[test]
fn a_value_outside_its_span_stays_and_the_slider_reaches_it() {
    let scene = COURSE.replace("radius: 0.3", "radius: 9.0");
    let size = (1280, 900);
    let mut r = Rig::with("span-out", &scene, size, Lang::En, ThemeChoice::Dark);
    r.click_row("ent_hero1", &[]);
    let rows = r.inspector_rows();
    let key = "f:CharacterController.radius";
    let row = rows.iter().find(|x| x.key == key).unwrap();
    assert_eq!(row.slider_range(), Some([0.0, 9.0]));
    let now = field_of(&r, "ent_hero1", "CharacterController", "radius");
    assert_eq!(now, Value::Float(9.0));
}

#[test]
fn an_enum_has_a_chevron_its_translated_value_and_a_tick_in_its_list() {
    let mut r = course("enums", Lang::Es);
    r.click_row("ent_mass1", &[]);
    let key = "f:RigidBody.kind";
    let button = insp(&r, &[inspector::GRID, key, key]).unwrap();
    let said = |r: &Rig, node: Option<UiNode>| r.tree().text(node.unwrap()).unwrap().to_owned();
    assert_eq!(said(&r, part(&r, button, "value")), "Dinámico"); // lang-ignore
    assert_eq!(said(&r, part(&r, button, "chevron")), "chevron_down");
    r.click_node(button, &[]);
    let menu = insp(&r, &[inspector::CHOICE_MENU]).unwrap();
    assert_eq!(said(&r, r.under(menu, &["dynamic", "check"])), "check");
    assert_eq!(said(&r, r.under(menu, &["static", "check"])), "");
    let title = r.under(menu, &["static", "title"]);
    assert_eq!(said(&r, title), "Estático"); // lang-ignore
    r.click_node(title.unwrap(), &[]);
    let now = field_of(&r, "ent_mass1", "RigidBody", "kind");
    assert_eq!(now, Value::Str("static".into()), "the file's own word");
}

#[test]
fn undo_in_a_committed_field_is_the_scenes() {
    let mut r = course("undo-field", Lang::En);
    r.click_row("ent_lamp1", &[]);
    let path = [inspector::HEAD, inspector::NAME_ROW];
    let name = insp(&r, &path).unwrap();
    let lamp = |r: &Rig| r.entity_name("ent_lamp1").unwrap();
    let typed = |r: &mut Rig| {
        r.key(PKey::Char('A'), &[CTRL]);
        r.type_text("Torch");
    };
    r.click_node(name, &[]);
    typed(&mut r);
    // Still typing: the undo is the text's, the scene has none to take back.
    r.key(PKey::Char('Z'), &[CTRL]);
    typed(&mut r);
    r.key(PKey::Enter, &[]);
    assert_eq!(lamp(&r), "Torch");
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(lamp(&r), "Lamp");
    let said = r.studio().fields_text_for_tests(r.tree(), name);
    assert_eq!(said.as_deref(), Some("Lamp"), "the field shows it");
    r.key(PKey::Char('Y'), &[CTRL]);
    assert_eq!(lamp(&r), "Torch");
    // A text in hand keeps its own undo: the scene stays.
    r.type_text("x");
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(lamp(&r), "Torch");
}

/// The keys of the names of every engine component, its fields and the words they take.
struct Names(Vec<String>);

impl atlas_scene::ComponentSink for Names {
    fn component<T: Describe + Default + atlas_reflect::Reflect>(&mut self) {
        let info = T::type_info();
        self.0.push(format!("component.{}", name_key(info.name)));
        for f in &info.fields {
            self.0.push(format!("field.{}", name_key(f.name)));
            if let Some(atlas_scene::FieldMeaning::OneOf(names)) =
                atlas_scene::field_meaning(info.name, f.name)
            {
                let key = |n: &&str| format!("choice.{}", name_key(n));
                self.0.extend(names.iter().map(key));
            }
        }
    }
}

#[test]
fn every_engine_component_field_and_choice_is_in_both_catalogues() {
    let mut names = Names(Vec::new());
    atlas_scene::engine_components(&mut names);
    for info in [
        atlas_scene::ColliderBox::type_info(),
        atlas_scene::ColliderPart::type_info(),
    ] {
        let key = |f: &atlas_reflect::FieldInfo| format!("field.{}", name_key(f.name));
        names.0.extend(info.fields.iter().map(key));
    }
    let shapes = atlas_scene::PART_SHAPES.iter();
    names.0.extend(shapes.map(|n| format!("choice.{n}")));
    for (_, name, _) in atlas_scene::COLOR_FIELDS {
        names.0.push(format!("field.{name}"));
    }
    assert!(names.0.len() > 90, "{}", names.0.len());
    for (i, table) in CATALOGUES.iter().enumerate() {
        let missing: Vec<&String> = names
            .0
            .iter()
            .filter(|key| !table.contains(&format!("{{ key: \"{key}\"")))
            .collect();
        assert!(missing.is_empty(), "catalogue {i}: {missing:?}");
    }
}

#[test]
fn every_command_the_palette_lists_has_a_title_in_both_languages() {
    for lang in [Lang::En, Lang::Es] {
        let mut r = Rig::with("titles", SCENE, (1280, 720), lang, ThemeChoice::Dark);
        r.click_row("ent_gamma", &[]);
        for letter in "abcdefghilmnoprstuv".chars() {
            r.key(PKey::Char('K'), &[CTRL]);
            r.type_text(&letter.to_string());
            r.settle();
            let path = ["studio", "palette", "box", crate::chrome::RESULTS];
            let results = r.s.node(&path).unwrap();
            for row in r.tree().children(results) {
                let Some(title) = part(&r, row, "title") else {
                    continue;
                };
                let said = r.tree().text(title).unwrap();
                assert!(!said.starts_with("cmd."), "{lang:?}: {said}");
            }
            r.key(PKey::Escape, &[]);
        }
    }
}

/// The contrast of two colours (WCAG 2).
fn contrast(a: Rgba, b: Rgba) -> f64 {
    let light = |c: Rgba| {
        let l = |v: u8| to_linear(&[f64::from(v) / 255.0])[0];
        0.2126 * l(c.r) + 0.7152 * l(c.g) + 0.0722 * l(c.b)
    };
    let (a, b) = (light(a) + 0.05, light(b) + 0.05);
    a.max(b) / a.min(b)
}

#[test]
fn the_words_of_both_themes_are_readable_on_what_they_stand_on() {
    for choice in [ThemeChoice::Light, ThemeChoice::Dark] {
        let mut r = Rig::with("contrast", COURSE, (1280, 900), Lang::Es, choice);
        let theme: Theme = *r.tree().style_context().theme();
        r.click_row("ent_floor1", &[]);
        let root = r.s.node(&["studio"]).unwrap();
        let mut seen = 0;
        for node in all(&r, root) {
            let tree = r.tree();
            let said = tree.text(node).unwrap_or_default();
            let icon = tree.kind(node) == Some(NodeKind::Image);
            let Some(style) = tree.style(node) else {
                continue;
            };
            // Disabled and tertiary words are quieter on purpose.
            let quiet = [ColorRole::TextDisabled, ColorRole::TextTertiary];
            if said.is_empty()
                || icon
                || disabled(&r, node)
                || quiet.iter().any(|q| theme.color(*q) == style.fg)
            {
                continue;
            }
            // What is behind the words: the nearest filled node.
            let mut up = Some(node);
            let mut bg = None;
            while let (Some(n), None) = (up, bg) {
                bg = tree.style(n).map(|s| s.bg).filter(|c| c.a == 255);
                up = tree.parent(n);
            }
            let Some(bg) = bg else { continue };
            seen += 1;
            let got = contrast(style.fg, bg);
            assert!(got >= 4.5, "{said}: {got} of {:?} on {bg:?}", style.fg);
        }
        assert!(seen > 40, "{seen}");
        let play = header(&r, "play");
        let icon = part(&r, play, "icon").unwrap();
        let on = r.tree().style(play).unwrap().bg;
        assert!(contrast(fg(&r, icon), on) >= 3.0, "Play is seen");
    }
}

#[test]
fn the_colour_of_a_look_tints_its_icon_only_where_it_is_seen() {
    let pale = COURSE.replace("r: 0.5, g: 0.5, b: 0.0", "r: 0.9, g: 0.9, b: 0.9");
    for (choice, tinted) in [(ThemeChoice::Light, false), (ThemeChoice::Dark, true)] {
        let r = Rig::with("pale", &pale, (1280, 900), Lang::En, choice);
        let icon = part(&r, r.row("ent_floor1"), "icon").unwrap();
        let panel = r.tree().style_context().theme().color(ColorRole::BgPanel);
        assert!(contrast(fg(&r, icon), panel) >= 3.0);
        assert_eq!(fg(&r, icon).r == 243, tinted, "{:?}", fg(&r, icon));
    }
}

#[test]
fn a_placeholder_stands_in_the_middle_of_its_field() {
    let r = course("placeholder", Lang::En);
    let h = r.panel(crate::panels::hierarchy::ID).unwrap();
    let field = part(&r, h, crate::panels::hierarchy::filter::BAR).unwrap();
    let field = part(&r, field, crate::panels::hierarchy::FILTER).unwrap();
    let text = part(&r, field, "text").unwrap();
    let placed = r.studio().placed_for_tests(text).expect("the placeholder");
    let (f, t) = (rect(&r, field), rect(&r, text));
    let line = 2.0 * placed[1];
    assert!(line > 8.0 && line < f.h, "above and below: {line}");
    assert!((t.y - f.y).abs() < 0.6 && (t.h - f.h).abs() < 1.2);
}
