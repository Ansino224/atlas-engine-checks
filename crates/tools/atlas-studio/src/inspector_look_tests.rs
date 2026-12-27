//! The inspector after the owner's screenshots (2026-11-29): the transform always shows Position,
//! Rotation and Scale in Simple mode, component and field names go through the string tables
//! (a missing one is the reflected name in title case), and a number sits inside its box at the
//! padding of the visual language with its axis letter centred beside it.

use atlas_ui::{LocalKey, UiNode};
use atlas_ui_style::{resolve, Component, State};

use crate::panels::inspector;
use crate::session::ThemeChoice;
use crate::shared::title_case;
use crate::strings::Lang;
use crate::studio_support::Rig;

/// An entity whose transform stores only its position, and a registered component.
const BOX: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_crate\", name: \"Box\", transform: { position: [1.0, 2.0, 3.0] }, Health: { hp: 5, regen: 0.5 } },
  ],
}
";

fn rig(test: &str, lang: Lang) -> Rig {
    let mut r = Rig::with(test, BOX, (1280, 720), lang, ThemeChoice::Dark);
    r.click_row("ent_crate", &[]);
    r
}

fn child(r: &Rig, parent: UiNode, name: &str) -> Option<UiNode> {
    r.tree()
        .children(parent)
        .find(|c| r.tree().local_key(*c) == Some(LocalKey::named(name)))
}

/// The node `path` under the inspector's grid.
fn grid(r: &Rig, path: &[&str]) -> Option<UiNode> {
    let insp = r.panel(inspector::ID)?;
    let mut full = vec![inspector::GRID];
    full.extend_from_slice(path);
    r.under(insp, &full)
}

fn text_at(r: &Rig, path: &[&str]) -> String {
    let node = grid(r, path).unwrap_or_else(|| panic!("no node {path:?}"));
    r.tree().text(node).unwrap_or_default().to_owned()
}

#[test]
fn simple_mode_shows_position_rotation_and_scale() {
    let r = rig("trs_simple", Lang::En);
    // The UI: Simple is the default, and the three rows are shown in this order.
    let keys: Vec<String> = {
        let insp = r.panel(inspector::ID).unwrap();
        let g = r.under(insp, &[inspector::GRID]).unwrap();
        r.tree()
            .children(g)
            .filter_map(|c| r.tree().local_key(c))
            .filter_map(|k| {
                [
                    "f:transform.position",
                    "f:transform.rotation",
                    "f:transform.scale",
                ]
                .into_iter()
                .find(|n| LocalKey::named(n) == k)
                .map(str::to_owned)
            })
            .collect()
    };
    assert_eq!(
        keys,
        [
            "f:transform.position",
            "f:transform.rotation",
            "f:transform.scale"
        ]
    );
    // The data side: a rotation the file leaves out is the identity, a scale is one.
    let p = r.studio().shared().project.as_ref().unwrap();
    let e = p.scene().unwrap().entity("ent_crate").unwrap();
    let rows = inspector::rows(
        e,
        p.components(),
        &std::collections::BTreeSet::new(),
        inspector::Mode::Simple,
    );
    let values = |key: &str| -> Vec<f64> {
        let row = rows.iter().find(|r| r.key == key).expect(key);
        (0..3).filter_map(|i| row.number(Some(i))).collect()
    };
    assert_eq!(values("f:transform.position"), [1.0, 2.0, 3.0]);
    assert_eq!(values("f:transform.rotation"), [0.0, 0.0, 0.0]);
    assert_eq!(values("f:transform.scale"), [1.0, 1.0, 1.0]);
    // Their paths are the scene's, so an edit writes the field the file left out.
    let scale = rows.iter().find(|r| r.key == "f:transform.scale").unwrap();
    assert_eq!(scale.path().as_deref(), Some("transform.scale"));
}

#[test]
fn every_animator_field_has_a_label_in_each_language() {
    use atlas_reflect::Describe as _;
    let info = atlas_scene::Animator::type_info();
    for table in crate::strings::CATALOGUES {
        for field in &info.fields {
            let key = format!("field.{}", crate::shared::name_key(field.name));
            assert!(table.contains(&format!("{{ key: \"{key}\"")), "{key}");
        }
    }
    let [en, es] = crate::strings::CATALOGUES;
    assert!(en.contains("{ key: \"field.graph\", text: \"Graph\" }"));
    assert!(es.contains("{ key: \"field.graph\", text: \"Grafo\" }"));
}

#[test]
fn root_motion_has_its_labels_in_each_language() {
    let mut names = atlas_scene::ComponentNames::default();
    atlas_scene::engine_components(&mut names);
    assert!(names.0.contains(&"RootMotion"), "the inspector adds it");
    for (lang, table) in crate::strings::CATALOGUES.iter().enumerate() {
        for key in ["component.root_motion", "field.states"] {
            let at = format!("{{ key: \"{key}\", text: \"");
            let text = table.split_once(&at).map(|(_, rest)| rest);
            let text = text.and_then(|rest| rest.split_once('"')).map(|(t, _)| t);
            assert!(text.is_some_and(|t| !t.is_empty()), "{lang}: {key}");
        }
    }
}

#[test]
fn component_and_field_names_are_localised_and_title_case() {
    let names = [
        (Lang::En, ["Transform", "Position", "Rotation", "Scale"]),
        (
            Lang::Es,
            ["Transformación", "Posición", "Rotación", "Escala"], // lang-ignore
        ),
    ];
    // Every table names the same components and fields (no language falls back to English for
    // a name another language has).
    let name_keys = |table: &str| -> Vec<String> {
        table
            .lines()
            .filter_map(|l| l.trim().strip_prefix("{ key: \""))
            .filter_map(|l| l.split('"').next())
            .filter(|k| k.starts_with("component.") || k.starts_with("field."))
            .map(str::to_owned)
            .collect()
    };
    let [en, es] = crate::strings::CATALOGUES.map(name_keys);
    assert!(en.len() >= 4, "{en:?}");
    assert_eq!(en, es);
    for (lang, [component, position, rotation, scale]) in names {
        let r = rig(&format!("names_{lang:?}"), lang);
        assert_eq!(text_at(&r, &["c:transform", "title"]), component);
        assert_eq!(text_at(&r, &["f:transform.position", "label"]), position);
        assert_eq!(text_at(&r, &["f:transform.rotation", "label"]), rotation);
        assert_eq!(text_at(&r, &["f:transform.scale", "label"]), scale);
        // The reflected names stay as they are: they are data and script API.
        let rows = r.inspector_rows();
        let row = rows
            .iter()
            .find(|r| r.key == "f:transform.position")
            .unwrap();
        assert_eq!(row.component.as_deref(), Some("transform"));
        assert_eq!(row.field.as_deref(), Some("position"));
        assert_eq!(row.path().as_deref(), Some("transform.position"));
    }
}

#[test]
fn a_missing_translation_falls_back_to_title_case_english() {
    // No table has `Health`, `hp` or `regen`: every language shows the reflected name in
    // title case.
    for lang in [Lang::En, Lang::Es] {
        let r = rig(&format!("fallback_{lang:?}"), lang);
        assert_eq!(text_at(&r, &["c:Health", "title"]), "Health");
        assert_eq!(text_at(&r, &["f:Health.hp", "label"]), "Hp");
        assert_eq!(text_at(&r, &["f:Health.regen", "label"]), "Regen");
    }
    for (name, shown) in [
        ("transform", "Transform"),
        ("move_speed", "Move Speed"),
        ("moveSpeed", "Move Speed"),
        ("RigidBody", "Rigid Body"),
        ("tone_curve", "Tone Curve"),
        ("hp", "Hp"),
        ("x2", "X2"),
        ("bone2Weight", "Bone2 Weight"),
        ("", ""),
        ("__a__b", "A B"),
    ] {
        assert_eq!(title_case(name), shown, "{name}");
    }
    // The key of a name is its words in lower case (catalogue keys are lower case).
    for (name, key) in [
        ("RigidBody", "rigid_body"),
        ("UiScreen", "ui_screen"),
        ("transform", "transform"),
        ("moveSpeed", "move_speed"),
    ] {
        assert_eq!(crate::shared::name_key(name), key, "{name}");
    }
}

#[test]
fn number_fields_have_the_padding_of_the_visual_language() {
    let r = rig("number_padding", Lang::En);
    let context = r.tree().style_context();
    let pad = resolve(
        Component::NumberField,
        State::Rest,
        context.theme(),
        context.density(),
    )
    .pad_x;
    let pad = f32::from(pad);
    // studio-visual-language section 11: a number field has 8 px inside its edge.
    assert!((pad - 8.0).abs() < f32::EPSILON, "{pad}");
    let rect = |n: UiNode| r.tree().layout_abs_rect(n).unwrap();
    for (row, index) in [
        ("f:transform.position", Some(0)),
        ("f:transform.position", Some(2)),
        ("f:transform.scale", Some(1)),
        ("f:Health.hp", None),
    ] {
        let id = index.map_or_else(|| row.to_owned(), |i| format!("{row}#{i}"));
        let field = grid(&r, &[row, &id]).unwrap_or_else(|| panic!("no {id}"));
        let value = child(&r, field, "value").unwrap();
        let (b, v) = (rect(field), rect(value));
        assert!(
            (v.x - b.x - pad).abs() < 0.5,
            "{id}: left {} vs {pad}",
            v.x - b.x
        );
        assert!(
            (b.x + b.w - (v.x + v.w) - pad).abs() < 0.5,
            "{id}: right {}",
            b.x + b.w - (v.x + v.w)
        );
        // The coloured axis letter sits before its box, centred on the same line.
        if let Some(i) = index {
            let axis = grid(&r, &[row, &format!("axis{i}")]).unwrap();
            let a = rect(axis);
            assert!(a.x + a.w <= b.x + 0.5, "{id}: the letter overlaps its box");
            let (ac, bc) = (a.y + a.h / 2.0, b.y + b.h / 2.0);
            assert!((ac - bc).abs() < 0.5, "{id}: letter {ac} vs box {bc}");
        }
    }
}

/// Every colour of three or four parts is a swatch and its hex, the ground of the environment and
/// a colour of the project's own component too; other numbers keep their boxes.
#[test]
fn every_colour_field_has_a_swatch() {
    use crate::panels::inspector::RowKind;
    let scene = "//! atlas scene 1
{
  entities: [
    { id: \"ent_sky01\", name: \"Sky\",
      Environment: { ground_color: [0.22, 0.215, 0.2], sun_color: [1.0, 0.95, 0.88], sky_zenith: [0.1, 0.3, 0.9] },
      Glow: { edgeColor: [1.0, 0.5, 0.0, 1.0], color: [0.1, 0.2, 0.3], color_offset: [0.1, 0.2, 0.3],
        wave_color: [0.5, 700.0, 0.5] } },
  ],
}
";
    let mut r = Rig::with(
        "every_colour",
        scene,
        (1280, 1000),
        Lang::En,
        ThemeChoice::Dark,
    );
    r.click_row("ent_sky01", &[]);
    let rows = r.inspector_rows();
    let is_colour = |key: &str| {
        let row = rows.iter().find(|r| r.key == key).expect(key);
        matches!(row.kind, RowKind::Color(_))
    };
    for key in [
        "f:Environment.ground_color",
        "f:Environment.sun_color",
        "f:Environment.sky_zenith",
        "f:Glow.edgeColor",
        "f:Glow.color",
    ] {
        assert!(is_colour(key), "{key}");
    }
    assert!(!is_colour("f:Glow.color_offset"));
    assert!(!is_colour("f:Glow.wave_color"), "not from 0 to 1");
    let swatch = ["f:Environment.ground_color", inspector::SWATCH];
    assert!(grid(&r, &swatch).is_some(), "the ground has a swatch");
}

/// The boxes of Position, Rotation and Scale stand in the same columns, with the unit after them.
#[test]
fn the_rows_of_a_transform_line_up() {
    let r = rig("trs_columns", Lang::En);
    let boxes = |part: &str| {
        let row = format!("f:transform.{part}");
        [0, 1, 2].map(|i| {
            let node = grid(&r, &[&row, &format!("{row}#{i}")]).expect("a number");
            r.tree().layout_abs_rect(node).unwrap()
        })
    };
    let position = boxes("position");
    for part in ["rotation", "scale"] {
        for (a, b) in position.iter().zip(boxes(part)) {
            assert!(
                (a.x - b.x).abs() < 0.5 && (a.w - b.w).abs() < 0.5,
                "{part}: {a:?} {b:?}"
            );
        }
    }
    let unit = |part: &str| text_at(&r, &[&format!("f:transform.{part}"), inspector::UNIT]);
    assert_eq!(unit("position"), "m");
    assert_eq!(unit("rotation"), "\u{b0}");
}
