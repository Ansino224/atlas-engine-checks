//! A lost device (L-rhi-08): the driver's device-lost callback is recorded, calls on the lost
//! device are coded errors instead of a crash, and a device made again after it works. Each test
//! opens a device of its own on the software adapter, because a loss ends the device for good.

use crate::{BufferUsage, Gpu};

fn fresh() -> Option<Gpu> {
    match Gpu::headless_software() {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

#[test]
fn a_lost_device_is_recorded_from_the_driver_callback() {
    let Some(gpu) = fresh() else { return };
    assert_eq!(gpu.lost(), None);
    gpu.check_device().unwrap();
    gpu.inject_loss().unwrap();
    let reason = gpu.lost().expect("the callback recorded the loss");
    assert!(
        !reason.contains("injected"),
        "the library's callback ran, not only the hook's fallback: {reason}"
    );
    let error = gpu.check_device().unwrap_err();
    assert_eq!(code(&error), "ATL-RHI-0010");
}

#[test]
fn calls_on_a_lost_device_are_coded_errors() {
    let Some(gpu) = fresh() else { return };
    let buffer = gpu.create_buffer_with(
        "probe",
        BufferUsage::STORAGE | BufferUsage::COPY_SRC,
        &[7; 16],
    );
    gpu.inject_loss().unwrap();
    let error = gpu.read_buffer(&buffer).unwrap_err();
    assert_eq!(code(&error), "ATL-RHI-0010");
}

#[test]
fn a_device_made_again_after_a_loss_works() {
    let Some(lost) = fresh() else { return };
    lost.inject_loss().unwrap();
    drop(lost);
    let Some(gpu) = fresh() else { return };
    let buffer = gpu.create_buffer_with(
        "probe",
        BufferUsage::STORAGE | BufferUsage::COPY_SRC,
        &[7; 16],
    );
    assert_eq!(gpu.read_buffer(&buffer).unwrap(), vec![7; 16]);
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn the_shared_test_device_refuses_an_injected_loss() {
    let gpu = match Gpu::shared_headless_software() {
        Ok(gpu) => gpu,
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            return;
        }
    };
    let error = gpu.inject_loss().unwrap_err();
    assert_eq!(code(&error), "ATL-RHI-0009");
    assert_eq!(gpu.lost(), None, "every other test still uses it");
}
