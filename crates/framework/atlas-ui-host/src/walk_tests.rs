//! The host's own walk over the tree (the text styles and the text padding) visits only the
//! nodes that changed, and an app that declares nothing new keeps the tree as it is.

use std::time::Duration;

use atlas_text::test_font::TestFontSpec;
use atlas_text::{FontSystem, TextStyle};
use atlas_ui::{Decl, NodeKind};
use atlas_ui_style::Theme;
use atlas_ui_text::TextBridge;

use crate::{FrameReport, HostConfig, UiApp, UiHost, View};

fn bridge() -> TextBridge {
    let mut fonts = FontSystem::new();
    fonts
        .add_font_bytes(TestFontSpec::default().build(), "CC0-1.0")
        .unwrap();
    TextBridge::new(fonts, TextStyle::new(&["Atlas Test"], 10.0))
}

fn host() -> UiHost {
    UiHost::new(
        bridge(),
        &HostConfig {
            size: (400, 300),
            scale: 1.0,
            theme: Theme::dark(),
            pad_text: true,
        },
    )
}

/// A column of labels; `fresh` says whether the app has something new to declare.
struct Labels {
    texts: Vec<String>,
    fresh: bool,
    declared: usize,
}

impl Labels {
    fn new(n: usize) -> Self {
        Self {
            texts: (0..n).map(|i| format!("row {i}")).collect(),
            fresh: true,
            declared: 0,
        }
    }
}

impl UiApp for Labels {
    fn declare(&mut self, _view: &View<'_>) -> Decl {
        self.declared += 1;
        Decl::named("root", NodeKind::Panel).children(
            self.texts
                .iter()
                .enumerate()
                .map(|(i, t)| Decl::named(&format!("l{i}"), NodeKind::Label).text(t.as_str())),
        )
    }

    fn declare_if_changed(&mut self, view: &View<'_>) -> Option<Decl> {
        let fresh = std::mem::take(&mut self.fresh);
        fresh.then(|| self.declare(view))
    }

    fn on_action(&mut self, _ui: &mut crate::Ui<'_>, _action: &atlas_ui::Action) {}
}

fn frame(host: &mut UiHost, app: &mut Labels) -> FrameReport {
    host.frame(app, &[], Duration::from_millis(16))
}

#[test]
fn host_walks_only_dirty_nodes() {
    let mut host = host();
    let mut app = Labels::new(200);
    let first = frame(&mut host, &mut app);
    assert!(first.walked >= 200, "the first frame sees every label");
    // The same declaration again: nothing changed, nothing is walked (the padding the first
    // frame set is not visited again).
    for _ in 0..2 {
        app.fresh = true;
        let same = frame(&mut host, &mut app);
        assert_eq!(same.walked, 0, "no node changed");
    }
    // One label changes: the walk visits it and nothing else.
    app.texts[7] = "seven".to_owned();
    app.fresh = true;
    let one = frame(&mut host, &mut app);
    assert_eq!(one.walked, 1);
    // Its text is laid out in its node's style and padded like the others.
    let tree = host.tree();
    let root = tree.root().unwrap();
    let pad = |i: usize| {
        let node = tree.children(root).nth(i).unwrap();
        tree.layout_style(node).unwrap().padding
    };
    assert_eq!(pad(7), pad(8));
    assert_eq!(
        tree.text(tree.children(root).nth(7).unwrap()),
        Some("seven")
    );
}

#[test]
fn an_app_with_nothing_new_to_declare_keeps_the_tree() {
    let mut host = host();
    let mut app = Labels::new(20);
    frame(&mut host, &mut app);
    frame(&mut host, &mut app);
    let len = host.tree().len();
    let idle = frame(&mut host, &mut app);
    assert_eq!(app.declared, 1, "declared once");
    assert_eq!(idle.declared, 0);
    assert_eq!(idle.walked, 0);
    assert_eq!(idle.reconcile, atlas_ui::ReconcileStats::default());
    assert!(idle.damage.is_empty(), "nothing to paint");
    assert_eq!(host.tree().len(), len, "the tree is kept");
    app.texts[3] = "three".to_owned();
    app.fresh = true;
    let changed = frame(&mut host, &mut app);
    assert_eq!(changed.declared, 21, "the root and its labels");
    assert_eq!(changed.reconcile.updated, 1);
    assert!(!changed.damage.is_empty());
}
