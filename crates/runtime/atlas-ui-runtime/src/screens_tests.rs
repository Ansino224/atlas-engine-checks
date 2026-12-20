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
    view.app.take(game.model.state());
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

/// A small seeded generator (splitmix64).
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % n
    }
}

/// Every node, in order: its name, kind, text, place and scroll, and what a press of it raises;
/// then the focus, the view textures and the window of the list.
fn picture(view: &GameUiView) -> String {
    fn node(view: &GameUiView, n: UiNode, out: &mut String) {
        use std::fmt::Write as _;
        let tree = view.host.tree();
        let props = tree.key(n).and_then(|k| view.host.router().props(k));
        let what = (tree.key(n), tree.kind(n), tree.text(n));
        let (rect, scroll) = (tree.layout_abs_rect(n), tree.scroll_offset(n));
        writeln!(out, "{what:?} {rect:?} {scroll:?} {props:?}").unwrap();
        for c in tree.children(n) {
            node(view, c, out);
        }
    }
    let mut out = String::new();
    if let Some(root) = view.host.tree().root() {
        node(view, root, &mut out);
    }
    let window = view.list_window("side", &["box", "items"]);
    format!("{out}{:?} {:?} {window:?}", view.focused(), view.views())
}

/// What is kept is of the screens that are shown, and no node of it is gone.
fn kept_is_shown(view: &GameUiView, at: &str) {
    let app = &view.app;
    let tree = view.host.tree();
    for (i, screen) in app.screens.iter().enumerate() {
        assert_eq!(screen.decl.is_some(), app.cells.shown(i), "{at}");
    }
    let nodes = app.image_nodes.iter();
    let mut images = nodes.map(|(node, (screen, _))| (*screen, tree.contains(*node)));
    assert!(images.all(|(s, live)| live && app.cells.shown(s)), "{at}");
    let mut held = app.lists.slots.keys().chain(app.lists.rows.keys());
    assert!(held.all(|k| tree.find(*k).is_some()), "{at}");
    let list = app.state.visible("side");
    assert_eq!(app.lists.slots.len(), usize::from(list), "{at}");
}

/// One change of the game: values, the rows of the list, what is shown, the documents.
fn change(game: &mut Game, rng: &mut Rng, pick: u64) {
    let n = i64::try_from(rng.below(6)).unwrap();
    let at = rng.below(1000) as usize;
    match pick {
        0 => game.set(|h| h.first = n),
        1 => game.set(|h| h.rest = n),
        2 => game.set(|h| h.shared = n),
        3 => game.set(|h| h.level = n as f64),
        4 => game.set(|h| {
            let len = h.items.len().max(1);
            if let Some(item) = h.items.get_mut(at % len) {
                item.count += 1;
            }
        }),
        5 => game.set(|h| {
            let id = format!("n{at}");
            if h.items.iter().all(|i| i.id != id) {
                let place = at % (h.items.len() + 1);
                h.items.insert(place, Item { id, count: n });
            }
        }),
        6 => game.set(|h| h.items.retain(|i| i.count % 3 != n % 3)),
        7 => game.set(|h| {
            let len = h.items.len().max(1);
            h.items.rotate_left(at % len);
        }),
        8 => game.set(|h| h.items.reverse()),
        9 => game.set(|h| h.items = items(n * 5)),
        10..=12 => {
            let name = ["hud", "side", "top"][at % 3];
            let shown = game.model.state().visible(name);
            game.model.set_visible(name, !shown);
        }
        // The same screen with the words of another language or another theme: a reload.
        13 => {
            let words = ["Go", "Adelante"][at % 2];
            let text = hud(words, ["dark", "light"][at / 2 % 2]);
            let document = parse_document("ui/hud.atl", &text).unwrap();
            let next = game
                .model
                .with_screen("ui/hud.atl", document, &game.sources, &game.world);
            game.model =
                next.unwrap_or_else(|_| load(&[("hud", &text)], &game.sources, &game.world));
            game.sync();
        }
        // Screens added and removed: another load.
        _ => {
            let text = hud("Go", "dark");
            let all = [("hud", text.as_str()), ("side", SIDE), ("top", TOP)];
            let some: Vec<_> = (0..3)
                .filter(|i| (at >> i) & 1 == 1)
                .map(|i| all[i])
                .collect();
            game.model = load(&some, &game.sources, &game.world);
            game.sync();
        }
    }
}

/// What a person does in one frame.
fn person(rng: &mut Rng, size: &mut (u32, u32)) -> (Vec<PlatformEvent>, Vec<UiNav>) {
    let (x, y) = (rng.below(320) as f64, rng.below(180) as f64);
    let button = |state| PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    };
    let dy = rng.below(9) as f64 - 4.0;
    let to = PlatformEvent::MouseMove { x, y };
    let events = match rng.below(9) {
        0 => vec![to],
        1 => vec![to, PlatformEvent::Scroll { dx: 0.0, dy }],
        2 => vec![
            to,
            button(ButtonState::Pressed),
            button(ButtonState::Released),
        ],
        3 => vec![button(ButtonState::Pressed)],
        4 => vec![to, button(ButtonState::Released)],
        5 => {
            *size = (280 + rng.below(90) as u32, 160 + rng.below(50) as u32);
            Vec::new()
        }
        _ => Vec::new(),
    };
    let nav = (0..rng.below(3)).map(|_| UiNav::ALL[rng.below(5) as usize]);
    (events, nav.collect())
}

/// Two views of one game, one that declares what changed and one that declares everything in
/// every frame, are the same tree and the same pixels. `ATLAS_UI_SEEDS` widens the sweep.
#[test]
fn declared_by_screen_equals_declared_whole() {
    let seeds = std::env::var("ATLAS_UI_SEEDS").map_or(24, |n| n.parse().unwrap());
    let mut parts = [0_usize; 2];
    for seed in 0..seeds {
        let mut rng = Rng(seed);
        let mut game = Game::all();
        let mut size = SIZE;
        let mut views = [view_of(&game), view_of(&game)];
        views[0].app.pace = Pace::Counted;
        views[1].app.pace = Pace::Whole;
        for step in 0..60 {
            // Several changes may come between two frames, and none.
            let picks: Vec<u64> = (0..rng.below(3)).map(|_| rng.below(15)).collect();
            for &pick in &picks {
                change(&mut game, &mut rng, pick);
            }
            let (events, nav) = person(&mut rng, &mut size);
            let at = format!("seed {seed}, step {step}, changes {picks:?}, {events:?}, {nav:?}");
            let state = game.model.state();
            let mut clicks = Vec::new();
            for (view, parts) in views.iter_mut().zip(&mut parts) {
                view.navigate(&nav);
                let out = view.frame(&state, size, &events);
                assert_eq!(out.error, None, "{at}");
                *parts += out.declared.len();
                kept_is_shown(view, &at);
                clicks.push(out.clicks);
            }
            let [a, b] = &views;
            assert_eq!(picture(a), picture(b), "{at}");
            assert!(a.surface().data == b.surface().data, "pixels: {at}");
            assert_eq!(clicks[0], clicks[1], "{at}");
            // A script answers a press: the change comes with the next frame.
            for click in &clicks[0] {
                match click.as_str() {
                    "ui:go" => game.set(|h| h.shared += 1),
                    "ui:yes" => drop(game.model.set_visible("top", false)),
                    _ => game.set(|h| h.first -= 1),
                }
            }
        }
    }
    assert!(parts[0] * 2 < parts[1], "the roots were used: {parts:?}");
}

/// What was read of a load goes with it: the view keeps no document and no value of the last one.
#[test]
fn what_a_reload_replaces_is_freed() {
    let mut game = Game::all();
    let mut view = view_of(&game);
    let state = game.model.state();
    let documents = Arc::downgrade(&state.loaded.screens);
    let values = Arc::downgrade(&state.live.screens[1]);
    drop(state);
    let document = parse_document("ui/hud.atl", &hud("Other", "light")).unwrap();
    game.model = game
        .model
        .with_screen("ui/hud.atl", document, &game.sources, &game.world)
        .unwrap();
    game.sync();
    assert_eq!(view.frame(&game.model.state(), SIZE, &[]).error, None);
    assert!(documents.upgrade().is_none());
    assert!(values.upgrade().is_none());
    assert_eq!(view.text("hud", &["top", "title"]).unwrap(), "Other");
}

/// A frame that could not be built says so every time, and the next good one is whole.
#[test]
fn a_refused_declaration_is_made_again() {
    let mut game = Game::all();
    let mut view = view_of(&game);
    let mut twice = parse_document("ui/hud.atl", &hud("Go", "dark")).unwrap();
    twice.elements.push(twice.elements[0].clone());
    let reload = |game: &mut Game, document| {
        let next = game
            .model
            .with_screen("ui/hud.atl", document, &game.sources, &game.world);
        game.model = next.unwrap();
        game.sync();
    };
    reload(&mut game, twice);
    let refused = |view: &mut GameUiView, game: &Game| {
        for _ in 0..2 {
            let out = view.frame(&game.model.state(), SIZE, &[]);
            assert!(out.error.is_some(), "two elements with one key");
        }
    };
    refused(&mut view, &game);
    // The same when the screen is not in the tree yet.
    assert!(game.model.set_visible("hud", false));
    assert_eq!(view.frame(&game.model.state(), SIZE, &[]).error, None);
    assert!(game.model.set_visible("hud", true));
    refused(&mut view, &game);
    let good = parse_document("ui/hud.atl", &hud("Go", "dark")).unwrap();
    reload(&mut game, good);
    assert_eq!(view.frame(&game.model.state(), SIZE, &[]).error, None);
    assert_eq!(picture(&view), picture(&view_of(&game)));
}

/// Items that share a key all draw, whatever the other keys are.
#[test]
fn rows_with_one_key_draw_whatever_the_others_are_called() {
    let mut game = Game::all();
    let mut view = view_of(&game);
    let item = |id: &str| Item {
        id: id.to_owned(),
        count: 1,
    };
    game.set(|h| h.items = vec![item("a"), item("a#2"), item("a")]);
    assert_eq!(view.frame(&game.model.state(), SIZE, &[]).error, None);
    let rows = |name: &str| view.rect("side", &["box", "items", name, "use"]).is_some();
    assert!(rows("a") && rows("a#2") && rows("a#2#2"));
}
