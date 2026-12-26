//! The feedback upload settings of a project (`feedback.upload`, `feedback.repository`).

use atlas_config::{Config, Configurable, Layer, Value};

use crate::testutil::Scratch;
use crate::{feedback_settings, feedback_settings_of, is_repository, Manifest, ProjectFeedback};

fn of(body: &str) -> atlas_core::Result<ProjectFeedback> {
    feedback_settings_of("settings.atl", &format!("//! atlas settings 1\n{body}\n"))
}

fn refused(body: &str, key: &str) {
    let error = of(body).unwrap_err();
    assert_eq!(
        error.code().to_string(),
        "ATL-PROJECT-0030",
        "{body}: {error}"
    );
    let shown = error.to_string();
    assert!(shown.contains(&format!("`{key}`")), "{body}: {shown}");
    assert!(shown.contains("`settings.atl`"), "{body}: {shown}");
}

#[test]
fn feedback_settings_default_to_upload_on_and_the_engine_repository() {
    let d = ProjectFeedback::default();
    assert!(d.upload);
    assert_eq!(d.repository, "Ansino224/Atlas-Engine");
    assert_eq!(of("{}").unwrap(), d, "no section: the defaults");
    assert_eq!(of("{ feedback: { } }").unwrap(), d);
}

#[test]
fn feedback_settings_read_both_keys() {
    let f = of("{ feedback: { upload: false } }").unwrap();
    assert!(!f.upload);
    assert_eq!(f.repository, "Ansino224/Atlas-Engine");
    let f = of("{ feedback: { upload: true, repository: \"studio-x/engine.fork_2\" } }").unwrap();
    assert!(f.upload);
    assert_eq!(f.repository, "studio-x/engine.fork_2");
}

#[test]
fn feedback_settings_refuse_what_is_of_the_wrong_kind() {
    refused("{ feedback: true }", "feedback");
    for body in [
        "{ feedback: { upload: 0 } }",
        "{ feedback: { upload: \"no\" } }",
    ] {
        refused(body, "feedback.upload");
    }
    for body in [
        "{ feedback: { repository: 3 } }",
        "{ feedback: { repository: \"\" } }",
        "{ feedback: { repository: \"just-a-name\" } }",
        "{ feedback: { repository: \"--repo/x\" } }",
        "{ feedback: { repository: \"a/b/c\" } }",
        "{ feedback: { repository: \"a b/c\" } }",
    ] {
        refused(body, "feedback.repository");
    }
}

#[test]
fn a_repository_is_owner_slash_name_of_safe_characters() {
    for good in [
        "Ansino224/Atlas-Engine",
        "a/b",
        "a-b/c.d_e",
        "x/.github",
        "o/n-",
    ] {
        assert!(is_repository(good), "{good}");
    }
    let long_owner = format!("{}/n", "o".repeat(40));
    let long_name = format!("o/{}", "n".repeat(101));
    for bad in [
        "",
        "/",
        "a/",
        "/b",
        "a/b/c",
        "-a/b",
        ".a/b",
        "a/-b",
        "a/.",
        "a/..",
        "a b/c",
        "a/b\n",
        "a/b;c",
        "a\\b",
        long_owner.as_str(),
        long_name.as_str(),
    ] {
        assert!(!is_repository(bad), "{bad:?}");
    }
    assert!(is_repository(&format!("{}/n", "o".repeat(39))));
    assert!(is_repository(&format!("o/{}", "n".repeat(100))));
}

#[test]
fn feedback_settings_of_a_project_folder() {
    let scratch = Scratch::new();
    let manifest = Manifest::new("p").unwrap();
    assert_eq!(
        feedback_settings(scratch.path(), &manifest).unwrap(),
        ProjectFeedback::default(),
        "no settings file: the defaults"
    );
    let settings = scratch.path().join(&manifest.settings);
    std::fs::write(
        &settings,
        "//! atlas settings 1\n{ feedback: { upload: false } }\n",
    )
    .unwrap();
    assert!(!feedback_settings(scratch.path(), &manifest).unwrap().upload);
    std::fs::write(
        &settings,
        "//! atlas settings 1\n{ feedback: { repository: \"x\" } }\n",
    )
    .unwrap();
    let error = feedback_settings(scratch.path(), &manifest).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0030");
}

#[test]
fn feedback_settings_are_declared_for_the_settings_reference() {
    let mut config = Config::new(Vec::new()).unwrap();
    let read = config.register_system::<ProjectFeedback>().unwrap();
    assert_eq!(read, ProjectFeedback::default());
    assert_eq!(config.get_bool("feedback.upload"), Some(true));
    assert_eq!(
        config.get_text("feedback.repository"),
        Some("Ansino224/Atlas-Engine")
    );
    let keys: Vec<String> = ProjectFeedback::specs()
        .iter()
        .map(|s| s.key().to_owned())
        .collect();
    assert_eq!(keys, ["feedback.upload", "feedback.repository"]);

    config
        .set(Layer::Project, "feedback.upload", Value::from(false))
        .unwrap();
    config
        .set(
            Layer::Project,
            "feedback.repository",
            Value::from("me/fork"),
        )
        .unwrap();
    let read = ProjectFeedback::read(&config);
    assert!(!read.upload);
    assert_eq!(read.repository, "me/fork");
    config
        .set(
            Layer::Project,
            "feedback.repository",
            Value::from("no-owner"),
        )
        .unwrap();
    assert_eq!(
        ProjectFeedback::read(&config).repository,
        "Ansino224/Atlas-Engine",
        "a repository that is not owner/name reads as the default"
    );
}
