//! Helpers of the widget tests: a surface holding one widget, bound and laid out, with a script
//! runner whose names are the paths the test lists.

use super::{Metrics, Widget, Widgets};
use crate::input::harness::Runner;
use crate::input::script::Names;
use crate::input::test_support::scene;
use crate::layout::{NoMeasure, Rect};
use crate::{Decl, InputRouter, NodeKind, UiNode, UiTree};

pub struct Surface {
    pub tree: UiTree,
    pub run: Runner,
}

/// A surface of 800 by 600 holding the widget under a `root` panel. `paths` are the nodes to
/// name, from the widget root (`bar`, `bar/file`); the widget root is the first child of `root`.
pub fn surface(widget: &Widget, paths: &[&str]) -> Surface {
    let root = Decl::named("root", NodeKind::Panel).child(widget.decl.clone());
    let mut tree = scene(&root);
    let mut router = InputRouter::new();
    let mut widgets = Widgets::new();
    let at: UiNode = tree
        .root()
        .and_then(|r| tree.children(r).next())
        .expect("the widget root");
    widgets
        .bind(&mut tree, &mut router, at, widget, None)
        .expect("binds");
    tree.layout_pass(&mut NoMeasure).expect("layout");
    let mut full: Vec<String> = paths.iter().map(|p| format!("root/{p}")).collect();
    full.insert(0, "root".to_owned());
    let refs: Vec<&str> = full.iter().map(String::as_str).collect();
    let names = Names::from_paths(&tree, &refs);
    let mut run = Runner::new(router, names);
    run.widgets = widgets;
    Surface { tree, run }
}

impl Surface {
    pub fn run(&mut self, script: &str) {
        self.run
            .run(&mut self.tree, script)
            .unwrap_or_else(|e| panic!("script failed: {e}"));
    }

    pub fn log(&self) -> Vec<&str> {
        self.run.log.iter().map(String::as_str).collect()
    }

    pub fn clear(&mut self) {
        self.run.log.clear();
    }

    pub fn node(&self, name: &str) -> UiNode {
        let key = self.run.names.key(name).expect("a known name");
        self.tree.find(key).expect("a live node")
    }

    pub fn rect(&self, name: &str) -> Rect {
        self.tree
            .layout_abs_rect(self.node(name))
            .expect("laid out")
    }

    /// The script words that move the pointer to the centre of a named node.
    pub fn at(&self, name: &str) -> String {
        let r = self.rect(name);
        format!("move {} {}", r.x + r.w / 2.0, r.y + r.h / 2.0)
    }
}

pub fn metrics() -> Metrics {
    Metrics::default()
}
