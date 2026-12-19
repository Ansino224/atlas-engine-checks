//! The device recovery budget (L-rhi-08): a lost device is made again with growing waits
//! between failed tries, and only a device that cannot be made again, or one lost too often,
//! ends the run with `ATL-RHI-0010`.

use std::time::{Duration, Instant};

use atlas_core::{err, AtlasError};

use crate::errors::DEVICE_REQUEST_FAILED;
use crate::{DeviceRecovery, LOSSES_IN_A_MINUTE, RECREATE_TRIES};

fn refused() -> AtlasError {
    err!(DEVICE_REQUEST_FAILED, reason = "the driver is resetting")
}

fn code(error: &AtlasError) -> String {
    error.code().to_string()
}

#[test]
fn a_loss_may_be_recovered_at_once() {
    let now = Instant::now();
    let mut recovery = DeviceRecovery::new();
    recovery.lost(now, "unknown").unwrap();
    assert!(recovery.may_try(now), "the first try is at once");
}

#[test]
fn failed_tries_wait_longer_each_time_and_end_with_the_code() {
    let start = Instant::now();
    let mut recovery = DeviceRecovery::new();
    recovery.lost(start, "unknown").unwrap();
    let mut now = start;
    let mut waits = Vec::new();
    for attempt in 1..RECREATE_TRIES {
        assert!(recovery.may_try(now), "try {attempt}");
        recovery.failed(now, &refused()).unwrap();
        assert!(!recovery.may_try(now), "no second try at the same instant");
        let mut waited = Duration::ZERO;
        while !recovery.may_try(now + waited) {
            waited += Duration::from_millis(10);
        }
        waits.push(waited);
        now += waited;
    }
    assert!(
        waits.windows(2).all(|w| w[0] < w[1]),
        "each wait is longer: {waits:?}"
    );
    assert!(waits[0] >= Duration::from_millis(200), "{waits:?}");
    let error = recovery.failed(now, &refused()).unwrap_err();
    assert_eq!(code(&error), "ATL-RHI-0010");
    assert!(
        error.to_string().contains("the driver is resetting"),
        "the last reason is kept: {error}"
    );
}

#[test]
fn a_recovered_device_starts_its_tries_again() {
    let now = Instant::now();
    let mut recovery = DeviceRecovery::new();
    recovery.lost(now, "unknown").unwrap();
    for _ in 1..RECREATE_TRIES {
        recovery.failed(now, &refused()).unwrap();
    }
    recovery.recovered();
    assert!(recovery.may_try(now));
    let later = now + Duration::from_mins(2);
    recovery.lost(later, "unknown").unwrap();
    // The tries counted before the recovery are gone: one more failure is not the last.
    recovery.failed(later, &refused()).unwrap();
}

#[test]
fn three_losses_in_a_minute_end_with_the_gpu_message() {
    let start = Instant::now();
    let mut recovery = DeviceRecovery::new();
    for i in 0..LOSSES_IN_A_MINUTE - 1 {
        let at = start + Duration::from_secs(20 * u64::try_from(i).unwrap());
        recovery.lost(at, "unknown").unwrap();
        recovery.recovered();
    }
    let error = recovery
        .lost(start + Duration::from_secs(50), "removed")
        .unwrap_err();
    assert_eq!(code(&error), "ATL-RHI-0010");
    assert!(error.to_string().contains("removed"), "{error}");
}

#[test]
fn losses_more_than_a_minute_apart_never_end_the_run() {
    let start = Instant::now();
    let mut recovery = DeviceRecovery::new();
    for i in 0..10_u64 {
        recovery
            .lost(start + Duration::from_secs(31 * i), "unknown")
            .unwrap();
        recovery.recovered();
    }
}
