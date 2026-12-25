//! The game interface v0: a document per screen, bindings from the world, buttons, layout over
//! a reference resolution and the software picture (golden images with the bundled default
//! font, so they show letters).

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(
    clippy::float_cmp,
    reason = "scales, sizes and fractions here are exact binary values"
)]

use std::sync::Arc;

use atlas_core::Resources;
use atlas_ecs::{Entity, World};
use atlas_platform::{ButtonState, MouseButton, PlatformEvent};
use atlas_reflect::{reflect, TypeRegistry};
use atlas_scene::UiScreen;
use atlas_ui::layout::PhysRect;
use atlas_ui_host::{HostConfig, Ui, UiApp, UiHost, View};
use atlas_ui_runtime::{
    default_text, parse_document, test_text, BindMax, BindSource, BoundValue, ElementKind,
    GameTheme, GameUiView, Press, UiDocument, UiImages, UiModel, UiSources, UiState,
};
use atlas_ui_style::Theme;

use crate::golden;

const HUD: &str = include_str!("../data/hud.atl");

/// The progress of an entity.
#[derive(Clone, Debug, Default, PartialEq)]
struct Meter {
    current: f64,
    max: f64,
}
reflect!(Meter {
    current: f64,
    max: f64
});

/// The score of the game, a resource.
#[derive(Clone, Debug, Default, PartialEq)]
struct Score {
    points: i64,
}
reflect!(Score { points: i64 });

/// A world with the subject and its screen, the resources and the sources of the bindings.
struct Game {
    world: World,
    resources: Resources,
    sources: UiSources,
    subject: Entity,
}

impl Game {
    fn new(progress: f64, points: i64) -> Self {
        let mut world = World::new();
        let subject = world
            .spawn((Meter {
                current: progress,
                max: 100.0,
            },))
            .unwrap();
        world
            .spawn((UiScreen {
                document: "ui/hud.atl".to_owned(),
                visible: true,
            },))
            .unwrap();
        let mut resources = Resources::default();
        resources.insert(Score { points });
        let mut types = TypeRegistry::new();
        types.register_component::<Meter>().unwrap();
        let mut sources = UiSources::new(Arc::new(types));
        sources.resource::<Score>().unwrap();
        sources.entity("ent_meter1", subject);
        Self {
            world,
            resources,
            sources,
            subject,
        }
    }

    fn model(&self, documents: &[(&str, &str)]) -> atlas_core::Result<UiModel> {
        let screens = documents
            .iter()
            .map(|(path, text)| Ok(((*path).to_owned(), parse_document(path, text)?)))
            .collect::<atlas_core::Result<Vec<_>>>()?;
        UiModel::load(screens, &self.sources, &self.world)
    }

    fn hud(&self) -> UiModel {
        self.model(&[("ui/hud.atl", HUD)]).unwrap()
    }

    fn sync(&self, model: &mut UiModel) -> bool {
        model.sync(&self.sources, &self.world, &self.resources)
    }
}

fn view() -> GameUiView {
    view_with(test_text().unwrap())
}

fn view_with(text: atlas_ui_text::TextBridge) -> GameUiView {
    let mut images = UiImages::new();
    images
        .insert("icon", 2, 2, [40, 200, 90, 255].repeat(4))
        .unwrap();
    GameUiView::new(text).with_images(images)
}

/// One frame at `size` with `events`; the commands of the buttons it pressed.
fn frame(
    view: &mut GameUiView,
    state: &UiState,
    size: (u32, u32),
    events: &[PlatformEvent],
) -> Vec<String> {
    let out = view.frame(state, size, events);
    assert_eq!(out.error, None, "the frame is built");
    out.clicks
}

fn rect(view: &GameUiView, path: &[&str]) -> PhysRect {
    view.rect("hud", path).unwrap()
}

/// A press and release of the left button at the centre of `r`.
fn click(r: PhysRect) -> Vec<PlatformEvent> {
    let (x, y) = (
        f64::from(r.x) + f64::from(r.w) / 2.0,
        f64::from(r.y) + f64::from(r.h) / 2.0,
    );
    vec![
        PlatformEvent::MouseMove { x, y },
        PlatformEvent::MouseButton {
            button: MouseButton::Left,
            state: ButtonState::Pressed,
        },
        PlatformEvent::MouseButton {
            button: MouseButton::Left,
            state: ButtonState::Released,
        },
    ]
}

#[test]
fn ui_document_loads_panels_labels_buttons_bars() {
    let doc: UiDocument = parse_document("ui/hud.atl", HUD).unwrap();
    assert_eq!(doc.name, "hud");
    assert_eq!(doc.reference, [320.0, 180.0]);
    let kinds = |kind| doc.count(kind);
    assert_eq!(
        [
            kinds(ElementKind::Panel),
            kinds(ElementKind::Bar),
            kinds(ElementKind::Label),
            kinds(ElementKind::Button),
            kinds(ElementKind::Image),
        ],
        [1, 1, 1, 2, 1]
    );
    let pause = doc.element(&["pause"]).unwrap();
    assert_eq!(pause.press, Some(Press::Event("pause".to_owned())));
    assert_eq!(pause.press.as_ref().unwrap().command(), "ui:pause");
    let jump = doc.element(&["jump"]).unwrap();
    assert_eq!(jump.press, Some(Press::Action("jump".to_owned())));
    assert_eq!(jump.press.as_ref().unwrap().command(), "jump");
    let bar = doc.element(&["status", "progress"]).unwrap();
    let bind = bar.bind.as_ref().unwrap();
    assert_eq!(
        bind.source,
        BindSource::Component {
            entity: "ent_meter1".to_owned(),
            component: "Meter".to_owned()
        }
    );
    assert_eq!(bind.field, "current");
    assert_eq!(bind.max, Some(BindMax::Field("max".to_owned())));
    let label = doc.element(&["status", "score"]).unwrap();
    assert_eq!(label.format.as_deref(), Some("Score {}"));
    assert_eq!(
        label.bind.as_ref().unwrap().source,
        BindSource::Resource("Score".to_owned())
    );
}

#[test]
fn layout_anchors_and_scales_with_reference_resolution() {
    let game = Game::new(50.0, 3);
    let mut model = game.hud();
    game.sync(&mut model);
    let mut view = view();
    // The reference size: one physical pixel per reference pixel.
    frame(&mut view, &model.state(), (320, 180), &[]);
    assert_eq!(view.scale(), 1.0);
    assert_eq!(
        rect(&view, &["pause"]),
        PhysRect {
            x: 248,
            y: 6,
            w: 64,
            h: 24
        }
    );
    assert_eq!(
        rect(&view, &["jump"]),
        PhysRect {
            x: 248,
            y: 150,
            w: 64,
            h: 24
        }
    );
    // Twice the reference: everything twice as large, still pinned to its corner.
    frame(&mut view, &model.state(), (640, 360), &[]);
    assert_eq!(view.scale(), 2.0);
    assert_eq!(
        rect(&view, &["pause"]),
        PhysRect {
            x: 496,
            y: 12,
            w: 128,
            h: 48
        }
    );
    assert_eq!(
        rect(&view, &["jump"]),
        PhysRect {
            x: 496,
            y: 300,
            w: 128,
            h: 48
        }
    );
    // Another aspect: the smaller ratio scales; the extra room stays between the corners.
    frame(&mut view, &model.state(), (480, 320), &[]);
    assert_eq!(view.scale(), 1.5);
    assert_eq!(
        rect(&view, &["pause"]),
        PhysRect {
            x: 372,
            y: 9,
            w: 96,
            h: 36
        }
    );
    assert_eq!(
        rect(&view, &["jump"]),
        PhysRect {
            x: 372,
            y: 275,
            w: 96,
            h: 36
        }
    );
}

#[test]
fn safe_area_insets_are_respected() {
    let game = Game::new(50.0, 3);
    let none = HUD.replace(
        "safe_area: { left: 8, top: 6, right: 8, bottom: 6 }",
        "safe_area: { left: 0, top: 0, right: 0, bottom: 0 }",
    );
    let mut view = view();
    let mut bare = game.model(&[("ui/hud.atl", &none)]).unwrap();
    game.sync(&mut bare);
    frame(&mut view, &bare.state(), (640, 360), &[]);
    assert_eq!(
        rect(&view, &["status"]),
        PhysRect {
            x: 0,
            y: 0,
            w: 280,
            h: 88
        }
    );
    assert_eq!(rect(&view, &["jump"]).x + 128, 640);
    let mut safe = game.hud();
    game.sync(&mut safe);
    frame(&mut view, &safe.state(), (640, 360), &[]);
    assert_eq!(
        rect(&view, &["status"]),
        PhysRect {
            x: 16,
            y: 12,
            w: 280,
            h: 88
        }
    );
    let jump = rect(&view, &["jump"]);
    assert_eq!((jump.x + jump.w, jump.y + jump.h), (640 - 16, 360 - 12));
}

#[test]
fn label_binds_to_a_resource() {
    let mut game = Game::new(50.0, 42);
    let mut model = game.hud();
    assert!(game.sync(&mut model));
    let text = |m: &UiModel| m.state().value("hud", &["status", "score"]).cloned();
    assert_eq!(text(&model), Some(BoundValue::Text("Score 42".to_owned())));
    let mut view = view();
    frame(&mut view, &model.state(), (320, 180), &[]);
    assert_eq!(
        view.text("hud", &["status", "score"]).as_deref(),
        Some("Score 42")
    );
    game.resources.insert(Score { points: 7 });
    assert!(game.sync(&mut model));
    assert_eq!(text(&model), Some(BoundValue::Text("Score 7".to_owned())));
    frame(&mut view, &model.state(), (320, 180), &[]);
    assert_eq!(
        view.text("hud", &["status", "score"]).as_deref(),
        Some("Score 7")
    );
}

#[test]
fn bar_binds_to_a_component_field() {
    let mut game = Game::new(25.0, 0);
    let mut model = game.hud();
    game.sync(&mut model);
    let fraction = |m: &UiModel| m.state().value("hud", &["status", "progress"]).cloned();
    assert_eq!(fraction(&model), Some(BoundValue::Fraction(0.25)));
    let mut view = view();
    frame(&mut view, &model.state(), (320, 180), &[]);
    assert_eq!(rect(&view, &["status", "progress", "fill"]).w, 32);
    assert_eq!(rect(&view, &["status", "progress"]).w, 128);
    game.world.get_mut::<Meter>(game.subject).unwrap().current = 150.0;
    game.sync(&mut model);
    assert_eq!(fraction(&model), Some(BoundValue::Fraction(1.0)), "clamped");
    frame(&mut view, &model.state(), (320, 180), &[]);
    assert_eq!(rect(&view, &["status", "progress", "fill"]).w, 128);
}

#[test]
fn bindings_update_once_per_tick_deterministically() {
    // Two runs of the same five ticks give the same states, read once per tick.
    let run = || {
        let mut game = Game::new(100.0, 0);
        let mut model = game.hud();
        let mut view = view();
        let mut states = Vec::new();
        for tick in 0..5_i64 {
            game.world.get_mut::<Meter>(game.subject).unwrap().current = 100.0 - 10.0 * tick as f64;
            game.resources.insert(Score { points: tick * 3 });
            game.sync(&mut model);
            // Frames between ticks read the state; they never read the world.
            for _ in 0..3 {
                frame(&mut view, &model.state(), (320, 180), &[]);
            }
            states.push(model.state());
        }
        assert_eq!(model.syncs(), 5, "one read of the bindings per tick");
        // A tick that changed nothing keeps the version: nothing to push.
        let version = model.state().version;
        assert!(!game.sync(&mut model));
        assert_eq!(model.state().version, version);
        states
    };
    let first = run();
    assert_eq!(first, run());
    let versions: Vec<u64> = first.iter().map(|s| s.version).collect();
    assert_eq!(versions, [1, 2, 3, 4, 5]);
}

#[test]
fn button_click_raises_its_action() {
    let game = Game::new(50.0, 0);
    let mut model = game.hud();
    game.sync(&mut model);
    let mut view = view();
    frame(&mut view, &model.state(), (640, 360), &[]);
    let jump = rect(&view, &["jump"]);
    let pause = rect(&view, &["pause"]);
    assert_eq!(
        frame(&mut view, &model.state(), (640, 360), &click(jump)),
        ["jump"]
    );
    assert_eq!(
        frame(&mut view, &model.state(), (640, 360), &click(pause)),
        ["ui:pause"]
    );
    // A press outside every button raises nothing.
    let outside = PhysRect {
        x: 300,
        y: 150,
        w: 2,
        h: 2,
    };
    assert!(frame(&mut view, &model.state(), (640, 360), &click(outside)).is_empty());
    // A hidden screen takes no clicks.
    assert!(model.set_visible("hud", false));
    assert!(!model.set_visible("nothing", false));
    assert!(frame(&mut view, &model.state(), (640, 360), &click(jump)).is_empty());
}

#[test]
fn hud_golden_at_two_window_sizes() {
    let game = Game::new(60.0, 1234);
    let mut model = game.hud();
    game.sync(&mut model);
    let mut view = view_with(default_text().unwrap());
    frame(&mut view, &model.state(), (320, 180), &[]);
    golden::check("hud_320x180", view.surface());
    frame(&mut view, &model.state(), (480, 320), &[]);
    golden::check("hud_480x320", view.surface());
}

/// A Studio-like surface with one panel.
struct Empty;

impl UiApp for Empty {
    fn declare(&mut self, _view: &View<'_>) -> atlas_ui::Decl {
        atlas_ui::Decl::named("root", atlas_ui::NodeKind::Panel)
    }
    fn on_action(&mut self, _ui: &mut Ui<'_>, _action: &atlas_ui::Action) {}
}

#[test]
fn game_ui_theme_is_separate_from_studio_theme() {
    let game_default = GameTheme::default().theme();
    for studio in [Theme::dark(), Theme::light(), Theme::high_contrast()] {
        assert_ne!(game_default, studio, "the game theme is its own");
    }
    let game = Game::new(50.0, 0);
    let mut model = game.hud();
    game.sync(&mut model);
    // A Studio surface and a game surface in one process keep their own themes.
    let mut studio = UiHost::new(
        test_text().unwrap(),
        &HostConfig {
            size: (64, 64),
            scale: 1.0,
            theme: Theme::dark(),
            pad_text: true,
        },
    );
    studio.frame(&mut Empty, &[], std::time::Duration::ZERO);
    let mut view = view();
    frame(&mut view, &model.state(), (320, 180), &[]);
    studio.frame(&mut Empty, &[], std::time::Duration::ZERO);
    let doc = parse_document("ui/hud.atl", HUD).unwrap();
    assert_eq!(view.theme(), doc.theme.theme(), "the document's theme");
    assert_ne!(view.theme(), Theme::dark());
    assert_eq!(*studio.tree().style_context().theme(), Theme::dark());
    assert_eq!(
        doc.theme.theme().color(atlas_ui_style::ColorRole::Accent),
        atlas_ui_style::Rgba::parse_hex("#e0a020").unwrap()
    );
}

#[test]
fn bad_ui_document_is_a_coded_error() {
    let code = |text: &str| {
        parse_document("ui/bad.atl", text)
            .err()
            .map(|e| e.code().to_string())
    };
    let invalid = Some("ATL-UIR-0001".to_owned());
    let swap = |from: &str, to: &str| HUD.replace(from, to);
    assert_eq!(code(&swap("kind: \"bar\"", "kind: \"slider\"")), invalid);
    assert_eq!(code(&swap("key: \"jump\"", "key: \"pause\"")), invalid);
    assert_eq!(code(&swap("width: 64", "width: -64")), invalid);
    assert_eq!(code(&swap("color: \"#d03030\"", "color: \"red\"")), invalid);
    assert_eq!(code(&swap("gap: 4", "gab: 4")), invalid);
    assert_eq!(code(&swap("//! atlas ui 1", "//! atlas scene 1")), invalid);
    assert_eq!(
        code(&swap("reference: [320, 180]", "reference: [0, 180]")),
        invalid
    );
    assert_eq!(
        code(&swap("event: \"pause\"", "event: \"pause\", action: \"x\"")),
        invalid
    );
    let message = parse_document("ui/bad.atl", &swap("kind: \"bar\"", "kind: \"slider\""))
        .unwrap_err()
        .to_string();
    assert!(
        message.contains("elements[0].children[0].kind"),
        "{message}"
    );

    // Bindings resolve at load: an unknown entity, component, resource or field is refused.
    let game = Game::new(50.0, 0);
    let unresolved = Some("ATL-UIR-0002".to_owned());
    let load = |text: &str| {
        game.model(&[("ui/hud.atl", text)])
            .err()
            .map(|e| e.code().to_string())
    };
    assert_eq!(load(&swap("ent_meter1", "ent_absent1")), unresolved);
    assert_eq!(
        load(&swap("component: \"Meter\"", "component: \"Gauge\"")),
        unresolved
    );
    assert_eq!(
        load(&swap("resource: \"Score\"", "resource: \"Gold\"")),
        unresolved
    );
    assert_eq!(
        load(&swap("field: \"points\"", "field: \"coins\"")),
        unresolved
    );
    assert_eq!(load(&swap("max: \"max\"", "max: \"limit\"")), unresolved);
    assert!(load(HUD).is_none());

    // Two documents with one name, or with two reference sizes, cannot be shown together.
    let conflict = Some("ATL-UIR-0003".to_owned());
    let two = |second: &str| {
        game.model(&[("ui/a.atl", HUD), ("ui/b.atl", second)])
            .err()
            .map(|e| e.code().to_string())
    };
    assert_eq!(two(HUD), conflict);
    let other = swap("name: \"hud\"", "name: \"menu\"");
    assert!(two(&other).is_none());
    assert_eq!(two(&other.replace("[320, 180]", "[640, 360]")), conflict);
}

/// A struct inside a component.
#[derive(Clone, Debug, Default, PartialEq)]
struct Stats {
    level: f64,
}
reflect!(Stats { level: f64 });

/// A component whose value sits one struct deep.
#[derive(Clone, Debug, Default, PartialEq)]
struct Pool {
    stats: Stats,
}
reflect!(Pool { stats: Stats });

#[test]
fn nested_field_paths_resolve_through_registered_types() {
    let load = |register_stats: bool, field: &str| {
        let mut world = World::new();
        let e = world
            .spawn((Pool {
                stats: Stats { level: 7.0 },
            },))
            .unwrap();
        let mut types = TypeRegistry::new();
        if register_stats {
            types.register::<Stats>().unwrap();
        }
        types.register_component::<Pool>().unwrap();
        let mut sources = UiSources::new(Arc::new(types));
        sources.entity("ent_pool1", e);
        let text = format!(
            "//! atlas ui 1\n{{ name: \"p\", reference: [320, 180], elements: [ {{ kind: \"label\", key: \"l\", \
             bind: {{ entity: \"ent_pool1\", component: \"Pool\", field: \"{field}\" }} }} ] }}"
        );
        let doc = parse_document("ui/p.atl", &text).unwrap();
        let mut model = UiModel::load(vec![("ui/p.atl".to_owned(), doc)], &sources, &world)?;
        model.sync(&sources, &world, &Resources::default());
        Ok::<_, atlas_core::AtlasError>(model.state().value("p", &["l"]).cloned())
    };
    assert_eq!(
        load(true, "stats.level").unwrap(),
        Some(BoundValue::Text("7".to_owned()))
    );
    let code = |r: atlas_core::Result<_>| r.err().map(|e| e.code().to_string());
    let unresolved = Some("ATL-UIR-0002".to_owned());
    assert_eq!(code(load(true, "stats.rank")), unresolved);
    assert_eq!(code(load(true, "level")), unresolved);
    // The struct's type is not registered: the path cannot be checked, so it is refused.
    assert_eq!(code(load(false, "stats.level")), unresolved);
}

#[test]
fn document_reader_never_panics_on_mutated_text() {
    // Fuzz-lite: deterministic byte edits of a valid document give a document or a coded error.
    let bytes = HUD.as_bytes();
    let mut seed = 0x9e37_79b9_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..400 {
        let mut text = bytes.to_vec();
        for _ in 0..=next() % 4 {
            let at = (next() % text.len() as u64) as usize;
            match next() % 3 {
                0 => text[at] = b"{}[]:,\"0-#x "[(next() % 12) as usize],
                1 => {
                    text.remove(at);
                }
                _ => text.insert(at, b'9'),
            }
        }
        let text = String::from_utf8_lossy(&text);
        if let Err(error) = parse_document("ui/fuzz.atl", &text) {
            assert!(
                error.code().to_string().starts_with("ATL-"),
                "a coded error: {error}"
            );
        }
    }
}

#[test]
fn code_sets_the_text_of_a_label_and_a_button_without_a_binding() {
    const FREE: &str = r#"//! atlas ui 1
{
  name: "hud",
  reference: [320, 180],
  elements: [
    { kind: "panel", key: "status", children: [ { kind: "label", key: "name", text: "Nobody" } ] },
    { kind: "button", key: "go", text: "Go" },
    { kind: "label", key: "points", bind: { resource: "Score", field: "points" } },
  ],
}
"#;
    let game = Game::new(50.0, 42);
    let other = FREE.replace("\"hud\"", "\"menu\"");
    let documents = [("ui/hud.atl", FREE), ("ui/menu.atl", other.as_str())];
    let mut model = game.model(&documents).unwrap();
    let state = model.state();
    let free: Vec<_> = state.settable().collect();
    let of = |path: &str| (path.to_owned(), ["status/name", "go"]);
    for (path, elements) in [of("ui/hud.atl"), of("ui/menu.atl")] {
        for element in elements {
            assert!(free.contains(&(path.as_str(), element.to_owned())));
        }
    }
    assert_eq!(free.len(), 4, "a bound label is not one");
    game.sync(&mut model);
    let mut view = view();
    let mut drawn = |model: &UiModel| {
        frame(&mut view, &model.state(), (320, 180), &[]);
        let text = |path: &[&str]| view.text("hud", path).unwrap();
        [text(&["status", "name"]), text(&["go"]), text(&["points"])]
    };
    assert_eq!(drawn(&model), ["Nobody", "Go", "42"]);
    let version = model.state().version;
    // Only the screen an entity shows is asked for, and only its free elements.
    let given = |name: &'static str| {
        move |_: Entity, path: &str| match path {
            "status/name" => Some(name),
            "go" => Some("Again"),
            other => panic!("{other} is bound"),
        }
    };
    assert!(model.set_texts(given("Ada")));
    assert_eq!(model.state().version, version + 1);
    assert_eq!(drawn(&model), ["Ada", "Again", "42"]);
    assert_eq!(model.state().value("menu", &["go"]), None);
    let writes = model.text_writes();
    assert!(!model.set_texts(given("Ada")), "the same texts");
    assert_eq!(model.state().version, version + 1);
    assert_eq!(model.text_writes(), writes);
    assert!(model.set_texts(given("Eve")));
    assert_eq!(model.text_writes(), writes + 1, "only the one that changed");
    // Without a text the document's comes back; the binding never moved.
    assert!(model.set_texts(|_, _| None));
    assert_eq!(drawn(&model), ["Nobody", "Go", "42"]);
}
