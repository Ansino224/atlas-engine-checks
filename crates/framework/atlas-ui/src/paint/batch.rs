//! Batching rules (ui-runtime 12.2): a pure function over a list.
//!
//! A batch is a set of commands with the same key (kind, texture, clip state, opacity group)
//! drawn together. Commands are reordered only under one guarantee: a command may join an
//! earlier batch of its key only when its bounds overlap **no** command of the batches it
//! would hop over (a conservative union per batch), so two commands that touch the same pixel
//! never swap. An opacity group is a barrier: nothing hops across its push or pop. Clip states
//! are interned, so two separate pushes of equal clips share a state. At most
//! [`MAX_LOOKBACK`] batches are searched back.

use std::collections::BTreeMap;

use crate::layout::PhysRect;
use crate::paint::geom::{overlaps, union};
use crate::paint::list::{DrawCmd, DrawList, Radii};

/// How many earlier batches a command looks at when searching for its own.
pub const MAX_LOOKBACK: usize = 32; // fixed: the search cost per command is bounded, a miss only costs one more batch

/// What kind of pipeline draws a batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BatchKind {
    /// Rectangles and borders.
    Quad,
    /// Shadows.
    Shadow,
    /// Images.
    Image,
    /// Glyph runs.
    Glyphs,
    /// Lines and polylines.
    Lines,
    /// Transparent boxes of see-through nodes (a replace, not a blend).
    Clear,
}

/// One clip of a clip state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ClipEntry {
    /// `[x, y, w, h]`.
    pub rect: [i32; 4],
    /// Corner radii.
    pub radii: Radii,
}

/// A run of commands drawn together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Batch {
    /// The pipeline.
    pub kind: BatchKind,
    /// The texture (image handle plus one), 0 for none.
    pub texture: u32,
    /// Index into [`BatchPlan::clips`].
    pub clip: u32,
    /// The innermost opacity group (0 for none).
    pub layer: u32,
    /// First entry in [`BatchPlan::order`].
    pub first: u32,
    /// How many commands.
    pub len: u32,
}

/// One step of a plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanItem {
    /// Draw a batch.
    Batch(Batch),
    /// Start a group under this clip state.
    PushOpacity {
        /// The opacity.
        alpha: u8,
        /// Index into [`BatchPlan::clips`].
        clip: u32,
    },
    /// End a group.
    PopOpacity,
}

/// The list regrouped into batches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BatchPlan {
    /// The steps in order.
    pub items: Vec<PlanItem>,
    /// Command indices of the list, grouped by batch.
    pub order: Vec<u32>,
    /// The clip states.
    pub clips: Vec<Vec<ClipEntry>>,
}

impl BatchPlan {
    /// The number of batches.
    #[must_use]
    pub fn batch_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| matches!(i, PlanItem::Batch(_)))
            .count()
    }
}

struct Open {
    key: (BatchKind, u32, u32, u32),
    cmds: Vec<u32>,
    bounds: PhysRect,
}

enum Step {
    Batch(usize),
    Push(u8, u32),
    Pop,
}

fn kind_of(cmd: &DrawCmd) -> Option<(BatchKind, u32)> {
    match cmd {
        DrawCmd::Rect { .. } | DrawCmd::Border { .. } => Some((BatchKind::Quad, 0)),
        DrawCmd::Shadow { .. } => Some((BatchKind::Shadow, 0)),
        DrawCmd::Image { image, .. } => Some((BatchKind::Image, image.0.saturating_add(1))),
        DrawCmd::GlyphRun { .. } => Some((BatchKind::Glyphs, 0)),
        DrawCmd::Line { .. } | DrawCmd::Polyline { .. } => Some((BatchKind::Lines, 0)),
        DrawCmd::Clear { .. } => Some((BatchKind::Clear, 0)),
        _ => None,
    }
}

fn intern(
    map: &mut BTreeMap<Vec<ClipEntry>, u32>,
    clips: &mut Vec<Vec<ClipEntry>>,
    stack: &[ClipEntry],
) -> u32 {
    if let Some(id) = map.get(stack) {
        return *id;
    }
    let id = u32::try_from(clips.len()).unwrap_or(u32::MAX);
    clips.push(stack.to_vec());
    map.insert(stack.to_vec(), id);
    id
}

/// Groups the commands of a list into batches.
#[must_use]
pub fn plan_batches(list: &DrawList) -> BatchPlan {
    let mut plan = BatchPlan::default();
    let mut map = BTreeMap::new();
    let mut stack: Vec<ClipEntry> = Vec::new();
    let mut clip = intern(&mut map, &mut plan.clips, &stack);
    let mut layers: Vec<u32> = Vec::new();
    let mut next_layer = 1u32;
    let mut open: Vec<Open> = Vec::new();
    let mut steps: Vec<Step> = Vec::new();
    let mut floor = 0usize;
    for (index, cmd) in list.cmds.iter().enumerate() {
        let id = u32::try_from(index).unwrap_or(u32::MAX);
        match *cmd {
            DrawCmd::PushClip { rect, radii } => {
                stack.push(ClipEntry {
                    rect: [rect.x, rect.y, rect.w, rect.h],
                    radii,
                });
                clip = intern(&mut map, &mut plan.clips, &stack);
            }
            DrawCmd::PopClip => {
                if stack.pop().is_some() {
                    clip = intern(&mut map, &mut plan.clips, &stack);
                }
            }
            DrawCmd::PushOpacity { alpha } => {
                steps.push(Step::Push(alpha, clip));
                floor = steps.len();
                layers.push(next_layer);
                next_layer += 1;
            }
            DrawCmd::PopOpacity => {
                if layers.pop().is_some() {
                    steps.push(Step::Pop);
                    floor = steps.len();
                }
            }
            _ => {
                let Some((kind, texture)) = kind_of(cmd) else {
                    continue;
                };
                let key = (kind, texture, clip, layers.last().copied().unwrap_or(0));
                let bounds = cmd.bounds(&list.points);
                let mut target = None;
                let mut seen = 0;
                for at in (floor..steps.len()).rev() {
                    let Step::Batch(b) = steps[at] else {
                        break;
                    };
                    if open[b].key == key {
                        target = Some(b);
                        break;
                    }
                    seen += 1;
                    if seen >= MAX_LOOKBACK || bounds.is_some_and(|r| overlaps(open[b].bounds, r)) {
                        break;
                    }
                }
                let b = target.unwrap_or_else(|| {
                    open.push(Open {
                        key,
                        cmds: Vec::new(),
                        bounds: PhysRect::default(),
                    });
                    steps.push(Step::Batch(open.len() - 1));
                    open.len() - 1
                });
                open[b].cmds.push(id);
                if let Some(r) = bounds {
                    open[b].bounds = union(open[b].bounds, r);
                }
            }
        }
    }
    for step in steps {
        plan.items.push(match step {
            Step::Push(alpha, clip) => PlanItem::PushOpacity { alpha, clip },
            Step::Pop => PlanItem::PopOpacity,
            Step::Batch(b) => {
                let o = &open[b];
                let first = u32::try_from(plan.order.len()).unwrap_or(u32::MAX);
                plan.order.extend_from_slice(&o.cmds);
                PlanItem::Batch(Batch {
                    kind: o.key.0,
                    texture: o.key.1,
                    clip: o.key.2,
                    layer: o.key.3,
                    first,
                    len: u32::try_from(o.cmds.len()).unwrap_or(u32::MAX),
                })
            }
        });
    }
    plan
}
