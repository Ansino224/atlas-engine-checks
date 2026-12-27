//! The colours of the links.

use std::collections::BTreeSet;

use super::colours::{Colours, Link, BLOCK};

/// Links between these slots. Slot 0 does not move.
fn links(list: &[(u32, u32)]) -> Vec<Link> {
    let moves = |slot: u32| (slot != 0).then_some(slot);
    list.iter()
        .map(|&(a, b)| Link {
            a: moves(a),
            b: moves(b),
            colour: None,
        })
        .collect()
}

fn colours(links: &[Link]) -> Vec<Option<u8>> {
    links.iter().map(|link| link.colour).collect()
}

/// The links by group and by block, as the solver takes them.
fn blocks(colouring: &Colours) -> Vec<Vec<Vec<u32>>> {
    let mut left = colouring.order();
    let mut block = |&size: &usize| {
        let (now, rest) = left.split_at(size);
        left = rest;
        now.to_vec()
    };
    let groups = colouring.groups();
    let all = groups
        .map(|sizes| sizes.iter().map(&mut block).collect())
        .collect();
    assert!(left.is_empty(), "every link is in a block");
    all
}

#[test]
fn a_chain_on_the_ground_takes_two_colours_and_the_ground_goes_last() {
    let mut links = links(&[(0, 4), (0, 1), (1, 2), (2, 3), (3, 4)]);
    let mut colouring = Colours::default();
    colouring.assign(&mut links, 5);
    assert_eq!(colours(&links), [None, None, Some(0), Some(1), Some(0)]);
    assert_eq!(colouring.order(), [2, 4, 3, 1, 0]);
    assert_eq!((colouring.count(), colouring.serial()), (3, 0));
}

#[test]
fn a_link_keeps_its_colour_while_it_lasts() {
    let mut colouring = Colours::default();
    let mut links_ = links(&[(1, 2), (2, 3), (3, 4)]);
    colouring.assign(&mut links_, 6);
    assert_eq!(colours(&links_), [Some(0), Some(1), Some(0)]);
    // The first is gone and a new one, first in the order, takes what the others leave free.
    links_[0] = links(&[(1, 3)])[0];
    colouring.assign(&mut links_, 6);
    assert_eq!(colours(&links_), [Some(2), Some(1), Some(0)]);
}

/// A body in the middle of `others` bodies, that also stands on ten that do not move.
fn star(others: u32) -> Vec<Link> {
    let mut list: Vec<(u32, u32)> = (0..others).map(|other| (1, other + 2)).collect();
    list.extend([(0, 1); 10]);
    links(&list)
}

#[test]
fn what_finds_no_colour_goes_first_and_the_ground_last() {
    let mut links_ = star(40);
    let mut colouring = Colours::default();
    colouring.assign(&mut links_, 42);
    let mut wanted: Vec<_> = (0..32).map(Some).collect();
    wanted.extend([None; 18]);
    assert_eq!(colours(&links_), wanted);
    assert_eq!((colouring.count(), colouring.serial()), (34, 8));
    let order = colouring.order();
    assert_eq!(order[..8], (32..40).collect::<Vec<u32>>());
    assert_eq!(order[8..40], (0..32).collect::<Vec<u32>>());
    assert_eq!(order[40..], (40..50).collect::<Vec<u32>>());
    // One that had no colour looks again when there is room.
    links_.truncate(20);
    links_.extend(links(&[(1, 31)]));
    colouring.assign(&mut links_, 42);
    assert_eq!(colours(&links_)[20], Some(20));
}

/// However many they are, those without a colour are one block, so one thread solves them.
#[test]
fn the_serial_colour_runs_on_one_thread() {
    let serial = 3 * BLOCK as u32;
    let mut links = star(32 + serial);
    let mut colouring = Colours::default();
    colouring.assign(&mut links, 34 + serial as usize);
    assert_eq!(colouring.serial(), serial as usize);
    let blocks = blocks(&colouring);
    assert_eq!(blocks[0], [(32..32 + serial).collect::<Vec<u32>>()]);
    assert_eq!(colouring.widest(), 1);
}

#[test]
fn a_large_colour_is_cut_and_a_small_one_is_not() {
    for (count, wanted) in [(BLOCK, 1), (BLOCK + 1, 2), (3 * BLOCK, 3)] {
        let list: Vec<_> = (0..count as u32).map(|i| (2 * i + 1, 2 * i + 2)).collect();
        let mut links = links(&list);
        let mut colouring = Colours::default();
        colouring.assign(&mut links, 2 * count + 1);
        assert_eq!(colouring.widest(), wanted, "{count} links");
        assert_eq!(colouring.count(), 1);
    }
}

/// What stands on the ground is cut too, between two bodies and never within one.
#[test]
fn the_ground_is_cut_between_bodies() {
    let per_body = BLOCK / 2 + 1;
    let list: Vec<_> = (0..6 * per_body)
        .map(|i| (0, 1 + (i / per_body) as u32))
        .collect();
    let mut links = links(&list);
    let mut colouring = Colours::default();
    colouring.assign(&mut links, 7);
    let sizes: Vec<_> = blocks(&colouring)[0].iter().map(Vec::len).collect();
    assert_eq!(sizes, [2 * per_body; 3]);
}

/// Numbers that look random and are the same on every run (splitmix64).
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, end: u32) -> u32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % u64::from(end)) as u32
    }
}

/// Property: whatever links come and go, no two of a colour share a moving body, and no two
/// blocks of any group do. So threads that take a block each never meet at a body.
#[test]
fn no_two_links_of_a_colour_share_a_moving_body() {
    for seed in 0..60 {
        let mut numbers = Numbers(seed);
        let bodies = 2 + numbers.below(400);
        let mut colouring = Colours::default();
        let mut links_: Vec<Link> = Vec::new();
        for _ in 0..6 {
            links_.retain(|_| numbers.below(4) > 0);
            for _ in 0..numbers.below(1500) {
                let a = numbers.below(bodies);
                // Slot 0 does not move, and is met more often than the others.
                let b = numbers.below(bodies) * numbers.below(4).min(1);
                if a != b {
                    links_.extend(links(&[(a, b)]));
                }
            }
            let before = colours(&links_);
            colouring.assign(&mut links_, bodies as usize);
            for (before, now) in before.iter().zip(colours(&links_)) {
                assert!(before.is_none() || *before == now, "seed {seed}: kept");
            }
            holds(&colouring, &links_, seed);
        }
    }
}

fn holds(colouring: &Colours, links: &[Link], seed: u64) {
    let blocks = blocks(colouring);
    assert_eq!(blocks.len(), colouring.count());
    let mut order = colouring.order().to_vec();
    order.sort_unstable();
    assert_eq!(order, (0..links.len() as u32).collect::<Vec<u32>>());
    for (number, group) in blocks.iter().enumerate() {
        let mut others = BTreeSet::new();
        for block in group {
            let mut own = BTreeSet::new();
            for &index in block {
                let link = links[index as usize];
                for body in [link.a, link.b].into_iter().flatten() {
                    assert!(!others.contains(&body), "seed {seed}: {link:?}");
                    let first = own.insert(body);
                    assert!(first || link.colour.is_none(), "seed {seed}: {link:?}");
                }
                // Two moving bodies and no colour: only in the one block that goes first.
                let serial = link.colour.is_none() && link.a.is_some() && link.b.is_some();
                assert!(!serial || (number, group.len()) == (0, 1), "seed {seed}");
                let ground = link.a.is_none() || link.b.is_none();
                assert!(!ground || number + 1 == blocks.len(), "seed {seed}");
            }
            others.extend(own);
        }
    }
}
