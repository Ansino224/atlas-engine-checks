//! What a frame of the view touches: an element whose value did not change is left alone.

use std::sync::Arc;

use atlas_core::Resources;
use atlas_ecs::World;
use atlas_reflect::{reflect, TypeRegistry};

use super::*;
use crate::{parse_document, UiModel, UiSources};

#[derive(Clone, Debug, Default, PartialEq)]
struct Score {
    now: i64,
}
reflect!(Score { now: i64 });

const DOCUMENT: &str = "//! atlas ui 1
{ name: \"s\", reference: [200, 100], elements: [
  { kind: \"label\", key: \"a\", text: \"one\" },
  { kind: \"label\", key: \"b\", text: \"two\" },
  { kind: \"button\", key: \"c\", text: \"three\", event: \"go\" },
  { kind: \"label\", key: \"v\", format: \"V {}\", bind: { resource: \"Score\", field: \"now\" } } ] }
";

#[test]
fn a_value_that_changed_touches_its_label_alone() {
    let (world, mut resources) = (World::new(), Resources::default());
    resources.insert(Score { now: 1 });
    let mut sources = UiSources::new(Arc::new(TypeRegistry::new()));
    sources.resource::<Score>().unwrap();
    let document = parse_document("ui/s.atl", DOCUMENT).unwrap();
    let mut model =
        UiModel::load(vec![("ui/s.atl".to_owned(), document)], &sources, &world).unwrap();
    model.sync(&sources, &world, &resources);
    let mut view = GameUiView::new(test_text().unwrap());
    assert_eq!(view.frame(&model.state(), (200, 100), &[]).error, None);
    let padding = |view: &GameUiView| {
        let node = view.node("s", &["a"]).unwrap();
        view.host.tree().layout_style(node).unwrap().padding
    };
    let before = padding(&view);
    for now in 2..5 {
        resources.get_mut::<Score>().unwrap().now = now;
        model.sync(&sources, &world, &resources);
        view.app.state = model.state();
        let report = view.host.frame(&mut view.app, &[], Duration::ZERO);
        assert_eq!(report.error, None);
        assert_eq!(report.walked, 1, "the label of the value and no other");
        assert_eq!(report.layout.synced, 1);
        assert_eq!(view.text("s", &["v"]).unwrap(), format!("V {now}"));
        assert_eq!(padding(&view), before, "the host's padding stays");
    }
}
