//! A screen is shown whole in the frame that first shows it: the window's presenter keeps the
//! interface picture in a texture and uploads only the damage of each frame, so every pixel a
//! frame changes must lie in its damage. These tests keep that texture's copy on the CPU (the
//! picture of the first frame, then each frame's damage copied in) and compare it with the
//! picture the view drew, frame by frame, for the menus of a game: a HUD from the start, a modal
//! menu shown over it, a second modal beside it, hidden again, and pointer moves over buttons.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::sync::Arc;

use atlas_core::Resources;
use atlas_ecs::World;
use atlas_platform::PlatformEvent;
use atlas_reflect::{reflect, TypeRegistry};
use atlas_ui_runtime::{parse_document, test_text, GameUiView, PhysRect, UiModel, UiSources};

/// The value the HUD's bar shows.
#[derive(Clone, Debug, Default, PartialEq)]
struct Gauge {
    level: f64,
}
reflect!(Gauge { level: f64 });

const HUD: &str = r##"//! atlas ui 1
{
  name: "hud",
  reference: [640, 360],
  safe_area: { left: 16, top: 12, right: 16, bottom: 12 },
  theme: { base: "dark", colors: { accent: "#40c0e0" } },
  elements: [
    { kind: "panel", key: "status", anchor: { left: 0, top: 0 }, width: 180, height: 52,
      direction: "column", gap: 6, padding: 8, children: [
        { kind: "label", key: "title", text: "Height" },
        { kind: "bar", key: "level", width: 164, height: 8, bind: { resource: "Gauge", field: "level", max: 3 } },
    ] },
    { kind: "label", key: "hint", text: "P / Start: pause", anchor: { right: 0, bottom: 0 } },
  ],
}"##;

const MENU: &str = r##"//! atlas ui 1
{
  name: "menu",
  reference: [640, 360],
  safe_area: { left: 16, top: 12, right: 16, bottom: 12 },
  theme: { base: "dark", colors: { accent: "#40c0e0" } },
  modal: true,
  first_focus: "box/resume",
  elements: [
    { kind: "panel", key: "box", anchor: { left: 224, top: 64 }, width: 160, height: 200,
      direction: "column", gap: 8, padding: 12, children: [
        { kind: "label", key: "title", text: "Paused" },
        { kind: "button", key: "resume", text: "Resume", width: 136, height: 28, event: "resume" },
        { kind: "button", key: "save", text: "Save", width: 136, height: 28, event: "save" },
        { kind: "button", key: "load", text: "Load", width: 136, height: 28, event: "load" },
        { kind: "button", key: "options", text: "Options", width: 136, height: 28, event: "options" },
    ] },
  ],
}"##;

const OPTIONS: &str = r##"//! atlas ui 1
{
  name: "options",
  reference: [640, 360],
  safe_area: { left: 16, top: 12, right: 16, bottom: 12 },
  theme: { base: "dark", colors: { accent: "#40c0e0" } },
  modal: true,
  first_focus: "box/quieter",
  elements: [
    { kind: "panel", key: "box", anchor: { left: 400, top: 64 }, width: 160, height: 164,
      direction: "column", gap: 8, padding: 12, children: [
        { kind: "label", key: "title", text: "Volume" },
        { kind: "button", key: "quieter", text: "Quieter", width: 136, height: 28, event: "quieter" },
        { kind: "button", key: "louder", text: "Louder", width: 136, height: 28, event: "louder" },
        { kind: "button", key: "back", text: "Back", width: 136, height: 28, event: "back" },
    ] },
  ],
}"##;

/// The copy of the presenter's texture: the whole picture at first, then each frame's damage.
struct Texture {
    size: (u32, u32),
    data: Vec<u8>,
}

impl Texture {
    fn new() -> Self {
        Self {
            size: (0, 0),
            data: Vec::new(),
        }
    }

    /// Takes a frame as the presenter does: a picture of another size is uploaded whole, else
    /// only the rectangles of `damage` are copied.
    fn upload(&mut self, view: &GameUiView, damage: &[PhysRect]) {
        let image = view.surface();
        if self.size != (image.width, image.height) {
            self.size = (image.width, image.height);
            self.data.clone_from(&image.data);
            return;
        }
        for r in damage {
            let x0 = usize::try_from(r.x.max(0)).unwrap();
            let y0 = usize::try_from(r.y.max(0)).unwrap();
            let x1 =
                usize::try_from((r.x + r.w).clamp(0, i32::try_from(image.width).unwrap())).unwrap();
            let y1 = usize::try_from((r.y + r.h).clamp(0, i32::try_from(image.height).unwrap()))
                .unwrap();
            for y in y0..y1 {
                for x in x0..x1.max(x0) {
                    let at = y * image.stride + x * 4;
                    self.data[at..at + 4].copy_from_slice(&image.data[at..at + 4]);
                }
            }
        }
    }

    /// The pixels where the texture and the view's picture differ.
    fn stale(&self, view: &GameUiView) -> usize {
        let image = view.surface();
        self.data
            .chunks(4)
            .zip(image.data.chunks(4))
            .filter(|(a, b)| a != b)
            .count()
    }
}

struct Game {
    world: World,
    resources: Resources,
    sources: UiSources,
    model: UiModel,
}

impl Game {
    fn new() -> Self {
        let world = World::new();
        let mut resources = Resources::default();
        resources.insert(Gauge { level: 1.0 });
        let mut sources = UiSources::new(Arc::new(TypeRegistry::new()));
        sources.resource::<Gauge>().unwrap();
        let screens = [
            ("ui/hud.atl", HUD),
            ("ui/menu.atl", MENU),
            ("ui/options.atl", OPTIONS),
        ]
        .iter()
        .map(|(path, text)| ((*path).to_owned(), parse_document(path, text).unwrap()))
        .collect();
        let mut model = UiModel::load(screens, &sources, &world).unwrap();
        model.set_visible("menu", false);
        model.set_visible("options", false);
        model.sync(&sources, &world, &resources);
        Self {
            world,
            resources,
            sources,
            model,
        }
    }

    fn level(&mut self, level: f64) {
        self.resources.insert(Gauge { level });
        self.model.sync(&self.sources, &self.world, &self.resources);
    }
}

fn moved(x: f64, y: f64) -> PlatformEvent {
    PlatformEvent::MouseMove { x, y }
}

/// One frame of `game` at `size` with `events`; the texture takes it, and no pixel is stale.
fn frame(
    view: &mut GameUiView,
    texture: &mut Texture,
    game: &Game,
    size: (u32, u32),
    events: &[PlatformEvent],
    what: &str,
) {
    let out = view.frame(&game.model.state(), size, events);
    assert_eq!(out.error, None, "{what}: the frame is built");
    texture.upload(view, &out.damage);
    let stale = texture.stale(view);
    assert_eq!(
        stale, 0,
        "{what}: {stale} pixels changed outside the damage of the frame that changed them"
    );
}

/// The menus of a game, frame by frame, at `size`.
fn menus_at(size: (u32, u32)) {
    let mut game = Game::new();
    let mut view = GameUiView::new(test_text().unwrap());
    let mut texture = Texture::new();
    let (w, h) = (f64::from(size.0), f64::from(size.1));
    let at = |x: f64, y: f64| moved(x * w / 640.0, y * h / 360.0);
    frame(&mut view, &mut texture, &game, size, &[], "the HUD");
    frame(&mut view, &mut texture, &game, size, &[], "the HUD again");
    game.level(2.0);
    frame(&mut view, &mut texture, &game, size, &[], "the bar moved");
    assert!(game.model.set_visible("menu", true));
    frame(&mut view, &mut texture, &game, size, &[], "the menu shows");
    frame(
        &mut view,
        &mut texture,
        &game,
        size,
        &[at(300.0, 110.0)],
        "over Resume",
    );
    frame(
        &mut view,
        &mut texture,
        &game,
        size,
        &[at(300.0, 150.0)],
        "over Save",
    );
    assert!(game.model.set_visible("options", true));
    frame(
        &mut view,
        &mut texture,
        &game,
        size,
        &[at(470.0, 110.0)],
        "the options show",
    );
    assert!(game.model.set_visible("options", false));
    frame(
        &mut view,
        &mut texture,
        &game,
        size,
        &[],
        "the options close",
    );
    assert!(game.model.set_visible("menu", false));
    frame(&mut view, &mut texture, &game, size, &[], "the menu closes");
    assert!(game.model.set_visible("menu", true));
    frame(
        &mut view,
        &mut texture,
        &game,
        size,
        &[at(300.0, 110.0)],
        "the menu again, under the pointer",
    );
}

/// The picture a fresh view draws of `game` at `size`.
fn fresh(game: &Game, size: (u32, u32)) -> Vec<u8> {
    let mut view = GameUiView::new(test_text().unwrap());
    let out = view.frame(&game.model.state(), size, &[]);
    assert_eq!(out.error, None);
    view.surface().data.clone()
}

/// A window resized while a menu shows (dragged, maximised, moved to a screen of another scale)
/// draws the same picture as a view that started at the new size.
#[test]
fn a_resized_window_draws_the_whole_menu() {
    let mut game = Game::new();
    let mut view = GameUiView::new(test_text().unwrap());
    let mut texture = Texture::new();
    frame(&mut view, &mut texture, &game, (640, 360), &[], "the HUD");
    assert!(game.model.set_visible("menu", true));
    for size in [
        (640, 360),
        (1280, 720),
        (1000, 700),
        (1280, 720),
        (641, 361),
    ] {
        frame(&mut view, &mut texture, &game, size, &[], "resized");
        assert!(
            view.surface().data == fresh(&game, size),
            "at {size:?} the picture is the one a fresh view draws"
        );
    }
}

/// A window whose size gives a scale a 32-bit float cannot hold keeps the whole HUD in every
/// frame, not only the part that changed (owner, 2026-12-11: the height HUD showed only while
/// it changed, and only the bar).
#[test]
fn the_whole_hud_shows_in_every_frame_at_any_window_size() {
    let mut game = Game::new();
    let mut level = 1.0;
    for size in [(1366, 705), (1920, 1009), (1100, 700)] {
        let mut view = GameUiView::new(test_text().unwrap());
        let mut texture = Texture::new();
        frame(&mut view, &mut texture, &game, size, &[], "the HUD");
        frame(&mut view, &mut texture, &game, size, &[], "the HUD again");
        assert!(
            view.surface().data == fresh(&game, size),
            "at {size:?} an idle frame shows the whole HUD"
        );
        level += 0.5;
        game.level(level);
        frame(&mut view, &mut texture, &game, size, &[], "the bar moved");
        assert!(
            view.surface().data == fresh(&game, size),
            "at {size:?} the frame that moves the bar shows the whole HUD"
        );
    }
}

#[test]
fn every_frame_of_the_menus_is_shown_whole_at_the_reference_size() {
    menus_at((640, 360));
}

#[test]
fn every_frame_of_the_menus_is_shown_whole_when_scaled() {
    menus_at((1280, 720));
    menus_at((1000, 700));
}
