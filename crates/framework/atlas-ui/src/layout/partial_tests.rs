//! A partial layout: what a change lays out again in a tree with anchored panels, and that the
//! result is the layout from scratch, to the bit, whatever changed (L-ui-12).

use atlas_ui_style::tokens::Density;

use crate::layout::fuzz_tests::{bits, pick, preorder, random_style, small, surface};
use crate::layout::test_support::{abs, at, boxed, set, text, tree_in, FakeText};
use crate::layout::{
    Align, Anchor, Container, Edges, Justify, LayoutStats, LayoutStyle, LayoutSurface, Len, Position, TaffyLayout, Track,
};
use crate::layout::{Avail, Constraint, LayoutEngine, NodeSpec, Size};
use crate::test_support::Rng;
use crate::{Decl, LocalKey, NodeKind, UiTree};

const SEEDS: u64 = 400; // tunable: random trees per run of the partial layout test
const ROUNDS: u64 = 10; // fixed: edits of one tree, each checked against a layout from scratch
const PANELS: usize = 20; // fixed: the anchored panels of the HUD of T-98

const TEXTS: [&str; 7] = ["hello", "hello world", "a b c d e f", "x", "y", "", "world"];

/// One node of the model the retained tree is compared with.
#[derive(Clone)]
struct Node {
    id: u64,
    parent: u64,
    label: bool,
    text: &'static str,
    style: LayoutStyle,
    visible: bool,
}

/// A tree as plain data: node 0 is the root, a child comes after its parent.
#[derive(Clone)]
struct Model {
    nodes: Vec<Node>,
    next: u64,
    surface: LayoutSurface,
    density: Density,
}

fn style(rng: &mut Rng) -> LayoutStyle {
    let mut s = random_style(rng);
    let part = |rng: &mut Rng| Len::Pct(rng.below(101) as f32 / 100.0);
    if rng.below(6) == 0 {
        (s.min_width, s.max_width) = (part(rng), Len::Auto);
    }
    if rng.below(6) == 0 {
        (s.min_height, s.max_height) = (Len::Auto, part(rng));
    }
    if rng.below(4) == 0 {
        let side = |rng: &mut Rng| match rng.below(3) {
            0 => Len::Auto,
            1 => Len::Px(small(rng) * 4.0),
            _ => part(rng),
        };
        s.position = Position::Anchor(Anchor {
            start: side(rng),
            end: side(rng),
            top: side(rng),
            bottom: side(rng),
            pivot: [rng.below(5) as f32 / 4.0, rng.below(5) as f32 / 4.0],
        });
    }
    s
}

impl Model {
    fn new(rng: &mut Rng) -> Self {
        let mut model = Self {
            nodes: Vec::new(),
            next: 0,
            surface: surface(rng),
            density: Density::Compact,
        };
        for _ in 0..2 + rng.below(30) {
            model.add(rng);
        }
        model
    }

    fn add(&mut self, rng: &mut Rng) {
        let parent = self.nodes.get(rng.below(self.nodes.len() as u64) as usize);
        let parent = parent.map_or(0, |p| p.id);
        let label = !self.nodes.is_empty() && rng.below(3) == 0;
        let mut s = style(rng);
        s.measured = label;
        if self.nodes.is_empty() {
            s.position = Position::Flow;
        }
        self.nodes.push(Node {
            id: self.next,
            parent,
            label,
            text: if label { pick(rng, &TEXTS) } else { "" },
            style: s,
            visible: true,
        });
        self.next += 1;
    }

    /// A node that is not the root, if there is one.
    fn some(&self, rng: &mut Rng) -> Option<usize> {
        let others = self.nodes.len() as u64 - 1;
        (others > 0).then(|| 1 + rng.below(others) as usize)
    }

    fn edit(&mut self, rng: &mut Rng) {
        match rng.below(13) {
            0..=2 => {
                let at = rng.below(self.nodes.len() as u64) as usize;
                let mut s = style(rng);
                s.measured = self.nodes[at].label;
                if at == 0 {
                    s.position = Position::Flow;
                }
                self.nodes[at].style = s;
            }
            3..=6 => {
                let labels: Vec<usize> = (0..self.nodes.len())
                    .filter(|i| self.nodes[*i].label)
                    .collect();
                if !labels.is_empty() {
                    self.nodes[pick(rng, &labels)].text = pick(rng, &TEXTS);
                }
            }
            7 => self.add(rng),
            8 => {
                if let Some(at) = self.some(rng) {
                    let mut gone = vec![self.nodes[at].id];
                    self.nodes.retain(|n| {
                        let out = gone.contains(&n.id) || (n.id != 0 && gone.contains(&n.parent));
                        if out {
                            gone.push(n.id);
                        }
                        !out
                    });
                }
            }
            9 => {
                if let Some(at) = self.some(rng) {
                    self.nodes[at].visible = !self.nodes[at].visible;
                }
            }
            10 => self.surface = surface(rng),
            11 => {
                // A node with no children goes last among its siblings.
                if let Some(at) = self.some(rng) {
                    let id = self.nodes[at].id;
                    if self.nodes.iter().all(|n| n.id == 0 || n.parent != id) {
                        let node = self.nodes.remove(at);
                        self.nodes.push(node);
                    }
                }
            }
            _ => self.density = pick(rng, &[Density::Compact, Density::Comfortable]),
        }
    }

    fn decl(&self, id: u64) -> Decl {
        let node = self.nodes.iter().find(|n| n.id == id).unwrap();
        let kind = if node.label {
            NodeKind::Label
        } else {
            NodeKind::Container
        };
        let kids = self.nodes.iter().filter(|n| n.id != 0 && n.parent == id);
        Decl::new(LocalKey::from_id(id), kind)
            .text(node.text)
            .children(kids.map(|n| self.decl(n.id)))
    }

    /// Brings `tree` to this model and lays it out.
    fn apply(&self, tree: &mut UiTree) -> LayoutStats {
        tree.reconcile(&self.decl(0)).unwrap();
        tree.set_density(self.density);
        tree.set_layout_surface(self.surface).unwrap();
        for node in preorder(tree) {
            let local = tree.local_key(node).unwrap();
            let of = |n: &&Node| LocalKey::from_id(n.id) == local;
            let model = self.nodes.iter().find(of).unwrap();
            tree.set_layout_style(node, model.style.clone()).unwrap();
            tree.set_visible(node, model.visible).unwrap();
        }
        tree.style_pass();
        tree.layout_pass(&mut FakeText::default()).unwrap()
    }
}

#[test]
fn partial_layout_equals_full_layout() {
    for seed in 0..SEEDS {
        let mut rng = Rng(seed);
        let mut model = Model::new(&mut rng);
        let mut tree = UiTree::new();
        model.apply(&mut tree);
        for round in 0..ROUNDS {
            for _ in 0..=rng.below(3) {
                model.edit(&mut rng);
            }
            model.apply(&mut tree);
            let mut fresh = UiTree::new();
            model.apply(&mut fresh);
            assert_eq!(
                bits(&tree),
                bits(&fresh),
                "seed {seed}, round {round}: a partial layout differs from one from scratch"
            );
            let idle = model.apply(&mut tree);
            assert!(!idle.computed, "seed {seed}: nothing changed");
        }
    }
}

/// Twenty panels anchored in a grid, each with a label to change, a fixed label and a bar.
fn hud() -> Decl {
    boxed("root").children((0..PANELS).map(|p| {
        boxed(&format!("p{p}"))
            .child(text("value", "ab"))
            .child(text("fixed", "hello world"))
            .child(boxed("bar").child(boxed("fill")))
    }))
}

fn hud_tree() -> UiTree {
    let mut tree = tree_in(&hud(), 1280.0, 720.0);
    for p in 0..PANELS {
        let name = format!("p{p}");
        let mut panel = LayoutStyle::column().sized(Len::Px(240.0), Len::Auto);
        let (x, y) = ((p % 5 * 256) as f32, (p / 5 * 180) as f32);
        panel.position = Position::Anchor(Anchor::at(Len::Px(x), Len::Px(y)));
        set(&mut tree, &["root", &name], panel);
        fill(&mut tree, &name, 0.25);
    }
    tree.layout_pass(&mut FakeText::default()).unwrap();
    tree
}

fn fill(tree: &mut UiTree, panel: &str, part: f32) {
    let bar = LayoutStyle::row().sized(Len::Px(200.0), Len::Px(6.0));
    set(tree, &["root", panel, "bar"], bar);
    let fill = LayoutStyle::column().sized(Len::Pct(part), Len::Pct(1.0));
    set(tree, &["root", panel, "bar", "fill"], fill);
}

#[test]
fn a_change_in_one_anchored_panel_lays_out_that_panel_alone() {
    let mut tree = hud_tree();
    let mut changed = hud();
    changed.children[3].children[0].text = "a longer value".into();
    tree.reconcile(&changed).unwrap();
    let mut text = FakeText::default();
    let stats = tree.layout_pass(&mut text).unwrap();
    assert_eq!(stats.synced, 1, "the label alone is given to the engine");
    assert!(stats.computed);
    let value = at(&tree, &["root", "p3", "value"]);
    assert!(!text.calls.is_empty());
    assert!(
        text.calls.iter().all(|n| *n == value),
        "an unchanged label was measured again"
    );
    // A bar's fill: no text is measured at all.
    fill(&mut tree, "p4", 0.5);
    let mut text = FakeText::default();
    let stats = tree.layout_pass(&mut text).unwrap();
    assert_eq!((stats.synced, text.calls.len()), (1, 0));
    assert_eq!(
        abs(&tree, &["root", "p4", "bar", "fill"]).w.to_bits(),
        100f32.to_bits()
    );
}

#[test]
fn a_text_that_measures_the_same_lays_nothing_out() {
    let mut tree = hud_tree();
    let mut changed = hud();
    for panel in &mut changed.children {
        panel.children[0].text = "cd".into();
    }
    tree.reconcile(&changed).unwrap();
    let mut text = FakeText::default();
    let stats = tree.layout_pass(&mut text).unwrap();
    assert_eq!(stats.synced as usize, PANELS);
    assert!(text.calls.len() >= PANELS, "each changed text is measured");
    assert!(!stats.computed, "every answer was the one before");
    // A pivot is the pass's own: the engine does not compute, the place still moves.
    let mut panel = tree
        .layout_style(at(&tree, &["root", "p6"]))
        .unwrap()
        .clone();
    let x = abs(&tree, &["root", "p6"]).x;
    panel.position = Position::Anchor(Anchor::at(Len::Px(256.0), Len::Px(180.0)).pivot(0.5, 0.0));
    set(&mut tree, &["root", "p6"], panel);
    let stats = tree.layout_pass(&mut FakeText::default()).unwrap();
    assert!(!stats.computed);
    assert_eq!(
        abs(&tree, &["root", "p6"]).x.to_bits(),
        (x - 120.0).to_bits()
    );
}

/// The state that made a partial layout wrong (seed 7 of the first fuzz test): the engine kept
/// the tracks of a node that stopped being a grid and placed its out-of-flow child in them.
#[test]
fn a_node_that_stops_being_a_grid_places_an_absolute_child_by_its_box() {
    let decl = boxed("root").child(boxed("free")).child(boxed("flow"));
    let mut tree = tree_in(&decl, 400.0, 300.0);
    let mut grid = LayoutStyle::grid(
        vec![Track::Px(100.0), Track::Px(50.0)],
        vec![Track::Px(40.0)],
    );
    grid.padding = Edges::all(Len::Px(5.0));
    set(&mut tree, &["root"], grid);
    let mut free = LayoutStyle::column();
    free.position = Position::Absolute(Edges::ZERO);
    free.column = crate::layout::Place::at(2, 1);
    set(&mut tree, &["root", "free"], free);
    tree.layout_pass(&mut FakeText::default()).unwrap();
    // From the second line of the grid to the edge.
    assert_eq!(abs(&tree, &["root", "free"]).w, 295.0);
    set(&mut tree, &["root"], LayoutStyle::row());
    tree.layout_pass(&mut FakeText::default()).unwrap();
    let free = abs(&tree, &["root", "free"]);
    assert_eq!((free.w, free.h), (400.0, 300.0));
}

fn spec<'a>(style: &'a LayoutStyle, children: &'a [u32]) -> NodeSpec<'a> {
    NodeSpec {
        style,
        shift: 0,
        children,
        hidden: false,
    }
}

/// The engine alone: what it remembers of a leaf is bounded and goes with the leaf.
#[test]
fn the_engine_remembers_a_bounded_number_of_answers() {
    let mut engine = TaffyLayout::new();
    let leaf = LayoutStyle::for_kind(NodeKind::Label);
    let root = |w: f32| LayoutStyle::column().sized(Len::Px(w), Len::Px(50.0));
    let compute = |engine: &mut TaffyLayout, w: f32, h: f32| {
        let mut calls = 0;
        let mut measure = |_: u32, c: &Constraint| {
            calls += 1;
            Size {
                w: c.known_w.unwrap_or(10.0),
                h,
            }
        };
        let room = [Avail::Definite(w), Avail::Definite(50.0)];
        let computed = engine.compute(0, room, &mut measure).unwrap();
        (computed, calls)
    };
    engine.set_node(1, &spec(&leaf, &[])).unwrap();
    for step in 0..100 {
        let width = 100.0 + step as f32;
        engine.set_node(0, &spec(&root(width), &[1])).unwrap();
        assert!(compute(&mut engine, width, 8.0).0);
        assert!(engine.answers(1) <= 16, "the answers of a leaf are bounded");
    }
    // Too many answers to check: the leaf is laid out again, rightly, and starts over.
    engine.set_node(1, &spec(&leaf, &[])).unwrap();
    assert!(compute(&mut engine, 199.0, 9.0).0);
    assert_eq!(engine.layout(1).unwrap().h.to_bits(), 9f32.to_bits());
    // Few answers, the same ones: nothing to compute. Another one: the leaf is laid out again.
    engine.set_node(1, &spec(&leaf, &[])).unwrap();
    let (again, calls) = compute(&mut engine, 199.0, 9.0);
    assert!(!again && calls > 0);
    engine.set_node(1, &spec(&leaf, &[])).unwrap();
    assert!(compute(&mut engine, 199.0, 12.0).0);
    assert_eq!(engine.layout(1).unwrap().h.to_bits(), 12f32.to_bits());
    engine.remove_node(1);
    assert_eq!(engine.answers(1), 0);
}

fn differs(a: &Model, b: &Model) -> bool {
    let mut tree = UiTree::new();
    a.apply(&mut tree);
    b.apply(&mut tree);
    let mut fresh = UiTree::new();
    b.apply(&mut fresh);
    bits(&tree) != bits(&fresh)
}

#[test]
fn zz_shrink() {
    let (mut found, mut tried) = (0, 0);
    for seed in 0..40_000 {
        let mut rng = Rng(seed);
        let mut model = Model::new(&mut rng);
        for _ in 0..ROUNDS {
            let before = model.clone();
            for _ in 0..=rng.below(3) {
                model.edit(&mut rng);
            }
            tried += 1;
            if !differs(&before, &model) {
                continue;
            }
            found += 1;
            if found > 8 {
                continue;
            }
            let (mut a, mut b) = (before, model.clone());
            loop {
                let mut smaller = false;
                let ids: Vec<u64> = a.nodes.iter().chain(&b.nodes).map(|n| n.id).collect();
                for id in ids {
                    if id != 0 {
                        let cut = |m: &Model| {
                            let mut m = m.clone();
                            let mut gone = vec![id];
                            m.nodes.retain(|n| {
                                let out = n.id != 0 && (gone.contains(&n.id) || gone.contains(&n.parent));
                                if out { gone.push(n.id); }
                                !out
                            });
                            m
                        };
                        let (x, y) = (cut(&a), cut(&b));
                        if x.nodes.len() + y.nodes.len() < a.nodes.len() + b.nodes.len() && differs(&x, &y) {
                            (a, b) = (x, y);
                            smaller = true;
                        }
                    }
                    for field in 0..20 {
                        let d = LayoutStyle::column();
                        let plain = |m: &Model| {
                            let mut m = m.clone();
                            if let Some(n) = m.nodes.iter_mut().find(|n| n.id == id) {
                                let s = &mut n.style;
                                match field {
                                    0 => s.container = d.container.clone(),
                                    1 => s.position = d.position,
                                    2 => s.width = d.width,
                                    3 => s.height = d.height,
                                    4 => s.min_width = d.min_width,
                                    5 => s.min_height = d.min_height,
                                    6 => s.max_width = d.max_width,
                                    7 => s.max_height = d.max_height,
                                    8 => s.grow = d.grow,
                                    9 => s.shrink = d.shrink,
                                    10 => s.basis = d.basis,
                                    11 => s.align_self = d.align_self,
                                    12 => s.margin = d.margin,
                                    13 => s.padding = d.padding,
                                    14 => s.column = d.column,
                                    15 => s.row = d.row,
                                    16 => n.visible = true,
                                    17 => n.text = "",
                                    18 => if let Container::Stack(st) = &mut s.container { (st.gap, st.wrap) = (Len::ZERO, false); },
                                    _ => if let Container::Stack(st) = &mut s.container { (st.align, st.justify) = (Align::Stretch, Justify::Start); },
                                }
                            }
                            m
                        };
                        let key = |m: &Model| m.nodes.iter().map(|n| format!("{:?}{}{}", n.style, n.visible, n.text)).collect::<String>();
                        for which in 0..3 {
                            let x = if which != 1 { plain(&a) } else { a.clone() };
                            let y = if which != 0 { plain(&b) } else { b.clone() };
                            if (key(&x) != key(&a) || key(&y) != key(&b)) && differs(&x, &y) {
                                (a, b) = (x, y);
                                smaller = true;
                            }
                        }
                    }
                }
                if !smaller { break; }
            }
            println!("SHRUNK seed {seed}");
            for (name, m) in [("before", &a), ("after", &b)] {
                println!("SHRUNK {name} {:?} {:?}", m.surface, m.density);
                for n in &m.nodes {
                    println!("SHRUNK   {} under {} {} {:?} {:?}", n.id, n.parent, n.visible, n.text, n.style);
                }
            }
            let mut tree = UiTree::new();
            a.apply(&mut tree);
            b.apply(&mut tree);
            let mut fresh = UiTree::new();
            b.apply(&mut fresh);
            for (x, y) in preorder(&tree).into_iter().zip(preorder(&fresh)) {
                println!("SHRUNK   partial {:?} full {:?}", tree.layout_rect(x), fresh.layout_rect(y));
            }
        }
    }
    println!("SHRUNK found {found} of {tried}");
}
