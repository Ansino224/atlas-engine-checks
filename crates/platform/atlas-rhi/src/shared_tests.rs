//! The shared test device: one device per backend kind for the whole test binary, each handle
//! with its own error sink (L-rhi-06 follow-up).

use std::thread;

use crate::gpu::same_device;
use crate::{BufferUsage, Gpu};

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
