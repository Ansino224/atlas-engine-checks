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

use crate::feature_tests::{draw, pixels, target};
use crate::gpu::LIFETIME;
use crate::{Binding, BlendMode, BufferUsage, Gpu, Resource, Stages};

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

/// The pattern of a test binary after L-rhi-06: one software device for every thread, each making
/// shaders, pipelines, targets and buffers of its own, drawing, computing, reading back and
/// dropping it all while the others do the same (L-test-12). Every shader differs, so the
/// library's caches answer none of them.
#[test]
#[ignore = "stress test, run by hand (slow on the software adapter)"]
fn many_threads_compile_and_draw_on_one_software_device() {
    let workers: Vec<_> = (0..THREADS)
        .map(|t| {
            thread::spawn(move || {
                for r in 0..ROUNDS * 5 {
                    let Ok(gpu) = Gpu::shared_headless_software() else {
                        return;
                    };
                    let level = u8::try_from((t * ROUNDS * 5 + r) % 256).unwrap_or(0);
                    let fragment = format!(
                        "@fragment fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {{
    var sum = 0.0;
    for (var i = 0; i < {}; i++) {{ sum += p.x * 0.0; }}
    return vec4<f32>({level}.0 / 255.0 + sum, 0.0, {t}.0 / 255.0, 1.0);
}}",
                        r + 1
                    );
                    let out = target(&gpu, 64, 64);
                    draw(&gpu, &fragment, None, None, &out, [0.0; 4], BlendMode::Opaque);
                    let seen = pixels(&gpu.read_texture(&out).unwrap());
                    let blue = u8::try_from(t).unwrap_or(0);
                    assert!(seen.iter().all(|p| *p == [level, 0, blue, 255]));
                    assert_eq!(gpu.take_errors(), Vec::<String>::new());
                }
            })
        })
        .collect();
    for worker in workers {
        assert!(worker.join().is_ok());
    }
}

/// Many threads make pipelines from the same few shaders on one DirectX 12 device, so the graphics
/// library answers from its shader cache. The cached blob of the shader compiler counts its
/// references without atomics: without the turn of `Gpu::pipeline_turn` a lost count frees a blob
/// the cache still holds, and the process ends with heap corruption or an access violation
/// (L-test-12). A hardware device makes the same cache, so this is not only about tests.
#[test]
#[ignore = "stress test, run by hand (slow on the software adapter)"]
fn many_threads_make_pipelines_from_the_same_cached_shaders() {
    let Ok(gpu) = Gpu::shared_headless_software() else {
        return;
    };
    let shaders: Vec<_> = (0..16)
        .map(|n| {
            let source = DOUBLE.replace("2u + 1u", &format!("2u + {n}u"));
            gpu.create_shader("cached", &source).unwrap()
        })
        .collect();
    let layout = gpu
        .create_bind_layout(
            "cached",
            &[Binding::storage(0, false).seen_by(Stages::COMPUTE)],
        )
        .unwrap();
    let started = std::time::Instant::now();
    thread::scope(|scope| {
        for t in 0..THREADS {
            let (shaders, layout) = (&shaders, &layout);
            scope.spawn(move || {
                let gpu = Gpu::shared_headless_software().unwrap();
                for r in 0..ROUNDS * 50 {
                    let shader = &shaders[(r * 7 + t * 3) % shaders.len()];
                    gpu.create_compute_pipeline("cached", shader, "main", &[layout])
                        .unwrap();
                }
                assert_eq!(gpu.take_errors(), Vec::<String>::new());
            });
        }
    });
    eprintln!(
        "{} pipelines in {:?}",
        THREADS * ROUNDS * 50,
        started.elapsed()
    );
}

/// Opening the software adapter alone still starts the driver of every graphics card: the library
/// opens a device on each adapter to read what it can do, then closes it, and the driver's
/// libraries are loaded and unloaded inside the process each time (L-test-12).
#[test]
#[ignore = "stress test, run by hand (slow on the software adapter)"]
fn software_devices_opened_one_after_another_stay_valid() {
    for seed in 0..200 {
        if round(true, seed).is_none() {
            return;
        }
    }
}

/// How a device is opened, for the runs on one busy processor below.
fn opened_on_a_busy_processor(open: impl Fn() -> bool) {
    let done = std::sync::atomic::AtomicBool::new(false);
    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    std::hint::spin_loop();
                }
            });
        }
        for n in 0..ROUNDS * 2 {
            if !open() {
                break;
            }
            eprintln!("opened {n}");
        }
        done.store(true, Ordering::Relaxed);
    });
}

/// A device let go before the threads its driver started have run: they read what was freed, and
/// the process ends with an access violation in the driver (L-rhi-13). Needs the process on one
/// processor, so those threads wait for their turn behind busy ones: start the test binary with
/// `cmd /c start /b /wait /affinity 1`.
#[test]
#[ignore = "stress test, run by hand on one processor"]
fn a_software_device_opened_on_a_busy_processor_stays_valid() {
    opened_on_a_busy_processor(|| open(true).is_some());
}

/// The same for the device a game opens.
#[test]
#[ignore = "stress test, run by hand on one processor"]
fn a_device_opened_on_a_busy_processor_stays_valid() {
    opened_on_a_busy_processor(|| open(false).is_some());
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
    // What a worker makes ahead and the frame draws with (SH-6).
    shared::<(crate::Shader, crate::BindLayout, crate::RenderPipeline)>();
    let Some(gpu) = open(std::env::var("ATLAS_TEST_GPU").is_ok_and(|v| v == "software")) else {
        return;
    };
    // Dropped on another thread; the gate is free again afterwards (no turn is left held).
    assert!(thread::spawn(move || drop(gpu)).join().is_ok());
    drop(LIFETIME.enter());
    assert!(open(true).is_some() || open(false).is_some());
}
