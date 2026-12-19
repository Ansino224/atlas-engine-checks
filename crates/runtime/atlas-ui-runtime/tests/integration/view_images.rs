//! An image element that shows a view texture (`view:<name>`, SCP-6): the interface leaves its
//! rectangle transparent and says where it is, so the host shows the texture there; nothing is
//! painted again while the rectangle stays.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::sync::Arc;

use atlas_core::Resources;
use atlas_ecs::{Entity, World};
use atlas_platform::PlatformEvent;
use atlas_reflect::TypeRegistry;
use atlas_scene::UiScreen;
use atlas_ui::layout::PhysRect;
use atlas_ui_runtime::{
    parse_document, test_text, GameUiView, ShownView, UiModel, UiSources, UiState,
};

const DOC: &str = "//! atlas ui 1
{
  name: \"map\",
  reference: [100, 100],
  elements: [
    { kind: \"panel\", key: \"frame\", anchor: { right: 0, top: 0 }, width: 40, height: 40, padding: 5, color: \"#ff0000\",
      children: [
        { kind: \"image\", key: \"map\", image: \"view:map\", width: 30, height: 30 },
        { kind: \"panel\", key: \"mark\", anchor: { left: 10, top: 10 }, width: 4, height: 4, color: \"#00ff00\" },
      ] },
    { kind: \"scroll\", key: \"list\", anchor: { left: 0, bottom: 0 }, width: 30, height: 20,
      children: [
        { kind: \"image\", key: \"rear\", image: \"view:rear\", width: 50, height: 50 },
        { kind: \"image\", key: \"last\", image: \"view:map\", width: 30, height: 30 },
      ] },
  ],
}
";

struct Screen {
    world: World,
    entity: Entity,
    sources: UiSources,
    model: UiModel,
}

impl Screen {
    fn new() -> Self {
        let mut world = World::new();
        let entity = world
            .spawn((UiScreen {
                document: "ui/map.atl".to_owned(),
                visible: true,
            },))
            .unwrap();
        let sources = UiSources::new(Arc::new(TypeRegistry::new()));
        let document = parse_document("ui/map.atl", DOC).unwrap();
        let screens = vec![("ui/map.atl".to_owned(), document)];
        let model = UiModel::load(screens, &sources, &world).unwrap();
        Self {
            world,
            entity,
            sources,
            model,
        }
    }

    fn state(&mut self, visible: bool) -> UiState {
        self.world.get_mut::<UiScreen>(self.entity).unwrap().visible = visible;
        self.model
            .sync(&self.sources, &self.world, &Resources::default());
        self.model.state()
    }
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> PhysRect {
    PhysRect { x, y, w, h }
}

fn shown(name: &str, rect: PhysRect, clip: PhysRect) -> ShownView {
    ShownView {
        name: name.to_owned(),
        rect,
        clip,
    }
}

#[test]
fn a_view_image_leaves_its_place_transparent_and_says_where_it_is() {
    let mut screen = Screen::new();
    let state = screen.state(true);
    let mut view = GameUiView::new(test_text().unwrap());
    let out = view.frame(&state, (200, 200), &[]);
    assert_eq!(out.error, None);
    // Twice the reference size. The image past the end of the scroll does not show.
    let map = shown("map", rect(130, 10, 60, 60), rect(0, 0, 200, 200));
    let rear = shown("rear", rect(0, 160, 100, 100), rect(0, 160, 60, 40));
    assert_eq!(view.views(), [map.clone(), rear]);
    let surface = view.surface();
    let at = |x: usize, y: usize| {
        let i = y * surface.stride + x * 4;
        <[u8; 4]>::try_from(&surface.data[i..i + 4]).unwrap()
    };
    assert_eq!(at(125, 40), [255, 0, 0, 255], "the panel around it");
    assert_eq!(at(130, 10), [0, 0, 0, 0], "replaced, not blended");
    assert_eq!(at(189, 69), [0, 0, 0, 0]);
    assert_eq!(at(144, 24), [0, 255, 0, 255], "what is after it is on top");
    // The host draws the texture: a frame with the same rectangles paints nothing.
    let again = view.frame(&state, (200, 200), &[]);
    assert!(again.damage.is_empty(), "{:?}", again.damage);
    // Scrolled (a wheel line is 40 logical pixels, and the list is 20 too wide), the rectangles follow.
    let events = [
        PlatformEvent::MouseMove { x: 20.0, y: 180.0 },
        PlatformEvent::Scroll { dx: -1.0, dy: -1.0 },
    ];
    view.frame(&state, (200, 200), &events);
    let list = rect(0, 160, 60, 40);
    assert_eq!(
        view.views(),
        [
            map.clone(),
            shown("rear", rect(-40, 80, 100, 100), list),
            shown("map", rect(-40, 180, 60, 60), list),
        ]
    );
    // A hidden screen shows no view.
    view.frame(&screen.state(false), (200, 200), &[]);
    assert!(view.views().is_empty());
    assert!(GameUiView::new(test_text().unwrap()).views().is_empty());
}
