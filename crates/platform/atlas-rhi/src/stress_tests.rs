//! Stress test of devices opened, used and dropped on many threads at once: the pattern of a test
//! binary whose tests each open their own device, with hardware and software devices side by side
//! (as `tests.rs` and the `ATLAS_TEST_GPU=software` tests are). Ignored by default; run it by hand
//! with `cargo test -p atlas-rhi --lib stress -- --ignored`. Before the fix of L-rhi-06 such
//! binaries ended now and then with an access violation (0xC0000005) inside the Vulkan loader or
//! the DirectX shader converter. The other tests check the gate that serialises opening and
//! closing devices.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;

use crate::gpu::LIFETIME;
use crate::{Binding, BufferUsage, Gpu, Resource, Stages};

// fixed: enough threads and rounds to overlap device creation with other devices in use
const THREADS: usize = 12;
// fixed: see THREADS
const ROUNDS: usize = 20;
// fixed: elements of the compute pass of each round (a multiple of the workgroup size)
const COUNT: u32 = 256;

const DOUBLE: &str = "
@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    data[id.x] = data[id.x] * 2u + 1u;
}
";

fn open(software: bool) -> Option<Gpu> {
    let device = if software {
        Gpu::headless_software()
    } else {
        Gpu::headless()
    };
    match device {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

/// One round: open a device, compile and run a compute pipeline, read the result, drop it all.
fn round(software: bool, seed: u32) -> Option<()> {
    let gpu = open(software)?;
    let input: Vec<u32> = (0..COUNT).map(|i| i.wrapping_mul(31) ^ seed).collect();
    let bytes: Vec<u8> = input.iter().flat_map(|v| v.to_ne_bytes()).collect();
    let data = gpu.create_buffer_with("data", BufferUsage::STORAGE | BufferUsage::COPY_SRC, &bytes);
    let layout = gpu
        .create_bind_layout(
            "stress",
            &[Binding::storage(0, false).seen_by(Stages::COMPUTE)],
        )
        .unwrap();
    let group = gpu
        .create_bind_group_for(&layout, &[Resource::Buffer(&data)])
        .unwrap();
    let shader = gpu.create_shader("double", DOUBLE).unwrap();
    let pipeline = gpu
        .create_compute_pipeline("double", &shader, "main", &[&layout])
        .unwrap();
    let mut frame = gpu.begin_frame();
    {
        let mut pass = frame.compute_pass();
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group);
        pass.dispatch(COUNT / 64, 1, 1);
    }
    gpu.submit(frame);
    let out = gpu.read_buffer(&data).unwrap();
    let expected: Vec<u8> = input
        .iter()
        .flat_map(|v| v.wrapping_mul(2).wrapping_add(1).to_ne_bytes())
        .collect();
    assert_eq!(out, expected);
    assert!(gpu.take_errors().is_empty());
    Some(())
}

#[test]
#[ignore = "stress test, run by hand (slow on the software adapter)"]
fn devices_opened_and_dropped_on_many_threads_at_once_stay_valid() {
    let workers: Vec<_> = (0..THREADS)
        .map(|t| {
            thread::spawn(move || {
                for r in 0..ROUNDS {
                    // Odd threads use the software adapter, even ones the first adapter.
                    let seed = u32::try_from(t * ROUNDS + r).unwrap_or(0);
                    if round(t % 2 == 1, seed).is_none() {
                        return;
                    }
                }
            })
        })
        .collect();
    for worker in workers {
        assert!(worker.join().is_ok());
    }
}

#[test]
fn the_gate_lets_one_thread_in_at_a_time() {
    let inside = Arc::new(AtomicUsize::new(0));
    let workers: Vec<_> = (0..8)
        .map(|_| {
            let inside = Arc::clone(&inside);
            thread::spawn(move || {
                for _ in 0..200 {
                    let _turn = LIFETIME.enter();
                    assert_eq!(inside.fetch_add(1, Ordering::SeqCst), 0);
                    thread::yield_now();
                    inside.fetch_sub(1, Ordering::SeqCst);
                }
            })
        })
        .collect();
    for worker in workers {
        assert!(worker.join().is_ok());
    }
}

#[test]
fn a_device_can_move_between_threads_and_its_drop_frees_the_gate() {
    fn shared<T: Send + Sync>() {}
    shared::<Gpu>();
    let Some(gpu) = open(std::env::var("ATLAS_TEST_GPU").is_ok_and(|v| v == "software")) else {
        return;
    };
    // Dropped on another thread; the gate is free again afterwards (no turn is left held).
    assert!(thread::spawn(move || drop(gpu)).join().is_ok());
    drop(LIFETIME.enter());
    assert!(open(true).is_some() || open(false).is_some());
}
