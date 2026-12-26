//! Batching rules: grouping by key, the order guarantees and the barriers.

use atlas_ui_style::Rgba;

use crate::paint::list::{DrawCmd, DrawList, Fill, Filter, Fit, GlyphRunId, ImageHandle};
use crate::paint::tests_soft::{r, solid};
use crate::paint::{plan_batches, BatchKind, BatchPlan, PlanItem};

const C: Rgba = Rgba::rgb(10, 20, 30);

fn list(cmds: &[DrawCmd]) -> DrawList {
    DrawList {
        cmds: cmds.to_vec(),
        points: Vec::new(),
    }
}

fn image(x: i32, y: i32, handle: u32) -> DrawCmd {
    DrawCmd::Image {
        rect: r(x, y, 4, 4),
        image: ImageHandle(handle),
        uv: [0, 0, 1 << 16, 1 << 16],
        tint: C,
        fit: Fit::Stretch,
        filter: Filter::Nearest,
    }
}

fn glyph(x: i32, y: i32) -> DrawCmd {
    DrawCmd::GlyphRun {
        origin: [x, y],
        color: C,
        run: GlyphRunId(1),
        clip: r(x, y, 20, 8),
    }
}

fn push(x: i32) -> DrawCmd {
    DrawCmd::PushClip {
        rect: r(x, 0, 50, 50),
        radii: [0; 4],
    }
}

/// The command indices in plan order, per batch.
fn groups(plan: &BatchPlan) -> Vec<Vec<u32>> {
    plan.items
        .iter()
        .filter_map(|i| match i {
            PlanItem::Batch(b) => {
                Some(plan.order[b.first as usize..(b.first + b.len) as usize].to_vec())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn adjacent_compatible_commands_form_one_batch() {
    let l = list(&[
        solid(r(0, 0, 4, 4), [0; 4], C),
        solid(r(10, 0, 4, 4), [2; 4], C),
        solid(r(20, 0, 4, 4), [0; 4], C),
    ]);
    let plan = plan_batches(&l);
    assert_eq!(plan.batch_count(), 1);
    assert_eq!(groups(&plan), vec![vec![0, 1, 2]]);
    assert!(matches!(&plan.items[0], PlanItem::Batch(b) if b.kind == BatchKind::Quad));
}

#[test]
fn a_hundred_buttons_in_the_same_state_are_two_batches() {
    let mut cmds = Vec::new();
    for i in 0..100 {
        let y = i * 12;
        cmds.push(solid(r(0, y, 60, 10), [2; 4], C));
        cmds.push(DrawCmd::Border {
            rect: r(0, y, 60, 10),
            widths: [1; 4],
            radii: [2; 4],
            color: C,
        });
        cmds.push(glyph(4, y + 1));
    }
    let plan = plan_batches(&list(&cmds));
    assert_eq!(plan.batch_count(), 2);
}

#[test]
fn textures_and_clips_split_batches_equal_ones_merge() {
    let same = plan_batches(&list(&[image(0, 0, 1), image(10, 0, 1)]));
    assert_eq!(same.batch_count(), 1);
    let other = plan_batches(&list(&[image(0, 0, 1), image(10, 0, 2)]));
    assert_eq!(other.batch_count(), 2);

    let clipped = |a, b| {
        list(&[
            push(a),
            solid(r(0, 0, 4, 4), [0; 4], C),
            DrawCmd::PopClip,
            push(b),
            solid(r(10, 0, 4, 4), [0; 4], C),
            DrawCmd::PopClip,
        ])
    };
    assert_eq!(
        plan_batches(&clipped(0, 0)).batch_count(),
        1,
        "equal clip states merge"
    );
    assert_eq!(
        plan_batches(&clipped(0, 1)).batch_count(),
        2,
        "different clips do not"
    );
}

#[test]
fn an_overlapping_command_never_crosses_the_one_it_overlaps() {
    let l = list(&[
        solid(r(0, 0, 10, 10), [0; 4], C),
        image(5, 5, 1),
        solid(r(6, 6, 3, 3), [0; 4], C),
    ]);
    let plan = plan_batches(&l);
    assert_eq!(groups(&plan), vec![vec![0], vec![1], vec![2]]);
}

#[test]
fn a_disjoint_command_hops_over_others_to_join_its_batch() {
    let l = list(&[
        solid(r(0, 0, 10, 10), [0; 4], C),
        image(100, 0, 1),
        solid(r(20, 0, 4, 4), [0; 4], C),
    ]);
    let plan = plan_batches(&l);
    assert_eq!(groups(&plan), vec![vec![0, 2], vec![1]]);
}

#[test]
fn an_opacity_group_is_a_barrier() {
    let l = list(&[
        solid(r(0, 0, 4, 4), [0; 4], C),
        DrawCmd::PushOpacity { alpha: 100 },
        solid(r(20, 0, 4, 4), [0; 4], C),
        DrawCmd::PopOpacity,
        solid(r(40, 0, 4, 4), [0; 4], C),
    ]);
    let plan = plan_batches(&l);
    assert_eq!(plan.batch_count(), 3);
    assert!(matches!(
        plan.items[1],
        PlanItem::PushOpacity { alpha: 100, .. }
    ));
    assert!(matches!(plan.items[3], PlanItem::PopOpacity));
}

#[test]
fn every_command_is_planned_exactly_once() {
    let l = list(&[
        push(0),
        solid(r(0, 0, 10, 10), [0; 4], C),
        image(5, 5, 1),
        DrawCmd::PopClip,
        glyph(0, 30),
        DrawCmd::Line {
            a: [0, 0],
            b: [9, 9],
            width: 1,
            color: C,
        },
        solid(r(60, 0, 4, 4), [0; 4], C),
    ]);
    let plan = plan_batches(&l);
    let mut seen: Vec<u32> = plan.order.clone();
    seen.sort_unstable();
    let drawing: Vec<u32> = [1u32, 2, 4, 5, 6].to_vec();
    assert_eq!(seen, drawing);
    assert!(
        plan.clips.iter().any(Vec::is_empty),
        "the state without a clip exists"
    );
}

#[test]
fn fills_with_gradients_are_quads_too() {
    let g = crate::paint::Gradient::vertical(4, &[C, C]).expect("a gradient");
    let l = list(&[
        DrawCmd::Rect {
            rect: r(0, 0, 4, 4),
            radii: [0; 4],
            fill: Fill::Linear(g),
        },
        solid(r(10, 0, 4, 4), [0; 4], C),
    ]);
    assert_eq!(plan_batches(&l).batch_count(), 1);
}
