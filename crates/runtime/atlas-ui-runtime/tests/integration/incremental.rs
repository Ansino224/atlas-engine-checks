//! The game interface does work in proportion to what changed (audit 2026-11-28 O5 to O7): a
//! state that did not change is shared, not compared or copied; one bound value re-declares only
//! its screen; bindings that did not change write no text. Property tests check that the
//! incremental paths draw what a fresh view draws.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::sync::Arc;

use atlas_core::Resources;
use atlas_ecs::{Entity, World};
use atlas_reflect::{reflect, TypeRegistry};
use atlas_ui_runtime::{
    parse_document, test_text, BoundValue, GameUiView, UiModel, UiSources, UiState,
};
use proptest::prelude::*;

/// The values the labels show.
#[derive(Clone, Debug, Default, PartialEq)]
struct Hud {
    first: i64,
    rest: i64,
}
reflect!(Hud {
    first: i64,
    rest: i64
});

/// The fill of a bar.
#[derive(Clone, Debug, Default, PartialEq)]
struct Meter {
    current: f64,
    max: f64,
}
reflect!(Meter {
    current: f64,
    max: f64
});

/// Screen `a` shows `Hud.first` and the meter; screen `b` shows `Hud.rest`.
const A: &str = r#"//! atlas ui 1
{
  name: "a",
  reference: [320, 180],
  elements: [
    { kind: "panel", key: "top", anchor: { left: 0, top: 0 }, width: 140, height: 40, children: [
      { kind: "label", key: "first", format: "A {}", bind: { resource: "Hud", field: "first" } },
      { kind: "bar", key: "meter", width: 100, height: 8,
        bind: { entity: "ent_m", component: "Meter", field: "current", max: "max" } },
    ] },
  ],
}"#;

const B: &str = r#"//! atlas ui 1
{
  name: "b",
  reference: [320, 180],
  elements: [
    { kind: "label", key: "rest", format: "B {}", anchor: { right: 0, bottom: 0 }, width: 80, height: 20,
      bind: { resource: "Hud", field: "rest" } },
  ],
}"#;

const SIZE: (u32, u32) = (320, 180);

struct Game {
    world: World,
    resources: Resources,
    sources: UiSources,
    meter: Entity,
}

impl Game {
    fn new() -> Self {
        let mut world = World::new();
        let meter = world
            .spawn((Meter {
                current: 50.0,
                max: 100.0,
            },))
            .unwrap();
        let mut resources = Resources::default();
        resources.insert(Hud { first: 1, rest: 2 });
        let mut types = TypeRegistry::new();
        types.register_component::<Meter>().unwrap();
        let mut sources = UiSources::new(Arc::new(types));
        sources.resource::<Hud>().unwrap();
        sources.entity("ent_m", meter);
        Self {
            world,
            resources,
            sources,
            meter,
        }
    }

    fn model(&self) -> UiModel {
        let screens = [("ui/a.atl", A), ("ui/b.atl", B)]
            .iter()
            .map(|(path, text)| ((*path).to_owned(), parse_document(path, text).unwrap()))
            .collect();
        UiModel::load(screens, &self.sources, &self.world).unwrap()
    }

    fn sync(&self, model: &mut UiModel) -> bool {
        model.sync(&self.sources, &self.world, &self.resources)
    }

    fn set(&mut self, first: i64, rest: i64, meter: f64) {
        self.resources.insert(Hud { first, rest });
        self.world.get_mut::<Meter>(self.meter).unwrap().current = meter;
    }
}

fn view() -> GameUiView {
    GameUiView::new(test_text().unwrap())
}

fn draw(view: &mut GameUiView, state: &UiState) -> Vec<usize> {
    let out = view.frame(state, SIZE, &[]);
    assert_eq!(out.error, None, "the frame is built");
    out.declared
}

#[test]
fn unchanged_state_is_not_compared_or_cloned() {
    let game = Game::new();
    let mut model = game.model();
    assert!(game.sync(&mut model));
    let first = model.state();
    // Two reads of one version share their storage.
    assert!(first.shares(&model.state()));
    // A tick that changed nothing keeps the very same storage.
    assert!(!game.sync(&mut model));
    assert!(model.state().shares(&first));
    let mut view = view();
    assert_eq!(
        draw(&mut view, &first),
        [0, 1],
        "the first frame declares both screens"
    );
    // The same state again: nothing is declared.
    assert!(draw(&mut view, &model.state()).is_empty());
    assert!(draw(&mut view, &first).is_empty());
    // Another model's state with equal content is a different state.
    let mut other = game.model();
    game.sync(&mut other);
    assert!(!other.state().shares(&first));
    assert_eq!(
        other.state().value("a", &["top", "first"]),
        first.value("a", &["top", "first"])
    );
}

#[test]
fn one_binding_change_redeclares_only_its_screen() {
    let mut game = Game::new();
    let mut model = game.model();
    game.sync(&mut model);
    let mut view = view();
    draw(&mut view, &model.state());
    game.set(7, 2, 50.0);
    assert!(game.sync(&mut model));
    assert_eq!(draw(&mut view, &model.state()), [0]);
    assert_eq!(view.text("a", &["top", "first"]).as_deref(), Some("A 7"));
    assert_eq!(view.text("b", &["rest"]).as_deref(), Some("B 2"));
    game.set(7, 9, 50.0);
    game.sync(&mut model);
    assert_eq!(draw(&mut view, &model.state()), [1]);
    assert_eq!(view.text("b", &["rest"]).as_deref(), Some("B 9"));
    // A bar's fill follows its value within its own screen.
    game.set(7, 9, 25.0);
    game.sync(&mut model);
    assert_eq!(draw(&mut view, &model.state()), [0]);
    assert_eq!(view.rect("a", &["top", "meter", "fill"]).unwrap().w, 25);
    // Hiding a screen declares no screen; showing it again declares it alone.
    assert!(model.set_visible("b", false));
    assert!(draw(&mut view, &model.state()).is_empty());
    assert_eq!(view.text("b", &["rest"]), None);
    assert!(model.set_visible("b", true));
    assert_eq!(draw(&mut view, &model.state()), [1]);
    assert_eq!(view.text("b", &["rest"]).as_deref(), Some("B 9"));
    assert_eq!(
        view.rect("b", &["rest"]).unwrap().w,
        80,
        "a shown screen is laid out again"
    );
}

#[test]
fn unchanged_bindings_allocate_nothing() {
    let mut game = Game::new();
    let mut model = game.model();
    game.sync(&mut model);
    let writes = model.text_writes();
    assert_eq!(writes, 2, "the first tick writes the two label texts");
    let text = |m: &UiModel| match m.state().value("a", &["top", "first"]) {
        Some(BoundValue::Text(t)) => t.as_ptr(),
        other => panic!("not a text: {other:?}"),
    };
    let before = text(&model);
    for _ in 0..5 {
        assert!(!game.sync(&mut model));
    }
    assert_eq!(
        model.text_writes(),
        writes,
        "an unchanged tick writes no text"
    );
    assert_eq!(text(&model), before, "the stored text is the same string");
    // The bar alone changes: still no text written.
    game.set(1, 2, 10.0);
    assert!(game.sync(&mut model));
    assert_eq!(model.text_writes(), writes);
    // One label changes: one text written.
    game.set(3, 2, 10.0);
    assert!(game.sync(&mut model));
    assert_eq!(model.text_writes(), writes + 1);
}

/// One step of a property run.
#[derive(Clone, Debug)]
enum Step {
    Values(i64, i64, f64),
    Show(bool),
    Same,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (0_i64..4, 0_i64..4, 0.0_f64..=100.0).prop_map(|(a, b, m)| Step::Values(a, b, m)),
        any::<bool>().prop_map(Step::Show),
        Just(Step::Same),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// A view drawn state after state shows what a fresh view shows for the last state, pixel
    /// for pixel, and the model's values are the formatted values of the world.
    #[test]
    fn incremental_frames_match_a_fresh_view(steps in prop::collection::vec(step(), 1..8)) {
        let mut game = Game::new();
        let mut model = game.model();
        game.sync(&mut model);
        let mut view = view();
        draw(&mut view, &model.state());
        let (mut first, mut rest) = (1, 2);
        for s in &steps {
            match s {
                Step::Values(a, b, m) => {
                    (first, rest) = (*a, *b);
                    game.set(*a, *b, *m);
                }
                Step::Show(shown) => {
                    model.set_visible("b", *shown);
                }
                Step::Same => {}
            }
            game.sync(&mut model);
            draw(&mut view, &model.state());
        }
        let state = model.state();
        prop_assert_eq!(
            state.value("a", &["top", "first"]),
            Some(&BoundValue::Text(format!("A {first}")))
        );
        prop_assert_eq!(
            state.value("b", &["rest"]),
            Some(&BoundValue::Text(format!("B {rest}")))
        );
        let mut fresh = self::view();
        draw(&mut fresh, &state);
        prop_assert_eq!(&view.surface().data, &fresh.surface().data);
        for path in [&["top", "first"][..], &["top", "meter", "fill"][..]] {
            prop_assert_eq!(view.rect("a", path), fresh.rect("a", path));
            prop_assert_eq!(view.text("a", path), fresh.text("a", path));
        }
        prop_assert_eq!(view.text("b", &["rest"]), fresh.text("b", &["rest"]));
    }
}
