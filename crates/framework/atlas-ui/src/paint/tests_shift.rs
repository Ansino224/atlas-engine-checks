//! The scroll shift: a scrolled frame that moves the pixels already drawn equals a full repaint
//! byte for byte, and paints only what came into view or changed.

use atlas_ui_style::component::{Component, StyleValues};
use atlas_ui_style::{Rgba, Theme};

use crate::layout::{Edges, LayoutStyle, LayoutSurface, Len, PhysRect, Position};
use crate::paint::geom::{area, intersect};
use crate::paint::pass::TextPlacement;
use crate::paint::testfont::run_id;
use crate::paint::tests_bands::banded;
use crate::paint::tests_pass::{build, child, colored, settle, sized};
use crate::paint::tests_soft::{painter, r};
use crate::paint::{
    add_damage, DrawCmd, Fill, PaintFrame, PaintHooks, PaintState, SoftPainter, Surface, UiPainter,
    MAX_DAMAGE_RECTS,
};
use crate::test_support::Rng;
use crate::{Decl, LocalKey, NodeKind, StyleOverrides, UiNode, UiTree};

const SEEDS: u64 = 120; // fixed: seeds of the property, each a scene with a dozen frames
const STEPS: usize = 12; // fixed: frames drawn one after another over the same surface

struct Text;
impl PaintHooks for Text {
    fn glyph_run(&mut self, _n: UiNode, text: &str, _s: &StyleValues) -> Option<TextPlacement> {
        Some(TextPlacement {
            run: run_id(text),
            offset: [2.0, 1.0],
        })
    }
}

/// One row of the list.
#[derive(Clone)]
struct Row {
    id: u64,
    color: Rgba,
    opacity: u8,
    text: String,
    /// A mark out of the flow, at this place of its row: it may reach over the next rows.
    mark: Option<[f32; 2]>,
}

/// A window with a list, what is under it and what is over it.
#[derive(Clone)]
struct Scene {
    size: [f32; 2],
    scale: f32,
    theme: Theme,
    list: PhysRect,
    frame: Option<Component>,
    list_opacity: u8,
    rows: Vec<Row>,
    row_height: f32,
    /// Boxes drawn after the list, some over it.
    over: Vec<(PhysRect, Rgba, Option<Component>)>,
    /// A box drawn before the list, under a list with no fill of its own.
    under: Option<(PhysRect, Rgba)>,
    popup: bool,
}

fn any_color(rng: &mut Rng, alpha: bool) -> Rgba {
    Rgba {
        r: rng.below(256) as u8,
        g: rng.below(256) as u8,
        b: rng.below(256) as u8,
        a: if alpha && rng.below(3) == 0 {
            60 + rng.below(150) as u8
        } else {
            255
        },
    }
}

fn row(rng: &mut Rng, id: u64) -> Row {
    Row {
        id,
        color: any_color(rng, true),
        opacity: if rng.below(6) == 0 { 60 } else { 100 },
        text: format!("Hi {}", id % 100),
        mark: (rng.below(5) == 0).then(|| [rng.below(60) as f32, rng.below(14) as f32]),
    }
}

fn any_box(rng: &mut Rng, size: [f32; 2]) -> PhysRect {
    r(
        rng.below(size[0] as u64) as i32,
        rng.below(size[1] as u64) as i32,
        3 + rng.below(40) as i32,
        3 + rng.below(40) as i32,
    )
}

fn any_frame(rng: &mut Rng) -> Option<Component> {
    [
        None,
        None,
        Some(Component::ContextMenu),
        Some(Component::Dialog),
        Some(Component::TextField),
    ][rng.below(5) as usize]
}

fn scene(rng: &mut Rng) -> Scene {
    let size = [120.0 + rng.below(80) as f32, 100.0 + rng.below(80) as f32];
    let overs = rng.below(3);
    Scene {
        size,
        scale: [1.0, 1.0, 1.5, 2.0][rng.below(4) as usize],
        theme: Theme::dark(),
        list: r(
            rng.below(20) as i32,
            rng.below(20) as i32,
            60 + rng.below(60) as i32,
            50 + rng.below(60) as i32,
        ),
        frame: any_frame(rng),
        list_opacity: if rng.below(6) == 0 { 50 } else { 100 },
        rows: (0..30).map(|i| row(rng, i)).collect(),
        row_height: 8.0 + rng.below(12) as f32,
        over: (0..overs)
            .map(|_| (any_box(rng, size), any_color(rng, true), any_frame(rng)))
            .collect(),
        under: (rng.below(4) == 0).then(|| (any_box(rng, size), any_color(rng, true))),
        popup: rng.below(5) == 0,
    }
}

fn faded(d: Decl, color: Rgba, opacity: u8) -> Decl {
    d.overrides(StyleOverrides {
        bg: Some(color),
        opacity_pct: Some(opacity),
        ..StyleOverrides::NONE
    })
}

fn declare(s: &Scene) -> Decl {
    let rows = s.rows.iter().map(|row| {
        let mut d = faded(
            Decl::new(LocalKey::from_id(row.id), NodeKind::Container),
            row.color,
            row.opacity,
        )
        .child(Decl::named("name", NodeKind::Label).text(row.text.as_str()));
        if row.mark.is_some() {
            d = d.child(colored("mark", NodeKind::Container, Rgba::rgb(9, 200, 90)));
        }
        d
    });
    let mut list = Decl::named("list", NodeKind::List).children(rows);
    if s.popup {
        list = list.child(colored("pop", NodeKind::Popup, Rgba::rgb(250, 240, 10)));
    }
    if let Some(c) = s.frame {
        list = list.component(c);
    }
    let fill = if s.under.is_some() {
        Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 0,
        }
    } else {
        Rgba::rgb(40, 44, 52)
    };
    list = faded(list, fill, s.list_opacity);
    let mut root = colored("root", NodeKind::Panel, Rgba::rgb(20, 22, 26));
    if let Some((_, c)) = &s.under {
        root = root.child(colored("under", NodeKind::Container, *c));
    }
    root = root.child(list);
    for (i, (_, c, frame)) in s.over.iter().enumerate() {
        let mut d = colored(&format!("over{i}"), NodeKind::Container, *c);
        if let Some(f) = frame {
            d = d.component(*f);
        }
        root = root.child(d);
    }
    root
}

fn place(tree: &mut UiTree, node: UiNode, at: PhysRect) {
    let mut style = LayoutStyle::column().sized(Len::Px(at.w as f32), Len::Px(at.h as f32));
    style.position = Position::Absolute(Edges {
        start: Len::Px(at.x as f32),
        end: Len::Auto,
        top: Len::Px(at.y as f32),
        bottom: Len::Auto,
    });
    tree.set_layout_style(node, style).expect("a valid style");
}

/// Declares the scene and lays it out.
fn apply(tree: &mut UiTree, s: &Scene) {
    tree.reconcile(&declare(s)).expect("declares");
    tree.set_theme(s.theme);
    tree.set_layout_surface(LayoutSurface {
        width: s.size[0],
        height: s.size[1],
        scale: s.scale,
        ..LayoutSurface::default()
    })
    .expect("surface");
    let root = tree.root().expect("root");
    if let Some((at, _)) = s.under {
        let under = child(tree, root, "under");
        place(tree, under, at);
    }
    let list = child(tree, root, "list");
    place(tree, list, s.list);
    for (i, (at, _, _)) in s.over.iter().enumerate() {
        let over = child(tree, root, &format!("over{i}"));
        place(tree, over, *at);
    }
    let nodes: Vec<UiNode> = tree.children(list).collect();
    for (node, row) in nodes.into_iter().zip(&s.rows) {
        // Wider than the list, so it scrolls both ways.
        sized(tree, node, 160.0, s.row_height);
        let name = child(tree, node, "name");
        sized(tree, name, 60.0, s.row_height);
        if let Some([x, y]) = row.mark {
            let mark = child(tree, node, "mark");
            place(tree, mark, r(x as i32, y as i32, 9, 9));
        }
    }
    if s.popup {
        let pop = child(tree, list, "pop");
        place(tree, pop, r(10, 30, 20, 14));
    }
    settle(tree);
}

fn pass(tree: &mut UiTree, state: &mut PaintState) -> PaintFrame {
    let mut frame = PaintFrame::default();
    tree.paint_pass(state, &mut Text, &mut frame);
    frame
}

/// Draws the frame over the pixels of the last one, the way a host does.
fn draw(frame: &PaintFrame, screen: &mut Surface) {
    draw_with(painter(), frame, screen);
}

fn draw_with(mut painter: SoftPainter, frame: &PaintFrame, screen: &mut Surface) {
    if let Some(shift) = &frame.shift {
        screen.shift(shift.to, shift.by);
    }
    painter.paint(&frame.list, screen, &frame.repaint);
}

fn full(frame: &PaintFrame, like: &Surface) -> Surface {
    let mut s = Surface::new(like.width, like.height, like.scale);
    let all = s.bounds();
    painter().paint(&frame.list, &mut s, &[all]);
    s
}

/// The screen shows what a full repaint of the frame shows, byte for byte.
fn assert_whole(frame: &PaintFrame, screen: &Surface, what: &str) {
    let same = screen.data == full(frame, screen).data;
    let (shift, repaint) = (&frame.shift, &frame.repaint);
    assert!(same, "{what}: shift {shift:?}, repaint {repaint:?}");
}

fn blank(s: &Scene) -> Surface {
    let px = |v: f32| (v * s.scale).round() as u32;
    Surface::new(px(s.size[0]), px(s.size[1]), s.scale)
}

/// The list of a scene.
fn list_of(tree: &UiTree) -> UiNode {
    child(tree, tree.root().expect("root"), "list")
}

fn edit(rng: &mut Rng, s: &mut Scene, next: &mut u64) {
    let i = rng.below(s.rows.len() as u64) as usize;
    match rng.below(14) {
        0 => s.rows[i].color = any_color(rng, true),
        1 => s.rows[i].text = format!("Hi {}", rng.below(99)),
        2 if s.rows.len() > 12 => {
            s.rows.remove(i);
        }
        3 => {
            *next += 1;
            s.rows.insert(i, row(rng, *next));
        }
        4 if s.rows.len() > 1 => {
            let j = rng.below(s.rows.len() as u64) as usize;
            s.rows.swap(i, j);
        }
        5 => s.rows[i].opacity = if s.rows[i].opacity == 100 { 40 } else { 100 },
        6 => s
            .over
            .push((any_box(rng, s.size), any_color(rng, true), any_frame(rng))),
        7 => {
            s.over.pop();
        }
        8 => {
            let to = any_box(rng, s.size);
            if let Some((at, _, _)) = s.over.first_mut() {
                *at = to;
            }
        }
        9 if rng.below(3) == 0 => s.theme = Theme::light(),
        10 if rng.below(3) == 0 => s.size[0] += 4.0,
        11 => s.popup = !s.popup,
        12 => s.rows[i].mark = s.rows[i].mark.map_or(Some([4.0, 3.0]), |_| None),
        13 if rng.below(3) == 0 => {
            s.list_opacity = if s.list_opacity == 100 { 70 } else { 100 };
        }
        _ => {}
    }
}

#[test]
fn scroll_blit_equals_full_repaint() {
    let (mut shifted, mut sideways, mut bands) = (0, 0, 0);
    for seed in 0..SEEDS {
        let mut rng = Rng(seed + 31_000);
        let mut s = scene(&mut rng);
        let mut next = 1000;
        let mut tree = UiTree::new();
        apply(&mut tree, &s);
        let mut state = PaintState::new();
        let mut screen = blank(&s);
        draw(&pass(&mut tree, &mut state), &mut screen);
        // The same frames, each split into another number of row bands.
        let mut split = screen.clone();
        for step in 0..STEPS {
            if rng.below(2) == 0 {
                edit(&mut rng, &mut s, &mut next);
                apply(&mut tree, &s);
            }
            let dx = if rng.below(4) == 0 {
                rng.below(21) as f32 - 10.0
            } else {
                0.0
            };
            let dy = rng.below(61) as f32 - 24.0;
            let list = list_of(&tree);
            tree.scroll_by(list, [dx, dy]).expect("live");
            settle(&mut tree);
            let frame = pass(&mut tree, &mut state);
            let size = blank(&s);
            if (size.width, size.height) != (screen.width, screen.height) {
                split = size.clone();
                screen = size;
            }
            draw(&frame, &mut screen);
            assert_whole(&frame, &screen, &format!("seed {seed} step {step}"));
            let threads = 2 + (seed as usize + step) % 7;
            let (banded, seen) = banded(threads);
            draw_with(banded, &frame, &mut split);
            assert!(split == screen, "seed {seed} step {step}: {threads} bands");
            if frame.shift.is_some() {
                bands += seen.take().len();
            }
            if let Some(shift) = frame.shift {
                shifted += 1;
                sideways += usize::from(shift.by[0] != 0);
            }
        }
    }
    // The property is worth something only when the shift really runs.
    assert!(shifted > 200, "only {shifted} frames moved their pixels");
    assert!(bands > 100, "only {bands} of them were split");
    assert!(sideways > 10, "only {sideways} frames moved them sideways");
}

/// A list of 30 plain rows of 10 in a 100 by 100 viewport at (10, 10), a 4 wide bar over its
/// right edge and, `with`, one more box over the list.
fn bar_scene(with: Option<PhysRect>) -> Scene {
    let mut s = Scene {
        size: [140.0, 130.0],
        scale: 1.0,
        theme: Theme::dark(),
        list: r(10, 10, 100, 100),
        frame: None,
        list_opacity: 100,
        rows: (0..30)
            .map(|id| Row {
                id,
                color: Rgba::rgb((id * 8) as u8, 90, 30),
                opacity: 100,
                text: format!("Hi {id}"),
                mark: None,
            })
            .collect(),
        row_height: 10.0,
        over: vec![(r(106, 20, 4, 20), Rgba::rgb(200, 200, 200), None)],
        under: None,
        popup: false,
    };
    if let Some(at) = with {
        s.over.push((at, Rgba::rgb(1, 2, 3), None));
    }
    s
}

/// The scene of [`bar_scene`], drawn once.
fn barred(with: Option<PhysRect>) -> (UiTree, PaintState, Surface) {
    let s = bar_scene(with);
    let mut tree = UiTree::new();
    apply(&mut tree, &s);
    let mut state = PaintState::new();
    let mut screen = blank(&s);
    draw(&pass(&mut tree, &mut state), &mut screen);
    (tree, state, screen)
}

fn scroll(tree: &mut UiTree, state: &mut PaintState, dy: f32) -> PaintFrame {
    let list = list_of(tree);
    tree.scroll_by(list, [0.0, dy]).expect("live");
    settle(tree);
    pass(tree, state)
}

fn pixels(rects: &[PhysRect]) -> i64 {
    rects.iter().map(|d| area(*d)).sum()
}

#[test]
fn scroll_damages_only_the_new_strip_and_the_bar() {
    let (mut tree, mut state, mut screen) = barred(None);
    let frame = scroll(&mut tree, &mut state, 30.0);
    let shift = frame.shift.expect("the drawn rows move");
    assert_eq!(shift.by, [0, -30]);
    // The list's thin edge stays, and so does what it paints.
    assert!(
        shift.to.y >= 10 && shift.to.y + shift.to.h <= 80,
        "{shift:?}"
    );
    assert!(shift.to.h >= 60 && shift.to.w >= 90, "{shift:?}");
    let painted = pixels(&frame.repaint);
    // The strip is 3000 pixels and the bar at its two places 200; the rest is the edge.
    assert!(
        (3000..=4600).contains(&painted),
        "{painted} pixels in {:?}",
        frame.repaint
    );
    // What the host uploads is still everything that changed.
    let whole = frame.damage.iter().any(|d| d.w >= 100 && d.h >= 100);
    assert!(whole, "{:?}", frame.damage);
    draw(&frame, &mut screen);
    assert_whole(&frame, &screen, "");
}

#[test]
fn an_element_over_the_list_turns_the_blit_off() {
    let (mut tree, mut state, _) = barred(Some(r(0, 0, 110, 90)));
    let frame = scroll(&mut tree, &mut state, 30.0);
    assert_eq!(frame.shift, None);
    assert_eq!(frame.repaint, frame.damage);
    // A small one over it is painted again where it is and where its copy would have gone.
    let (mut tree, mut state, mut screen) = barred(Some(r(40, 60, 12, 12)));
    let frame = scroll(&mut tree, &mut state, 30.0);
    assert!(frame.shift.is_some());
    draw(&frame, &mut screen);
    assert_whole(&frame, &screen, "");
}

#[test]
fn a_frame_with_no_scroll_moves_no_pixels() {
    let (mut tree, mut state, _) = barred(None);
    let frame = pass(&mut tree, &mut state);
    assert_eq!((frame.shift, frame.repaint.len()), (None, 0));
    let root = tree.root().expect("root");
    let bar = child(&tree, root, "over0");
    place(&mut tree, bar, r(106, 50, 4, 20));
    settle(&mut tree);
    let frame = pass(&mut tree, &mut state);
    assert_eq!(frame.shift, None);
    assert_eq!(frame.repaint, frame.damage);
    assert!(!frame.damage.is_empty());
    // A scroll past the whole viewport leaves nothing to move.
    let frame = scroll(&mut tree, &mut state, 150.0);
    assert_eq!(frame.shift, None);
}

#[test]
fn a_moved_list_and_two_scrolled_lists_are_still_drawn_right() {
    let decl = |n: &str| {
        Decl::named(n, NodeKind::List).children((0..20u64).map(|i| {
            faded(
                Decl::new(LocalKey::from_id(i), NodeKind::Container),
                Rgba::rgb((i * 12) as u8, 40, 90),
                100,
            )
        }))
    };
    let root = colored("root", NodeKind::Panel, Rgba::rgb(5, 5, 5))
        .child(decl("a"))
        .child(decl("b"));
    let mut tree = build(&root, 200.0, 100.0, 1.0);
    let top = tree.root().expect("root");
    for (n, x) in [("a", 0), ("b", 100)] {
        let list = child(&tree, top, n);
        place(&mut tree, list, r(x, 0, 80, 80));
        for row in tree.children(list).collect::<Vec<_>>() {
            sized(&mut tree, row, 80.0, 10.0);
        }
    }
    settle(&mut tree);
    let mut state = PaintState::new();
    let mut screen = Surface::new(200, 100, 1.0);
    draw(&pass(&mut tree, &mut state), &mut screen);
    let (a, b) = (child(&tree, top, "a"), child(&tree, top, "b"));
    tree.scroll_by(a, [0.0, 20.0]).expect("live");
    tree.scroll_by(b, [0.0, 10.0]).expect("live");
    settle(&mut tree);
    let frame = pass(&mut tree, &mut state);
    draw(&frame, &mut screen);
    assert_whole(&frame, &screen, "two lists");
    // A list that scrolls and moves at once is painted again whole.
    tree.scroll_by(a, [0.0, 20.0]).expect("live");
    place(&mut tree, a, r(10, 5, 80, 80));
    settle(&mut tree);
    let frame = pass(&mut tree, &mut state);
    assert_eq!(frame.shift, None);
    draw(&frame, &mut screen);
    assert_whole(&frame, &screen, "a moved list");
}

#[test]
fn a_group_back_to_full_opacity_repaints_a_child_outside_it() {
    let decl = |pct: u8| {
        colored("root", NodeKind::Panel, Rgba::rgb(250, 250, 250)).child(
            faded(
                Decl::named("g", NodeKind::Container),
                Rgba::rgb(10, 10, 10),
                pct,
            )
            .child(colored("k", NodeKind::Container, Rgba::rgb(200, 0, 0))),
        )
    };
    let mut tree = build(&decl(50), 60.0, 60.0, 1.0);
    let root = tree.root().expect("root");
    let g = child(&tree, root, "g");
    let k = child(&tree, g, "k");
    sized(&mut tree, g, 10.0, 10.0);
    sized(&mut tree, k, 40.0, 40.0);
    settle(&mut tree);
    let mut state = PaintState::new();
    let mut screen = Surface::new(60, 60, 1.0);
    draw(&pass(&mut tree, &mut state), &mut screen);
    tree.reconcile(&decl(100)).expect("declares");
    settle(&mut tree);
    let frame = pass(&mut tree, &mut state);
    draw(&frame, &mut screen);
    assert_whole(&frame, &screen, "");
}

#[test]
fn the_pixels_of_a_surface_move_every_way_and_stay_inside() {
    let mut rng = Rng(77);
    for _ in 0..200 {
        let mut s = Surface::new(13, 11, 1.0);
        for b in &mut s.data {
            *b = rng.below(256) as u8;
        }
        let before = s.clone();
        let to = r(
            rng.below(16) as i32 - 3,
            rng.below(16) as i32 - 3,
            rng.below(14) as i32,
            rng.below(14) as i32,
        );
        let by = [rng.below(19) as i32 - 9, rng.below(19) as i32 - 9];
        s.shift(to, by);
        for y in 0..11i32 {
            for x in 0..13i32 {
                let (fx, fy) = (x - by[0], y - by[1]);
                let moved = (to.x..to.x + to.w).contains(&x)
                    && (to.y..to.y + to.h).contains(&y)
                    && (0..13).contains(&fx)
                    && (0..11).contains(&fy);
                let (fx, fy) = if moved { (fx, fy) } else { (x, y) };
                assert_eq!(
                    s.pixel(x as u32, y as u32),
                    before.pixel(fx as u32, fy as u32),
                    "{to:?} by {by:?} at {x},{y}"
                );
            }
        }
    }
}

/// Whether one of the rectangles holds the pixel.
fn covers(rects: &[PhysRect], [x, y]: [i32; 2]) -> bool {
    let at = r(x, y, 1, 1);
    rects.iter().any(|d| intersect(*d, at).is_some())
}

#[test]
fn a_row_changed_while_it_scrolls_is_painted_where_it_is_now() {
    let (mut tree, mut state, mut screen) = barred(None);
    let mut s = bar_scene(None);
    s.rows[5].color = Rgba::rgb(255, 0, 255);
    apply(&mut tree, &s);
    let frame = scroll(&mut tree, &mut state, 30.0);
    assert!(frame.shift.is_some());
    // The row went from y 60 to y 30: another row, moved, is at its old place.
    assert!(covers(&frame.repaint, [50, 35]), "{:?}", frame.repaint);
    assert!(!covers(&frame.repaint, [50, 65]), "{:?}", frame.repaint);
    let (emitted, visited) = (frame.stats.emitted, frame.stats.visited);
    assert!(0 < emitted && emitted < visited, "{emitted} of {visited}");
    draw(&frame, &mut screen);
    assert_whole(&frame, &screen, "");
}

#[test]
fn a_new_scale_or_a_new_size_builds_the_whole_frame_again() {
    let root = colored("root", NodeKind::Panel, Rgba::rgb(5, 5, 5));
    let mut tree = build(&root, 80.0, 60.0, 1.0);
    settle(&mut tree);
    let mut state = PaintState::new();
    pass(&mut tree, &mut state);
    // The same pixels at another scale, then more of them at the same scale.
    for (width, scale, pixels) in [(80.0, 1.005, 80), (100.0, 1.005, 101)] {
        tree.set_layout_surface(LayoutSurface {
            width,
            height: 60.0,
            scale,
            ..LayoutSurface::default()
        })
        .expect("surface");
        settle(&mut tree);
        let frame = pass(&mut tree, &mut state);
        assert_eq!(frame.stats.emitted, frame.stats.visited);
        assert_eq!(frame.damage, [r(0, 0, pixels, 60)]);
    }
}

#[test]
fn a_new_colour_damages_the_node_and_not_a_child_outside_it() {
    let ink = Rgba::rgb(200, 0, 0);
    let decl = |c: Rgba| {
        colored("root", NodeKind::Panel, Rgba::rgb(250, 250, 250)).child(
            colored("g", NodeKind::Container, c).child(colored("k", NodeKind::Container, ink)),
        )
    };
    let mut tree = build(&decl(Rgba::rgb(1, 1, 1)), 60.0, 60.0, 1.0);
    let root = tree.root().expect("root");
    let g = child(&tree, root, "g");
    let k = child(&tree, g, "k");
    sized(&mut tree, g, 10.0, 10.0);
    sized(&mut tree, k, 40.0, 40.0);
    settle(&mut tree);
    let mut state = PaintState::new();
    pass(&mut tree, &mut state);
    tree.reconcile(&decl(Rgba::rgb(2, 2, 2))).expect("declares");
    settle(&mut tree);
    let frame = pass(&mut tree, &mut state);
    assert!(covers(&frame.damage, [5, 5]), "{:?}", frame.damage);
    assert!(!covers(&frame.damage, [35, 35]), "{:?}", frame.damage);
}

#[test]
fn a_list_in_a_list_moves_by_both_offsets() {
    let ink = Rgba::rgb(200, 0, 0);
    let root = colored("root", NodeKind::Panel, Rgba::rgb(5, 5, 5)).child(
        Decl::named("outer", NodeKind::List).child(
            Decl::named("inner", NodeKind::List).child(colored("leaf", NodeKind::Container, ink)),
        ),
    );
    let mut tree = build(&root, 100.0, 100.0, 1.0);
    let top = tree.root().expect("root");
    let outer = child(&tree, top, "outer");
    let inner = child(&tree, outer, "inner");
    let leaf = child(&tree, inner, "leaf");
    place(&mut tree, outer, r(0, 0, 50, 50));
    sized(&mut tree, inner, 80.0, 80.0);
    sized(&mut tree, leaf, 200.0, 200.0);
    settle(&mut tree);
    let mut state = PaintState::new();
    let leaf_at = |frame: &PaintFrame| {
        frame.list.cmds.iter().find_map(|c| match c {
            DrawCmd::Rect { rect, fill, .. } if *fill == Fill::Solid(ink) => Some([rect.x, rect.y]),
            _ => None,
        })
    };
    let [x, y] = leaf_at(&pass(&mut tree, &mut state)).expect("drawn");
    tree.scroll_by(outer, [5.0, 3.0]).expect("live");
    tree.scroll_by(inner, [10.0, 20.0]).expect("live");
    settle(&mut tree);
    let frame = pass(&mut tree, &mut state);
    assert_eq!(leaf_at(&frame), Some([x - 15, y - 23]));
}

#[test]
fn past_the_most_rectangles_the_nearest_two_merge() {
    // A gap of 100 between all of them, but 60 between the fifth and the sixth.
    let mut damage = Vec::new();
    for i in 0..17 {
        let x = i * 110 - if i > 4 { 40 } else { 0 };
        add_damage(&mut damage, r(x, 0, 10, 10));
    }
    assert_eq!(damage.len(), MAX_DAMAGE_RECTS);
    assert!(damage.contains(&r(440, 0, 80, 10)), "{damage:?}");
    // Two columns whose union is three tenths more than the two stay apart.
    let mut damage = Vec::new();
    add_damage(&mut damage, r(0, 0, 50, 100));
    add_damage(&mut damage, r(80, 0, 50, 100));
    assert_eq!(damage.len(), 2);
}
