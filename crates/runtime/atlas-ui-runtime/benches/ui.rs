//! Game interface cost at 500 elements (target T-46, audit 2026-11-28 O5 to O7): five screens of
//! 100 elements (bound labels, bound bars and fixed labels). `sync_*` reads the bindings once
//! (a tick); `frame_*` draws a state at 640x360; `*_unchanged` changes nothing, `*_one_change`
//! changes the one value the labels of the first screen show. Run with
//! `cargo bench -p atlas-ui-runtime --bench ui`.
//!
//! The game UI frame budget (GUI1-0, ui-and-hud section 12, targets T-97 to T-101): `hud_300_*`
//! is one tick's sync plus one frame of a 300-element HUD at 1280x720 drawn with the default
//! font (20 anchored panels of 14 children), `hud_300_unchanged` with nothing changed and
//! `hud_300_all_changed` with every bound value changed. `focus_move` (GUI1-2) is one focus
//! move and the frame that draws it, in a 1280x720 menu of 10 rows of 10 buttons with the
//! default font, moving right and left in turn. `list_10000_scroll` (GUI1-3) is one wheel line
//! over a list of 10 000 rows (20 rows of 30 show, at 1280x720 with the default font) and the
//! frame that draws it, down and up in turn; `list_10000_sync` is one tick's sync of that list
//! with nothing changed. `world_panels_4` joins when its slice lands; until then `main` prints
//! it as not built.

use std::fmt::Write as _;
use std::sync::Arc;

use atlas_core::Resources;
use atlas_ecs::{Entity, World};
use atlas_platform::PlatformEvent;
use atlas_reflect::{reflect, TypeRegistry};
use atlas_ui_runtime::{
    default_text, parse_document, test_text, GameUiView, UiModel, UiNav, UiSources,
};

/// Screens of the bench.
const SCREENS: usize = 5; // fixed: 5 screens of 100 elements, the 500 of the measurement
/// Elements per screen: a panel and its 99 children.
const CHILDREN: usize = 99; // fixed: with the panel, 100 elements per screen
/// HUD panels: a grid of 5 columns and 4 rows.
const HUD_PANELS: usize = 20; // fixed: with 14 children each, the 300 elements of GUI1-0
/// Children per HUD panel.
const HUD_CHILDREN: usize = 14; // fixed: 20 panels + 280 children = 300 elements
/// The HUD window, a common game resolution.
const HUD_SIZE: (u32, u32) = (1280, 720); // fixed: the reference size of the HUD document
/// The cases of GUI1-0 whose feature is not built yet, with the slice that adds it.
const NOT_BUILT: [(&str, &str); 1] = [
    // fixed: the GUI1-0 case list; a case leaves this table when its slice lands
    ("world_panels_4", "world panels (ui-and-hud section 5)"),
];
/// Rows of the list case.
const LIST_ROWS: usize = 10_000; // fixed: the 10 000 rows of GUI1-0

fn main() {
    for (case, slice) in NOT_BUILT {
        println!("{case}: not built (waits for {slice})");
    }
    if std::env::args().any(|a| a == "--split") {
        return split();
    }
    divan::main();
}

fn split() {
    let var = |name: &str| -> usize { std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(0) };
    for _ in 0..var("TG_BUSY") {
        std::thread::spawn(|| { let mut x = 1u64; loop { x = std::hint::black_box(x.wrapping_mul(31).wrapping_add(7)); } });
    }
    if var("TG_SHORT") > 0 {
        let Some((mut game, mut view, meter)) = hud() else { return };
        let mut v = [Vec::new(), Vec::new()];
        for _ in 0..1000 {
            let t = std::time::Instant::now();
            game.change_all(meter);
            game.sync();
            view.frame(&game.model.state(), HUD_SIZE, &[]);
            v[0].push(t.elapsed().as_nanos() as u64 / 1000);
            if let Ok(mut s) = atlas_ui_host::SPLIT.lock() {
                v[1].extend(s.iter().filter(|l| l.0 == "software paint").map(|l| l.1 / 1000));
                s.clear();
            }
        }
        for (name, v) in ["whole", "paint"].iter().zip(&mut v) {
            v.sort_unstable();
            let n = v.len();
            println!("SPLIT {name} us: fastest {} median {} p99 {}", v[0], v[n / 2], v[n * 99 / 100]);
        }
        return;
    }
    for profiled in [false, true] {
        let Some((mut game, mut view, meter)) = hud() else { return };
        atlas_ui_host::PROFILED.store(profiled, std::sync::atomic::Ordering::Relaxed);
        let mut frames: Vec<Vec<(&'static str, u64)>> = Vec::new();
        for _ in 0..300 {
            let t = std::time::Instant::now();
            game.change_all(meter);
            game.sync();
            let sync = t.elapsed().as_nanos() as u64;
            if let Ok(mut s) = atlas_ui_host::SPLIT.lock() { s.clear(); }
            view.frame(&game.model.state(), HUD_SIZE, &[]);
            let all = t.elapsed().as_nanos() as u64;
            let mut row = vec![("whole", all), ("sync", sync)];
            if let Ok(s) = atlas_ui_host::SPLIT.lock() { row.extend(s.iter().copied()); }
            frames.push(row);
        }
        println!("SPLIT profiled {profiled}");
        for k in 0..frames[10].len() {
            let mut v: Vec<u64> = frames.iter().filter_map(|f| f.get(k).map(|c| c.1)).collect();
            v.sort_unstable();
            println!("SPLIT {:24} fastest {:9} median {:9}", frames[10][k].0, v[0], v[v.len() / 2]);
        }
    }
}

/// The values the labels show, a resource.
#[derive(Clone, Debug, Default, PartialEq)]
struct Hud {
    first: i64,
    rest: i64,
}
reflect!(Hud {
    first: i64,
    rest: i64
});

/// The fill of the bars, a component.
#[derive(Clone, Debug, Default, PartialEq)]
struct Meter {
    current: f64,
    max: f64,
}
reflect!(Meter {
    current: f64,
    max: f64
});

/// The document of screen `s`: its labels show `Hud.first` on the first screen and
/// `Hud.rest` on the others.
fn document(s: usize) -> String {
    let field = if s == 0 { "first" } else { "rest" };
    let mut text = format!(
        "//! atlas ui 1\n{{ name: \"s{s}\", reference: [640, 360], elements: [\n\
         {{ kind: \"panel\", key: \"p\", anchor: {{ left: 0, top: 0 }}, width: 600, gap: 1, children: [\n"
    );
    for c in 0..CHILDREN {
        let line = match c % 3 {
            0 => format!(
                "{{ kind: \"label\", key: \"c{c}\", format: \"V {{}}\", \
                 bind: {{ resource: \"Hud\", field: \"{field}\" }} }},\n"
            ),
            1 => format!(
                "{{ kind: \"bar\", key: \"c{c}\", width: 40, height: 2, \
                 bind: {{ entity: \"ent_m\", component: \"Meter\", field: \"current\", max: \"max\" }} }},\n"
            ),
            _ => format!("{{ kind: \"label\", key: \"c{c}\", text: \"fixed {c}\" }},\n"),
        };
        text.push_str(&line);
    }
    let _ = write!(text, "] }}\n] }}\n");
    text
}

struct Game {
    world: World,
    resources: Resources,
    sources: UiSources,
    model: UiModel,
}

fn game() -> Option<Game> {
    let mut world = World::new();
    let meter = world
        .spawn((Meter {
            current: 30.0,
            max: 100.0,
        },))
        .ok()?;
    let mut resources = Resources::default();
    resources.insert(Hud { first: 1, rest: 2 });
    let mut types = TypeRegistry::new();
    types.register_component::<Meter>().ok()?;
    let mut sources = UiSources::new(Arc::new(types));
    sources.resource::<Hud>().ok()?;
    sources.entity("ent_m", meter);
    let screens = (0..SCREENS)
        .map(|s| {
            let path = format!("ui/s{s}.atl");
            let doc = parse_document(&path, &document(s))?;
            Ok((path, doc))
        })
        .collect::<atlas_core::Result<Vec<_>>>();
    let screens = match screens {
        Ok(s) => s,
        Err(error) => {
            eprintln!("the bench documents do not load: {error}");
            return None;
        }
    };
    let mut model = UiModel::load(screens, &sources, &world).ok()?;
    model.sync(&sources, &world, &resources);
    Some(Game {
        world,
        resources,
        sources,
        model,
    })
}

impl Game {
    fn sync(&mut self) -> bool {
        self.model.sync(&self.sources, &self.world, &self.resources)
    }

    fn bump(&mut self) {
        if let Some(hud) = self.resources.get_mut::<Hud>() {
            hud.first += 1;
        }
    }
}

fn view(game: &Game) -> Option<GameUiView> {
    let mut view = GameUiView::new(test_text().ok()?);
    let first = view.frame(&game.model.state(), (640, 360), &[]);
    first.error.is_none().then_some(view)
}

#[divan::bench(sample_count = 20, sample_size = 10)]
fn sync_unchanged(bencher: divan::Bencher<'_, '_>) {
    let Some(mut game) = game() else { return };
    bencher.bench_local(|| game.sync());
}

#[divan::bench(sample_count = 20, sample_size = 10)]
fn sync_one_change(bencher: divan::Bencher<'_, '_>) {
    let Some(mut game) = game() else { return };
    bencher.bench_local(|| {
        game.bump();
        game.sync()
    });
}

#[divan::bench(sample_count = 20, sample_size = 10)]
fn frame_unchanged(bencher: divan::Bencher<'_, '_>) {
    let Some(game) = game() else { return };
    let Some(mut view) = view(&game) else { return };
    bencher.bench_local(|| view.frame(&game.model.state(), (640, 360), &[]));
}

#[divan::bench(sample_count = 20, sample_size = 1)]
fn frame_one_change(bencher: divan::Bencher<'_, '_>) {
    let Some(mut game) = game() else { return };
    let Some(mut view) = view(&game) else { return };
    bencher.bench_local(|| {
        game.bump();
        game.sync();
        view.frame(&game.model.state(), (640, 360), &[])
    });
}

/// The 300-element HUD: 20 panels anchored in a 5 by 4 grid, each with 14 children (bound
/// labels showing `Hud.first`, bound bars showing `Meter.current`, fixed labels).
fn hud_document() -> String {
    let mut text =
        String::from("//! atlas ui 1\n{ name: \"hud\", reference: [1280, 720], elements: [\n");
    for p in 0..HUD_PANELS {
        let (x, y) = ((p % 5) * 256, (p / 5) * 180);
        let _ = writeln!(
            text,
            "{{ kind: \"panel\", key: \"p{p}\", anchor: {{ left: {x}, top: {y} }}, width: 240, \
             gap: 1, padding: 2, children: ["
        );
        for c in 0..HUD_CHILDREN {
            let line = match c % 3 {
                0 => format!(
                    "{{ kind: \"label\", key: \"c{c}\", format: \"V {{}}\", \
                     bind: {{ resource: \"Hud\", field: \"first\" }} }},\n"
                ),
                1 => format!(
                    "{{ kind: \"bar\", key: \"c{c}\", width: 200, height: 6, \
                     bind: {{ entity: \"ent_m\", component: \"Meter\", field: \"current\", max: \"max\" }} }},\n"
                ),
                _ => format!("{{ kind: \"label\", key: \"c{c}\", text: \"fixed {c}\" }},\n"),
            };
            text.push_str(&line);
        }
        text.push_str("] },\n");
    }
    text.push_str("] }\n");
    text
}

/// A game showing the HUD, and a view that drew its first frame with the default font.
fn hud() -> Option<(Game, GameUiView, Entity)> {
    let mut world = World::new();
    let meter = world
        .spawn((Meter {
            current: 30.0,
            max: 100.0,
        },))
        .ok()?;
    let mut resources = Resources::default();
    resources.insert(Hud { first: 1, rest: 2 });
    let mut types = TypeRegistry::new();
    types.register_component::<Meter>().ok()?;
    let mut sources = UiSources::new(Arc::new(types));
    sources.resource::<Hud>().ok()?;
    sources.entity("ent_m", meter);
    let doc = match parse_document("ui/hud.atl", &hud_document()) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("the HUD document does not load: {error}");
            return None;
        }
    };
    let mut model = UiModel::load(vec![("ui/hud.atl".to_owned(), doc)], &sources, &world).ok()?;
    model.sync(&sources, &world, &resources);
    let mut view = GameUiView::new(default_text().ok()?);
    let first = view.frame(&model.state(), HUD_SIZE, &[]);
    if let Some(error) = first.error {
        eprintln!("the HUD does not draw: {error}");
        return None;
    }
    let game = Game {
        world,
        resources,
        sources,
        model,
    };
    Some((game, view, meter))
}

impl Game {
    /// Changes every bound value of the HUD: the labels' resource field and the bars' fill.
    fn change_all(&mut self, meter: Entity) {
        self.bump();
        if let Some(meter) = self.world.get_mut::<Meter>(meter) {
            meter.current = (meter.current + 1.0) % meter.max;
        }
    }
}

#[divan::bench(sample_count = 20, sample_size = 10)]
fn hud_300_unchanged(bencher: divan::Bencher<'_, '_>) {
    let Some((mut game, mut view, _)) = hud() else {
        return;
    };
    bencher.bench_local(|| {
        game.sync();
        view.frame(&game.model.state(), HUD_SIZE, &[])
    });
}

#[divan::bench(sample_count = 20, sample_size = 1)]
fn hud_300_all_changed(bencher: divan::Bencher<'_, '_>) {
    let Some((mut game, mut view, meter)) = hud() else {
        return;
    };
    bencher.bench_local(|| {
        game.change_all(meter);
        game.sync();
        view.frame(&game.model.state(), HUD_SIZE, &[])
    });
}

/// Rows and columns of the focus menu.
const MENU_SIDE: usize = 10; // fixed: 100 buttons, a large game menu

/// A 1280x720 menu of 10 rows of 10 buttons.
fn menu_document() -> String {
    let mut text =
        String::from("//! atlas ui 1\n{ name: \"menu\", reference: [1280, 720], elements: [\n");
    for r in 0..MENU_SIDE {
        let _ = writeln!(
            text,
            "{{ kind: \"panel\", key: \"r{r}\", direction: \"row\", gap: 8, children: ["
        );
        for c in 0..MENU_SIDE {
            let _ = writeln!(
                text,
                "{{ kind: \"button\", key: \"b{c}\", text: \"Item {r}.{c}\", width: 110, height: 40, event: \"b{r}{c}\" }},"
            );
        }
        text.push_str("] },\n");
    }
    text.push_str("] }\n");
    text
}

#[divan::bench(sample_count = 20, sample_size = 10)]
fn focus_move(bencher: divan::Bencher<'_, '_>) {
    let doc = match parse_document("ui/menu.atl", &menu_document()) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("the menu document does not load: {error}");
            return;
        }
    };
    let sources = UiSources::new(Arc::new(TypeRegistry::new()));
    let Ok(model) = UiModel::load(
        vec![("ui/menu.atl".to_owned(), doc)],
        &sources,
        &World::new(),
    ) else {
        return;
    };
    let state = model.state();
    let Some(text) = default_text().ok() else {
        return;
    };
    let mut view = GameUiView::new(text);
    // The first move focuses the first button; the measured moves go right and back.
    view.navigate(&[UiNav::Down]);
    if view.frame(&state, HUD_SIZE, &[]).error.is_some() || view.focused().is_none() {
        eprintln!("the menu does not take focus");
        return;
    }
    let mut right = true;
    bencher.bench_local(|| {
        view.navigate(&[if right { UiNav::Right } else { UiNav::Left }]);
        right = !right;
        view.frame(&state, HUD_SIZE, &[])
    });
}

/// One item of the list case.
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

/// The items of the list case, a resource.
#[derive(Clone, Debug, Default, PartialEq)]
struct Catalog {
    items: Vec<Item>,
}
reflect!(Catalog { items: Vec<Item> });

/// A 1280x720 screen with one list of rows 30 high in a viewport 600 high: a name, a count and
/// a button per row.
const LIST_DOCUMENT: &str = "//! atlas ui 1
{ name: \"catalog\", reference: [1280, 720], elements: [
    { kind: \"list\", key: \"items\", anchor: { left: 40, top: 40 }, width: 600, height: 600,
      row_height: 30, row_key: \"id\", bind: { resource: \"Catalog\", field: \"items\" },
      template: { kind: \"panel\", key: \"row\", direction: \"row\", gap: 8, children: [
        { kind: \"label\", key: \"name\", width: 300, bind: { field: \"name\" } },
        { kind: \"label\", key: \"count\", width: 100, format: \"x{}\", bind: { field: \"count\" } },
        { kind: \"button\", key: \"use\", text: \"Use\", width: 80, height: 26, event: \"use\" } ] } } ] }
"; // fixed: the bench screen

/// A game showing the list of 10 000 rows, synced once.
fn catalog() -> Option<Game> {
    let world = World::new();
    let mut resources = Resources::default();
    let items = (0..LIST_ROWS)
        .map(|i| Item {
            id: format!("i{i}"),
            name: format!("Item {i}"),
            count: i64::try_from(i).unwrap_or(0),
        })
        .collect();
    resources.insert(Catalog { items });
    let mut types = TypeRegistry::new();
    types.register::<Item>().ok()?;
    let mut sources = UiSources::new(Arc::new(types));
    sources.resource::<Catalog>().ok()?;
    let doc = match parse_document("ui/catalog.atl", LIST_DOCUMENT) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("the list document does not load: {error}");
            return None;
        }
    };
    let screens = vec![("ui/catalog.atl".to_owned(), doc)];
    let mut model = UiModel::load(screens, &sources, &world).ok()?;
    model.sync(&sources, &world, &resources);
    Some(Game {
        world,
        resources,
        sources,
        model,
    })
}

#[divan::bench(sample_count = 20, sample_size = 10)]
fn list_10000_scroll(bencher: divan::Bencher<'_, '_>) {
    let Some(game) = catalog() else { return };
    let state = game.model.state();
    let Some(text) = default_text().ok() else {
        return;
    };
    let mut view = GameUiView::new(text);
    // The pointer rests over the list; the measured frames scroll it down and up a line.
    let over = [PlatformEvent::MouseMove { x: 100.0, y: 100.0 }];
    if view.frame(&state, HUD_SIZE, &over).error.is_some() {
        eprintln!("the list does not draw");
        return;
    }
    let mut down = true;
    bencher.bench_local(|| {
        let dy = if down { -1.0 } else { 1.0 };
        down = !down;
        view.frame(&state, HUD_SIZE, &[PlatformEvent::Scroll { dx: 0.0, dy }])
    });
}

#[divan::bench(sample_count = 20, sample_size = 10)]
fn list_10000_sync(bencher: divan::Bencher<'_, '_>) {
    let Some(mut game) = catalog() else { return };
    bencher.bench_local(|| game.sync());
}
