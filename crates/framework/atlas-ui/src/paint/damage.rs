//! Damage rectangles: the merge rule.
//!
//! A rectangle added to the list merges with an existing one when they **touch or overlap**, or
//! when painting their union wastes little: the pixels of the union that belong to neither are
//! at most [`MERGE_WASTE_PX`], or at most a quarter of the pixels of the two. The merge repeats
//! while the grown rectangle still qualifies against another. The list never holds more than
//! [`MAX_DAMAGE_RECTS`]: past that, the pair whose union wastes least is merged. Merging only
//! enlarges, so the damage always covers every input rectangle.

use crate::layout::PhysRect;
use crate::paint::geom::{area, is_empty, touches, union};

/// The most rectangles a frame keeps.
pub const MAX_DAMAGE_RECTS: usize = 16; // fixed: more rectangles cost more replays than the pixels they save

/// Wasted pixels always tolerated when merging two rectangles.
const MERGE_WASTE_PX: i64 = 512; // fixed: a replay of the list costs more than painting a few hundred extra pixels

/// A merge also happens when the waste is at most one over this part of the two areas.
const MERGE_WASTE_RATIO: i64 = 4; // fixed: waste up to a quarter of the painted area is accepted

fn waste(a: PhysRect, b: PhysRect) -> i64 {
    area(union(a, b)) - area(a) - area(b)
}

fn mergeable(a: PhysRect, b: PhysRect) -> bool {
    touches(a, b) || cheap(a, b)
}

/// Whether painting the union wastes little.
fn cheap(a: PhysRect, b: PhysRect) -> bool {
    let w = waste(a, b);
    w <= MERGE_WASTE_PX || w * MERGE_WASTE_RATIO <= area(a) + area(b)
}

/// Adds a rectangle to the list under the merge rule (empty rectangles are dropped).
pub fn add_damage(list: &mut Vec<PhysRect>, r: PhysRect) {
    add(list, r, mergeable);
}

/// Adds a rectangle to the list, merged only when the union wastes little: the strips around a
/// shifted list touch, and their union would be the whole list.
pub(crate) fn add_apart(list: &mut Vec<PhysRect>, r: PhysRect) {
    add(list, r, cheap);
}

fn add(list: &mut Vec<PhysRect>, r: PhysRect, mergeable: fn(PhysRect, PhysRect) -> bool) {
    if is_empty(r) {
        return;
    }
    let mut r = r;
    while let Some(i) = list.iter().position(|d| mergeable(*d, r)) {
        r = union(list.swap_remove(i), r);
    }
    list.push(r);
    while list.len() > MAX_DAMAGE_RECTS {
        let mut best = (i64::MAX, 0, 1);
        for i in 0..list.len() {
            for j in i + 1..list.len() {
                let w = waste(list[i], list[j]);
                if w < best.0 {
                    best = (w, i, j);
                }
            }
        }
        let b = list.swap_remove(best.2);
        list[best.1] = union(list[best.1], b);
    }
}
