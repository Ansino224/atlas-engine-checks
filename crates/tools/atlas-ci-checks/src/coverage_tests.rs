use crate::coverage::{crate_of, parse_args, summarize, Args};
use crate::test_support::words;

fn args(floor: f64, exempt: &[&str]) -> Args {
    Args {
        floor,
        exempt: exempt.iter().map(|s| (*s).to_string()).collect(),
    }
}

fn file(name: &str, covered: u32, count: u32) -> String {
    format!(
        "{{\"filename\":\"{}\",\"summary\":{{\"lines\":{{\"count\":{count},\"covered\":{covered}}}}}}}",
        name.replace('\\', "\\\\")
    )
}

fn summary(files: &[String], total: &str) -> String {
    format!(
        "{{\"data\":[{{\"files\":[{}],\"totals\":{{\"lines\":{total}}}}}]}}",
        files.join(",")
    )
}

const TOTAL: &str = "{\"count\":300,\"covered\":250,\"percent\":83.33333}";

#[test]
fn crates_come_from_the_path_with_either_separator() {
    assert_eq!(
        crate_of("C:\\repo\\crates\\core\\atlas-math\\src\\lib.rs").as_deref(),
        Some("atlas-math")
    );
    assert_eq!(
        crate_of("/repo/crates/services/atlas-ui-style/src/a.rs").as_deref(),
        Some("atlas-ui-style")
    );
    assert_eq!(crate_of("/repo/examples/atlas-x/src/main.rs"), None);
    assert_eq!(crate_of("/repo/crates/core/other/src/lib.rs"), None);
    assert_eq!(
        crate_of("/repo/crates/core/atlas-core"),
        None,
        "needs a separator after the name"
    );
    assert_eq!(
        crate_of("/crates/x1/ignored/crates/core/atlas-a/src/b.rs").as_deref(),
        Some("atlas-a"),
        "a later match counts"
    );
}

#[test]
fn arguments_parse() {
    assert_eq!(
        parse_args(&[]).unwrap(),
        args(0.0, &["atlas-platform", "atlas-profile"])
    );
    assert_eq!(
        parse_args(&words("--floor 85 --exempt a,b")).unwrap(),
        args(85.0, &["a", "b"])
    );
    assert!(parse_args(&words("--floor")).is_err());
    assert!(parse_args(&words("--floor abc")).is_err());
    assert!(parse_args(&words("--floor 101")).is_err());
    assert!(parse_args(&words("--bogus")).is_err());
}

#[test]
fn files_are_summed_per_crate_and_printed_sorted_in_the_script_format() {
    let json = summary(
        &[
            file("C:\\r\\crates\\core\\atlas-math\\src\\a.rs", 50, 100),
            file("C:\\r\\crates\\core\\atlas-math\\src\\b.rs", 100, 100),
            file("C:\\r\\crates\\core\\atlas-core\\src\\a.rs", 30, 100),
            file("C:\\r\\xtask\\src\\a.rs", 1, 1),
        ],
        TOTAL,
    );
    let report = summarize(&json, &args(0.0, &[])).unwrap();
    assert_eq!(
        report.lines(),
        [
            "atlas-core               30%  (30 of 100 lines)",
            "atlas-math               75%  (150 of 200 lines)",
            "total                  83.3%  (250 of 300 lines)",
        ]
    );
    assert!(!report.failed());
}

#[test]
fn a_crate_under_the_floor_fails_unless_exempt() {
    let json = summary(
        &[
            file("/r/crates/core/atlas-a/src/a.rs", 84, 100),
            file("/r/crates/core/atlas-b/src/a.rs", 85, 100),
            file("/r/crates/core/atlas-c/src/a.rs", 10, 100),
        ],
        TOTAL,
    );
    let report = summarize(&json, &args(85.0, &["atlas-c"])).unwrap();
    assert!(report.failed());
    assert_eq!(
        report.lines().last().unwrap(),
        "under the floor of 85 percent: atlas-a 84%"
    );
    let ok = summarize(&json, &args(85.0, &["atlas-a", "atlas-c"])).unwrap();
    assert!(!ok.failed());
}

#[test]
fn the_floor_compares_the_rounded_percentage_like_the_script() {
    // 84.96 percent rounds to 85.0 and passes an 85 floor.
    let json = summary(
        &[file("/r/crates/core/atlas-a/src/a.rs", 8496, 10000)],
        TOTAL,
    );
    assert!(!summarize(&json, &args(85.0, &[])).unwrap().failed());
}

#[test]
fn a_crate_with_no_lines_is_one_hundred_percent() {
    let json = summary(&[file("/r/crates/core/atlas-a/src/a.rs", 0, 0)], TOTAL);
    let report = summarize(&json, &args(99.0, &[])).unwrap();
    assert_eq!(
        report.lines()[0],
        "atlas-a                 100%  (0 of 0 lines)"
    );
    assert!(!report.failed());
}

#[test]
fn damaged_summaries_are_errors_not_panics() {
    assert!(summarize("not json", &args(0.0, &[])).is_err());
    assert!(summarize("{}", &args(0.0, &[])).is_err());
    assert!(summarize("{\"data\":[]}", &args(0.0, &[])).is_err());
    assert!(summarize("{\"data\":[{}]}", &args(0.0, &[])).is_ok());
}
