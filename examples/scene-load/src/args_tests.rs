//! Tests of the command line and of what the window option leaves alone.

use super::{parse_args, Options};
use crate::load::run;

/// The recorded hash after 120 ticks on one thread (the same as in `load_tests`).
const GOLDEN_AFTER_STEPS: u64 = 0x702e_d8b5_5136_e8de;

fn parse(args: &[&str]) -> atlas_core::Result<Options> {
    parse_args(args.iter().map(|a| (*a).to_owned()))
}

#[test]
fn the_defaults_are_headless() {
    let o = parse(&[]).unwrap();
    assert_eq!(
        (o.threads, o.ticks, o.window),
        (vec![1, 2, 4, 8], 120, false)
    );
}

#[test]
fn the_window_option_is_a_flag_without_a_value() {
    let o = parse(&["--window", "--ticks", "10"]).unwrap();
    assert!(o.window);
    assert_eq!(o.ticks, 10);
    assert!(parse(&["--ticks", "10", "--window"]).unwrap().window);
}

#[test]
fn bad_options_are_still_refused() {
    assert!(parse(&["--nope"]).is_err());
    assert!(parse(&["--ticks"]).is_err());
    assert!(parse(&["--threads", "0"]).is_err());
}

#[test]
fn the_headless_default_run_is_unchanged_by_the_window_option() {
    let plain = parse(&[]).unwrap();
    let windowed = parse(&["--window"]).unwrap();
    assert_eq!(
        (plain.threads, plain.ticks),
        (windowed.threads, windowed.ticks)
    );
    assert_eq!(run(1, 120).unwrap().1, GOLDEN_AFTER_STEPS);
}

#[test]
fn the_hidden_option_is_a_flag_without_a_value() {
    assert!(!parse(&["--window"]).unwrap().hidden);
    let o = parse(&["--window", "--hidden", "--ticks", "10"]).unwrap();
    assert!(o.hidden && o.window);
    assert!(
        parse(&["--hidden"]).is_err(),
        "nothing to hide without a window"
    );
}
