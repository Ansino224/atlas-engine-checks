//! Lists and scroll in the game interface (GUI1-3): a `list` bound to a list field of a resource
//! draws one row per item from its `template`, keyed by a named field, declares only the rows
//! that show, scrolls by the wheel, a drag and focus, and a press in a row names the row.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::sync::Arc;

use atlas_core::Resources;
use atlas_ecs::World;
use atlas_platform::{ButtonState, MouseButton, PlatformEvent};
use atlas_reflect::{reflect, TypeRegistry};
use atlas_ui_runtime::{
    parse_document, split_row_command, test_text, BoundValue, GameUiView, UiFrame, UiModel, UiNav,
    UiSources, UiState,
};
use proptest::prelude::*;

const SIZE: (u32, u32) = (320, 180);

/// One item of the list.
#[derive(Clone, Debug, Default, PartialEq)]
struct Item {
    id: String,
    name: String,
    count: i64,
}
reflect!(Item {
    id: String,
    name: String,
    count: i64
});

/// What the list shows, a resource.
#[derive(Clone, Debug, Default, PartialEq)]
struct Catalog {
    items: Vec<Item>,
    size: i64,
}
reflect!(Catalog {
    items: Vec<Item>,
    size: i64
});

/// A menu with one list of rows 20 high in a viewport 100 high (five rows show); `bind` and
/// `extra` go into the list's fields.
fn menu(bind: &str, extra: &str) -> String {
    format!(
        "//! atlas ui 1\n{{ name: \"menu\", reference: [320, 180], elements: [\n\
         {{ kind: \"list\", key: \"items\", anchor: {{ left: 10, top: 10 }}, width: 200, height: 100,\n\
           row_height: 20, bind: {{ {bind} }}{extra},\n\
           template: {{ kind: \"panel\", key: \"row\", direction: \"row\", gap: 4, children: [\n\
             {{ kind: \"label\", key: \"name\", width: 80, bind: {{ field: \"name\" }} }},\n\
             {{ kind: \"label\", key: \"count\", width: 40, format: \"x{{}}\", bind: {{ field: \"count\" }} }},\n\
             {{ kind: \"button\", key: \"use\", text: \"Use\", width: 40, height: 16, event: \"use\" }} ] }} }} ] }}\n"
    )
}

const BIND: &str = "resource: \"Catalog\", field: \"items\"";
const KEYED: &str = ", row_key: \"id\"";

fn items(n: usize) -> Vec<Item> {
    (0..n)
        .map(|i| Item {
            id: format!("i{i}"),
            name: format!("Item {i}"),
            count: i64::try_from(i).unwrap(),
        })
        .collect()
}

struct Game {
    world: World,
    resources: Resources,
    sources: UiSources,
    model: UiModel,
}

impl Game {
    fn load(text: &str, items: Vec<Item>) -> atlas_core::Result<Self> {
        Self::load_all(&[("ui/menu.atl", text)], items)
    }

    fn load_all(docs: &[(&str, &str)], items: Vec<Item>) -> atlas_core::Result<Self> {
        let world = World::new();
        let mut resources = Resources::default();
        resources.insert(Catalog { items, size: 0 });
        let mut types = TypeRegistry::new();
        types.register::<Item>().unwrap();
        let mut sources = UiSources::new(Arc::new(types));
        sources.resource::<Catalog>().unwrap();
        let docs = docs
            .iter()
            .map(|(path, text)| Ok(((*path).to_owned(), parse_document(path, text)?)))
            .collect::<atlas_core::Result<Vec<_>>>()?;
        let model = UiModel::load(docs, &sources, &world)?;
        let mut game = Self {
            world,
            resources,
            sources,
            model,
        };
        game.sync();
        Ok(game)
    }

    fn new(n: usize) -> Self {
        Self::load(&menu(BIND, KEYED), items(n)).unwrap()
    }

    fn sync(&mut self) -> bool {
        self.model.sync(&self.sources, &self.world, &self.resources)
    }

    fn items(&mut self) -> &mut Vec<Item> {
        &mut self.resources.get_mut::<Catalog>().unwrap().items
    }

    /// The value the second screen of the scroll tests shows.
    fn tick(&mut self, size: i64) {
        self.resources.get_mut::<Catalog>().unwrap().size = size;
        self.sync();
    }

    fn state(&self) -> UiState {
        self.model.state()
    }
}

fn frame(view: &mut GameUiView, state: &UiState, events: &[PlatformEvent]) -> UiFrame {
    let out = view.frame(state, SIZE, events);
    assert_eq!(out.error, None, "the frame is built");
    out
}

fn centre(view: &GameUiView, path: &[&str]) -> (f64, f64) {
    let r = view.rect("menu", path).unwrap();
    (
        f64::from(r.x) + f64::from(r.w) / 2.0,
        f64::from(r.y) + f64::from(r.h) / 2.0,
    )
}

fn button(state: ButtonState) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    }
}

#[test]
fn list_binds_a_vec_field_and_draws_rows() {
    let game = Game::new(3);
    let state = game.state();
    let rows = state.list("menu", &["items"]).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows.key(1), Some("i1"), "rows are keyed by the named field");
    assert_eq!(
        rows.value(1, &["name"]),
        Some(&BoundValue::Text("Item 1".to_owned()))
    );
    assert_eq!(
        rows.value(2, &["count"]),
        Some(&BoundValue::Text("x2".to_owned()))
    );
    assert_eq!(rows.value(3, &["name"]), None, "there is no fourth row");

    let mut view = GameUiView::new(test_text().unwrap());
    frame(&mut view, &state, &[]);
    assert_eq!(
        view.text("menu", &["items", "i1", "name"]).as_deref(),
        Some("Item 1")
    );
    assert_eq!(
        view.text("menu", &["items", "i2", "count"]).as_deref(),
        Some("x2")
    );
    // The rows stack in order, one row height apart.
    let y = |key: &str| view.rect("menu", &["items", key]).unwrap().y;
    assert_eq!(y("i1") - y("i0"), 20);
    assert_eq!(y("i2") - y("i1"), 20);

    // Without a key field, a row is keyed by its index.
    let by_index = Game::load(&menu(BIND, ""), items(2)).unwrap();
    let state = by_index.state();
    let rows = state.list("menu", &["items"]).unwrap();
    assert_eq!((rows.key(0), rows.key(1)), (Some("0"), Some("1")));
    let mut view = GameUiView::new(test_text().unwrap());
    frame(&mut view, &state, &[]);
    assert_eq!(
        view.text("menu", &["items", "1", "name"]).as_deref(),
        Some("Item 1")
    );
}

#[test]
fn list_change_redeclares_only_changed_rows() {
    let mut game = Game::new(50);
    let mut view = GameUiView::new(test_text().unwrap());
    let first = frame(&mut view, &game.state(), &[]);
    assert!(first.rows >= 5, "the first frame declares the shown rows");

    game.items()[2].count = 99;
    assert!(game.sync(), "a row value changed");
    let out = frame(&mut view, &game.state(), &[]);
    assert_eq!(out.rows, 1, "only the changed row is declared again");
    assert_eq!(out.declared, vec![0]);
    assert_eq!(
        view.text("menu", &["items", "i2", "count"]).as_deref(),
        Some("x99")
    );
    assert_eq!(
        game.state()
            .list("menu", &["items"])
            .unwrap()
            .value(2, &["count"]),
        Some(&BoundValue::Text("x99".to_owned()))
    );

    // A tick with no change declares nothing.
    assert!(!game.sync());
    let out = frame(&mut view, &game.state(), &[]);
    assert_eq!((out.rows, out.declared.len()), (0, 0));

    // A row added at the end shows in the list; a row removed leaves it.
    game.items().truncate(3);
    assert!(game.sync());
    frame(&mut view, &game.state(), &[]);
    assert_eq!(game.state().list("menu", &["items"]).unwrap().len(), 3);
    assert_eq!(view.text("menu", &["items", "i3", "name"]), None);
}

#[test]
fn list_of_10000_rows_declares_only_visible_rows() {
    let game = Game::new(10_000);
    let state = game.state();
    assert_eq!(state.list("menu", &["items"]).unwrap().len(), 10_000);
    let mut view = GameUiView::new(test_text().unwrap());
    let out = frame(&mut view, &state, &[]);
    // Five rows show; a few more are declared on each side, never the whole list.
    let (first, end) = view.list_window("menu", &["items"]).unwrap();
    assert_eq!(first, 0);
    assert!((5..=12).contains(&end), "window 0..{end}");
    assert_eq!(out.rows, end - first);
    assert!(view.text("menu", &["items", "i0", "name"]).is_some());
    assert_eq!(view.text("menu", &["items", "i5000", "name"]), None);
}

#[test]
fn scroll_by_wheel_and_drag() {
    let game = Game::new(100);
    let state = game.state();
    let mut view = GameUiView::new(test_text().unwrap());
    frame(&mut view, &state, &[]);
    let (x, y) = centre(&view, &["items"]);
    assert_eq!(view.scroll_offset("menu", &["items"]), Some([0.0, 0.0]));

    // A wheel line down scrolls 40 logical pixels; the window follows in the same frame.
    let wheel = |lines: f64| PlatformEvent::Scroll {
        dx: 0.0,
        dy: -lines,
    };
    let out = frame(
        &mut view,
        &state,
        &[PlatformEvent::MouseMove { x, y }, wheel(4.0)],
    );
    assert!(out.clicks.is_empty());
    assert_eq!(view.scroll_offset("menu", &["items"]), Some([0.0, 160.0]));
    let (first, end) = view.list_window("menu", &["items"]).unwrap();
    assert!(
        first <= 8 && end > 12,
        "window {first}..{end} holds rows 8 to 12"
    );
    assert!(first > 0, "the rows above left the window");
    assert!(view.text("menu", &["items", "i8", "name"]).is_some());
    assert_eq!(view.text("menu", &["items", "i0", "name"]), None);
    assert!(!out.damage.is_empty(), "the scrolled list is painted again");

    // A drag up by 30 pixels on a row scrolls the list 30 pixels down; it raises no command.
    let (x, y) = centre(&view, &["items", "i9", "name"]);
    let (x, y) = (x, y - 160.0);
    let out = frame(
        &mut view,
        &state,
        &[
            PlatformEvent::MouseMove { x, y },
            button(ButtonState::Pressed),
            PlatformEvent::MouseMove { x, y: y - 10.0 },
            PlatformEvent::MouseMove { x, y: y - 30.0 },
            button(ButtonState::Released),
        ],
    );
    assert!(out.clicks.is_empty(), "a drag is not a click");
    assert_eq!(view.scroll_offset("menu", &["items"]), Some([0.0, 190.0]));

    // The wheel stops at the end of the content: 100 rows of 20 in a viewport of 100.
    frame(
        &mut view,
        &state,
        &[PlatformEvent::MouseMove { x, y }, wheel(100.0)],
    );
    assert_eq!(view.scroll_offset("menu", &["items"]), Some([0.0, 1900.0]));
    assert!(view.text("menu", &["items", "i99", "name"]).is_some());
}

#[test]
fn scroll_element_scrolls_its_children() {
    let text = "//! atlas ui 1\n{ name: \"menu\", reference: [320, 180], elements: [\n\
        { kind: \"scroll\", key: \"box\", anchor: { left: 0, top: 0 }, width: 100, height: 50, gap: 0, children: [\n\
          { kind: \"label\", key: \"a\", text: \"A\", height: 40 },\n\
          { kind: \"label\", key: \"b\", text: \"BB BB BB\", height: 40 },\n\
          { kind: \"label\", key: \"c\", text: \"C C\", height: 40 } ] } ] }\n";
    let sources = UiSources::new(Arc::new(TypeRegistry::new()));
    let doc = parse_document("ui/menu.atl", text).unwrap();
    let model = UiModel::load(
        vec![("ui/menu.atl".to_owned(), doc)],
        &sources,
        &World::new(),
    )
    .unwrap();
    let state = model.state();
    let mut view = GameUiView::new(test_text().unwrap());
    frame(&mut view, &state, &[]);
    let before = view.surface().data.clone();
    let (x, y) = centre(&view, &["box"]);
    let out = frame(
        &mut view,
        &state,
        &[
            PlatformEvent::MouseMove { x, y },
            PlatformEvent::Scroll { dx: 0.0, dy: -1.0 },
        ],
    );
    assert_eq!(view.scroll_offset("menu", &["box"]), Some([0.0, 40.0]));
    // Nothing was declared again, yet the scrolled content is painted at its new place.
    assert_eq!((out.declared.len(), out.rows), (0, 0));
    assert_ne!(view.surface().data, before, "the scroll is painted");
    // The content is 120 high in a viewport of 50: the wheel stops at 70.
    frame(
        &mut view,
        &state,
        &[PlatformEvent::Scroll { dx: 0.0, dy: -5.0 }],
    );
    assert_eq!(view.scroll_offset("menu", &["box"]), Some([0.0, 70.0]));
}

#[test]
fn focus_moving_past_the_edge_scrolls_the_list() {
    let game = Game::new(100);
    let state = game.state();
    let mut view = GameUiView::new(test_text().unwrap());
    frame(&mut view, &state, &[]);
    view.navigate(&[UiNav::Down]);
    frame(&mut view, &state, &[]);
    assert_eq!(
        view.focused(),
        Some(("menu".to_owned(), "items/i0/use".to_owned()))
    );
    for _ in 0..9 {
        view.navigate(&[UiNav::Down]);
        frame(&mut view, &state, &[]);
    }
    assert_eq!(
        view.focused(),
        Some(("menu".to_owned(), "items/i9/use".to_owned()))
    );
    // Row 9 spans 180 to 200: the least scroll that shows it in a viewport of 100 is 100.
    assert_eq!(view.scroll_offset("menu", &["items"]), Some([0.0, 100.0]));
    // Back up past the top edge: the list follows.
    for _ in 0..9 {
        view.navigate(&[UiNav::Up]);
        frame(&mut view, &state, &[]);
    }
    assert_eq!(
        view.focused(),
        Some(("menu".to_owned(), "items/i0/use".to_owned()))
    );
    assert_eq!(view.scroll_offset("menu", &["items"]), Some([0.0, 0.0]));

    // A focused row scrolled away by the wheel keeps its node and its focus.
    view.navigate(&[UiNav::Down]);
    frame(&mut view, &state, &[]);
    let (x, y) = centre(&view, &["items"]);
    frame(
        &mut view,
        &state,
        &[
            PlatformEvent::MouseMove { x, y },
            PlatformEvent::Scroll { dx: 0.0, dy: -20.0 },
        ],
    );
    assert_eq!(
        view.focused(),
        Some(("menu".to_owned(), "items/i1/use".to_owned()))
    );
}

#[test]
fn list_row_press_names_its_row() {
    let game = Game::new(5);
    let state = game.state();
    let mut view = GameUiView::new(test_text().unwrap());
    frame(&mut view, &state, &[]);
    let (x, y) = centre(&view, &["items", "i2", "use"]);
    let out = frame(
        &mut view,
        &state,
        &[
            PlatformEvent::MouseMove { x, y },
            button(ButtonState::Pressed),
            button(ButtonState::Released),
        ],
    );
    assert_eq!(out.clicks, ["ui:use#i2"]);
    assert_eq!(split_row_command("ui:use#i2"), ("ui:use", Some("i2")));
    assert_eq!(split_row_command("ui:use"), ("ui:use", None));

    // Accept on a focused row button raises the same command as its click. The command is a
    // plain value: the same moves give the same commands (a run records and replays them as it
    // does a click).
    for _ in 0..2 {
        let mut fresh = GameUiView::new(test_text().unwrap());
        frame(&mut fresh, &state, &[]);
        fresh.navigate(&[UiNav::Down, UiNav::Down, UiNav::Accept]);
        assert_eq!(frame(&mut fresh, &state, &[]).clicks, ["ui:use#i1"]);
    }
}

#[test]
fn unknown_list_field_is_atl_uir_0002() {
    let code = |text: &str| {
        Game::load(text, items(2))
            .err()
            .map(|e| e.code().to_string())
    };
    let unresolved = Some("ATL-UIR-0002".to_owned());
    // No such field, a field that is not a list, a row field the item type does not have, a
    // key field the item type does not have.
    let missing = menu("resource: \"Catalog\", field: \"things\"", KEYED);
    assert_eq!(code(&missing), unresolved);
    let scalar = menu("resource: \"Catalog\", field: \"size\"", KEYED);
    assert_eq!(code(&scalar), unresolved);
    let message = Game::load(&scalar, items(2)).err().unwrap().to_string();
    assert!(message.contains("not a list"), "{message}");
    let row = menu(BIND, KEYED).replace("field: \"count\"", "field: \"weight\"");
    assert_eq!(code(&row), unresolved);
    let key = menu(BIND, ", row_key: \"serial\"");
    assert_eq!(code(&key), unresolved);
    assert_eq!(code(&menu(BIND, KEYED)), None);
}

#[test]
fn list_document_errors_are_atl_uir_0001() {
    let code = |text: String| {
        parse_document("ui/menu.atl", &text)
            .err()
            .map(|e| (e.code().to_string(), e.to_string()))
    };
    let invalid = |text: String, at: &str| {
        let (code, message) = code(text).unwrap();
        assert_eq!(code, "ATL-UIR-0001", "{message}");
        assert!(message.contains(at), "{message} names {at}");
    };
    // A list needs a template and a binding.
    let no_template = menu(BIND, KEYED).replace("template:", "children:");
    invalid(no_template, "elements[0]");
    let no_bind = menu("", KEYED).replace("bind: {  },", "");
    invalid(no_bind, "elements[0].bind");
    // A binding in a row reads the row: no resource or entity.
    let sourced = menu(BIND, KEYED).replace(
        "bind: { field: \"name\" }",
        "bind: { resource: \"Catalog\", field: \"size\" }",
    );
    invalid(sourced, "elements[0].template.children[0].bind");
    // A binding outside a row names its source.
    let unsourced = menu("field: \"items\"", KEYED);
    invalid(unsourced, "elements[0].bind");
    // A row button raises an event (it carries the row), not an input action.
    let action = menu(BIND, KEYED).replace("event: \"use\"", "action: \"jump\"");
    invalid(action, "elements[0].template.children[2].action");
    // A row height is more than zero; only a list takes row fields.
    invalid(
        menu(BIND, ", row_height: 0").replace("row_height: 20, ", ""),
        "row_height",
    );
    let panel_row_key = "//! atlas ui 1\n{ name: \"m\", reference: [10, 10], elements: [\n\
        { kind: \"panel\", key: \"p\", row_key: \"id\" } ] }\n";
    invalid(panel_row_key.to_owned(), "elements[0].row_key");
    // A list in a row is refused.
    let nested = menu(BIND, KEYED).replace(
        "{ kind: \"label\", key: \"name\", width: 80, bind: { field: \"name\" } }",
        "{ kind: \"list\", key: \"inner\", bind: { field: \"name\" }, template: { kind: \"label\", key: \"x\" } }",
    );
    invalid(nested, "elements[0].template.children[0]");
}

/// A screen over the list: a panel across some of its rows with a label that shows
/// `Catalog.size`.
const CLOCK: &str = "//! atlas ui 1\n{ name: \"zclock\", reference: [320, 180], elements: [\n\
    { kind: \"panel\", key: \"box\", anchor: { left: 150, top: 40 }, width: 50, height: 24, children: [\n\
      { kind: \"label\", key: \"size\", format: \"T{}\", bind: { resource: \"Catalog\", field: \"size\" } } ] } ] }\n";

fn with_clock(menu: &str, n: usize) -> Game {
    Game::load_all(&[("ui/menu.atl", menu), ("ui/zclock.atl", CLOCK)], items(n)).unwrap()
}

#[test]
fn moved_window_redeclares_only_the_list() {
    let mut game = with_clock(&menu(BIND, KEYED), 100);
    let state = game.state();
    let mut view = GameUiView::new(test_text().unwrap());
    frame(&mut view, &state, &[]);
    let (x, y) = centre(&view, &["items"]);
    frame(&mut view, &state, &[PlatformEvent::MouseMove { x, y }]);
    let line = [PlatformEvent::Scroll { dx: 0.0, dy: -1.0 }];
    // The first lines fill the rows kept above the viewport, then every line moves the window.
    for _ in 0..3 {
        frame(&mut view, &state, &line);
    }
    for _ in 0..5 {
        let (first, end) = view.list_window("menu", &["items"]).unwrap();
        let out = frame(&mut view, &state, &line);
        assert_eq!(
            view.list_window("menu", &["items"]),
            Some((first + 2, end + 2)),
            "a line is two rows"
        );
        assert_eq!(out.declared, Vec::<usize>::new(), "no screen is built");
        assert_eq!(out.rows, 2, "only the rows that came in are built");
        assert!(!out.damage.is_empty());
    }
    let (_, end) = view.list_window("menu", &["items"]).unwrap();
    let last = format!("i{}", end - 1);
    assert!(view.text("menu", &["items", &last, "name"]).is_some());
    assert_eq!(view.text("menu", &["items", "i0", "name"]), None);
    // The row that came in is laid out and its button names it.
    assert_eq!(view.rect("menu", &["items", &last]).unwrap().h, 20);

    // A change of the other screen leaves the scrolled list as it is, rows and all.
    game.tick(7);
    let out = frame(&mut view, &game.state(), &[]);
    assert_eq!((out.declared, out.rows), (vec![1], 0));
    assert!(view.text("menu", &["items", &last, "name"]).is_some());
}

#[test]
fn a_list_scrolled_by_focus_shows_its_rows_while_another_screen_changes() {
    // A clock that ticks every frame: the window of the list follows the scroll all the same.
    let mut game = with_clock(&menu(BIND, KEYED), 100);
    let mut view = GameUiView::new(test_text().unwrap());
    frame(&mut view, &game.state(), &[]);
    for i in 1..=15 {
        game.tick(i);
        view.navigate(&[UiNav::Down]);
        frame(&mut view, &game.state(), &[]);
    }
    assert_eq!(
        view.focused(),
        Some(("menu".to_owned(), "items/i14/use".to_owned()))
    );
}

/// One step of a person over the list while the game runs.
#[derive(Clone, Debug)]
enum Step {
    Wheel(f64),
    Count(usize, i64),
    Rows(usize),
    Clock(i64),
    Down,
    Size(u32),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => (-12_i32..12).prop_map(|q| Step::Wheel(f64::from(q) / 4.0)),
        2 => (0_usize..40, 0_i64..999).prop_map(|(i, n)| Step::Count(i, n)),
        1 => (3_usize..40).prop_map(Step::Rows),
        2 => (0_i64..99).prop_map(Step::Clock),
        1 => Just(Step::Down),
        1 => (0_u32..3).prop_map(Step::Size),
    ]
}

/// Draws every pixel again: a window of another size and back.
fn repainted(view: &mut GameUiView, state: &UiState, size: (u32, u32)) -> Vec<u8> {
    for size in [(size.0 + 2, size.1 + 2), size] {
        assert_eq!(view.frame(state, size, &[]).error, None);
    }
    view.surface().data.clone()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// A list scrolled, changed, resized and covered by another screen draws byte for byte what
    /// a full repaint draws, in both base themes.
    #[test]
    fn scrolled_frames_equal_a_full_repaint(
        steps in prop::collection::vec(step(), 1..24),
        light in any::<bool>(),
    ) {
        let theme = if light { "], theme: { base: \"light\" } }" } else { "] }" };
        let document = menu(BIND, KEYED);
        let document = format!("{}{theme}\n", document.trim_end().strip_suffix("] }").unwrap());
        let mut game = with_clock(&document, 40);
        let mut size = SIZE;
        let mut view = GameUiView::new(test_text().unwrap());
        frame(&mut view, &game.state(), &[PlatformEvent::MouseMove { x: 60.0, y: 60.0 }]);
        for s in &steps {
            let mut events = Vec::new();
            match s {
                Step::Wheel(dy) => events.push(PlatformEvent::Scroll { dx: 0.0, dy: *dy }),
                Step::Count(i, n) => {
                    if let Some(item) = game.items().get_mut(*i) {
                        item.count = *n;
                    }
                }
                Step::Rows(n) => *game.items() = items(*n),
                Step::Clock(n) => game.tick(*n),
                Step::Down => view.navigate(&[UiNav::Down]),
                Step::Size(k) => size = (SIZE.0 + k * SIZE.0 / 4, SIZE.1 + k * SIZE.1 / 4),
            }
            game.sync();
            prop_assert_eq!(view.frame(&game.state(), size, &events).error, None);
        }
        // A quiet frame: a focus move that scrolled last has its rows declared now.
        let state = game.state();
        view.frame(&state, size, &[]);
        let drawn = view.surface().data.clone();
        prop_assert!(drawn == repainted(&mut view, &state, size));
    }
}

#[test]
fn two_lists_lay_their_rows_out_each_with_its_own_template() {
    let list = |key: &str, left: u32, width: u32| {
        format!(
            "{{ kind: \"list\", key: \"{key}\", anchor: {{ left: {left}, top: 10 }}, width: 120, height: 100,\n\
             row_height: 20, bind: {{ {BIND} }}{KEYED},\n\
             template: {{ kind: \"panel\", key: \"row\", direction: \"row\", gap: 4, children: [\n\
               {{ kind: \"label\", key: \"name\", width: {width}, bind: {{ field: \"name\" }} }} ] }} }}"
        )
    };
    let text = format!(
        "//! atlas ui 1\n{{ name: \"menu\", reference: [320, 180], elements: [\n{},\n{} ] }}\n",
        list("a", 10, 80),
        list("b", 150, 50)
    );
    let game = Game::load(&text, items(100)).unwrap();
    let mut view = GameUiView::new(test_text().unwrap());
    frame(&mut view, &game.state(), &[]);
    let width = |view: &GameUiView, list: &str, row: &str| {
        view.rect("menu", &[list, row, "name"]).map(|r| r.w)
    };
    assert_eq!(width(&view, "a", "i1"), Some(80));
    assert_eq!(width(&view, "b", "i1"), Some(50));
    // The rows that come in with a scroll of one of them too.
    let (x, y) = centre(&view, &["b"]);
    let wheel = PlatformEvent::Scroll { dx: 0.0, dy: -4.0 };
    frame(
        &mut view,
        &game.state(),
        &[PlatformEvent::MouseMove { x, y }, wheel],
    );
    assert_eq!(width(&view, "a", "i1"), Some(80));
    assert_eq!(width(&view, "b", "i9"), Some(50));
}
