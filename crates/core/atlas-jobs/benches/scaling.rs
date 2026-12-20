//! Scaling of `parallel_reduce` with the number of threads.

use atlas_jobs::JobSystem;

const N: usize = 1 << 22;

fn main() {
    divan::main();
}

#[divan::bench(args = [1, 2, 4, 8, 12])]
fn parallel_reduce_threads(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let Ok(jobs) = JobSystem::new(threads) else {
        return;
    };
    bencher.bench_local(|| {
        jobs.parallel_reduce(
            N,
            4096,
            0.0_f64,
            |r| r.map(|i| (i as f64).sqrt().sin()).sum::<f64>(),
            |a, b| a + b,
        )
    });
}
