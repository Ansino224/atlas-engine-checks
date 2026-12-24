//! Tests of time as a whole count: the unit, its seconds, its literals, the steps of the clock
//! and the periods. The expected counts were worked out apart, with exact fractions.

use crate::{FixedTime, Period, SimDuration};

const RATES: std::ops::RangeInclusive<u32> = 1..=480;

fn literal(text: &str) -> SimDuration {
    let (time, exact) = SimDuration::from_literal(text).unwrap();
    assert!(exact, "{text}");
    time
}

fn clock(rate_hz: u32) -> FixedTime {
    FixedTime::new(rate_hz).unwrap()
}

fn length_of(clock: &FixedTime, step: u64) -> SimDuration {
    clock.length_of(step).unwrap()
}

/// Whether the length of a step at this rate is a whole count.
fn whole(rate_hz: u32) -> bool {
    SimDuration::PER_SECOND % i64::from(rate_hz) == 0
}

#[test]
fn sixty_seconds_end_in_step_3600() {
    for (rate_hz, steps) in [(60, 3_600), (144, 8_640)] {
        let clock = clock(rate_hz);
        let mut left = literal("60s");
        let mut step = 0;
        while left > SimDuration::ZERO {
            left = left.checked_sub(length_of(&clock, step)).unwrap();
            step += 1;
        }
        assert_eq!((step, left), (steps, SimDuration::ZERO), "{rate_hz} Hz");
        assert_eq!(clock.step_at(literal("60s")), Some(steps), "{rate_hz} Hz");
    }
    assert_eq!(clock(240).step_at(literal("10min")), Some(144_000));
}

#[test]
fn the_step_in_seconds_has_the_bits_of_fixed_time() {
    let mut same = 0;
    for rate_hz in RATES.filter(|r| whole(*r)) {
        let clock = clock(rate_hz);
        for step in [0, 1, 2, 1_000_003] {
            let seconds = length_of(&clock, step).seconds();
            assert_eq!(seconds.to_bits(), clock.dt().to_bits(), "{rate_hz} Hz");
        }
        same += 1;
    }
    assert_eq!(same, 86);
}

#[test]
fn thirty_days_leave_no_error_at_any_rate() {
    let month = literal("720h");
    for rate_hz in RATES {
        let clock = clock(rate_hz);
        let steps = 30 * 86_400 * u64::from(rate_hz);
        assert_eq!(clock.start_of(steps), Some(month), "{rate_hz} Hz");
        assert_eq!(clock.step_at(month), Some(steps), "{rate_hz} Hz");
        // The steps of one second add up to it, on the first day and on the last.
        for first in [0, steps] {
            let mut sum = SimDuration::ZERO;
            for step in first..first + u64::from(rate_hz) {
                sum = sum.checked_add(length_of(&clock, step)).unwrap();
            }
            assert_eq!(sum, literal("1s"), "{rate_hz} Hz from step {first}");
        }
    }
}

#[test]
fn a_step_at_another_rate_changes_by_one_count_at_most() {
    for rate_hz in RATES {
        let clock = clock(rate_hz);
        let shortest = SimDuration::PER_SECOND / i64::from(rate_hz);
        let longest = shortest + i64::from(!whole(rate_hz));
        for step in 0..u64::from(rate_hz) {
            let counts = length_of(&clock, step).counts();
            assert!((shortest..=longest).contains(&counts), "{rate_hz} Hz");
        }
    }
}

#[test]
fn a_wait_ends_in_the_first_step_that_begins_at_or_after_it() {
    for rate_hz in [1, 60, 165, 480] {
        let clock = clock(rate_hz);
        for counts in [1, 11_759_999, 11_760_000, 11_760_001, 705_600_001] {
            let time = SimDuration::from_counts(counts);
            let step = clock.step_at(time).unwrap();
            assert!(clock.start_of(step).unwrap() >= time);
            assert!(clock.start_of(step - 1).unwrap() < time);
        }
        assert_eq!(clock.step_at(SimDuration::ZERO), Some(0));
        assert_eq!(clock.step_at(SimDuration::from_counts(-5)), Some(0));
    }
}

#[test]
fn a_step_past_the_range_has_no_time() {
    let clock = clock(1);
    // 414 years of seconds: the last whole second that fits.
    let last = 13_071_672_387;
    assert!(clock.start_of(last).is_some());
    assert_eq!(clock.start_of(last + 1), None);
    assert_eq!(clock.length_of(last), None);
    assert_eq!(clock.length_of(u64::MAX), None);
    let longest = SimDuration::from_counts(i64::MAX);
    assert_eq!(FixedTime::new(u32::MAX).unwrap().step_at(longest), None);
}

/// The steps before `steps` in which a moment of `period` falls, with the time they cover.
fn turns(period: Period, clock: &FixedTime, steps: u64) -> Vec<(u64, SimDuration)> {
    let mut before = SimDuration::from_counts(-1);
    let mut turns = Vec::new();
    for step in 0..steps {
        let now = clock.start_of(step).unwrap();
        let time = period.time_between(before, now).unwrap();
        if time > SimDuration::ZERO {
            turns.push((step, time));
            before = now;
        }
    }
    turns
}

#[test]
fn a_period_of_25_ms_keeps_its_average_at_60_hz() {
    let length = literal("25ms");
    let period = Period::new(length, SimDuration::ZERO).unwrap();
    let turns = turns(period, &clock(60), 60);
    let steps: Vec<u64> = turns.iter().map(|(step, _)| *step).collect();
    assert_eq!(steps[..7], [0, 2, 3, 5, 6, 8, 9], "one step, then two");
    assert_eq!(turns.len(), 40, "forty times a second");
    assert!(turns.iter().all(|(_, time)| *time == length));
}

#[test]
fn a_period_shorter_than_a_step_runs_once_a_step() {
    let period = Period::new(literal("5ms"), SimDuration::ZERO).unwrap();
    let turns = turns(period, &clock(50), 10);
    assert_eq!(turns.len(), 10);
    assert_eq!(turns[0].1, literal("5ms"), "the moment of the start alone");
    assert!(turns[1..].iter().all(|(_, time)| *time == literal("20ms")));
}

#[test]
fn a_late_turn_gets_the_time_of_every_moment_that_fell() {
    let length = literal("70ms");
    let clock = clock(165);
    for phase in ["0s", "1ms", "69.5ms"] {
        let period = Period::new(length, literal(phase)).unwrap();
        // Asked in every step, or in every seventh as an entity with a slower rate is.
        for stride in [1, 7] {
            let mut sum = SimDuration::ZERO;
            for step in (0..16_500).step_by(stride) {
                let from = clock.start_of(step).unwrap();
                let to = clock.start_of(step + stride as u64).unwrap();
                sum = sum
                    .checked_add(period.time_between(from, to).unwrap())
                    .unwrap();
            }
            let end = clock.start_of(16_500_u64.next_multiple_of(stride as u64));
            let whole = period.time_between(SimDuration::ZERO, end.unwrap());
            assert_eq!(Some(sum), whole, "{phase} by {stride}");
            let off = end.unwrap().checked_sub(sum).unwrap().counts().abs();
            assert!(off < length.counts(), "{phase} by {stride}");
        }
    }
}

#[test]
fn the_phase_moves_the_turns_and_counts_within_the_period() {
    let clock = clock(60);
    let length = literal("100ms");
    let late = |phase| Period::new(length, phase).unwrap();
    let first = |phase| turns(late(phase), &clock, 12)[0].0;
    assert_eq!(first(SimDuration::ZERO), 0);
    assert_eq!(first(literal("50ms")), 3);
    assert_eq!(late(literal("250ms")), late(literal("50ms")));
    let below = SimDuration::from_counts(-literal("50ms").counts());
    assert_eq!(late(below), late(literal("50ms")));
}

#[test]
fn a_period_needs_a_length_and_never_goes_back() {
    for counts in [0, -1] {
        let length = SimDuration::from_counts(counts);
        assert!(Period::new(length, SimDuration::ZERO).is_err());
    }
    let second = Period::new(literal("1s"), SimDuration::ZERO).unwrap();
    let back = second.time_between(literal("5s"), literal("2s"));
    assert_eq!(back, Some(SimDuration::ZERO));
    let longest = Period::new(SimDuration::from_counts(i64::MAX), SimDuration::ZERO).unwrap();
    let all = longest.time_between(
        SimDuration::from_counts(i64::MIN),
        SimDuration::from_counts(i64::MAX),
    );
    assert_eq!(all, None, "three times the range");
}

#[test]
fn a_literal_finer_than_a_count_is_named() {
    for (text, counts) in [
        ("1.5s", 1_058_400_000),
        ("200ms", 141_120_000),
        ("0.1s", 70_560_000),
        ("0s", 0),
        ("2min", 84_672_000_000),
        ("0.5h", 1_270_080_000_000),
        ("1_000ms", 705_600_000),
        ("0.10000000000000000000000000000000000000s", 70_560_000),
    ] {
        let read = SimDuration::from_literal(text).unwrap();
        assert_eq!(read, (SimDuration::from_counts(counts), true), "{text}");
    }
    for (text, counts) in [
        ("0.0000001ms", 0),
        ("0.000001s", 706),
        ("0.10000000000000000000000000000000000001s", 70_560_000),
        // Half a count goes to the even one, and a digit far behind it still counts.
        ("0.00006103515625h", 155_039_062),
        ("0.0000610351562500000000000000001h", 155_039_063),
    ] {
        let read = SimDuration::from_literal(text).unwrap();
        assert_eq!(read, (SimDuration::from_counts(counts), false), "{text}");
    }
}

#[test]
fn a_text_that_is_no_time_is_refused() {
    let digits = format!("{}s", "9".repeat(60));
    for text in [
        "",
        "s",
        "5",
        "1.s",
        ".5s",
        "1.2.3s",
        "-1s",
        "+1s",
        "1 s",
        "1e3s",
        "_1s",
        "1_s",
        "1._5s",
        "5m",
        "5S",
        "4000000h",
        digits.as_str(),
    ] {
        let error = SimDuration::from_literal(text).unwrap_err().to_string();
        assert!(error.contains(&format!("`{text}`")), "{error}");
    }
}

#[test]
fn seconds_come_in_and_out_as_the_nearest() {
    for (seconds, counts) in [
        (0.1, 70_560_000),
        (-1.5, -1_058_400_000),
        (1.0 / 165.0, 4_276_364),
        (1e-9, 1),
        (5e-10, 0),
        (f64::from_bits(1), 0),
        (-0.0, 0),
        (1e10, 7_056_000_000_000_000_000),
    ] {
        let time = SimDuration::from_seconds(seconds);
        assert_eq!(time, Some(SimDuration::from_counts(counts)), "{seconds}");
    }
    for seconds in [f64::NAN, f64::INFINITY, -f64::INFINITY, 1.4e10, f64::MAX] {
        assert_eq!(SimDuration::from_seconds(seconds), None, "{seconds}");
    }
    let mut counts = 1_i64;
    while counts < 1 << 52 {
        for near in [counts - 1, counts, -counts] {
            let time = SimDuration::from_counts(near);
            assert_eq!(SimDuration::from_seconds(time.seconds()), Some(time));
        }
        counts = counts * 3 + 1;
    }
}

#[test]
fn seconds_of_a_long_time_are_rounded_once() {
    // Counts past 2^53, where the count itself is no longer a number of 64 bits: these are the
    // ones a plain division gets wrong in the last place.
    for (counts, bits) in LONG {
        let seconds = SimDuration::from_counts(counts).seconds();
        assert_eq!(seconds.to_bits(), bits, "{counts}");
        let seconds = SimDuration::from_counts(-counts).seconds();
        assert_eq!(seconds.to_bits(), bits | (1 << 63), "-{counts}");
    }
}

const LONG: [(i64, u64); 3] = [
    (22_439_289_344_712_647, 0x417e_5417_1ec8_5874),
    (426_290_572_310_197_349, 0x41c2_0152_ecb6_d204),
    (5_700_043_739_366_362_598, 0x41fe_180f_9216_a37c),
];

#[test]
fn a_part_of_a_time_is_the_nearest_count() {
    let scaled = |counts, by| SimDuration::from_counts(counts).scaled(by);
    let is = |counts| Some(SimDuration::from_counts(counts));
    assert_eq!(scaled(1, 0.5), is(0), "half goes to the even count");
    assert_eq!(scaled(3, 0.5), is(2));
    assert_eq!(scaled(5, 0.5), is(2));
    assert_eq!(scaled(-3, 0.5), is(-2));
    assert_eq!(scaled(7, -2.0), is(-14));
    assert_eq!(scaled(i64::MAX, 1.0), is(i64::MAX), "no digit is lost");
    assert_eq!(scaled(i64::MIN, 1.0), is(i64::MIN));
    assert_eq!(scaled(i64::MIN, -1.0), None);
    assert_eq!(scaled(1, 9.3e18), None);
    assert_eq!(scaled(1, f64::NAN), None);
    assert_eq!(scaled(0, f64::MAX), is(0));
}

#[test]
fn a_sum_that_does_not_fit_is_said() {
    let one = SimDuration::from_counts(1);
    let longest = SimDuration::from_counts(i64::MAX);
    assert_eq!(longest.checked_add(one), None);
    assert_eq!(
        SimDuration::ZERO
            .checked_sub(longest)
            .map(SimDuration::counts),
        Some(-i64::MAX)
    );
    assert_eq!(SimDuration::from_counts(i64::MIN).checked_sub(one), None);
}
