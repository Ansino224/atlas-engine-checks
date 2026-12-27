//! Tests of `boot`.

use super::{BootConfig, ClockMode, Profile};

fn parse(args: &[&str]) -> BootConfig {
    BootConfig::from_args(args.iter().map(ToString::to_string)).unwrap()
}

fn code_of(args: &[&str]) -> String {
    BootConfig::from_args(args.iter().map(ToString::to_string))
        .unwrap_err()
        .code()
        .to_string()
}

#[test]
fn defaults_describe_a_normal_game() {
    let c = BootConfig::default();
    assert_eq!(c.profile, Profile::Full);
    assert_eq!(c.clock, ClockMode::Real);
    assert_eq!(
        (c.rate_hz, c.seed, c.max_ticks, c.threads),
        (64, 0, None, None)
    );
    assert_eq!(c.log_filter, "info");
    assert!(c.rest.is_empty());
}

#[test]
fn profiles_parse_by_name_ignoring_case_and_display_back() {
    for profile in Profile::ALL {
        assert_eq!(
            Profile::parse(&profile.to_string().to_uppercase()),
            Some(profile)
        );
    }
    assert_eq!(Profile::parse("nope"), None);
}

#[test]
fn headless_uses_a_simulated_clock_and_server_a_real_one() {
    let h = parse(&["--headless"]);
    assert_eq!(
        (h.profile, h.clock),
        (Profile::Headless, ClockMode::Simulated)
    );
    let s = parse(&["--server"]);
    assert_eq!((s.profile, s.clock), (Profile::Server, ClockMode::Real));
    assert_eq!(parse(&["--minimal"]).profile, Profile::Minimal);
    assert_eq!(parse(&["--editor"]).profile, Profile::Editor);
    assert_eq!(parse(&["--profile=Editor"]).profile, Profile::Editor);
}

#[test]
fn an_explicit_clock_wins_over_the_profile_default_in_any_order() {
    assert_eq!(
        parse(&["--headless", "--clock=real"]).clock,
        ClockMode::Real
    );
    assert_eq!(
        parse(&["--clock=real", "--headless"]).clock,
        ClockMode::Real
    );
    assert_eq!(
        parse(&["--server", "--clock=simulated"]).clock,
        ClockMode::Simulated
    );
}

#[test]
fn numeric_and_text_options_are_read() {
    let c = parse(&[
        "--rate=128",
        "--seed=9",
        "--ticks=500",
        "--threads=3",
        "--log=debug",
    ]);
    assert_eq!(
        (c.rate_hz, c.seed, c.max_ticks, c.threads),
        (128, 9, Some(500), Some(3))
    );
    assert_eq!(c.log_filter, "debug");
}

#[test]
fn bad_values_are_rejected_with_a_code() {
    for args in [
        &["--rate=abc"][..],
        &["--rate=0"],
        &["--threads=0"],
        &["--seed=-1"],
        &["--ticks="],
        &["--profile=nope"],
        &["--clock=sometimes"],
        &["--rate"],
    ] {
        assert_eq!(code_of(args), "ATL-CORE-0010", "{args:?}");
    }
}

#[test]
fn unknown_flags_and_positionals_are_passed_through_in_order() {
    let c = parse(&["--headless", "--my-flag", "level1", "--volume=3"]);
    assert_eq!(c.rest, ["--my-flag", "level1", "--volume=3"]);
}

#[test]
fn double_dash_ends_the_engine_options() {
    let c = parse(&["--seed=1", "--", "--seed=2", "--headless"]);
    assert_eq!(c.seed, 1);
    assert_eq!(c.profile, Profile::Full);
    assert_eq!(c.rest, ["--seed=2", "--headless"]);
}

#[test]
fn environment_sets_defaults_and_arguments_win() {
    let env = |key: &str| match key {
        "ATLAS_PROFILE" => Some("headless".to_string()),
        "ATLAS_RATE" => Some("30".to_string()),
        "ATLAS_SEED" => Some("5".to_string()),
        "ATLAS_LOG" => Some("trace".to_string()),
        _ => None,
    };
    let c = BootConfig::from_env_and_args(env, ["--seed=8".to_string()]).unwrap();
    assert_eq!(c.profile, Profile::Headless);
    assert_eq!(c.clock, ClockMode::Simulated);
    assert_eq!((c.rate_hz, c.seed), (30, 8));
    assert_eq!(c.log_filter, "trace");
    let bad = |key: &str| (key == "ATLAS_RATE").then(|| "x".to_string());
    assert!(BootConfig::from_env_and_args(bad, Vec::<String>::new()).is_err());
}
