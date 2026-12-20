//! Tests of the records the rays read.

use super::{Source, LANES};
use crate::{BoxN, Bvh};

#[test]
fn the_stack_has_room_for_the_worst_order_of_the_children() {
    // Uneven on purpose: each group of boxes is three times as far as the one before.
    let items: Vec<(BoxN<2>, u32)> = (0..3000_u16)
        .map(|i| {
            let at = atlas_math::Real::from(i % 60)
                + atlas_math::Real::from(3.0_f32).powi(i32::from(i / 60 % 20));
            (BoxN::new([at, 0.0], [at + 0.5, 1.0]), u32::from(i))
        })
        .collect();
    let bvh = Bvh::build(&items);
    let tree = bvh.tree();
    let shape = tree.shape();
    let mut need = 0;
    // Every way down, with all the other children of each record still waiting.
    let mut paths = vec![(0_usize, 0_usize)];
    while let Some((record, waiting)) = paths.pop() {
        if let Source::Inner { node, record } = &shape.sources[record] {
            let used = node.iter().filter(|&&n| n != u32::MAX).count();
            need = need.max(waiting + used);
            for below in &record[..used] {
                paths.push((*below as usize, waiting + used - 1));
            }
        }
    }
    assert!(need > LANES);
    assert_eq!(shape.stack, need);
}
