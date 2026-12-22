//! GPU errors are kept once each with a count (GI-15): the list is bounded, loses no count
//! between threads, says an error at its first time and at each power of ten, and goes on when
//! the device is made again.

use std::thread;

use crate::error_sink::{as_error, GpuErrors, GPU_ERRORS_KEPT};
use crate::{BufferUsage, Gpu};

/// Each error with its count.
fn counts(errors: &GpuErrors) -> Vec<(String, u64)> {
    let taken = errors.take();
    taken.into_iter().map(|e| (e.message, e.count)).collect()
}

/// The counts said now.
fn said(errors: &GpuErrors) -> Vec<u64> {
    errors.due().iter().map(|e| e.count).collect()
}

/// Writes at an offset that is not a multiple of 4: a validation error.
fn misaligned_write(gpu: &Gpu) {
    let buffer = gpu.create_buffer_with("probe", BufferUsage::UNIFORM, &[0; 16]);
    gpu.write_buffer(&buffer, 2, &[1, 2, 3, 4]);
}

fn skip<T>(device: atlas_core::Result<T>) -> Option<T> {
    device
        .inspect_err(|e| eprintln!("skipping GPU test: {e}"))
        .ok()
}

#[test]
fn a_repeated_error_is_kept_once_with_its_count() {
    let errors = GpuErrors::default();
    for _ in 0..1_000_000 {
        errors.0.add("Validation Error\n\nCaused by:\n  a bad draw");
    }
    let once = "Validation Error Caused by: a bad draw".to_owned();
    assert_eq!(counts(&errors), [(once, 1_000_000)]);
    assert_eq!(counts(&errors), [], "taken once");
}

#[test]
fn the_sink_never_holds_more_than_its_cap() {
    let errors = GpuErrors::default();
    let past = 1000;
    for i in 0..GPU_ERRORS_KEPT + past {
        errors.0.add(&format!("error number {i}"));
    }
    // One kept before the list was full still counts for itself.
    errors.0.add("error number 3");
    let taken = errors.take();
    assert_eq!(taken.len(), GPU_ERRORS_KEPT + 1);
    assert_eq!((taken[3].count, taken[3].others), (2, false));
    let last = &taken[GPU_ERRORS_KEPT];
    assert!(last.others);
    assert_eq!(last.count, past as u64);
    assert!(last.text().ends_with("(1000 times)"), "{}", last.text());
    assert!(last.text().contains("other kinds"), "{}", last.text());
}

#[test]
fn a_long_text_is_cut_at_a_whole_character() {
    let errors = GpuErrors::default();
    errors.0.add(&"\u{20ac}".repeat(100_000));
    let text = &errors.take()[0].message;
    assert!(text.len() > 2000 && text.len() <= 2048, "{}", text.len());
}

#[test]
fn two_threads_lose_no_count() {
    let errors = GpuErrors::default();
    let each = 20_000;
    let mut added = 0;
    thread::scope(|scope| {
        for worker in 0..4 {
            let errors = errors.clone();
            scope.spawn(move || {
                for _ in 0..each {
                    errors.0.add("shared");
                    errors.0.add(&format!("of binding {worker}"));
                }
            });
        }
        for _ in 0..100 {
            added += errors.due().iter().map(|e| e.added).sum::<u64>();
            thread::yield_now();
        }
    });
    added += errors.unsaid().iter().map(|e| e.added).sum::<u64>();
    assert_eq!(added, 8 * each, "what was said adds up");
    let mut counts = counts(&errors);
    counts.sort();
    let one = |w| (format!("of binding {w}"), each);
    let all = [
        one(0),
        one(1),
        one(2),
        one(3),
        ("shared".to_owned(), 4 * each),
    ];
    assert_eq!(counts, all);
}

#[test]
fn an_error_is_said_at_first_then_at_each_power_of_ten_and_at_the_end() {
    let errors = GpuErrors::default();
    assert_eq!(said(&errors), []);
    let mut lines = Vec::new();
    for _ in 0..1234 {
        errors.0.add("a bad draw");
        lines.extend(said(&errors));
    }
    assert_eq!(lines, [1, 10, 100, 1000]);
    let rest = errors.unsaid();
    assert_eq!((rest[0].count, rest[0].added), (1234, 234));
    assert_eq!(errors.unsaid(), [], "each count is said once");
    // Many in one frame: said once, then at the next power of ten.
    let errors = GpuErrors::default();
    for _ in 0..37 {
        errors.0.add("a bad draw");
    }
    assert_eq!(said(&errors), [37]);
    for _ in 0..62 {
        errors.0.add("a bad draw");
    }
    assert_eq!(said(&errors), []);
    errors.0.add("a bad draw");
    assert_eq!(said(&errors), [100]);
}

#[test]
fn asking_with_no_error_due_takes_no_lock() {
    let errors = GpuErrors::default();
    errors.0.add("a bad draw");
    assert_eq!(said(&errors), [1]);
    errors.0.add("a bad draw");
    // With the list locked by this very thread, a lock here would never end.
    let held = errors.0.hold();
    assert_eq!(said(&errors), []);
    drop(held);
}

#[test]
fn errors_that_differ_only_in_an_address_or_an_id_are_one() {
    for (a, b) in [
        ("VkBuffer 0x55d0a1 is lost", "VkBuffer 0x7FF09C is lost"),
        ("buffer id 7 is gone", "buffer id 12 is gone"),
        ("buffer id: 7 is gone", "buffer id: 12 is gone"),
        (
            "BufferId(0,3,Vulkan) is gone",
            "BufferId(11,4,Vulkan) is gone",
        ),
    ] {
        let errors = GpuErrors::default();
        errors.0.add(a);
        errors.0.add(b);
        assert_eq!(counts(&errors), [(a.to_owned(), 2)]);
    }
    for (a, b) in [
        ("binding 1 is missing", "binding 2 is missing"),
        ("grid 1", "grid 2"),
        ("Rgba8 does not fit", "Rgba16 does not fit"),
        ("id 1 at binding 1", "id 1 at binding 2"),
    ] {
        let errors = GpuErrors::default();
        errors.0.add(a);
        errors.0.add(b);
        assert_eq!(counts(&errors).len(), 2, "{a} / {b}");
    }
}

#[test]
fn the_errors_as_one_coded_error_name_the_first_few() {
    assert!(as_error(&[]).is_none());
    let errors = GpuErrors::default();
    errors.check().unwrap();
    errors.0.add("a bad draw");
    errors.0.add("a bad draw");
    errors.0.add("a bad copy");
    let error = errors.check().unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-RHI-0005");
    let text = error.to_string();
    assert!(text.contains("a bad draw (2 times); a bad copy"), "{text}");
    errors.check().unwrap();
    let many: Vec<String> = (0..20).map(|i| format!("<{i}>")).collect();
    let text = as_error(&many).map(|e| e.to_string()).unwrap_or_default();
    assert!(
        text.contains("<7>; and 12 more") && !text.contains("<8>"),
        "{text}"
    );
}

#[test]
fn take_errors_still_gives_every_message_to_a_test() {
    let Some(gpu) = skip(Gpu::shared_headless_software()) else {
        return;
    };
    assert!(gpu.take_errors().is_empty());
    for _ in 0..1000 {
        misaligned_write(&gpu);
    }
    let long = gpu.create_buffer_with("short", BufferUsage::UNIFORM, &[0; 16]);
    gpu.write_buffer(&long, 12, &[0; 16]);
    let errors = gpu.take_errors();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors[0].ends_with("(1000 times)"), "{errors:?}");
    assert!(errors.iter().all(|e| !e.contains('\n')), "{errors:?}");
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_device_made_again_goes_on_with_the_same_list() {
    let Some(first) = skip(Gpu::headless_software()) else {
        return;
    };
    let errors = first.errors();
    misaligned_write(&first);
    first.inject_loss().unwrap();
    drop(first);
    // The errors outlive the device, the ones nobody asked for included.
    assert!(!errors.due().is_empty());
    let _ = errors.take();
    let Some(mut again) = skip(Gpu::headless_software()) else {
        return;
    };
    // Made before the list was given: it goes along.
    misaligned_write(&again);
    again.send_errors_to(&errors);
    for _ in 0..9 {
        misaligned_write(&again);
    }
    assert_eq!(
        counts(&errors).iter().map(|e| e.1).collect::<Vec<_>>(),
        [10]
    );
    assert!(again.take_errors().is_empty(), "one list, taken once");
}

#[test]
fn a_list_given_to_another_keeps_the_counts_of_both() {
    let (to, from) = (GpuErrors::default(), GpuErrors::default());
    to.0.add("a");
    assert_eq!(said(&to), [1]);
    for i in 0..GPU_ERRORS_KEPT + 5 {
        from.0.add(&format!("from {i}"));
    }
    for _ in 0..9 {
        from.0.add("a");
    }
    to.absorb(&from);
    to.absorb(&to.clone());
    let taken = to.take();
    assert_eq!(taken.len(), GPU_ERRORS_KEPT + 1);
    assert_eq!(taken[0].count, 1);
    // 255 of the other list fit, and the rest of it is counted.
    assert_eq!(taken.iter().map(|e| e.count).sum::<u64>(), 256 + 5 + 10);
    assert_eq!(counts(&from), []);
}
