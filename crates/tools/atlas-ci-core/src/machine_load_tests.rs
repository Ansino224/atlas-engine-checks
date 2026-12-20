use crate::machine_load::{
    busy_between, fmt, machine, parse_proc_stat, parse_ticks_line, sample, windows_release,
};

#[test]
fn the_busy_fraction_is_one_minus_idle_over_total() {
    let busy = busy_between(Some((0, 0, 0)), Some((40, 60, 40))).unwrap();
    assert!((busy - 0.6).abs() < 1e-12);
    assert_eq!(
        busy_between(Some((0, 0, 0)), Some((100, 100, 0))),
        Some(0.0)
    );
    assert_eq!(busy_between(Some((0, 0, 0)), Some((0, 50, 50))), Some(1.0));
}

#[test]
fn unknown_or_empty_windows_have_no_fraction() {
    assert_eq!(busy_between(None, Some((1, 1, 1))), None);
    assert_eq!(busy_between(Some((1, 1, 1)), None), None);
    assert_eq!(busy_between(Some((1, 1, 1)), Some((1, 1, 1))), None);
    assert_eq!(
        busy_between(Some((5, 5, 5)), Some((4, 9, 9))),
        None,
        "a counter that went back"
    );
}

#[test]
fn the_load_is_formatted_as_a_percentage_or_unknown() {
    assert_eq!(fmt(Some(0.256)), "26%");
    assert_eq!(fmt(Some(0.0)), "0%");
    assert_eq!(fmt(None), "unknown");
}

#[test]
fn proc_stat_maps_to_the_windows_meaning() {
    // user nice system idle iowait irq softirq steal
    let ticks =
        parse_proc_stat("cpu  100 10 50 800 20 5 15 2 0 0\ncpu0 1 1 1 1 1 1 1 1\n").unwrap();
    assert_eq!(ticks, (820, 50 + 5 + 15 + 820, 100 + 10 + 2));
    assert_eq!(parse_proc_stat("cpu 1 2 3 4\n"), Some((4, 3 + 4, 1 + 2)));
    assert_eq!(parse_proc_stat("cpu 1 2 3\n"), None);
    assert_eq!(parse_proc_stat("intr 1 2 3 4\n"), None);
    assert_eq!(parse_proc_stat(""), None);
}

#[test]
fn the_helper_line_parses_or_is_unknown() {
    assert_eq!(parse_ticks_line("10 20 30\r\n"), Some((10, 20, 30)));
    assert_eq!(parse_ticks_line("none\n"), None);
    assert_eq!(parse_ticks_line("1 2\n"), None);
    assert_eq!(parse_ticks_line("1 2 3 4\n"), None);
    assert_eq!(parse_ticks_line(""), None);
}

#[test]
fn windows_eleven_starts_at_build_22000() {
    assert_eq!(
        windows_release("\r\nMicrosoft Windows [Version 10.0.26100.1234]\r\n"),
        "11"
    );
    assert_eq!(
        windows_release("Microsoft Windows [Version 10.0.22000.1]"),
        "11"
    );
    assert_eq!(
        windows_release("Microsoft Windows [Version 10.0.21999.1]"),
        "10"
    );
    assert_eq!(windows_release("nothing"), "10");
}

#[test]
fn the_machine_description_has_the_three_parts_of_the_baselines() {
    let text = machine();
    assert!(
        text.contains(" / ") && text.contains(" threads / "),
        "{text}"
    );
}

#[test]
fn a_real_sample_is_unknown_or_a_fraction() {
    if let Some(load) = sample(0.2) {
        assert!((0.0..=1.0).contains(&load), "{load}");
    }
}
