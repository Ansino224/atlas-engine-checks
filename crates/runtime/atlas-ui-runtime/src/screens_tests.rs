//! Each screen is a declaration root: a frame declares the screens something changed in and
//! leaves the others alone, and what comes out is what declaring everything gives.

use std::sync::Arc;

use atlas_core::Resources;
use atlas_ecs::World;
use atlas_reflect::{reflect, TypeRegistry};
use atlas_ui_host::FrameReport;

use super::*;
use crate::{parse_document, UiModel, UiSources};

const SIZE: (u32, u32) = (320, 180);

#[derive(Clone, Debug, Default, PartialEq)]
struct Item {
    id: String,
    count: i64,
}
reflect!(Item {
    id: String,
    count: i64
});

/// What the screens show.
#[derive(Clone, Debug, Default, PartialEq)]
struct Hud {
    first: i64,
    rest: i64,
    shared: i64,
    level: f64,
    items: Vec<Item>,
}
reflect!(Hud {
    first: i64,
    rest: i64,
    shared: i64,
    level: f64,
    items: Vec<Item>
});

/// A HUD: its own label, a label it shares with the side screen, a bar, a button and a view
/// texture. `words` are the fixed texts of a language, `base` the theme.
fn hud(words: &str, base: &str) -> String {
    format!(
        "//! atlas ui 1\n{{ name: \"hud\", reference: [320, 180], theme: {{ base: \"{base}\" }}, elements: [\n\
         {{ kind: \"panel\", key: \"top\", anchor: {{ left: 4, top: 4 }}, width: 130, gap: 2, children: [\n\
           {{ kind: \"label\", key: \"title\", text: \"{words}\" }},\n\
           {{ kind: \"label\", key: \"first\", format: \"F {{}}\", bind: {{ resource: \"Hud\", field: \"first\" }} }},\n\
           {{ kind: \"label\", key: \"shared\", format: \"S {{}}\", bind: {{ resource: \"Hud\", field: \"shared\" }} }},\n\
           {{ kind: \"bar\", key: \"level\", width: 100, height: 6, bind: {{ resource: \"Hud\", field: \"level\", max: 4 }} }},\n\
           {{ kind: \"button\", key: \"go\", text: \"{words}\", width: 60, height: 16, event: \"go\" }},\n\
           {{ kind: \"image\", key: \"map\", image: \"view:map\", width: 30, height: 20 }} ] }} ] }}\n"
    )
}

/// A side screen over the edge of the HUD: two labels and a list.
const SIDE: &str = "//! atlas ui 1\n{ name: \"side\", reference: [320, 180], elements: [\n\
    { kind: \"panel\", key: \"box\", anchor: { left: 120, top: 10 }, width: 120, height: 130, gap: 2, children: [\n\
      { kind: \"label\", key: \"rest\", format: \"R {}\", bind: { resource: \"Hud\", field: \"rest\" } },\n\
      { kind: \"label\", key: \"shared\", format: \"S {}\", bind: { resource: \"Hud\", field: \"shared\" } },\n\
      { kind: \"list\", key: \"items\", width: 110, height: 70, row_height: 16, row_key: \"id\",\n\
        bind: { resource: \"Hud\", field: \"items\" },\n\
        template: { kind: \"panel\", key: \"row\", direction: \"row\", gap: 2, children: [\n\
          { kind: \"label\", key: \"count\", width: 40, format: \"x{}\", bind: { field: \"count\" } },\n\
          { kind: \"image\", key: \"map\", image: \"view:map\", width: 10, height: 10 },\n\
          { kind: \"button\", key: \"use\", text: \"Use\", width: 40, height: 14, event: \"use\" } ] } } ] } ] }\n";

/// A modal menu on top of both.
const TOP: &str = "//! atlas ui 1\n{ name: \"top\", reference: [320, 180], modal: true, first_focus: \"box/yes\", elements: [\n\
    { kind: \"panel\", key: \"box\", anchor: { left: 60, top: 30 }, width: 150, height: 90, gap: 4, padding: 4, children: [\n\
      { kind: \"label\", key: \"rest\", format: \"Rest {}\", bind: { resource: \"Hud\", field: \"rest\" } },\n\
      { kind: \"button\", key: \"yes\", text: \"Yes\", width: 60, height: 18, event: \"yes\" },\n\
      { kind: \"button\", key: \"no\", text: \"No\", width: 60, height: 18, event: \"no\" } ] } ] }\n";

fn items(count: i64) -> Vec<Item> {
    let item = |i| Item {
        id: format!("i{i}"),
        count: i,
    };
    (0..count).map(item).collect()
}

struct Game {
    world: World,
    resources: Resources,
    sources: UiSources,
    model: UiModel,
}

impl Game {
    /// A game that shows `screens` (name, document), twenty items in the list.
    fn new(screens: &[(&str, &str)]) -> Self {
        let (world, mut resources) = (World::new(), Resources::default());
        resources.insert(Hud {
            items: items(20),
            ..Hud::default()
        });
        let mut types = TypeRegistry::new();
        types.register::<Item>().unwrap();
        let mut sources = UiSources::new(Arc::new(types));
        sources.resource::<Hud>().unwrap();
        let model = load(screens, &sources, &world);
        let mut game = Self {
            world,
            resources,
            sources,
            model,
        };
        game.sync();
        game
    }

    fn all() -> Self {
        Self::new(&[("hud", &hud("Go", "dark")), ("side", SIDE), ("top", TOP)])
    }

    fn sync(&mut self) {
        self.model.sync(&self.sources, &self.world, &self.resources);
    }

    /// Changes what the game holds and reads it.
    fn set(&mut self, change: impl FnOnce(&mut Hud)) {
        change(self.resources.get_mut::<Hud>().unwrap());
        self.sync();
    }
}

fn load(screens: &[(&str, &str)], sources: &UiSources, world: &World) -> UiModel {
    let documents = screens.iter().map(|(name, text)| {
        let path = format!("ui/{name}.atl");
        let document = parse_document(&path, text).unwrap();
        (path, document)
    });
    UiModel::load(documents.collect(), sources, world).unwrap()
}

/// A view that drew the state of `game`.
fn view_of(game: &Game) -> GameUiView {
    let mut view = GameUiView::new(test_text().unwrap());
    assert_eq!(view.frame(&game.model.state(), SIZE, &[]).error, None);
    view
}

/// One frame of the host with the state of `game`.
fn report(view: &mut GameUiView, game: &Game) -> FrameReport {
    view.app.state = game.model.state();
    let report = view.host.frame(&mut view.app, &[], Duration::ZERO);
    assert_eq!(report.error, None);
    report
}

fn screen_node(name: &str) -> WidgetKey {
    root_key().child(LocalKey::named(name), NodeKind::Container)
}

/// The screens a frame declared on their own.
fn parts(report: &FrameReport) -> Vec<&'static str> {
    let name = |key: &WidgetKey| {
        let mut names = ["hud", "side", "top"].into_iter();
        names.find(|n| screen_node(n) == *key).unwrap_or("a list")
    };
    report.parts.iter().map(|(key, _)| name(key)).collect()
}

#[test]
fn a_changed_value_declares_only_its_screen() {
    let mut game = Game::all();
    let mut view = view_of(&game);
    assert_eq!(report(&mut view, &game).declared, 0, "nothing changed");
    game.set(|h| h.first = 5);
    let first = report(&mut view, &game);
    assert_eq!(parts(&first), ["hud"]);
    assert_eq!(first.declared, 9, "the nodes of the HUD and no other");
    assert_eq!(view.text("hud", &["top", "first"]).unwrap(), "F 5");
    assert_eq!(report(&mut view, &game).declared, 0, "and only once");
    // One value two screens show, and one that another two show.
    game.set(|h| h.shared = 7);
    assert_eq!(parts(&report(&mut view, &game)), ["hud", "side"]);
    assert_eq!(view.text("side", &["box", "shared"]).unwrap(), "S 7");
    game.set(|h| h.rest = 8);
    assert_eq!(parts(&report(&mut view, &game)), ["side", "top"]);
    // A hidden screen declares nothing.
    assert!(game.model.set_visible("side", false));
    report(&mut view, &game);
    game.set(|h| h.items[0].count = 40);
    assert_eq!(report(&mut view, &game).declared, 0);
    game.set(|h| h.rest = 9);
    assert_eq!(parts(&report(&mut view, &game)), ["top"]);
    // Shown again, it shows what changed meanwhile.
    assert!(game.model.set_visible("side", true));
    report(&mut view, &game);
    let count = ["box", "items", "i0", "count"];
    assert_eq!(view.text("side", &count).unwrap(), "x40");
}

/// The run keeps a copy of the state for its frames: a change copies the values of its screen,
/// not those of every other (a long list under a clock).
#[test]
fn a_changed_value_copies_only_its_screen() {
    let mut game = Game::all();
    let held = game.model.state();
    let text = |state: &UiState, screen: &str, path: &[&str]| match state.value(screen, path) {
        Some(BoundValue::Text(t)) => t.as_ptr(),
        other => panic!("not a text: {other:?}"),
    };
    let row = |state: &UiState| {
        let rows = state.list("side", &["box", "items"]).unwrap();
        rows.key(3).unwrap().as_ptr()
    };
    game.set(|h| h.first = 5);
    let next = game.model.state();
    let (first, shared) = (["top", "first"], ["box", "shared"]);
    assert_ne!(text(&held, "hud", &first), text(&next, "hud", &first));
    assert_eq!(text(&held, "side", &shared), text(&next, "side", &shared));
    assert_eq!(row(&held), row(&next), "the rows are the same storage");
    assert_eq!(
        held.value("hud", &first),
        Some(&BoundValue::Text("F 0".to_owned())),
        "the held state keeps what it showed"
    );
}

/// The row that holds focus stays declared out of the viewport, also when its place in the list
/// changes.
#[test]
fn a_focused_row_out_of_sight_keeps_its_focus_when_the_rows_move() {
    let mut game = Game::new(&[("side", SIDE)]);
    let mut view = view_of(&game);
    view.navigate(&[UiNav::Down, UiNav::Down]);
    let over = PlatformEvent::MouseMove { x: 150.0, y: 80.0 };
    let down = PlatformEvent::Scroll { dx: 0.0, dy: -20.0 };
    view.frame(&game.model.state(), SIZE, &[]);
    let focused = Some(("side".to_owned(), "box/items/i1/use".to_owned()));
    assert_eq!(view.focused(), focused);
    view.frame(&game.model.state(), SIZE, &[over, down]);
    assert_eq!(view.focused(), focused, "scrolled out of sight");
    for _ in 0..3 {
        game.set(|h| h.items.rotate_right(3));
        for _ in 0..2 {
            view.frame(&game.model.state(), SIZE, &[]);
            assert_eq!(view.focused(), focused);
        }
    }
}
