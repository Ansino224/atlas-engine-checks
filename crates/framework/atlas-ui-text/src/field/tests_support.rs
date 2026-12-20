//! A surface with two text fields, laid out with the test font, driven by the interaction
//! script harness of `atlas-ui` with the field system as its host and a fake clipboard.

use std::cell::RefCell;
use std::rc::Rc;

use atlas_text::test_font::TestFontSpec;
use atlas_text::{FontSystem, TextStyle};
use atlas_ui::input::harness::{Runner, ScenarioHost};
use atlas_ui::input::script::Names;
use atlas_ui::layout::{Direction, LayoutSurface, Rect};
use atlas_ui::widgets::{text_field, FieldKind, Metrics, Widget, WidgetEvent, Widgets};
use atlas_ui::{Decl, InputRouter, NodeKind, UiNode, UiTree, WidgetKey};

use super::{Clipboard, FieldEvent, FieldSpec, TextFields};
use crate::TextBridge;

pub fn bridge() -> TextBridge {
    let mut fonts = FontSystem::new();
    fonts
        .add_font_bytes(TestFontSpec::default().build(), "CC0-1.0")
        .unwrap();
    TextBridge::new(fonts, TextStyle::new(&["Atlas Test"], 10.0))
}

/// A clipboard in memory.
#[derive(Debug, Default)]
pub struct FakeClipboard(pub Option<String>);

impl Clipboard for FakeClipboard {
    fn read(&mut self) -> Option<String> {
        self.0.clone()
    }
    fn write(&mut self, text: &str) {
        self.0 = Some(text.to_owned());
    }
}

/// The field system as the host of a scenario.
#[derive(Debug)]
pub struct Host {
    pub bridge: TextBridge,
    pub fields: TextFields,
    pub clip: FakeClipboard,
    pub names: Names,
    pub events: Vec<FieldEvent>,
}

impl Host {
    /// Places the parts and lays the surface out again when they moved.
    pub fn sync(&mut self, tree: &mut UiTree, widgets: &mut Widgets, now_ms: u64) {
        if self.fields.sync(&self.bridge, tree, widgets, now_ms) {
            tree.layout_pass(&mut self.bridge.clone()).unwrap();
        }
    }
}

/// The host as the runner holds it, shared with the test.
#[derive(Debug)]
pub struct Shared(pub Rc<RefCell<Host>>);

impl ScenarioHost for Shared {
    fn after(
        &mut self,
        tree: &mut UiTree,
        _router: &mut InputRouter,
        widgets: &mut Widgets,
        events: &[WidgetEvent],
        now_ms: u64,
    ) -> Vec<String> {
        let mut h = self.0.borrow_mut();
        let h = &mut *h;
        let out = h
            .fields
            .handle(&h.bridge, tree, events, now_ms, &mut h.clip);
        h.sync(tree, widgets, now_ms);
        let lines = out
            .iter()
            .map(|e| match e {
                FieldEvent::Changed { node, text } => {
                    format!("field changed {} {text}", h.names.name(*node))
                }
                FieldEvent::Committed { node, text } => {
                    format!("field committed {} {text}", h.names.name(*node))
                }
                FieldEvent::Reverted { node, text } => {
                    format!("field reverted {} {text}", h.names.name(*node))
                }
            })
            .collect();
        h.events.extend(out);
        lines
    }
}

pub struct Surface {
    pub tree: UiTree,
    pub run: Runner,
    pub host: Rc<RefCell<Host>>,
}

/// Two fields, `f` above `g`, each declared with its spec and value; `f` is `kind`.
pub fn surface(kind: FieldKind, spec: FieldSpec, value: &str, disabled: bool) -> Surface {
    let m = Metrics::default();
    let read_only = spec.read_only;
    let row = Widget::new(Decl::named("row", NodeKind::Panel))
        .child(text_field(
            "f", &m, "f.name", "f.hint", kind, read_only, disabled,
        ))
        .child(text_field(
            "g",
            &m,
            "g.name",
            "g.hint",
            FieldKind::Text,
            false,
            false,
        ));
    let root = Decl::named("root", NodeKind::Panel).child(row.decl.clone());
    let mut tree = UiTree::new();
    tree.reconcile(&root).unwrap();
    tree.set_layout_surface(LayoutSurface {
        width: 400.0,
        height: 200.0,
        scale: 1.0,
        direction: Direction::Ltr,
        ..LayoutSurface::default()
    })
    .unwrap();
    let mut router = InputRouter::new();
    let mut widgets = Widgets::new();
    let at = tree.children(tree.root().unwrap()).next().unwrap();
    widgets
        .bind(&mut tree, &mut router, at, &row, None)
        .unwrap();
    let b = bridge();
    tree.layout_pass(&mut b.clone()).unwrap();
    let names = Names::from_paths(&tree, &["root", "root/row", "root/row/f", "root/row/g"]);
    let mut fields = TextFields::new();
    let (f, g) = (names.key("f").unwrap(), names.key("g").unwrap());
    fields.declare(&b, f, spec, value);
    fields.declare(&b, g, FieldSpec::default(), "");
    let mut host = Host {
        bridge: b,
        fields,
        clip: FakeClipboard::default(),
        names: names.clone(),
        events: Vec::new(),
    };
    host.sync(&mut tree, &mut widgets, 0);
    let mut run = Runner::new(router, names);
    run.widgets = widgets;
    let host = Rc::new(RefCell::new(host));
    run.host = Some(Box::new(Shared(Rc::clone(&host))));
    Surface { tree, run, host }
}

impl Surface {
    pub fn run(&mut self, script: &str) {
        self.run
            .run(&mut self.tree, script)
            .unwrap_or_else(|e| panic!("script failed: {e}\nlog: {:#?}", self.run.log));
    }

    pub fn log(&self) -> Vec<&str> {
        self.run.log.iter().map(String::as_str).collect()
    }

    /// The lines of the field system.
    pub fn field_log(&self) -> Vec<&str> {
        self.log()
            .into_iter()
            .filter(|l| l.starts_with("field "))
            .collect()
    }

    pub fn key(&self, name: &str) -> WidgetKey {
        self.run.names.key(name).unwrap()
    }

    pub fn node(&self, name: &str) -> UiNode {
        self.tree.find(self.key(name)).unwrap()
    }

    pub fn rect(&self, name: &str) -> Rect {
        self.tree.layout_abs_rect(self.node(name)).unwrap()
    }

    /// The absolute rectangle of a part of field `f`.
    pub fn part(&self, name: &str) -> Option<Rect> {
        let local = atlas_ui::LocalKey::named(name);
        let n = self
            .tree
            .children(self.node("f"))
            .find(|c| self.tree.local_key(*c) == Some(local))?;
        (self.tree.is_visible(n) == Some(true))
            .then(|| self.tree.layout_abs_rect(n))
            .flatten()
    }

    /// The script words that move the pointer to byte `index` of the text of field `f` (the
    /// test font is 6 px per glyph, and the text starts at the inner padding).
    pub fn at_index(&self, index: usize) -> String {
        let r = self.rect("f");
        let pad = Metrics::default().gap;
        let scroll = self
            .host
            .borrow()
            .fields
            .scroll(self.key("f"))
            .unwrap_or(0.0);
        format!(
            "move {} {}",
            r.x + pad + 6.0 * index as f32 - scroll,
            r.y + r.h / 2.0
        )
    }
}
