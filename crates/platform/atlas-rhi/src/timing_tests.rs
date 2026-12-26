//! GPU timestamps: per-pass timings where the adapter supports them, a clear error where not.

use crate::{Gpu, PassDesc, TextureFormat, TextureUsage};

fn gpu() -> Option<Gpu> {
    let software = std::env::var("ATLAS_TEST_GPU").is_ok_and(|v| v == "software");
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

fn target(gpu: &Gpu) -> crate::Texture {
    gpu.create_texture(
        "target",
        64,
        64,
        TextureFormat::Rgba8Unorm,
        TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
    )
    .unwrap()
}

#[test]
fn a_timer_exists_exactly_when_the_adapter_supports_timestamps() {
    let Some(gpu) = gpu() else { return };
    let timer = gpu.create_timer(4);
    if gpu.supports_timestamps() {
        assert_eq!(timer.unwrap().capacity(), 4);
    } else {
        let message = timer.err().unwrap().to_string();
        assert!(
            message.contains("ATL-RHI-0009") && message.contains("timestamp"),
            "{message}"
        );
    }
}

#[test]
fn bad_capacities_are_refused() {
    let Some(gpu) = gpu() else { return };
    if !gpu.supports_timestamps() {
        return;
    }
    assert!(gpu
        .create_timer(0)
        .err()
        .unwrap()
        .to_string()
        .contains("ATL-RHI-0007"));
    assert!(gpu
        .create_timer(2049)
        .err()
        .unwrap()
        .to_string()
        .contains("ATL-RHI-0009"));
    assert!(gpu.create_timer(2048).is_ok());
}

#[test]
fn passes_report_a_time_each_and_the_picture_is_the_same_as_without_timing() {
    let Some(gpu) = gpu() else { return };
    if !gpu.supports_timestamps() {
        eprintln!("skipping: no timestamp queries on this adapter");
        return;
    }
    let draw = |timed: bool| {
        let first = target(&gpu);
        let second = target(&gpu);
        let timer = gpu.create_timer(2).unwrap();
        let mut frame = gpu.begin_frame();
        for (slot, texture, clear) in [(0, &first, 0.25), (1, &second, 0.75)] {
            let desc = PassDesc {
                color: texture,
                clear: [clear, 0.0, 0.0, 1.0],
                depth: None,
                resolve: None,
            };
            if timed {
                let timing = timer.slot(slot).unwrap();
                let _pass = frame.render_pass_timed(&desc, &timing);
            } else {
                let _pass = frame.render_pass(&desc);
            }
        }
        if timed {
            frame.resolve_timer(&timer, 2);
        }
        let started = std::time::Instant::now();
        gpu.submit(frame);
        let elapsed = timed.then(|| gpu.read_timer(&timer, 2).unwrap());
        let wall_ms = started.elapsed().as_secs_f64() * 1e3;
        if let Some(times) = &elapsed {
            assert!(
                times.iter().all(|t| *t <= wall_ms + 1.0),
                "the GPU cannot have worked longer than the CPU waited: {times:?} against {wall_ms} ms"
            );
        }
        (
            gpu.read_texture(&first).unwrap(),
            gpu.read_texture(&second).unwrap(),
            elapsed,
        )
    };
    let (a, b, times) = draw(true);
    let (plain_a, plain_b, _) = draw(false);
    assert_eq!(
        (a, b),
        (plain_a, plain_b),
        "timing must not change what is drawn"
    );
    let times = times.unwrap();
    assert_eq!(times.len(), 2);
    assert!(
        times
            .iter()
            .all(|t| t.is_finite() && *t >= 0.0 && *t < 1000.0),
        "{times:?}"
    );
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
}

#[test]
fn a_slot_outside_the_timer_is_none() {
    let Some(gpu) = gpu() else { return };
    if !gpu.supports_timestamps() {
        return;
    }
    let timer = gpu.create_timer(3).unwrap();
    assert!(timer.slot(2).is_some());
    assert!(timer.slot(3).is_none());
}

#[test]
fn ticks_become_milliseconds_through_the_period_of_the_counter() {
    use crate::timing::ticks_to_ms;
    assert!(
        (ticks_to_ms(0, 1_000_000, 1.0) - 1.0).abs() < 1e-12,
        "a million ns is one ms"
    );
    assert!(
        (ticks_to_ms(500, 1_000_500, 2.0) - 2.0).abs() < 1e-12,
        "the period scales it"
    );
    assert!((ticks_to_ms(10, 10, 1.0)).abs() < 1e-12);
    assert!(
        (ticks_to_ms(20, 10, 1.0)).abs() < 1e-12,
        "a wrapped counter reports no time"
    );
}
