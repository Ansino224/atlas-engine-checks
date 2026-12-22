use std::fs;
use std::path::Path;

use crate::layers::Package;
use crate::mutants_diff::{
    copy_dir_all, copy_tree, diff_text, jobs_from, new_file_diff, parallel_flags, parse_args,
    parse_diff_files, parse_listed, parse_missed, proptest_cases_for_mutation, run_in_diff, split,
    touched_packages, DiffArgs, Survivor, ToolRun,
};
use crate::select::Workspace;
use crate::test_support::Fixture;

fn lines(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn missed_lines_become_file_line_and_mutation() {
    let found = parse_missed(&lines(&[
        "crates/core/a/src/lib.rs:12:5: replace f -> bool with true",
        "crates\\core\\a\\src\\x.rs:3:9: replace + with * in g",
        "",
        "something unexpected",
    ]));
    assert_eq!(found.len(), 3);
    assert_eq!(found[0].file, "crates/core/a/src/lib.rs");
    assert_eq!(found[0].line, 12);
    assert_eq!(found[0].what, "replace f -> bool with true");
    assert_eq!(
        found[0].text(),
        "crates/core/a/src/lib.rs:12: replace f -> bool with true"
    );
    assert_eq!(
        found[1].file, "crates/core/a/src/x.rs",
        "backslashes become slashes"
    );
    assert_eq!(
        found[2].file, "",
        "a line that is not a mutation is kept, not dropped"
    );
    assert_eq!(found[2].what, "something unexpected");
}

#[test]
fn the_survivors_list_is_read_and_matches_by_file_and_mutation_not_by_line() {
    let listed = parse_listed(
        "# header\n\ncrates/a/src/lib.rs | replace f -> bool with true | equivalent: f is only called with true\n",
    )
    .unwrap();
    assert_eq!(listed.len(), 1);
    let moved = Survivor {
        file: "crates/a/src/lib.rs".into(),
        line: 999,
        what: "replace f -> bool with true".into(),
    };
    let other_file = Survivor {
        file: "crates/b/src/lib.rs".into(),
        line: 1,
        what: "replace f -> bool with true".into(),
    };
    let other_what = Survivor {
        file: "crates/a/src/lib.rs".into(),
        line: 1,
        what: "replace f -> bool with false".into(),
    };
    let (unlisted, accepted) = split(vec![moved.clone(), other_file, other_what], &listed);
    assert_eq!(accepted, [moved]);
    assert_eq!(unlisted.len(), 2);
}

#[test]
fn a_malformed_list_line_names_its_number() {
    for bad in ["a | b\n", "a | b | \n", " | b | c\n", "a | b | c | d\n"] {
        let message = parse_listed(&format!("# ok\n{bad}")).unwrap_err();
        assert!(message.contains(":2:"), "{bad}: {message}");
    }
}

#[test]
fn the_files_of_a_diff_are_read_from_the_plus_lines() {
    let diff = "diff --git a/x/b.rs b/x/b.rs\n--- a/x/b.rs\n+++ b/x/b.rs\n@@ -1 +1 @@\n-a\n+b\ndiff --git a/x/a.rs b/x/a.rs\nnew file mode 100644\n--- /dev/null\n+++ b/x/a.rs\n@@ -0,0 +1 @@\n+c\ndiff --git a/gone.rs b/gone.rs\n--- a/gone.rs\n+++ /dev/null\n";
    assert_eq!(parse_diff_files(diff), ["x/a.rs", "x/b.rs"]);
}

#[test]
fn a_new_file_is_a_diff_that_adds_every_line() {
    let diff = new_file_diff("p/src/n.rs", "one\ntwo\n");
    assert!(diff.contains("--- /dev/null\n+++ b/p/src/n.rs\n@@ -0,0 +1,2 @@\n+one\n+two\n"));
    assert_eq!(parse_diff_files(&diff), ["p/src/n.rs"]);
}

fn workspace() -> Workspace {
    let package = |name: &str, dir: &str| Package {
        name: name.into(),
        manifest: format!("{dir}/Cargo.toml"),
        ..Package::default()
    };
    Workspace::from_packages(&[package("a", "crates/core/a"), package("b", "crates/core/b")])
}

#[test]
fn only_rust_files_inside_packages_name_a_package() {
    let files = lines(&[
        "crates/core/a/src/lib.rs",
        "crates/core/a/src/more.rs",
        "crates/core/b/README.md",
        "docs/x.rs",
        "scripts/tool.rs",
    ]);
    assert_eq!(touched_packages(&files, &workspace()), ["a"]);
}

fn repository() -> Fixture {
    Fixture::git_copy(
        "mutants-diff",
        &[
            (".gitignore", "target/\n.worktrees/\n"),
            ("crates/core/a/Cargo.toml", "[package]\n"),
            (
                "crates/core/a/src/lib.rs",
                "pub fn f() -> bool {\n    true\n}\n",
            ),
            ("crates/core/b/Cargo.toml", "[package]\n"),
            ("crates/core/b/src/lib.rs", "pub fn g() {}\n"),
        ],
        Some("work"),
    )
}

#[test]
fn the_diff_has_zero_context_and_includes_untracked_rust_files() {
    let dir = repository();
    dir.write(
        "crates/core/a/src/lib.rs",
        b"pub fn f() -> bool {\n    false\n}\n",
    );
    dir.write("crates/core/b/src/new.rs", b"pub fn n() {}\n");
    dir.write("notes.txt", b"not rust\n");
    let diff = diff_text(dir.root(), None).unwrap();
    assert_eq!(
        parse_diff_files(&diff),
        ["crates/core/a/src/lib.rs", "crates/core/b/src/new.rs"]
    );
    assert!(diff.contains("@@ -2 +2 @@"), "zero context: {diff}");
    assert!(!diff.contains("notes.txt"));
}

#[test]
fn the_copy_has_the_tracked_and_untracked_files_but_not_ignored_or_deleted_ones() {
    let dir = repository();
    dir.write("target/junk.bin", b"x");
    dir.write(".worktrees/other/locked.bin", b"x");
    dir.write("crates/core/b/src/new.rs", b"pub fn n() {}\n");
    fs::remove_file(dir.root().join("crates/core/b/src/lib.rs")).unwrap();
    let dest = dir.root().join("target/copy");
    let copied = copy_tree(dir.root(), &dest).unwrap();
    assert!(copied >= 4);
    assert!(dest.join("crates/core/a/src/lib.rs").is_file());
    assert!(dest.join("crates/core/b/src/new.rs").is_file());
    assert!(
        !dest.join("crates/core/b/src/lib.rs").exists(),
        "deleted on disk"
    );
    assert!(!dest.join("target/junk.bin").exists());
    assert!(
        !dest.join(".worktrees").exists(),
        "other agents' folders are never copied"
    );
    // a second copy replaces the first
    fs::write(dest.join("stale.txt"), "x").unwrap();
    copy_tree(dir.root(), &dest).unwrap();
    assert!(!dest.join("stale.txt").exists());
}

#[test]
fn arguments_parse() {
    let words = |t: &str| -> Vec<String> { t.split_whitespace().map(str::to_string).collect() };
    let args = parse_args(&words("--in-diff --base HEAD~2 --max-survivors 3 -p a,b")).unwrap();
    assert_eq!(
        args,
        DiffArgs {
            base: Some("HEAD~2".into()),
            max_survivors: 3,
            packages: lines(&["a", "b"]),
        }
    );
    assert!(parse_args(&words("--in-diff --base")).is_err());
    assert!(parse_args(&words("--in-diff --max-survivors x")).is_err());
    assert!(parse_args(&words("--in-diff --wat")).is_err());
}

/// A stand-in for `cargo mutants`: writes the result files, and "mutates" the copy it is given.
fn fake_tool(
    missed: &'static str,
    write_outcomes: bool,
) -> impl Fn(&Path, &Path, &[String], &Path) -> Result<ToolRun, String> {
    move |tree: &Path, _patch: &Path, _packages: &[String], out: &Path| {
        let result = out.join("mutants.out");
        fs::create_dir_all(&result).map_err(|e| e.to_string())?;
        if write_outcomes {
            fs::write(result.join("outcomes.json"), "{}").map_err(|e| e.to_string())?;
            fs::write(result.join("missed.txt"), missed).map_err(|e| e.to_string())?;
        }
        // the tool mutates its copy
        fs::write(tree.join("crates/core/a/src/lib.rs"), "MUTATED").map_err(|e| e.to_string())?;
        Ok(ToolRun::Ran)
    }
}

fn changed_repo() -> Fixture {
    let dir = repository();
    dir.write(
        "crates/core/a/src/lib.rs",
        b"pub fn f() -> bool {\n    false\n}\n",
    );
    dir
}

fn run_with(dir: &Fixture, tool: &crate::mutants_diff::ToolFn, args: &DiffArgs) -> (bool, String) {
    let mut out = Vec::new();
    let report = run_in_diff(&dir.repo(), args, &workspace(), tool, &mut out).unwrap();
    (
        report.failed(),
        String::from_utf8(out).unwrap() + &report.lines().join("\n"),
    )
}

#[test]
fn a_clean_run_passes_and_the_original_sources_are_never_touched() {
    let dir = changed_repo();
    let before = fs::read_to_string(dir.root().join("crates/core/a/src/lib.rs")).unwrap();
    let (failed, text) = run_with(&dir, &fake_tool("", true), &DiffArgs::default());
    assert!(!failed, "{text}");
    assert!(text.contains("0 survivors not listed"));
    let after = fs::read_to_string(dir.root().join("crates/core/a/src/lib.rs")).unwrap();
    assert_eq!(before, after, "the tool worked on a copy");
    let copy = fs::read_to_string(
        dir.root()
            .join("target/mutants/tree/crates/core/a/src/lib.rs"),
    )
    .unwrap();
    assert_eq!(copy, "MUTATED");
}

#[test]
fn an_unlisted_survivor_fails_and_is_printed_as_file_line_and_mutation() {
    let dir = changed_repo();
    let tool = fake_tool(
        "crates/core/a/src/lib.rs:2:5: replace f -> bool with true\n",
        true,
    );
    let (failed, text) = run_with(&dir, &tool, &DiffArgs::default());
    assert!(failed);
    assert!(
        text.contains("survivor: crates/core/a/src/lib.rs:2: replace f -> bool with true"),
        "{text}"
    );
    assert!(text.contains("1 survivors not listed"));
}

#[test]
fn a_listed_survivor_passes_and_max_survivors_tolerates_a_number() {
    let dir = changed_repo();
    dir.write(
        "scripts/mutants-survivors.txt",
        b"crates/core/a/src/lib.rs | replace f -> bool with true | equivalent\n",
    );
    let tool = fake_tool(
        "crates/core/a/src/lib.rs:2:5: replace f -> bool with true\n",
        true,
    );
    let (failed, text) = run_with(&dir, &tool, &DiffArgs::default());
    assert!(!failed, "{text}");
    assert!(text.contains("listed: crates/core/a/src/lib.rs:2"));
    let other = fake_tool(
        "crates/core/a/src/lib.rs:2:5: replace f -> bool with false\n",
        true,
    );
    let (failed, _) = run_with(
        &dir,
        &other,
        &DiffArgs {
            max_survivors: 1,
            ..DiffArgs::default()
        },
    );
    assert!(!failed, "one survivor is within the limit of one");
    let (failed, _) = run_with(&dir, &other, &DiffArgs::default());
    assert!(failed);
}

#[test]
fn no_result_from_the_tool_is_a_failure_never_zero_survivors() {
    let dir = changed_repo();
    let (failed, text) = run_with(&dir, &fake_tool("", false), &DiffArgs::default());
    assert!(failed);
    assert!(text.contains("produced no result"), "{text}");
}

#[test]
fn a_diff_without_rust_code_in_a_package_has_nothing_to_mutate() {
    let dir = repository();
    dir.write("docs/readme.md", b"text\n");
    dir.write("tools/script.rs", b"fn main() {}\n");
    let never = |_: &Path, _: &Path, _: &[String], _: &Path| -> Result<ToolRun, String> {
        Err("the tool must not run".into())
    };
    let (failed, text) = run_with(&dir, &never, &DiffArgs::default());
    assert!(!failed);
    assert!(text.contains("nothing to mutate"));
}

#[test]
fn the_packages_can_be_narrowed() {
    let dir = changed_repo();
    let only_b = DiffArgs {
        packages: lines(&["b"]),
        ..DiffArgs::default()
    };
    let never = |_: &Path, _: &Path, _: &[String], _: &Path| -> Result<ToolRun, String> {
        Err("the tool must not run".into())
    };
    let (failed, text) = run_with(&dir, &never, &only_b);
    assert!(!failed);
    assert!(text.contains("nothing to mutate"));
}

#[test]
fn a_diff_that_overlaps_no_mutant_passes_without_a_result_file() {
    let dir = changed_repo();
    let none = |_: &Path, _: &Path, _: &[String], _: &Path| -> Result<ToolRun, String> {
        Ok(ToolRun::NoMutants)
    };
    let (failed, text) = run_with(&dir, &none, &DiffArgs::default());
    assert!(!failed, "{text}");
    assert!(text.contains("no mutant overlaps"), "{text}");
}

#[test]
fn a_mutant_that_times_out_counts_as_a_survivor() {
    let dir = changed_repo();
    let tool = |_: &Path, _: &Path, _: &[String], out: &Path| -> Result<ToolRun, String> {
        let result = out.join("mutants.out");
        fs::create_dir_all(&result).map_err(|e| e.to_string())?;
        fs::write(result.join("outcomes.json"), "{}").map_err(|e| e.to_string())?;
        fs::write(result.join("missed.txt"), "").map_err(|e| e.to_string())?;
        fs::write(
            result.join("timeout.txt"),
            "crates/core/a/src/lib.rs:2:5: replace f -> bool with true\n",
        )
        .map_err(|e| e.to_string())?;
        Ok(ToolRun::Ran)
    };
    let (failed, text) = run_with(&dir, &tool, &DiffArgs::default());
    assert!(failed, "{text}");
    assert!(
        text.contains("survivor: crates/core/a/src/lib.rs:2"),
        "{text}"
    );
}

#[test]
fn a_mutation_text_that_contains_a_double_pipe_is_one_field() {
    let listed = parse_listed("a.rs | replace && with || in f | why it cannot matter\n").unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].what, "replace && with || in f");
}

#[test]
fn mutation_runs_use_few_property_cases_unless_the_caller_chose() {
    assert_eq!(proptest_cases_for_mutation(None), "16");
    assert_eq!(proptest_cases_for_mutation(Some("256")), "256");
}

#[test]
fn one_job_runs_in_place_and_several_jobs_copy_the_warm_target() {
    assert_eq!(parallel_flags(1), vec!["--in-place"]);
    assert_eq!(parallel_flags(0), vec!["--in-place"]);
    assert_eq!(
        parallel_flags(3),
        vec!["--jobs", "3", "--copy-target", "true"]
    );
}

#[test]
fn the_number_of_jobs_comes_from_the_environment_and_is_bounded() {
    assert_eq!(jobs_from(None), 1);
    assert_eq!(jobs_from(Some("3")), 3);
    assert_eq!(jobs_from(Some("0")), 1);
    assert_eq!(jobs_from(Some("many")), 1);
    assert_eq!(jobs_from(Some("64")), 8);
}

#[test]
fn a_directory_is_copied_with_its_nested_files() {
    let fixture = Fixture::new()
        .with("from/a.txt", "a")
        .with("from/deep/er/b.txt", "bb");
    let to = fixture.root().join("to");
    let count = copy_dir_all(&fixture.root().join("from"), &to).unwrap();
    assert_eq!(count, 2);
    assert_eq!(
        std::fs::read_to_string(to.join("deep/er/b.txt")).unwrap(),
        "bb"
    );
}

#[test]
fn temporary_linker_files_are_not_copied() {
    let fixture = Fixture::new()
        .with("from/keep.exe", "k")
        .with("from/deps/a.exe.tmp0", "t");
    let to = fixture.root().join("to");
    let count = copy_dir_all(&fixture.root().join("from"), &to).unwrap();
    assert_eq!(count, 1);
    assert!(!to.join("deps/a.exe.tmp0").exists());
}
