//! Seeded property tests of the paint pass, the damage, the batching and the clip.

use atlas_ui_style::Rgba;

use crate::layout::{Edges, LayoutStyle, Len, Position};
use crate::paint::list::{DrawCmd, DrawList, Fill, Filter, Fit, Gradient, ImageHandle};
use crate::paint::testfont::run_id;
use crate::paint::tests_pass::{build, paint, settle};
use crate::paint::tests_soft::{painter, r};
use crate::paint::{PaintState, Surface, UiPainter};
use crate::test_support::Rng;
use crate::{Decl, NodeKind, StyleOverrides, UiNode, UiTree};

const SEEDS: u64 = 40; // fixed: seeds per property, enough to hit every edit kind

#[derive(Clone)]
struct Spec {
    name: u64,
    kind: NodeKind,
    color: Rgba,
    opacity: u8,
    w: f32,
    h: f32,
    absolute: Option<[f32; 2]>,
    hidden: bool,
    kids: Vec<Spec>,
}

fn color(rng: &mut Rng) -> Rgba {
    Rgba {
        r: rng.below(256) as u8,
        g: rng.below(256) as u8,
        b: rng.below(256) as u8,
        a: 255,
    }
}

fn spec(rng: &mut Rng, depth: u32, next: &mut u64) -> Spec {
    *next += 1;
    let kind = match rng.below(8) {
        0 => NodeKind::Scroll,
        1 if depth > 0 => NodeKind::Popup,
        _ => NodeKind::Container,
    };
    let kids = if depth < 3 {
        (0..rng.below(4))
            .map(|_| spec(rng, depth + 1, next))
            .collect()
    } else {
        Vec::new()
    };
    Spec {
        name: *next,
        kind,
        color: color(rng),
        opacity: if rng.below(4) == 0 {
            30 + rng.below(70) as u8
        } else {
            100
        },
        w: 10.0 + rng.below(50) as f32,
        h: 8.0 + rng.below(30) as f32,
        absolute: (depth > 0 && rng.below(5) == 0)
            .then(|| [rng.below(40) as f32, rng.below(40) as f32]),
        hidden: rng.below(10) == 0,
        kids,
    }
}

fn decl(s: &Spec) -> Decl {
    let mut d = Decl::new(crate::LocalKey::from_id(s.name), s.kind).overrides(StyleOverrides {
        bg: Some(s.color),
        opacity_pct: Some(s.opacity),
        ..StyleOverrides::NONE
    });
    for k in &s.kids {
        d = d.child(decl(k));
    }
    d
}

fn count(s: &Spec) -> usize {
    1 + s.kids.iter().map(count).sum::<usize>()
}

fn nth(s: &mut Spec, mut n: usize) -> &mut Spec {
    if n == 0 {
        return s;
    }
    n -= 1;
    for k in &mut s.kids {
        let c = count(k);
        if n < c {
            return nth(k, n);
        }
        n -= c;
    }
    unreachable!("the index is below the count")
}

fn apply(tree: &mut UiTree, root: &Spec) {
    tree.reconcile(&decl(root)).expect("declares");
    let mut stack: Vec<(&Spec, UiNode)> = vec![(root, tree.root().expect("root"))];
    while let Some((s, node)) = stack.pop() {
        let mut st = LayoutStyle::column().sized(Len::Px(s.w), Len::Px(s.h));
        st.shrink = 0.0;
        if let Some([x, y]) = s.absolute {
            st.position = Position::Absolute(Edges {
                start: Len::Px(x),
                end: Len::Auto,
                top: Len::Px(y),
                bottom: Len::Auto,
            });
        }
        tree.set_layout_style(node, st).expect("style");
        tree.set_visible(node, !s.hidden).expect("live");
        for (k, n) in s.kids.iter().zip(tree.children(node).collect::<Vec<_>>()) {
            stack.push((k, n));
        }
    }
}

fn render(
    list: &DrawList,
    partial: Option<(&mut Surface, &[crate::layout::PhysRect])>,
    width: u32,
    height: u32,
) -> Surface {
    let mut painter = painter();
    if let Some((surface, damage)) = partial {
        painter.paint(list, surface, damage);
        return surface.clone();
    }
    let mut surface = Surface::new(width, height, 1.0);
    let bounds = surface.bounds();
    painter.paint(list, &mut surface, &[bounds]);
    surface
}

fn tree_of(spec: &Spec, scale: f32) -> UiTree {
    let mut tree = build(&decl(spec), 160.0, 120.0, scale);
    apply(&mut tree, spec);
    settle(&mut tree);
    tree
}

fn edit(rng: &mut Rng, root: &mut Spec, tree: &mut UiTree) {
    let n = count(root);
    let i = rng.below(n as u64) as usize;
    let node = nth(root, i);
    match rng.below(6) {
        0 => node.color = color(rng),
        1 => {
            node.w = 8.0 + rng.below(60) as f32;
            node.h = 8.0 + rng.below(40) as f32;
        }
        2 => node.opacity = if node.opacity == 100 { 50 } else { 100 },
        3 => node.hidden = !node.hidden,
        4 if node.kids.len() > 1 => node.kids.swap(0, 1),
        4 => {
            node.kids.pop();
        }
        _ => {
            node.absolute = node
                .absolute
                .map_or(Some([rng.below(30) as f32, 5.0]), |_| None);
        }
    }
    apply(tree, root);
    settle(tree);
    // Scrolling is a state of the tree, not of the declaration.
    if rng.below(3) == 0 {
        let scrolls: Vec<UiNode> = (0..tree.slot_count() as u32)
            .map(|i| tree.handle(i))
            .filter(|n| tree.contains(*n) && tree.kind(*n) == Some(NodeKind::Scroll))
            .collect();
        if let Some(s) = scrolls.first() {
            tree.scroll_to(*s, [0.0, rng.below(20) as f32]);
            settle(tree);
        }
    }
}

#[test]
fn the_pass_is_deterministic_and_idempotent() {
    for seed in 0..SEEDS {
        let mut rng = Rng(seed);
        let mut next = 0;
        let root = spec(&mut rng, 0, &mut next);
        let (mut a, mut b) = (tree_of(&root, 1.5), tree_of(&root, 1.5));
        let (mut sa, mut sb) = (PaintState::new(), PaintState::new());
        let fa = paint(&mut a, &mut sa);
        let fb = paint(&mut b, &mut sb);
        assert_eq!(fa.list, fb.list, "seed {seed}");
        let again = paint(&mut a, &mut sa);
        assert_eq!(again.list, fa.list, "seed {seed}");
        assert!(again.damage.is_empty(), "seed {seed}");
        assert!(again.list.is_balanced());
    }
}

#[test]
fn the_incremental_list_equals_a_fresh_one_and_the_damage_covers_every_change() {
    for seed in 0..SEEDS {
        let mut rng = Rng(seed + 1000);
        let mut next = 0;
        let mut root = spec(&mut rng, 0, &mut next);
        let scale = if seed % 2 == 0 { 1.0 } else { 1.5 };
        let mut tree = tree_of(&root, scale);
        let mut state = PaintState::new();
        let mut frame = paint(&mut tree, &mut state);
        let (w, h) = ((160.0 * scale) as u32, (120.0 * scale) as u32);
        let mut screen = render(&frame.list, None, w, h);
        for step in 0..4 {
            edit(&mut rng, &mut root, &mut tree);
            frame = paint(&mut tree, &mut state);
            let fresh = paint(&mut tree, &mut PaintState::new());
            assert_eq!(
                frame.list, fresh.list,
                "seed {seed} step {step}: incremental list"
            );
            let full = render(&frame.list, None, w, h);
            let partial = render(&frame.list, Some((&mut screen, &frame.damage)), w, h);
            let wrong: Vec<(u32, u32)> = (0..h)
                .flat_map(|y| (0..w).map(move |x| (x, y)))
                .filter(|&(x, y)| partial.pixel(x, y) != full.pixel(x, y))
                .collect();
            assert!(
                wrong.is_empty(),
                "seed {seed} step {step}: damage {:?} misses {} pixels, first {:?}",
                frame.damage,
                wrong.len(),
                wrong.first()
            );
            screen = partial;
        }
    }
}

fn cmd(rng: &mut Rng) -> DrawCmd {
    let rect = r(
        rng.below(30) as i32 - 4,
        rng.below(30) as i32 - 4,
        1 + rng.below(30) as i32,
        1 + rng.below(30) as i32,
    );
    let radii = [
        rng.below(9) as u16,
        rng.below(9) as u16,
        rng.below(9) as u16,
        rng.below(9) as u16,
    ];
    let c = Rgba {
        r: rng.below(256) as u8,
        g: rng.below(256) as u8,
        b: rng.below(256) as u8,
        a: 40 + rng.below(216) as u8,
    };
    match rng.below(7) {
        0 => DrawCmd::Rect {
            rect,
            radii,
            fill: Fill::Solid(c),
        },
        1 => DrawCmd::Rect {
            rect,
            radii,
            fill: Fill::Linear(
                Gradient::vertical(rect.h, &[c, Rgba::rgb(9, 99, 199)]).expect("stops"),
            ),
        },
        2 => DrawCmd::Border {
            rect,
            widths: [1 + rng.below(3) as u16; 4],
            radii,
            color: c,
        },
        3 => DrawCmd::Shadow {
            rect,
            radii,
            blur: rng.below(10) as u16,
            spread: rng.below(3) as i16,
            offset: [rng.below(5) as i16 - 2, 2],
            color: c,
        },
        4 => DrawCmd::Image {
            rect,
            image: ImageHandle(1 + rng.below(2) as u32),
            uv: [0, 0, 1 << 16, 1 << 16],
            tint: c,
            fit: [Fit::Stretch, Fit::Contain, Fit::Cover, Fit::Natural][rng.below(4) as usize],
            filter: if rng.below(2) == 0 {
                Filter::Nearest
            } else {
                Filter::Bilinear
            },
        },
        5 => DrawCmd::GlyphRun {
            origin: [rect.x, rect.y],
            color: c,
            run: run_id("Hi 42"),
            clip: rect,
        },
        _ => DrawCmd::Line {
            a: [rect.x, rect.y],
            b: [rect.x + rect.w, rect.y + rect.h],
            width: 1 + rng.below(3) as u16,
            color: c,
        },
    }
}

pub(crate) fn random_list(rng: &mut Rng) -> DrawList {
    let mut list = DrawList::new();
    let (mut clips, mut layers) = (0, 0);
    for _ in 0..40 {
        match rng.below(10) {
            0 => {
                list.push(DrawCmd::PushClip {
                    rect: r(
                        rng.below(20) as i32,
                        rng.below(20) as i32,
                        5 + rng.below(30) as i32,
                        5 + rng.below(30) as i32,
                    ),
                    radii: [rng.below(6) as u16; 4],
                });
                clips += 1;
            }
            1 if clips > 0 => {
                list.push(DrawCmd::PopClip);
                clips -= 1;
            }
            2 => {
                list.push(DrawCmd::PushOpacity {
                    alpha: rng.below(256) as u8,
                });
                layers += 1;
            }
            3 if layers > 0 => {
                list.push(DrawCmd::PopOpacity);
                layers -= 1;
            }
            _ => list.push(cmd(rng)),
        }
    }
    for _ in 0..clips {
        list.push(DrawCmd::PopClip);
    }
    for _ in 0..layers {
        list.push(DrawCmd::PopOpacity);
    }
    list
}

#[test]
fn batching_never_changes_the_painted_result() {
    for seed in 0..SEEDS * 3 {
        let list = random_list(&mut Rng(seed + 5000));
        assert!(list.is_balanced());
        let plain = render(&list, None, 48, 48);
        let mut p = painter();
        p.set_batching(true);
        let mut s = Surface::new(48, 48, 1.0);
        let b = s.bounds();
        p.paint(&list, &mut s, &[b]);
        assert!(s == plain, "seed {seed}");
    }
}

#[test]
fn the_plan_is_a_permutation_of_the_drawing_commands() {
    for seed in 0..SEEDS {
        let list = random_list(&mut Rng(seed + 9000));
        let plan = crate::paint::plan_batches(&list);
        let mut got = plan.order.clone();
        got.sort_unstable();
        let want: Vec<u32> = list
            .cmds
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                !matches!(
                    c,
                    DrawCmd::PushClip { .. }
                        | DrawCmd::PopClip
                        | DrawCmd::PushOpacity { .. }
                        | DrawCmd::PopOpacity
                )
            })
            .map(|(i, _)| i as u32)
            .collect();
        assert_eq!(got, want, "seed {seed}");
    }
}

#[test]
fn a_clip_never_lets_a_pixel_outside_it_change() {
    for seed in 0..SEEDS {
        let mut rng = Rng(seed + 7000);
        let clip = r(
            8 + rng.below(8) as i32,
            8 + rng.below(8) as i32,
            6 + rng.below(20) as i32,
            6 + rng.below(20) as i32,
        );
        let radii = [rng.below(5) as u16; 4];
        let mut list = DrawList::new();
        list.push(DrawCmd::PushClip { rect: clip, radii });
        list.cmds
            .extend(random_list(&mut rng).cmds.into_iter().filter(|c| {
                !matches!(
                    c,
                    DrawCmd::PopClip
                        | DrawCmd::PushClip { .. }
                        | DrawCmd::PushOpacity { .. }
                        | DrawCmd::PopOpacity
                )
            }));
        list.push(DrawCmd::PopClip);
        let s = render(&list, None, 48, 48);
        for y in 0..48u32 {
            for x in 0..48u32 {
                let inside = (clip.x..clip.x + clip.w).contains(&x.cast_signed())
                    && (clip.y..clip.y + clip.h).contains(&y.cast_signed());
                if !inside {
                    assert_eq!(s.pixel(x, y), [0; 4], "seed {seed} pixel {x},{y}");
                }
            }
        }
    }
}
