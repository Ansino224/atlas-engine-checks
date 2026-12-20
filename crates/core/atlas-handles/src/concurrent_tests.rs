//! Tests of `concurrent`.

use std::collections::HashSet;

use super::ConcurrentHandleTable;
use crate::{Handle, HandleTable};

/// Small seeded generator (xorshift64*), so schedules are reproducible.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Create(u64),
    Remove(usize),
    Read(usize),
    ReadStale(usize),
}

/// One recorded interleaving: the logical thread of every operation, in execution order.
fn schedule(rng: &mut Rng, threads: usize, steps: usize) -> Vec<(usize, Op)> {
    (0..steps)
        .map(|_| {
            let thread = rng.below(threads);
            let op = match rng.below(4) {
                0 | 1 => Op::Create(rng.next()),
                2 => Op::Remove(rng.next() as usize),
                _ if rng.below(2) == 0 => Op::Read(rng.next() as usize),
                _ => Op::ReadStale(rng.next() as usize),
            };
            (thread, op)
        })
        .collect()
}

#[test]
fn concurrent_table_matches_the_single_thread_oracle_on_random_schedules() {
    for seed in 1..=200_u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let threads = 1 + rng.below(8);
        let table = ConcurrentHandleTable::<u64>::new("model");
        let mut oracle = HandleTable::<u64>::new("oracle");
        // Live handles per logical thread, as (concurrent, oracle) pairs; removed ones.
        let mut live: Vec<Vec<(Handle<u64>, Handle<u64>)>> = vec![Vec::new(); threads];
        let mut dead: Vec<(Handle<u64>, Handle<u64>)> = Vec::new();
        for (thread, op) in schedule(&mut rng, threads, 300) {
            match op {
                Op::Create(value) => {
                    let handle = table.create_on_lane(thread, value);
                    live[thread].push((handle, oracle.create(value)));
                }
                Op::Remove(pick) if !live[thread].is_empty() => {
                    let at = pick % live[thread].len();
                    let (handle, twin) = live[thread].swap_remove(at);
                    assert_eq!(table.remove(handle).unwrap(), oracle.remove(twin).unwrap());
                    dead.push((handle, twin));
                }
                Op::Read(pick) if !live[thread].is_empty() => {
                    let (handle, twin) = live[thread][pick % live[thread].len()];
                    assert_eq!(table.get_cloned(handle), oracle.get(twin).copied());
                }
                Op::ReadStale(pick) if !dead.is_empty() => {
                    let (handle, twin) = dead[pick % dead.len()];
                    assert_eq!(table.get_cloned(handle), None);
                    assert_eq!(oracle.get(twin), None);
                    assert!(table.remove(handle).is_err());
                }
                _ => {}
            }
            assert_eq!(table.len(), oracle.len());
        }
        let total: usize = live.iter().map(Vec::len).sum();
        assert_eq!(table.len(), total, "seed {seed}");
        for (handle, twin) in live.iter().flatten() {
            assert_eq!(table.get_cloned(*handle), oracle.get(*twin).copied());
        }
        for (handle, _) in dead {
            assert!(!table.contains(handle), "seed {seed}");
        }
    }
}

#[test]
fn stale_handles_are_rejected_after_remove_and_reuse_across_threads() {
    let table = ConcurrentHandleTable::<u32>::new("t");
    let old: Vec<Handle<u32>> = (0..64).map(|i| table.create(i)).collect();
    for handle in &old {
        table.remove(*handle).unwrap();
    }
    std::thread::scope(|scope| {
        for lane in 0..8 {
            let table = &table;
            let old = &old;
            scope.spawn(move || {
                for round in 0..500_u32 {
                    let fresh = table.create_on_lane(lane, round);
                    assert_eq!(table.get_cloned(fresh), Some(round));
                    for handle in old {
                        assert_eq!(table.get_cloned(*handle), None);
                        assert!(table.remove(*handle).is_err());
                    }
                    table.remove(fresh).unwrap();
                    assert!(table.remove(fresh).is_err());
                    assert_eq!(table.get_cloned(fresh), None);
                }
            });
        }
    });
    table.finish().unwrap();
}

#[test]
fn no_two_live_handles_are_equal() {
    let table = ConcurrentHandleTable::<usize>::new("t");
    let mut all: Vec<Handle<usize>> = Vec::new();
    let mut rng = Rng(7);
    for step in 0..5000 {
        if all.is_empty() || rng.below(3) != 0 {
            all.push(table.create_on_lane(rng.below(20), step));
        } else {
            let at = rng.below(all.len());
            table.remove(all.swap_remove(at)).unwrap();
        }
        let distinct: HashSet<Handle<usize>> = all.iter().copied().collect();
        assert_eq!(distinct.len(), all.len());
    }
}

#[test]
fn leak_report_counts_live_entries_of_the_concurrent_table() {
    let table = ConcurrentHandleTable::<u8>::new("leaky");
    let first = table.create_on_lane(1, 1);
    let second = table.create_on_lane(5, 2);
    let held = table.reserve_on_lane(7);
    let held_too = table.reserve_on_lane(9);
    let report = table.leak_report();
    assert_eq!(
        (report.live, report.reserved, report.table),
        (2, 2, "leaky")
    );
    assert_eq!((table.len(), table.reserved_len()), (2, 2));
    table.remove(first).unwrap();
    table.insert(held, 3).unwrap();
    assert!(table
        .insert(held, 4)
        .unwrap_err()
        .to_string()
        .contains("HANDLE-0002"));
    assert_eq!(table.get_cloned(held), Some(3));
    let report = table.leak_report();
    assert_eq!((report.live, report.reserved), (2, 1));
    let leaked = table.finish().unwrap_err().to_string();
    assert!(
        leaked.contains("HANDLE-0003") && leaked.contains("leaky"),
        "{leaked}"
    );
    let table = ConcurrentHandleTable::<u8>::new("clean");
    let entry = table.create(1);
    let spare = table.reserve();
    table.remove(entry).unwrap();
    table.release(spare).unwrap();
    assert!(table.release(spare).is_err());
    assert!(table.leak_report().is_clean());
    let _ = (second, held_too);
    table.finish().unwrap();
}

#[test]
fn errors_name_the_handle_the_caller_holds() {
    let table = ConcurrentHandleTable::<u8>::new("t");
    let handle = table.create_on_lane(3, 1);
    table.remove(handle).unwrap();
    let text = table.remove(handle).unwrap_err().to_string();
    assert!(text.contains(&handle.index().to_string()), "{text}");
    assert!(table.with(handle, |_| ()).is_none());
    assert!(table.with_mut(handle, |_| ()).is_none());
}

#[test]
fn many_threads_create_remove_and_read_without_losing_an_entry() {
    const THREADS: usize = 12;
    const ROUNDS: usize = 20_000;
    let table = ConcurrentHandleTable::<u64>::new("stress");
    let kept: Vec<Vec<(Handle<u64>, u64)>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..THREADS)
            .map(|id| {
                let table = &table;
                scope.spawn(move || {
                    let mut rng = Rng(id as u64 + 1);
                    let mut mine: Vec<(Handle<u64>, u64)> = Vec::new();
                    let mut gone: Vec<Handle<u64>> = Vec::new();
                    for round in 0..ROUNDS {
                        let value = ((id as u64) << 32) | round as u64;
                        match rng.below(3) {
                            0 => mine.push((table.create(value), value)),
                            1 if !mine.is_empty() => {
                                let (handle, expect) = mine.swap_remove(rng.below(mine.len()));
                                assert_eq!(table.remove(handle).unwrap(), expect);
                                gone.push(handle);
                            }
                            _ if !mine.is_empty() => {
                                let (handle, expect) = mine[rng.below(mine.len())];
                                assert_eq!(table.get_cloned(handle), Some(expect));
                            }
                            _ => {}
                        }
                        if let Some(handle) = gone.last() {
                            assert_eq!(table.get_cloned(*handle), None);
                        }
                    }
                    for handle in gone {
                        assert!(!table.contains(handle));
                    }
                    mine
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).collect()
    });
    let total: usize = kept.iter().map(Vec::len).sum();
    assert_eq!(table.len(), total);
    let mut seen = HashSet::new();
    for (handle, value) in kept.iter().flatten() {
        assert!(seen.insert(*handle), "duplicate live handle");
        assert_eq!(table.get_cloned(*handle), Some(*value));
    }
    for (handle, _) in kept.iter().flatten() {
        table.remove(*handle).unwrap();
    }
    table.finish().unwrap();
}

#[test]
fn the_lane_picks_the_shard_named_by_the_low_index_bits() {
    let table = ConcurrentHandleTable::<u8>::new("t");
    for lane in 0..40 {
        let handle = table.create_on_lane(lane, 0);
        assert_eq!(handle.index() & 15, (lane % 16) as u32);
        let reserved = table.reserve_on_lane(lane);
        assert_eq!(reserved.index() & 15, (lane % 16) as u32);
        table.release(reserved).unwrap();
        table.remove(handle).unwrap();
    }
}
