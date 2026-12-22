use crate::shaders::{check, projects};
use crate::test_support::{real_repo, Fixture};

#[test]
fn the_engine_and_every_project_with_shaders_are_checked() {
    let f = Fixture::new()
        .with("samples/one/project.atl", "")
        .with("samples/one/shaders/a.wgsl", "")
        .with("samples/one/shaders/deep/b.wgsl", "")
        .with("samples/none/project.atl", "")
        .with("samples/loose.wgsl", "");
    assert_eq!(projects(&f.repo()), ["samples/one"]);
    let mut seen = Vec::new();
    let report = check(&f.repo(), &mut |args| {
        seen.push(args.join(" "));
        Ok((true, vec!["atlas shader check: all ok".to_owned()]))
    })
    .unwrap();
    assert_eq!(seen, ["shader check", "shader check samples/one"]);
    assert!(!report.failed());
}

#[test]
fn a_failed_command_fails_the_check_with_its_lines() {
    let f = Fixture::new();
    let report = check(&f.repo(), &mut |_| {
        Ok((false, vec!["error: a.wgsl: ATL-SHADER-0002: no".to_owned()]))
    })
    .unwrap();
    assert!(report.failed());
    assert!(report.lines().iter().any(|l| l.contains("ATL-SHADER-0002")));
    // A command that does not start stops the check: silence is not a pass.
    assert!(check(&f.repo(), &mut |_| Err("cannot start".to_owned())).is_err());
}

#[test]
fn the_samples_of_the_repository_are_found() {
    for project in projects(&real_repo()) {
        assert!(project.starts_with("samples/"), "{project}");
    }
}
