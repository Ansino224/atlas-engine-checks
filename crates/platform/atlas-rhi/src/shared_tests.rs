//! The shared test device: one device per backend kind for the whole test binary, each handle
//! with its own error sink (L-rhi-06 follow-up).

use std::sync::mpsc::{channel, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use crate::feature_tests::{draw, target, GREEN};
use crate::gpu::same_device;
use crate::{Binding, BlendMode, BufferUsage, Gpu, Stages};

fn shared(software: bool) -> Option<Gpu> {
    let device = if software {
        Gpu::shared_headless_software()
    } else {
        Gpu::shared_headless()
    };
    match device {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

/// Writes at an offset that is not a multiple of 4: a validation error on this handle's thread.
fn misaligned_write(gpu: &Gpu) {
    let buffer = gpu.create_buffer_with("probe", BufferUsage::UNIFORM, &[0; 16]);
    gpu.write_buffer(&buffer, 2, &[1, 2, 3, 4]);
}

#[test]
fn two_tests_share_one_device_and_see_only_their_own_errors() {
    for software in [false, true] {
        let Some(first) = shared(software) else {
            continue;
        };
        let (faulty, clean) = thread::scope(|scope| {
            let faulty = scope.spawn(move || {
                let gpu = shared(software)?;
                misaligned_write(&gpu);
                Some((gpu.take_errors(), gpu))
            });
            let clean = scope.spawn(move || {
                let gpu = shared(software)?;
                let buffer = gpu.create_buffer_with("fine", BufferUsage::UNIFORM, &[0; 16]);
                gpu.write_buffer(&buffer, 4, &[1, 2, 3, 4]);
                Some((gpu.take_errors(), gpu))
            });
            (faulty.join(), clean.join())
        });
        let (Ok(Some((faulty_errors, faulty))), Ok(Some((clean_errors, clean)))) = (faulty, clean)
        else {
            panic!("a test thread could not get the shared device");
        };
        assert!(same_device(&first, &faulty) && same_device(&first, &clean));
        assert_eq!(faulty_errors.len(), 1, "{faulty_errors:?}");
        assert!(clean_errors.is_empty(), "{clean_errors:?}");
        // The handle of this thread saw neither: the error belongs to the thread that made it.
        assert!(first.take_errors().is_empty());
        // A handle taken on this thread after an error sees only what comes after it.
        misaligned_write(&first);
        let later = shared(software).expect("the shared device is open");
        misaligned_write(&later);
        assert_eq!(later.take_errors().len(), 1);
    }
}

#[test]
fn the_shared_device_is_created_once_per_binary() {
    for software in [false, true] {
        let handles: Vec<Option<Gpu>> = thread::scope(|scope| {
            let workers: Vec<_> = (0..6)
                .map(|_| scope.spawn(move || shared(software)))
                .collect();
            workers
                .into_iter()
                .map(|w| w.join().ok().flatten())
                .collect()
        });
        let handles: Vec<Gpu> = handles.into_iter().flatten().collect();
        let Some(first) = handles.first() else {
            continue;
        };
        assert!(handles.iter().all(|h| same_device(h, first)));
        assert_eq!(crate::gpu::shared_openings(software), 1);
        // A dropped handle leaves the device open for the next one.
        drop(handles);
        let again = shared(software).expect("the shared device stays open");
        assert_eq!(crate::gpu::shared_openings(software), 1);
        assert!(again.take_errors().is_empty());
    }
}

const COMPUTE: &str = "
@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(1) fn main() { data[0] = 1u; }
";

/// Makes one render and one compute pipeline, telling `made` after each.
fn make_pipelines(gpu: &Gpu, made: impl Fn(&'static str) + Sync) {
    let out = target(gpu, 4, 4);
    let fragment =
        "@fragment fn fs() -> @location(0) vec4<f32> { return vec4(0.0, 1.0, 0.0, 1.0); }";
    let layout = gpu
        .create_bind_layout(
            "turn",
            &[Binding::storage(0, false).seen_by(Stages::COMPUTE)],
        )
        .unwrap();
    let shader = gpu.create_shader("turn", COMPUTE).unwrap();
    thread::scope(|scope| {
        scope.spawn(|| {
            let gpu = shared(true).expect("the shared device is open");
            draw(
                &gpu,
                fragment,
                None,
                None,
                &out,
                [0.0; 4],
                BlendMode::Opaque,
            );
            made("render");
        });
        scope.spawn(|| {
            let gpu = shared(true).expect("the shared device is open");
            gpu.create_compute_pipeline("turn", &shader, "main", &[&layout])
                .unwrap();
            made("compute");
        });
    });
    let seen = gpu.read_texture(&out).unwrap();
    assert!(seen.chunks(4).all(|p| p == GREEN));
}

/// Pipelines are made one at a time on a DirectX 12 device, whatever handle asks (L-test-12). The
/// short wait can only miss a broken turn on a slow machine, never fail a working one.
#[test]
fn a_pipeline_of_the_shared_device_waits_for_the_turn_of_another_handle() {
    let Some(holder) = shared(true) else {
        return;
    };
    // Compiled once before, so the second time both answer from the shader cache at once.
    make_pipelines(&holder, |_| {});
    let Some(turn) = holder.pipeline_turn() else {
        assert_ne!(holder.adapter_info().backend, "Dx12");
        return;
    };
    let (sender, made) = channel();
    thread::scope(|scope| {
        scope.spawn(move || {
            let gpu = shared(true).expect("the shared device is open");
            make_pipelines(&gpu, |kind| sender.send(kind).unwrap());
        });
        assert_eq!(
            made.recv_timeout(Duration::from_millis(500)),
            Err(RecvTimeoutError::Timeout)
        );
        drop(turn);
        let mut kinds: Vec<_> = made.iter().collect();
        kinds.sort_unstable();
        assert_eq!(kinds, ["compute", "render"]);
    });
}

#[test]
fn a_value_for_another_thread_is_the_same_device_and_outlives_the_first() {
    let Ok(gpu) = Gpu::headless_software() else {
        eprintln!("skipping GPU test: no adapter");
        return;
    };
    let worker = gpu.for_worker();
    assert!(same_device(&gpu, &worker));
    let id = gpu.device_id();
    assert_eq!(id, worker.device_id());
    // An error of the worker's thread is told by the first value.
    let worker = thread::spawn(move || {
        misaligned_write(&worker);
        worker
    });
    let worker = worker.join().unwrap();
    assert_eq!(gpu.take_errors().len(), 1);
    drop(gpu);
    let _ = worker.create_buffer_with("after", BufferUsage::UNIFORM, &[0; 16]);
    assert!(worker.lost().is_none() && worker.take_errors().is_empty());
    let Ok(other) = Gpu::headless_software() else {
        return;
    };
    assert_ne!(other.device_id(), id);
    drop(worker);
    assert_ne!(other.device_id(), id, "a name is not used again");
}
