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

#[test]
fn what_is_kept_in_tree_order_answers_like_the_boxes_after_a_refit() {
    let jobs = atlas_jobs::JobSystem::new(3).unwrap();
    let row = |shift: u16| -> Vec<(BoxN<2>, u32)> {
        (0..5000_u16)
            .map(|i| {
                let at = |n: u16| atlas_math::Real::from(n);
                let min = [at(i % 71 * 3 + shift), at(i / 71 * 2)];
                (
                    BoxN::new(min, [min[0] + 1.0, min[1] + 1.0]),
                    u32::from(i) * 2,
                )
            })
            .collect()
    };
    let mut bvh = Bvh::build(&row(0));
    let mut kept: Vec<BoxN<2>> = Vec::new();
    for shift in [0, 1] {
        let boxes = row(shift);
        if shift > 0 {
            bvh.refit(|id| boxes[id as usize / 2].0);
        }
        bvh.map_places(&jobs, &mut kept, |id| boxes[id as usize / 2].0);
        assert_eq!(kept.len(), boxes.len());
        for i in 0..300_u16 {
            let origin = [atlas_math::Real::from(i), -5.0];
            let dir = [atlas_math::Real::from(i % 7) - 3.0, 4.0];
            let by_place = bvh.raycast_places(origin, dir, 60.0, |place, ray, limit| {
                let id = boxes.iter().find(|(b, _)| *b == kept[place])?.1;
                Some((id, ray.enter(&kept[place], limit)?))
            });
            assert_eq!(
                by_place,
                bvh.raycast(origin, dir, 60.0),
                "ray {i}, shift {shift}"
            );
        }
    }
    Bvh::<2>::build(&[]).map_places(&jobs, &mut kept, |_| unreachable!());
    assert!(kept.is_empty());
}
