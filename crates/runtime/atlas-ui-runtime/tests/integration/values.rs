//! A screen binds a game value (GS-1b, docs/design/foundations/game-script-calls.md section
//! 2.3): `bind: { value: "name" }` on a label or a bar, the bar's `max` a number or another
//! value, read once per sync through the reader the run gives `UiSources::values`.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_core::Resources;
use atlas_ecs::World;
use atlas_reflect::{TypeRegistry, Value};
use atlas_ui_runtime::{
    parse_document, BindMax, BindSource, BoundValue, UiModel, UiSources, UiState,
};

/// The game values of the test run, a resource.
#[derive(Default)]
struct Values(BTreeMap<String, Value>);

/// The reader the run gives the interface: a number is `Value::Float`, a flag `Value::Bool`.
fn read(resources: &Resources, name: &str) -> Option<Value> {
    resources.get::<Values>()?.0.get(name).cloned()
}

const HUD: &str = r#"//! atlas ui 1
{
  name: "hud",
  reference: [320, 180],
  elements: [
    { kind: "label", key: "clock", format: "{} s", bind: { value: "course.clock" } },
    { kind: "label", key: "on", bind: { value: "course.on" } },
    { kind: "bar", key: "speed", width: 100, height: 8, bind: { value: "body.speed", max: "body.speed_max" } },
    { kind: "bar", key: "volume", width: 100, height: 8, bind: { value: "options.volume", max: 4 } },
  ],
}
"#;

/// A run with no entity, its values and the sources that read them.
struct Run {
    world: World,
    resources: Resources,
    sources: UiSources,
}

impl Run {
    fn new() -> Self {
        let mut sources = UiSources::new(Arc::new(TypeRegistry::new()));
        sources.values(read);
        Self {
            world: World::new(),
            resources: Resources::default(),
            sources,
        }
    }

    fn set(&mut self, name: &str, value: Value) {
        if self.resources.get::<Values>().is_none() {
            self.resources.insert(Values::default());
        }
        self.resources
            .get_mut::<Values>()
            .unwrap()
            .0
            .insert(name.to_owned(), value);
    }

    fn model(&self, text: &str) -> atlas_core::Result<UiModel> {
        let doc = parse_document("ui/hud.atl", text)?;
        UiModel::load(
            vec![("ui/hud.atl".to_owned(), doc)],
            &self.sources,
            &self.world,
        )
    }

    fn sync(&self, model: &mut UiModel) -> UiState {
        model.sync(&self.sources, &self.world, &self.resources);
        model.state()
    }
}

fn text(state: &UiState, key: &str) -> Option<BoundValue> {
    state.value("hud", &[key]).cloned()
}

#[test]
fn a_label_binds_a_value() {
    let doc = parse_document("ui/hud.atl", HUD).unwrap();
    let clock = doc.element(&["clock"]).unwrap().bind.as_ref().unwrap();
    assert_eq!(clock.source, BindSource::Value("course.clock".to_owned()));
    assert_eq!(clock.max, None);
    let speed = doc.element(&["speed"]).unwrap().bind.as_ref().unwrap();
    assert_eq!(speed.max, Some(BindMax::Field("body.speed_max".to_owned())));

    let mut run = Run::new();
    run.set("course.clock", Value::Float(12.5));
    run.set("course.on", Value::Bool(true));
    let mut model = run.model(HUD).unwrap();
    let state = run.sync(&mut model);
    // A number is formatted as a number field is (two decimals), a flag as a bool field is.
    assert_eq!(
        text(&state, "clock"),
        Some(BoundValue::Text("12.50 s".to_owned()))
    );
    assert_eq!(
        text(&state, "on"),
        Some(BoundValue::Text("true".to_owned()))
    );
    run.set("course.clock", Value::Float(13.0));
    let state = run.sync(&mut model);
    assert_eq!(
        text(&state, "clock"),
        Some(BoundValue::Text("13 s".to_owned())),
        "the label follows the value at the next sync"
    );
}

#[test]
fn a_bar_takes_its_max_from_a_value_or_a_number() {
    let mut run = Run::new();
    run.set("body.speed", Value::Float(3.0));
    run.set("body.speed_max", Value::Float(12.0));
    run.set("options.volume", Value::Float(1.0));
    let mut model = run.model(HUD).unwrap();
    let state = run.sync(&mut model);
    assert_eq!(text(&state, "speed"), Some(BoundValue::Fraction(0.25)));
    assert_eq!(text(&state, "volume"), Some(BoundValue::Fraction(0.25)));
    // The max value moves the fill; the fill stays within 0..=1.
    run.set("body.speed_max", Value::Float(6.0));
    run.set("options.volume", Value::Float(9.0));
    let state = run.sync(&mut model);
    assert_eq!(text(&state, "speed"), Some(BoundValue::Fraction(0.5)));
    assert_eq!(text(&state, "volume"), Some(BoundValue::Fraction(1.0)));
}

#[test]
fn a_value_never_set_draws_empty() {
    // No value at all, then the resource without the names: both load and show nothing.
    let mut run = Run::new();
    let mut model = run.model(HUD).unwrap();
    let state = run.sync(&mut model);
    for key in ["clock", "on", "speed", "volume"] {
        assert_eq!(text(&state, key), None, "{key} is empty");
    }
    run.set("other.name", Value::Float(1.0));
    // A bar whose max value is never set is empty too.
    run.set("body.speed", Value::Float(3.0));
    let state = run.sync(&mut model);
    assert_eq!(text(&state, "speed"), None);
    assert_eq!(text(&state, "clock"), None);
    // A max value that holds a flag is no maximum: the bar stays empty, not filled to zero.
    run.set("body.speed_max", Value::Bool(true));
    let state = run.sync(&mut model);
    assert_eq!(text(&state, "speed"), None);
    // Sources the run never gave a reader: the same document loads and shows nothing.
    let bare = UiSources::new(Arc::new(TypeRegistry::new()));
    let doc = parse_document("ui/hud.atl", HUD).unwrap();
    let mut model = UiModel::load(vec![("ui/hud.atl".to_owned(), doc)], &bare, &run.world).unwrap();
    model.sync(&bare, &run.world, &run.resources);
    assert_eq!(text(&model.state(), "clock"), None);
}

#[test]
fn an_unchanged_value_writes_no_text() {
    let mut run = Run::new();
    run.set("course.clock", Value::Float(1.0));
    let mut model = run.model(HUD).unwrap();
    run.sync(&mut model);
    let writes = model.text_writes();
    let version = model.state().version;
    // Nothing moved: no text stored, the version stays.
    run.sync(&mut model);
    assert_eq!(model.text_writes(), writes);
    assert_eq!(model.state().version, version);
    // One label changes: one text stored.
    run.set("course.clock", Value::Float(2.0));
    run.sync(&mut model);
    assert_eq!(model.text_writes(), writes + 1);
    assert!(model.state().version > version);
}

#[test]
fn a_bad_value_name_is_atl_uir_0001() {
    let code = |text: &str| {
        parse_document("ui/hud.atl", text)
            .err()
            .map(|e| e.code().to_string())
    };
    let doc = |bind: &str| {
        format!(
            "//! atlas ui 1\n{{ name: \"hud\", reference: [320, 180], elements: [ {{ kind: \"bar\", key: \"b\", bind: {bind} }} ] }}\n"
        )
    };
    let long = "a".repeat(65);
    for bad in [
        r#"{ value: "" }"#.to_owned(),
        r#"{ value: "has space" }"#.to_owned(),
        r#"{ value: "dash-name" }"#.to_owned(),
        format!(r#"{{ value: "{long}" }}"#),
        r#"{ value: "ok", max: "bad name" }"#.to_owned(),
        r#"{ value: "ok", field: "x" }"#.to_owned(),
        r#"{ value: "ok", resource: "Score" }"#.to_owned(),
        r"{ value: 3 }".to_owned(),
    ] {
        assert_eq!(
            code(&doc(&bad)).as_deref(),
            Some("ATL-UIR-0001"),
            "{bad} is refused"
        );
    }
    let longest = "a".repeat(64);
    for good in [
        r#"{ value: "course.clock" }"#.to_owned(),
        r#"{ value: "A_b.9", max: "A_b.10" }"#.to_owned(),
        format!(r#"{{ value: "{longest}", max: 2 }}"#),
    ] {
        assert_eq!(code(&doc(&good)), None, "{good} loads");
    }
}

#[test]
fn a_list_and_a_row_never_bind_a_value() {
    let list = r#"//! atlas ui 1
{ name: "hud", reference: [320, 180], elements: [
  { kind: "list", key: "rows", width: 100, height: 100, row_height: 20, bind: { value: "course.items" },
    template: { kind: "label", key: "name", bind: { field: "name" } } } ] }
"#;
    let error = parse_document("ui/hud.atl", list).err().unwrap();
    assert_eq!(error.code().to_string(), "ATL-UIR-0001");
    assert!(error.to_string().contains("elements[0].bind"), "{error}");
    let row = r#"//! atlas ui 1
{ name: "hud", reference: [320, 180], elements: [
  { kind: "list", key: "rows", width: 100, height: 100, row_height: 20, bind: { resource: "Items", field: "items" },
    template: { kind: "label", key: "name", bind: { value: "course.clock" } } } ] }
"#;
    let error = parse_document("ui/hud.atl", row).err().unwrap();
    assert_eq!(error.code().to_string(), "ATL-UIR-0001");
}
