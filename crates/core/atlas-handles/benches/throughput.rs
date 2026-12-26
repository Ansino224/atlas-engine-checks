//! Create and remove throughput: the single-thread table, the sharded concurrent table and one
//! `Mutex` around the single-thread table (the baseline the shards must beat), at 1 and 12 threads.
//! Each thread creates a batch of entries and removes them all, many times; one item is one
//! create or one remove.

use std::sync::Mutex;

use atlas_handles::{ConcurrentHandleTable, HandleTable};
use divan::counter::ItemsCount;

const BATCH: usize = 1024;
const ROUNDS: usize = 256;
const OPS_PER_THREAD: usize = BATCH * ROUNDS * 2;

fn main() {
    divan::main();
}

#[divan::bench]
fn single_thread_table(bencher: divan::Bencher<'_, '_>) {
    bencher
        .counter(ItemsCount::new(OPS_PER_THREAD))
        .bench_local(|| {
            let mut table = HandleTable::<u64>::new("bench");
            let mut live = Vec::with_capacity(BATCH);
            for round in 0..ROUNDS {
                for i in 0..BATCH {
                    live.push(table.create((round + i) as u64));
                }
                for handle in live.drain(..) {
                    divan::black_box(table.remove(handle).ok());
                }
            }
        });
}

fn run_threads(threads: usize, work: impl Fn() + Sync) {
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(&work);
        }
    });
}

#[divan::bench(args = [1, 12])]
fn concurrent_table(bencher: divan::Bencher<'_, '_>, threads: usize) {
    bencher
        .counter(ItemsCount::new(OPS_PER_THREAD * threads))
        .bench_local(|| {
            let table = ConcurrentHandleTable::<u64>::new("bench");
            run_threads(threads, || {
                let mut live = Vec::with_capacity(BATCH);
                for round in 0..ROUNDS {
                    for i in 0..BATCH {
                        live.push(table.create((round + i) as u64));
                    }
                    for handle in live.drain(..) {
                        divan::black_box(table.remove(handle).ok());
                    }
                }
            });
        });
}

#[divan::bench(args = [1, 12])]
fn one_mutex_around_the_single_table(bencher: divan::Bencher<'_, '_>, threads: usize) {
    bencher
        .counter(ItemsCount::new(OPS_PER_THREAD * threads))
        .bench_local(|| {
            let table = Mutex::new(HandleTable::<u64>::new("bench"));
            run_threads(threads, || {
                let mut live = Vec::with_capacity(BATCH);
                for round in 0..ROUNDS {
                    for i in 0..BATCH {
                        if let Ok(mut guard) = table.lock() {
                            live.push(guard.create((round + i) as u64));
                        }
                    }
                    for handle in live.drain(..) {
                        if let Ok(mut guard) = table.lock() {
                            divan::black_box(guard.remove(handle).ok());
                        }
                    }
                }
            });
        });
}
