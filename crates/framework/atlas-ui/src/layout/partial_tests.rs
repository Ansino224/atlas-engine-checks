//! A partial layout: what a change lays out again in a tree with anchored panels, and that the
//! result is the layout from scratch, to the bit, whatever changed (L-ui-12).

use atlas_ui_style::tokens::Density;

use crate::layout::fuzz_tests::{bits, pick, preorder, random_style, small, surface};
use crate::layout::test_support::{abs, at, boxed, set, text, tree_in, FakeText};
use crate::layout::{
    Align, Anchor, Edges, LayoutStats, LayoutStyle, LayoutSurface, Len, Position, TaffyLayout,
    Track,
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
        (s.min_height, s.max_height) = match rng.below(2) {
            0 => (Len::Auto, part(rng)),
            _ => (part(rng), Len::Auto),
        };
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
    assert_eq!(abs(&tree, &["root", "free"]).w.to_bits(), 295f32.to_bits());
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

/// A greatest height that is a part of the parent's follows a parent whose height changed, in the
/// flow and out of it (the engine's cache has no height of the parent in its key).
#[test]
fn a_part_of_the_height_of_the_parent_follows_it() {
    let height = |tree: &UiTree| abs(tree, &["root", "panel", "part"]).h.to_bits();
    for free in [false, true] {
        let decl = boxed("root").child(
            boxed("panel")
                .child(boxed("part").child(text("t", "hello")))
                .child(text("grows", "hello")),
        );
        let mut tree = tree_in(&decl, 400.0, 300.0);
        let mut part = LayoutStyle::column();
        part.max_height = Len::Pct(0.5);
        if free {
            part.position = Position::Absolute(Edges::ZERO);
            part.align_self = Some(Align::Start);
        }
        set(&mut tree, &["root", "panel", "part"], part);
        let mut panel = LayoutStyle::row().sized(Len::Auto, Len::Px(20.0));
        set(&mut tree, &["root", "panel"], panel.clone());
        tree.layout_pass(&mut FakeText::default()).unwrap();
        assert_eq!(height(&tree), 10f32.to_bits());
        panel.height = Len::Px(28.0);
        set(&mut tree, &["root", "panel"], panel);
        tree.layout_pass(&mut FakeText::default()).unwrap();
        assert_eq!(height(&tree), 14f32.to_bits());
    }
}

/// The engine alone: what it remembers of a leaf is bounded and goes with the leaf.
#[test]
fn the_engine_remembers_a_bounded_number_of_answers() {
    let mut engine = TaffyLayout::new();
    let leaf = LayoutStyle::for_kind(NodeKind::Label);
    let wide = |w: f32| LayoutStyle::column().sized(Len::Px(w), Len::Px(50.0));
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
        let ran = engine.compute(0, room, &mut measure).unwrap();
        (ran, calls)
    };
    engine.set_node(1, &spec(&leaf, &[])).unwrap();
    for step in 0..100 {
        let width = 100.0 + step as f32;
        engine.set_node(0, &spec(&wide(width), &[1])).unwrap();
        assert!(compute(&mut engine, width, 8.0).0);
        assert!(engine.answers(1) <= 16, "the answers of a leaf are bounded");
    }
    // Too many answers to check: the leaf is laid out again, rightly, and starts over. Here only
    // an answer that was not remembered is another one.
    engine.set_node(1, &spec(&leaf, &[])).unwrap();
    let mut measure = |_: u32, c: &Constraint| Size {
        w: c.known_w.unwrap_or(10.0),
        h: if c.known_w == Some(199.0) { 9.0 } else { 8.0 },
    };
    let room = [Avail::Definite(199.0), Avail::Definite(50.0)];
    assert!(engine.compute(0, room, &mut measure).unwrap());
    assert_eq!(engine.layout(1).unwrap().h.to_bits(), 9f32.to_bits());
    assert_eq!(compute(&mut engine, 199.0, 9.0), (false, 0));
    engine.set_node(1, &spec(&leaf, &[])).unwrap();
    compute(&mut engine, 199.0, 9.0);
    // Few answers, the same ones: nothing to compute. Another one: the leaf is laid out again.
    engine.set_node(1, &spec(&leaf, &[])).unwrap();
    let (again, calls) = compute(&mut engine, 199.0, 9.0);
    assert!(!again && calls > 0);
    engine.set_node(1, &spec(&leaf, &[])).unwrap();
    assert!(compute(&mut engine, 199.0, 12.0).0);
    assert_eq!(engine.layout(1).unwrap().h.to_bits(), 12f32.to_bits());
    assert!(compute(&mut engine, 198.0, 12.0).0, "another room");
    engine.remove_node(1);
    assert_eq!(engine.answers(1), 0);
}

/// The size a one-leaf tree gives its leaf, whose text is `h` high now.
fn lay(engine: &mut TaffyLayout, h: f32) -> (bool, f32) {
    let mut measure = |_: u32, c: &Constraint| Size {
        w: c.known_w.unwrap_or(10.0),
        h,
    };
    let room = [Avail::Definite(100.0), Avail::Definite(50.0)];
    let ran = engine.compute(0, room, &mut measure).unwrap();
    (ran, engine.layout(1).unwrap().h)
}

/// The answers remembered are the ones behind the sizes held: a new style forgets them, and a
/// question asked again is remembered once.
#[test]
fn the_answers_of_a_leaf_are_the_ones_its_size_came_from() {
    let mut engine = TaffyLayout::new();
    let root = LayoutStyle::column().sized(Len::Px(100.0), Len::Px(50.0));
    let mut leaf = LayoutStyle::for_kind(NodeKind::Label);
    engine.set_node(0, &spec(&root, &[1])).unwrap();
    engine.set_node(1, &spec(&leaf, &[])).unwrap();
    assert_eq!(lay(&mut engine, 8.0), (true, 8.0));
    // The style and the text at once, with the same questions (a place in a grid says nothing in
    // a stack), then the first text again.
    leaf.column = crate::layout::Place::at(1, 1);
    engine.set_node(1, &spec(&leaf, &[])).unwrap();
    assert_eq!(lay(&mut engine, 9.0), (true, 9.0));
    engine.set_node(1, &spec(&leaf, &[])).unwrap();
    assert_eq!(lay(&mut engine, 8.0), (true, 8.0));
    // Measured again every time, with the same questions.
    leaf.max_height = Len::Pct(1.0);
    engine.set_node(1, &spec(&leaf, &[])).unwrap();
    lay(&mut engine, 8.0);
    let asked = engine.answers(1);
    for step in 0..20 {
        let mut root = root.clone();
        root.min_height = Len::Px(step as f32);
        engine.set_node(0, &spec(&root, &[1])).unwrap();
        assert!(lay(&mut engine, 8.0).0);
    }
    assert_eq!(engine.answers(1), asked);
    // A leaf that stops having a text is empty.
    leaf.measured = false;
    engine.set_node(1, &spec(&leaf, &[])).unwrap();
    assert_eq!(lay(&mut engine, 8.0), (true, 0.0));
}

/// A child given to another parent leaves the first one, whichever parent is given first.
#[test]
fn a_child_that_moves_leaves_its_parent_smaller() {
    let root = LayoutStyle::column().sized(Len::Px(100.0), Len::Px(50.0));
    let (stack, leaf) = (
        LayoutStyle::column(),
        LayoutStyle::for_kind(NodeKind::Label),
    );
    for first in [1, 2] {
        let mut engine = TaffyLayout::new();
        engine.set_node(0, &spec(&root, &[1, 2])).unwrap();
        engine.set_node(1, &spec(&stack, &[3])).unwrap();
        engine.set_node(2, &spec(&stack, &[])).unwrap();
        engine.set_node(3, &spec(&leaf, &[])).unwrap();
        let heights = |engine: &mut TaffyLayout| {
            lay(engine, 8.0);
            [1, 2, 3].map(|n| engine.layout(n).unwrap().h.to_bits())
        };
        let (none, text) = (0f32.to_bits(), 8f32.to_bits());
        assert_eq!(heights(&mut engine), [text, none, text]);
        for parent in [first, 3 - first] {
            let children: &[u32] = if parent == 2 { &[3] } else { &[] };
            engine.set_node(parent, &spec(&stack, children)).unwrap();
        }
        assert_eq!(heights(&mut engine), [none, text, text]);
    }
}

/// A node shown again takes its room, and a change made while it was hidden is seen then.
#[test]
fn a_node_shown_again_takes_its_room() {
    let root = LayoutStyle::column().sized(Len::Px(100.0), Len::Px(50.0));
    let (stack, leaf) = (
        LayoutStyle::column(),
        LayoutStyle::for_kind(NodeKind::Label),
    );
    let mut engine = TaffyLayout::new();
    let show = |engine: &mut TaffyLayout, hidden: bool| {
        let node = NodeSpec {
            hidden,
            ..spec(&stack, &[2])
        };
        engine.set_node(1, &node).unwrap();
    };
    engine.set_node(0, &spec(&root, &[1])).unwrap();
    engine.set_node(2, &spec(&leaf, &[])).unwrap();
    show(&mut engine, false);
    assert_eq!(lay(&mut engine, 8.0), (true, 8.0));
    show(&mut engine, true);
    assert_eq!(lay(&mut engine, 8.0), (true, 0.0));
    engine.set_node(2, &spec(&leaf, &[])).unwrap();
    lay(&mut engine, 9.0);
    show(&mut engine, false);
    assert_eq!(lay(&mut engine, 9.0), (true, 9.0));
}
