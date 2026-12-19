//! The scratch-folder rule (`hub.md` section 11.3, MF-1): a project under the system temporary
//! folder or under an engine repository's `target/` is a copy no person made; a folder that
//! only looks like one is not.

use std::path::Path;

use crate::testutil::Scratch;
use crate::{in_engine_folder, is_scratch_folder};

/// Makes `path` and its parents.
fn folder(path: &Path) {
    std::fs::create_dir_all(path).unwrap();
}

/// An engine repository at `root`: a `Cargo.toml` beside a `crates/` folder.
fn engine_repository(root: &Path) {
    folder(&root.join("crates"));
    std::fs::write(root.join("Cargo.toml"), "[workspace]\n").unwrap();
}

#[test]
fn scratch_folder_under_temp_is_detected() {
    let scratch = Scratch::new();
    let temp = scratch.path().join("temp");
    let project = temp.join("claude").join("third-person");
    folder(&project);
    assert!(is_scratch_folder(&project, Some(&temp)));
    // A folder already deleted (an old entry of the list) is still under the temp folder.
    assert!(is_scratch_folder(&temp.join("gone").join("p"), Some(&temp)));
    // The temp folder spelled with `..` names the same folder.
    let spelled = temp.join("claude").join("..");
    assert!(is_scratch_folder(&project, Some(&spelled)));
    // A folder beside the temp folder, and a folder whose name only starts like it, are not.
    let beside = scratch.path().join("work").join("game");
    folder(&beside);
    assert!(!is_scratch_folder(&beside, Some(&temp)));
    let prefix = scratch.path().join("temp-not").join("game");
    folder(&prefix);
    assert!(!is_scratch_folder(&prefix, Some(&temp)));
    // Without a temp folder only the engine rule is left.
    assert!(!is_scratch_folder(&project, None));
}

#[cfg(windows)]
#[test]
fn scratch_folder_under_temp_ignores_letter_case_on_windows() {
    let scratch = Scratch::new();
    let temp = scratch.path().join("Temp");
    folder(&temp);
    let gone = Path::new(&temp.to_string_lossy().to_uppercase()).join("gone");
    assert!(is_scratch_folder(&gone, Some(&temp)));
}

/// A temporary folder reached by another name (a short name such as `RUNNER~1`, or a link): a
/// project deleted since is still known as a scratch copy (found on a hosted machine, 2026-12-19).
#[cfg(windows)]
#[test]
fn a_deleted_folder_under_another_name_of_temp_is_detected() {
    let scratch = Scratch::new();
    let temp = scratch.path().join("temp");
    folder(&temp);
    let alias = scratch.path().join("alias");
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([&alias, &temp])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let gone = alias.join("gone").join("p");
    assert!(is_scratch_folder(&gone, Some(&temp)));
    assert!(is_scratch_folder(&temp.join("gone"), Some(&alias)));
    let beside = scratch.path().join("work").join("gone");
    assert!(!is_scratch_folder(&beside, Some(&alias)));
    std::fs::remove_dir(&alias).unwrap();
}

#[test]
fn scratch_folder_under_engine_target_is_detected() {
    let scratch = Scratch::new();
    let repo = scratch.path().join("Atlas");
    engine_repository(&repo);
    let elsewhere = scratch.path().join("elsewhere");
    let gate = repo.join("target").join("gate").join("project");
    folder(&gate);
    assert!(is_scratch_folder(&gate, Some(&elsewhere)));
    assert!(is_scratch_folder(&gate, None));
    // Deleted since: the repository is still there, so the rule still holds.
    let gone = repo.join("target").join("tmp").join("p");
    assert!(is_scratch_folder(&gone, None));
    assert!(in_engine_folder(&gone, "target"));
    // The engine's samples are not scratch (a person opens a sample on purpose), but the
    // feedback check can ask for them.
    let sample = repo.join("samples").join("third-person");
    folder(&sample);
    assert!(!is_scratch_folder(&sample, None));
    assert!(in_engine_folder(&sample, "samples"));
    assert!(!in_engine_folder(&sample, "target"));
    // The repository itself and a project at its top are not.
    assert!(!is_scratch_folder(&repo, None));
    let top = repo.join("game");
    folder(&top);
    assert!(!is_scratch_folder(&top, None));
}

#[test]
fn folder_named_target_outside_a_repository_is_not_scratch() {
    let scratch = Scratch::new();
    // No Cargo.toml and no crates/: a person's own folder called target.
    let mine = scratch.path().join("mine").join("target").join("game");
    folder(&mine);
    assert!(!is_scratch_folder(&mine, None));
    // A Cargo.toml without crates/ is a plain Rust project, not the engine.
    let rust = scratch.path().join("rust");
    folder(&rust);
    std::fs::write(rust.join("Cargo.toml"), "[package]\n").unwrap();
    let built = rust.join("target").join("game");
    folder(&built);
    assert!(!is_scratch_folder(&built, None));
    // crates/ without a Cargo.toml is not the engine either.
    let half = scratch.path().join("half");
    folder(&half.join("crates"));
    let inside = half.join("target").join("game");
    folder(&inside);
    assert!(!is_scratch_folder(&inside, None));
    // A file named Cargo.toml is needed, not a folder; crates must be a folder.
    let odd = scratch.path().join("odd");
    folder(&odd.join("Cargo.toml"));
    std::fs::write(odd.join("crates"), "").unwrap();
    let under = odd.join("target").join("game");
    folder(&under);
    assert!(!is_scratch_folder(&under, None));
}
