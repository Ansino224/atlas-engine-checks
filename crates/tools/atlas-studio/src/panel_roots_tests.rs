//! A panel that reacts is declared again when its face says that something of its own shows.

use std::cell::Cell;
use std::rc::Rc;

use atlas_ui::widgets::Widget;
use atlas_ui::{Decl, NodeKind};

use super::Held;
use crate::panel::{Panel, PanelCx, PanelDecl, PanelEvent, PanelView};
use crate::studio_support::Rig;

struct Faced(Rc<Cell<Option<u32>>>);

impl Panel for Faced {
    fn id(&self) -> &'static str {
        "test.faced"
    }

    fn title_key(&self) -> &'static str {
        "test.faced"
    }

    fn declare(&mut self, _view: &PanelView<'_>) -> PanelDecl {
        PanelDecl {
            widget: Widget::new(Decl::named("content", NodeKind::Container)),
            fields: Vec::new(),
            scroll: None,
        }
    }

    fn on_event(&mut self, _cx: &mut PanelCx<'_>, _event: &PanelEvent<'_>) {}

    fn face(&self) -> Option<u32> {
        self.0.get()
    }
}

#[test]
fn a_panel_that_reacts_is_declared_again_when_its_face_changed_or_is_not_known() {
    let r = Rig::new("panel-face");
    let (shared, tree) = (r.studio().shared(), r.tree());
    for (before, after, again) in [
        (Some(1), Some(1), false),
        (Some(1), Some(2), true),
        (None, None, true),
        (None, Some(1), true),
        (Some(1), None, true),
    ] {
        let face = Rc::new(Cell::new(before));
        let mut held = Held::new(Box::new(Faced(face.clone())));
        for _ in 0..2 {
            held.content.declare(shared, tree, 0, |_| ());
            held.layer.declare(shared, tree, 0, |_| ());
        }
        assert!(!held.content.stale(shared, tree));
        held.react(|_| face.set(after));
        let case = format!("{before:?} to {after:?}");
        assert_eq!(held.content.stale(shared, tree), again, "{case}");
        assert!(held.layer.stale(shared, tree), "{case}: its marks");
    }
}
