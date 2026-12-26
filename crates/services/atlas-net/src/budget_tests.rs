use std::time::Duration;

use proptest::prelude::*;

use crate::budget::{Budget, DEFAULT_BYTES, LEAST_BYTES};

fn seconds(count: u64) -> Duration {
    Duration::from_secs(count)
}

fn told(budget: &mut Budget, arrived: u32, lost: u32) {
    for _ in 0..arrived {
        budget.arrived();
    }
    for _ in 0..lost {
        budget.lost();
    }
}

#[test]
fn the_budget_falls_with_loss_and_grows_back() {
    let mut budget = Budget::new(DEFAULT_BYTES);
    assert_eq!(budget.rate(), 64_000);

    told(&mut budget, 19, 1);
    budget.advance(seconds(1));
    assert_eq!(budget.rate(), 64_000, "5 percent is accepted");

    told(&mut budget, 18, 1);
    budget.advance(Duration::from_millis(1999));
    assert_eq!(budget.rate(), 64_000, "the second is not over");
    budget.advance(seconds(2));
    assert_eq!(budget.rate(), 32_000);

    for (second, rate) in [(3, 16_000), (4, 8_000), (5, 8_000)] {
        told(&mut budget, 0, 1);
        budget.advance(seconds(second));
        assert_eq!(budget.rate(), rate);
    }
    budget.advance(seconds(6));
    assert_eq!(budget.rate(), 12_000);
    budget.advance(seconds(8));
    assert_eq!(budget.rate(), 20_000, "two seconds at once count as two");
    budget.advance(seconds(100));
    assert_eq!(budget.rate(), 64_000, "never over its most");
}

#[test]
fn a_fall_after_a_long_wait_grows_for_the_rest_of_it() {
    let mut budget = Budget::new(DEFAULT_BYTES);
    told(&mut budget, 0, 1);
    budget.advance(seconds(4));
    assert_eq!(budget.rate(), 32_000 + 3 * 4_000);
}

#[test]
fn a_budget_is_never_under_the_least() {
    assert_eq!(Budget::new(0).rate(), LEAST_BYTES);
    assert_eq!(Budget::new(u32::MAX).rate(), u32::MAX);
}

#[test]
fn a_quiet_connection_saves_a_tenth_of_a_second() {
    let mut budget = Budget::new(10_000);
    budget.advance(seconds(50));
    budget.spend(999);
    assert!(budget.open());
    budget.spend(1);
    assert!(!budget.open(), "1 000 bytes are a tenth of a second");
    budget.spend(100);
    budget.advance(seconds(50) + Duration::from_millis(10));
    assert!(!budget.open(), "the 100 bytes over are paid first");
    budget.advance(seconds(50) + Duration::from_micros(10_100));
    assert!(budget.open());
}

#[test]
fn a_time_that_goes_back_earns_nothing() {
    let mut budget = Budget::new(10_000);
    budget.advance(seconds(10));
    budget.spend(2_000);
    for _ in 0..100 {
        budget.advance(seconds(9));
        budget.advance(seconds(10));
    }
    assert!(!budget.open());
    budget.advance(Duration::MAX);
    assert!(budget.open());
}

proptest! {
    /// Over any time what leaves is at most the speed for that time, what was saved and the one
    /// datagram that may pass the end.
    #[test]
    fn the_budget_is_never_passed(
        bytes in 0_u32..1_000_000,
        steps in prop::collection::vec((0_u64..200_000_000, 1_usize..1_228), 1..200),
    ) {
        let mut budget = Budget::new(bytes);
        let most = u128::from(budget.rate());
        let mut now = Duration::ZERO;
        let mut sent = 0_u128;
        for (passed, size) in steps {
            now += Duration::from_nanos(passed);
            budget.advance(now);
            while budget.open() {
                budget.spend(size);
                sent += size as u128;
            }
            let allowed = most * now.as_nanos() / 1_000_000_000 + most / 10 + 1_229;
            prop_assert!(sent <= allowed, "{sent} of {allowed}");
        }
    }
}
