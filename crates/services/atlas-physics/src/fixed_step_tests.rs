use atlas_math::Real;

use crate::FixedStep;

const DT: Real = 0.01;

/// A tolerance: `x` in f64, so these tests are unchanged there; at least `1e-6` with
/// `precision-f32`, a few rounding steps of the times of a frame (L-physics-06).
fn tol(x: f64) -> Real {
    if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
        x as Real
    } else {
        x.max(1e-6) as Real
    }
}

fn code<T: std::fmt::Debug>(result: atlas_core::Result<T>) -> String {
    result.unwrap_err().code().to_string()
}

#[test]
fn catch_up_is_capped_and_lost_time_reported() {
    let mut driver = FixedStep::new(4).unwrap();
    let hitch = driver.advance(0.1, DT).unwrap();
    assert_eq!(hitch.steps, 4);
    assert!((hitch.lost_time - 0.06).abs() < tol(1e-12), "{hitch:?}");
    assert!(driver.leftover() < DT);
    // The next normal frame is not slowed by the hitch.
    let next = driver.advance(0.025, DT).unwrap();
    assert_eq!(next.steps, 2);
    assert!(next.lost_time.abs() < tol(1e-15));
    assert!((driver.leftover() - 0.005).abs() < tol(1e-9));
    assert!((next.alpha - 0.5).abs() < tol(1e-6));
}

#[test]
fn exactly_the_cap_loses_nothing() {
    let mut driver = FixedStep::new(4).unwrap();
    let full = driver.advance(0.0405, DT).unwrap();
    assert_eq!(full.steps, 4);
    assert!(full.lost_time.abs() < tol(1e-15));
    let one_more = driver.advance(0.0505, DT).unwrap();
    assert_eq!(one_more.steps, 4);
    assert!((one_more.lost_time - DT).abs() < tol(1e-12), "{one_more:?}");
}

#[test]
fn short_frames_accumulate() {
    let mut driver = FixedStep::new(4).unwrap();
    assert_eq!(driver.advance(0.004, DT).unwrap().steps, 0);
    assert_eq!(driver.advance(0.004, DT).unwrap().steps, 0);
    let third = driver.advance(0.004, DT).unwrap();
    assert_eq!(third.steps, 1);
    assert!((driver.leftover() - 0.002).abs() < tol(1e-12));
    assert_eq!(driver.max_steps(), 4);
}

#[test]
fn bad_input_is_a_coded_error() {
    assert_eq!(code(FixedStep::new(0)), "ATL-PHYS-0002");
    let mut driver = FixedStep::new(1).unwrap();
    assert_eq!(code(driver.advance(-0.1, DT)), "ATL-PHYS-0002");
    assert_eq!(code(driver.advance(Real::NAN, DT)), "ATL-PHYS-0002");
    assert_eq!(code(driver.advance(Real::INFINITY, DT)), "ATL-PHYS-0002");
    assert_eq!(code(driver.advance(0.1, 0.0)), "ATL-PHYS-0002");
    assert_eq!(code(driver.advance(0.1, Real::NAN)), "ATL-PHYS-0002");
    // A refused frame changes nothing.
    assert!(driver.leftover().abs() < tol(1e-15));
    assert_eq!(driver.advance(0.0, DT).unwrap().steps, 0);
}

#[test]
fn a_step_due_on_a_boundary_is_not_lost_to_rounding() {
    // 1/30 s then a one-second frame at 60 Hz: 62 steps, nothing left. In f32 the sum lands a
    // hair under 62 steps; the step is still due (L-physics-06).
    let dt: Real = 1.0 / 60.0;
    let mut driver = FixedStep::new(100).unwrap();
    let first = driver.advance(1.0 / 30.0, dt).unwrap();
    let second = driver.advance(1.0, dt).unwrap();
    assert_eq!(first.steps + second.steps, 62, "{first:?} {second:?}");
    assert!(driver.leftover() < tol(1e-9), "{}", driver.leftover());
    assert!(second.alpha < tol(1e-9), "{second:?}");
}
