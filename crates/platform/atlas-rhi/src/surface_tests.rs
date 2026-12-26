//! A window surface that is lost, outdated, slow or refused is made again and the next frame is
//! drawn (runtime robustness RR-4), and a graphics card that cannot be used is a coded error
//! (RR-5). The window is a [`TestWindow`]: its faults are the test's, on the software adapter.

use crate::adapter::{choose, Want};
use crate::gpu::{request_device, LIFETIME};
use crate::{
    BlendMode, CullMode, Gpu, PipelineDesc, PresentMode, PrimitiveTopology, Surface, SurfaceFault,
    TestWindow, TextureFormat, SURFACE_LOSSES_IN_A_ROW,
};

const SIZE: (u32, u32) = (8, 4);

fn gpu() -> Option<Gpu> {
    Gpu::shared_headless_software()
        .inspect_err(|e| eprintln!("skipping GPU test: {e}"))
        .ok()
}

fn window() -> (TestWindow, Surface) {
    let window = TestWindow::new();
    let surface = window.surface(SIZE);
    (window, surface)
}

/// Takes one frame; whether there was an image.
fn frame(surface: &mut Surface, gpu: &Gpu) -> bool {
    match surface.acquire(gpu).unwrap() {
        Some(image) => {
            let size = (image.texture().width(), image.texture().height());
            assert_eq!(size, surface.size(), "the image fits the window");
            gpu.present(image);
            true
        }
        None => false,
    }
}

#[test]
fn every_fault_but_outdated_images_skips_one_frame_and_the_next_is_drawn() {
    use SurfaceFault::{Lost, Occluded, Refused, RefusedSize, Timeout};
    let Some(gpu) = gpu() else { return };
    for (fault, made_again) in [
        (Lost, 1),
        (Refused, 1),
        (RefusedSize, 1),
        (Timeout, 0),
        (Occluded, 0),
    ] {
        let (window, mut surface) = window();
        assert!(frame(&mut surface, &gpu));
        window.fault(fault);
        if fault == RefusedSize {
            surface.resize(16, 8);
        }
        assert!(!frame(&mut surface, &gpu), "{fault:?} skips its frame");
        assert!(frame(&mut surface, &gpu), "{fault:?}: the next is drawn");
        assert_eq!(window.made(), 1 + made_again, "{fault:?}");
        assert_eq!((window.alive(), window.most_alive()), (1, 1), "{fault:?}");
        assert_eq!(window.unready(), 0, "{fault:?}");
    }
    assert!(gpu.take_errors().is_empty());
}

/// The window grew while its frame was drawn: its images are made again and the same frame is
/// shown, so a drag of its edge has no frame without a picture.
#[test]
fn outdated_images_are_made_again_in_the_same_frame() {
    let Some(gpu) = gpu() else { return };
    let (window, mut surface) = window();
    assert!(frame(&mut surface, &gpu));
    for step in 1..=20 {
        surface.resize(SIZE.0 + step, SIZE.1 + step);
        window.fault(SurfaceFault::Outdated);
        // `frame` checks the size of the image.
        assert!(frame(&mut surface, &gpu), "step {step}");
    }
    assert_eq!(window.configured(), 1 + 2 * 20);
    assert_eq!(window.made(), 1, "the surface is the same");
    // Outdated again at once: the frame is skipped, the window is not asked for ever.
    window.fault(SurfaceFault::Outdated);
    window.fault(SurfaceFault::Outdated);
    assert!(!frame(&mut surface, &gpu));
    assert!(frame(&mut surface, &gpu));
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn three_losses_in_a_row_are_an_error_and_a_drawn_frame_ends_the_row() {
    let Some(gpu) = gpu() else { return };
    let (window, mut surface) = window();
    for _ in 0..4 {
        for _ in 1..SURFACE_LOSSES_IN_A_ROW {
            window.fault(SurfaceFault::Lost);
            assert!(!frame(&mut surface, &gpu));
        }
        assert!(frame(&mut surface, &gpu));
    }
    window.always(Some(SurfaceFault::Refused));
    for _ in 1..SURFACE_LOSSES_IN_A_ROW {
        assert!(!frame(&mut surface, &gpu));
    }
    let error = surface.acquire(&gpu).map(|_| ()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-RHI-0006");
    assert!(
        error.to_string().contains("Refused"),
        "it says why: {error}"
    );
}

/// The library panics when it is asked for an image of a surface it never could make ready.
#[test]
fn a_surface_that_refuses_its_size_is_never_asked_for_an_image() {
    let Some(gpu) = gpu() else { return };
    let (window, mut surface) = window();
    window.always(Some(SurfaceFault::RefusedSize));
    for _ in 1..SURFACE_LOSSES_IN_A_ROW {
        assert!(!frame(&mut surface, &gpu));
    }
    assert!(surface.acquire(&gpu).is_err());
    assert_eq!(window.unready(), 0);
    // It works again: so does the same surface.
    window.always(None);
    assert!(frame(&mut surface, &gpu));
    assert_eq!(window.most_alive(), 1);
}

#[test]
fn a_loss_during_a_resize_is_made_again_at_the_new_size() {
    let Some(gpu) = gpu() else { return };
    let (window, mut surface) = window();
    assert!(frame(&mut surface, &gpu));
    for step in 1..6 {
        surface.resize(8 + step, 4 + step);
        window.fault(SurfaceFault::Lost);
        assert!(!frame(&mut surface, &gpu));
        surface.resize(20 + step, 10 + step);
        // `frame` checks the size of the image.
        assert!(frame(&mut surface, &gpu));
    }
    assert_eq!(window.most_alive(), 1);
}

#[test]
fn a_window_of_no_size_waits_whatever_its_surface_does() {
    let Some(gpu) = gpu() else { return };
    let (window, mut surface) = window();
    assert!(frame(&mut surface, &gpu));
    window.always(Some(SurfaceFault::Lost));
    assert!(!frame(&mut surface, &gpu));
    for (width, height) in [(0, 0), (SIZE.0, 0), (0, SIZE.1)] {
        surface.resize(width, height);
        for _ in 0..100 {
            assert!(!frame(&mut surface, &gpu), "minimised: no loss is counted");
        }
    }
    window.always(None);
    assert!(!frame(&mut surface, &gpu));
    surface.resize(SIZE.0, SIZE.1);
    assert!(frame(&mut surface, &gpu));
    assert_eq!(window.unready(), 0);
}

/// A window that is hidden or slow for good never ends the run.
#[test]
fn faults_that_are_not_losses_never_end_the_run() {
    let Some(gpu) = gpu() else { return };
    for fault in [
        SurfaceFault::Outdated,
        SurfaceFault::Timeout,
        SurfaceFault::Occluded,
    ] {
        let (window, mut surface) = window();
        window.always(Some(fault));
        for _ in 0..200 {
            assert!(!frame(&mut surface, &gpu));
        }
        window.always(None);
        assert!(frame(&mut surface, &gpu), "{fault:?}");
        assert_eq!(window.made(), 1, "{fault:?}");
    }
}

#[test]
fn a_loss_every_few_frames_for_a_long_time_leaves_nothing_behind() {
    const LOSSES: u64 = 20_000;
    let Some(gpu) = gpu() else { return };
    let (window, mut surface) = window();
    for n in 0..LOSSES {
        window.fault(if n % 2 == 0 {
            SurfaceFault::Lost
        } else {
            SurfaceFault::Refused
        });
        assert!(!frame(&mut surface, &gpu));
        assert!(frame(&mut surface, &gpu));
    }
    assert_eq!(window.made(), LOSSES + 1);
    assert_eq!((window.alive(), window.most_alive()), (1, 1));
    assert!(gpu.take_errors().is_empty());
    drop(surface);
    assert_eq!(window.alive(), 0);
}

#[test]
fn the_losses_of_one_window_are_not_those_of_another() {
    let Some(gpu) = gpu() else { return };
    let ((bad, mut lost), (good, mut other)) = (window(), window());
    bad.always(Some(SurfaceFault::Lost));
    for _ in 1..SURFACE_LOSSES_IN_A_ROW {
        assert!(!frame(&mut lost, &gpu));
        assert!(frame(&mut other, &gpu));
    }
    assert!(lost.acquire(&gpu).is_err());
    assert!(frame(&mut other, &gpu));
    assert_eq!(good.made(), 1);
}

#[test]
fn a_lost_device_is_the_error_whatever_the_surface_says() {
    let Ok(gpu) = Gpu::headless_software() else {
        return;
    };
    let (window, mut surface) = window();
    assert!(frame(&mut surface, &gpu));
    gpu.inject_loss().unwrap();
    window.always(Some(SurfaceFault::Lost));
    let error = surface.acquire(&gpu).map(|_| ()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-RHI-0010");
}

/// What a lost device refuses afterwards is not an error of the run that goes on without it.
#[test]
fn a_lost_device_adds_no_errors() {
    let Ok(gpu) = Gpu::headless_software() else {
        return;
    };
    let bad = |gpu: &Gpu| {
        let buffer = gpu.create_buffer_with("probe", crate::BufferUsage::UNIFORM, &[0; 16]);
        gpu.write_buffer(&buffer, 2, &[1, 2, 3, 4]);
    };
    bad(&gpu);
    assert_eq!(gpu.take_errors().len(), 1, "a device that works says it");
    gpu.inject_loss().unwrap();
    bad(&gpu);
    assert_eq!(gpu.take_errors(), Vec::<String>::new());
}

#[test]
fn a_caught_error_is_given_once_and_not_listed() {
    let Some(gpu) = gpu() else { return };
    let buffer = gpu.create_buffer_with("probe", crate::BufferUsage::UNIFORM, &[0; 16]);
    let (done, error) = gpu.caught(|| {
        gpu.write_buffer(&buffer, 2, &[1, 2, 3, 4]);
        7
    });
    assert_eq!(done, 7);
    assert!(error.is_some());
    assert!(gpu.take_errors().is_empty());
    assert!(gpu.caught(|| ()).1.is_none());
}

#[test]
fn a_pipeline_the_driver_cannot_build_is_an_error() {
    const FLAT: &str = "
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i), 0.0, 0.0, 1.0);
}
@fragment fn fs() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }
";
    let Some(gpu) = gpu() else { return };
    let shader = gpu.create_shader("flat", FLAT).unwrap();
    let desc = PipelineDesc {
        label: "flat",
        shader: &shader,
        vertex_entry: "vs",
        fragment_entry: "fs",
        vertex_buffers: &[],
        color_format: TextureFormat::Rgba8UnormSrgb,
        depth_format: None,
        topology: PrimitiveTopology::TriangleList,
        cull: CullMode::None,
        uniform_buffers: 0,
        bind_layout: None,
        blend: BlendMode::Opaque,
        samples: 1,
    };
    gpu.create_pipeline(&desc).unwrap();
    gpu.inject_pipeline_failure();
    let error = gpu.create_pipeline(&desc).map(|_| ()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-RHI-0011");
    assert!(error.to_string().contains("flat"), "{error}");
    let another = Gpu::shared_headless_software().unwrap();
    another.create_pipeline(&desc).unwrap();
}

#[test]
fn a_device_below_the_baseline_is_a_coded_error() {
    let _turn = LIFETIME.enter();
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    if cfg!(windows) {
        descriptor.backends = wgpu::Backends::DX12;
    }
    let instance = wgpu::Instance::new(descriptor);
    let Ok((adapter, _others)) = choose(&instance, None, Want::Software) else {
        return;
    };
    // The same request on an adapter one texel short.
    let limits = wgpu::Limits {
        max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d + 1,
        ..Default::default()
    };
    let error = request_device(&adapter, wgpu::Features::empty(), limits)
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-RHI-0002");
    assert!(
        error.to_string().contains("max_texture_dimension_2d"),
        "it names what is missing: {error}"
    );
}

#[test]
fn no_adapter_is_a_coded_error() {
    let turn = LIFETIME.enter();
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::empty();
    let instance = wgpu::Instance::new(descriptor);
    let error = Gpu::with_instance(&turn, &instance, None, Want::Any)
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-RHI-0001");
}

#[test]
fn a_changed_present_mode_makes_the_images_again_once_and_outlives_a_loss() {
    let Some(gpu) = gpu() else { return };
    let (window, mut surface) = window();
    assert!(frame(&mut surface, &gpu));
    assert_eq!(surface.present_mode(), PresentMode::Vsync);
    assert_eq!(window.configured(), 1);
    surface.set_present_mode(PresentMode::Immediate);
    assert_eq!(surface.present_mode(), PresentMode::Immediate);
    assert!(frame(&mut surface, &gpu));
    assert_eq!(window.configured(), 2);
    // The mode it has changes nothing.
    surface.set_present_mode(PresentMode::Immediate);
    assert!(frame(&mut surface, &gpu));
    assert_eq!(window.configured(), 2);
    window.fault(SurfaceFault::Lost);
    assert!(!frame(&mut surface, &gpu));
    assert!(frame(&mut surface, &gpu));
    assert_eq!(surface.present_mode(), PresentMode::Immediate);
    // One the window does not have is the one it has.
    surface.set_present_mode(PresentMode::Adaptive);
    assert_eq!(surface.present_mode(), PresentMode::Vsync);
}
