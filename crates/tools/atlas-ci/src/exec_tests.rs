use crate::exec::{built_program, compile_cache_with, exe_name, Cmd, Runner};
use crate::test_support::Fixture;

#[test]
fn only_cargo_commands_that_compile_and_are_not_quiet_are_watched() {
    assert!(Cmd::cargo("x", &["build", "--locked"]).prints_progress());
    assert!(Cmd::cargo("x", &["clippy"]).prints_progress());
    assert!(Cmd::cargo("x", &["test"]).prints_progress());
    assert!(!Cmd::cargo("x", &["fmt", "--all"]).prints_progress());
    assert!(!Cmd::cargo("x", &["metadata"]).prints_progress());
    assert!(!Cmd::cargo("x", &["run", "-q"]).prints_progress());
    assert!(!Cmd::cargo("x", &["build", "--quiet"]).prints_progress());
    assert!(!Cmd::new("x", "git", &["status"]).prints_progress());
    assert!(!Cmd::cargo("x", &[]).prints_progress());
}

#[test]
fn builders_add_arguments_and_environment() {
    let cmd = Cmd::cargo("label", &["test"])
        .with_args(&["-p".to_string(), "a".to_string()])
        .with_env("K", "V");
    assert_eq!(cmd.args, ["test", "-p", "a"]);
    assert_eq!(cmd.env, [("K".to_string(), "V".to_string())]);
    assert_eq!(cmd.label, "label");
}

#[test]
fn built_programs_live_in_the_profile_folder_with_the_platform_suffix() {
    let path = built_program(std::path::Path::new("/t"), "ci-release", "tool");
    assert!(path.parent().unwrap().ends_with("ci-release"));
    assert_eq!(
        path.file_name().unwrap().to_string_lossy(),
        exe_name("tool")
    );
    let suffix = std::path::Path::new(&exe_name("tool"))
        .extension()
        .is_some();
    assert_eq!(suffix, cfg!(windows));
}

#[test]
fn a_failing_command_reports_its_label_and_a_missing_program_says_so() {
    let dir = Fixture::new();
    let repo = dir.repo();
    let runner = Runner::new(&repo);
    let me = std::env::current_exe().unwrap();
    let bad = Cmd::new("the label", &me.to_string_lossy(), &["--no-such-flag-xyz"]);
    assert_eq!(runner.run(&bad).unwrap_err(), "failed: the label");
    let missing = Cmd::new("x", "definitely-not-a-program-xyz", &[]);
    assert!(runner.run(&missing).unwrap_err().contains("cannot start"));
    assert!(runner
        .capture(&missing)
        .unwrap_err()
        .contains("cannot start"));
}

#[test]
fn a_test_run_keeps_its_standard_output_and_its_verdict() {
    let dir = Fixture::new();
    let repo = dir.repo();
    let runner = Runner::new(&repo);
    let me = std::env::current_exe().unwrap();
    let list = Cmd::new("list", &me.to_string_lossy(), &["--list"]);
    let (result, text) = runner.run_keep_stdout(&list);
    assert!(result.is_ok());
    assert!(
        text.contains("exec_tests::a_test_run_keeps_its_standard_output_and_its_verdict"),
        "{text}"
    );
    let logged = std::fs::read_to_string(dir.root().join("target/ci/tests.log")).unwrap();
    assert!(logged.contains("exec_tests::"), "the text is logged too");
    let bad = Cmd::new("the label", &me.to_string_lossy(), &["--no-such-flag-xyz"]);
    assert_eq!(
        runner.run_keep_stdout(&bad).0.unwrap_err(),
        "failed: the label"
    );
    let missing = Cmd::new("x", "definitely-not-a-program-xyz", &[]);
    assert!(runner
        .run_keep_stdout(&missing)
        .0
        .unwrap_err()
        .contains("cannot start"));
}

#[test]
fn capture_returns_standard_output() {
    let dir = Fixture::new();
    let repo = dir.repo();
    let runner = Runner::new(&repo);
    let text = runner
        .capture(&Cmd::new("git version", "git", &["--version"]))
        .unwrap();
    assert!(text.starts_with("git version"), "{text}");
    assert!(!runner.units().observed, "git is not watched");
}

#[test]
fn the_compile_cache_is_used_only_when_its_program_is_there_and_no_wrapper_was_chosen() {
    let root = std::env::temp_dir().join(format!("atlas-ci-cache-{}", std::process::id()));
    let folder = root.join(".tools").join("sccache");
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        compile_cache_with(&root, false).is_empty(),
        "no program, no cache"
    );
    std::fs::create_dir_all(&folder).expect("create the folder");
    std::fs::write(folder.join("sccache.exe"), b"x").expect("write the program");
    let env = compile_cache_with(&root, false);
    let keys: Vec<_> = env.iter().map(|(key, _)| *key).collect();
    assert_eq!(keys, ["RUSTC_WRAPPER", "SCCACHE_DIR", "SCCACHE_CACHE_SIZE"]);
    assert!(
        std::path::Path::new(&env[1].1).starts_with(&root),
        "the cache stays inside the repository"
    );
    assert!(
        compile_cache_with(&root, true).is_empty(),
        "a chosen wrapper wins"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_compile_cache_holds_25_gb_and_a_worktree_uses_the_main_checkouts_cache() {
    use crate::test_support::Fixture;
    let main = Fixture::new().with(".tools/sccache/sccache.exe", "x");
    let gitdir = main.root().join(".git").join("worktrees").join("slot-x");
    std::fs::create_dir_all(&gitdir).expect("create the gitdir");
    let worktree = Fixture::new().with(".git", &format!("gitdir: {}\n", gitdir.display()));
    let env = compile_cache_with(worktree.root(), false);
    let get = |key: &str| {
        env.iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| std::path::PathBuf::from(v))
    };
    assert_eq!(
        get("RUSTC_WRAPPER"),
        Some(main.root().join(".tools/sccache/sccache.exe"))
    );
    assert_eq!(
        get("SCCACHE_DIR"),
        Some(main.root().join(".tools").join("sccache-cache"))
    );
    assert_eq!(
        get("SCCACHE_CACHE_SIZE"),
        Some("25G".into()),
        "owner decision 20"
    );
}

#[test]
fn mutation_copies_get_the_compile_cache_of_the_repository_they_copy() {
    use crate::exec::mutation_cache_with;
    use crate::test_support::Fixture;
    let repo = Fixture::new().with(".tools/sccache/sccache.exe", "x");
    let tree = repo.root().join("target").join("mutants").join("tree");
    std::fs::create_dir_all(&tree).expect("create the copy");
    let env = mutation_cache_with(&tree, false);
    assert!(
        env.iter().any(|(k, v)| *k == "RUSTC_WRAPPER"
            && std::path::Path::new(v) == repo.root().join(".tools/sccache/sccache.exe")),
        "{env:?}"
    );
    // a run in place (the tree is the repository) uses the repository's own cache
    assert!(!mutation_cache_with(repo.root(), false).is_empty());
    assert!(
        mutation_cache_with(&tree, true).is_empty(),
        "a chosen wrapper wins"
    );
}
