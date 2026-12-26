//! The check sees what stays and nothing else, and the allocator keeps the system's behaviour.

use std::collections::VecDeque;

use crate::{asked, flat, flat_after, process_handles, Counting};

#[global_allocator]
static COUNTING: Counting = Counting;

#[test]
fn a_cycle_that_keeps_nothing_is_flat() {
    let figures = flat(500, String::new, |text| {
        text.clear();
        text.push_str(&vec!["word"; 20].join(" "));
    })
    .unwrap();
    assert!(figures.to_string().starts_with("2000 cycles"), "{figures}");
}

#[test]
fn a_bounded_cache_is_flat_once_it_is_full() {
    flat(300, VecDeque::new, |kept: &mut VecDeque<Vec<u8>>| {
        kept.push_back(vec![0; 100]);
        if kept.len() > 200 {
            kept.pop_front();
        }
    })
    .unwrap();
}

#[test]
fn a_cache_emptied_before_the_reading_does_not_count_and_a_list_beside_it_does() {
    let kept: (Vec<Vec<u8>>, Vec<Vec<u8>>) = (Vec::new(), Vec::new());
    let leak = flat_after(
        100,
        || kept,
        |(cache, list)| {
            cache.push(vec![0; 100]);
            cache.push(vec![0; 100]);
            list.push(vec![0; 10]);
        },
        |(cache, _)| cache.clear(),
    )
    .unwrap_err()
    .to_string();
    assert!(leak.contains(" 1.000 blocks"), "only the list: {leak}");
}

/// Up at each of the first three readings (after 10, 20 and 40 cycles), but not more and more.
#[test]
fn memory_that_goes_up_and_down_is_flat() {
    let measured = flat(
        10,
        || (0, Vec::new()),
        |(n, wave): &mut (u32, Vec<u8>)| {
            *n += 1;
            let size = match *n {
                0..=10 => 1000,
                11..=20 => 2000,
                21..=40 => 3000,
                _ => 3000 + (*n as usize % 7) * 100,
            };
            *wave = vec![0; size];
        },
    )
    .unwrap();
    assert!(
        measured.to_string().starts_with("80 cycles"),
        "the third span decided: {measured}"
    );
}

/// Up at each of the first four readings (after 10, 20, 40 and 80 cycles) and then no more: what
/// has a bound can reach it late.
#[test]
fn a_bound_reached_late_is_flat() {
    let measured = flat(
        10,
        || (0, Vec::new()),
        |(n, room): &mut (u32, Vec<u8>)| {
            *n += 1;
            let size = match *n {
                0..=10 => 1000,
                11..=20 => 2000,
                21..=40 => 3000,
                _ => 5000,
            };
            *room = vec![0; size];
        },
    )
    .unwrap();
    let measured = measured.to_string();
    assert!(measured.starts_with("160 cycles"), "{measured}");
    assert!(measured.ends_with("last span: none"), "{measured}");
}

/// Something large made once in the first cycles read does not hide the few bytes each cycle keeps.
#[test]
fn a_small_leak_after_a_large_first_use_is_told() {
    let mut n = 0;
    let leak = flat(2, Vec::new, |kept: &mut Vec<Vec<u8>>| {
        n += 1;
        kept.reserve_exact(1);
        kept.push(vec![0; if n == 3 { 4096 } else { 8 }]);
    });
    let told = leak.unwrap_err().to_string();
    assert!(told.contains("a cycle keeps memory"), "{told}");
}

/// More of them at each reading: they are gone a little later.
#[test]
fn threads_on_their_way_out_are_no_leak() {
    flat(
        2,
        || (),
        |()| {
            let kept = vec![1_u8; 10_000];
            drop(std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(50));
                drop(kept);
            }));
        },
    )
    .unwrap();
}

#[test]
fn a_leak_says_the_sizes_of_the_blocks_that_stay() {
    let room = || Vec::with_capacity(2000);
    let leak = flat(50, room, |kept: &mut Vec<Vec<u8>>| {
        kept.push(vec![1; 1234]);
        kept.push(vec![1; 70_000]);
    })
    .unwrap_err()
    .to_string();
    assert!(leak.contains("+400 of 1234 bytes"), "{leak}");
    assert!(leak.contains("+400 of 65535 bytes or more"), "{leak}");
}

#[test]
fn a_list_that_only_grows_is_a_leak_and_its_place_is_told() {
    // Four bytes a cycle, and its room doubles only now and then.
    let leak = flat(500, Vec::new, |list: &mut Vec<u32>| list.push(1)).unwrap_err();
    assert!(leak.to_string().contains("a cycle keeps memory"), "{leak}");
}

#[test]
fn a_block_per_cycle_is_told_with_the_code_that_asked_for_it() {
    #[inline(never)]
    fn keep_one(kept: &mut Vec<Vec<u8>>) {
        kept.push(vec![1; 40]);
    }
    let leak = flat(100, Vec::new, keep_one).unwrap_err();
    assert!(leak.to_string().contains("keep_one"), "{leak}");
}

#[test]
fn a_file_left_open_is_a_leak() {
    if process_handles().is_none() {
        return;
    }
    let open = || std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
    flat(50, || (), |()| drop(open())).unwrap();
}

#[test]
fn a_handle_that_stays_is_a_leak() {
    if process_handles().is_none() {
        return;
    }
    // With room for all of them, only the handles grow.
    let room = || Vec::with_capacity(1000);
    let leak = flat(50, room, |files| {
        files.push(std::fs::File::open(std::env::current_exe().unwrap()).unwrap());
    })
    .unwrap_err();
    assert!(leak.to_string().contains("1.000 handles"), "{leak}");
}

#[test]
fn a_cycle_that_fails_is_not_flat() {
    let leak = flat(
        10,
        || (),
        |()| assert!(std::hint::black_box(false), "the cycle broke"),
    );
    assert!(leak.unwrap_err().to_string().contains("the cycle broke"));
}

#[test]
fn an_open_file_is_one_handle_more() {
    // Other tests of this binary open and close handles meanwhile, so many are opened at once.
    let Some(before) = process_handles() else {
        return;
    };
    let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
    let files: Vec<_> = (0..500).map(|_| file.try_clone().unwrap()).collect();
    assert!(process_handles().unwrap() >= before + 400);
    drop(files);
}

#[test]
fn random_requests_through_it_keep_their_bytes() {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let mut blocks: Vec<(u8, Vec<u8>)> = Vec::new();
    for _ in 0..20_000 {
        match next(4) {
            0 => blocks.push((0, vec![0; next(5000)])),
            1 => {
                let fill = next(256) as u8;
                let size = next(300);
                blocks.push((fill, std::iter::repeat_n(fill, size).collect()));
            }
            2 if !blocks.is_empty() => {
                let at = next(blocks.len());
                let (fill, block) = &mut blocks[at];
                block.resize(next(9000), *fill);
                block.shrink_to_fit();
            }
            _ if !blocks.is_empty() => {
                let at = next(blocks.len());
                let (fill, block) = blocks.swap_remove(at);
                assert!(block.iter().all(|b| *b == fill));
            }
            _ => {}
        }
    }
    assert!(blocks.iter().all(|(fill, b)| b.iter().all(|x| x == fill)));
}

#[test]
fn an_aligned_block_keeps_its_alignment() {
    #[repr(align(256))]
    struct Wide(#[expect(dead_code, reason = "its place is what counts")] [u8; 256]);
    let blocks: Vec<Box<Wide>> = (0..64).map(|_| Box::new(Wide([7; 256]))).collect();
    for block in &blocks {
        assert_eq!(std::ptr::from_ref(&**block).addr() % 256, 0);
    }
}

/// The fewest requests of many tries: other tests of this program ask at the same time.
fn requests(mut of: impl FnMut()) -> u64 {
    let tries = (0..2_000).map(|_| {
        let before = asked();
        of();
        asked() - before
    });
    tries.min().unwrap()
}

#[test]
fn a_block_that_grows_is_asked_for_again() {
    assert_eq!(requests(|| ()), 0);
    let one = || Vec::<u64>::with_capacity(4);
    assert_eq!(requests(|| drop(std::hint::black_box(one()))), 1);
    let grown = || {
        let mut list = std::hint::black_box(one());
        list.reserve_exact(1_000);
        drop(std::hint::black_box(list));
    };
    assert_eq!(requests(grown), 2);
    assert_eq!(requests(|| drop(std::hint::black_box(vec![0_u8; 64]))), 1);
}
