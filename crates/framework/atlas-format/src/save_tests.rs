//! Tests of `save_config`: only changes, atomic, and only when something differs.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use atlas_config::{Config, Layer, Spec, Value};

use crate::{load_config, save_config, Limits};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A temporary folder removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-format-save-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn config() -> Config {
    Config::new(vec![
        Spec::new("gfx.shadows", 2_i64),
        Spec::new("gfx.bloom", false),
        Spec::new("audio.volume", 0.8_f64),
        Spec::new("ui.language", "en"),
    ])
    .unwrap()
}

fn files_in(dir: &Scratch) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn the_file_holds_only_what_differs_from_the_defaults() {
    let dir = Scratch::new();
    let path = dir.file("user.config.atl");
    let mut c = config();
    c.set(Layer::User, "gfx.bloom", Value::from(true)).unwrap();
    c.set(Layer::User, "gfx.shadows", Value::from(2_i64))
        .unwrap(); // the default
    c.set(Layer::Project, "audio.volume", Value::from(0.3))
        .unwrap(); // another layer
    assert!(save_config(&c, Layer::User, &path).unwrap());
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("bloom: true"), "{text}");
    assert!(
        !text.contains("shadows") && !text.contains("volume"),
        "{text}"
    );
}

#[test]
fn a_saved_file_loads_back_to_the_same_values() {
    let dir = Scratch::new();
    let path = dir.file("user.config.atl");
    let mut c = config();
    c.set(Layer::User, "gfx.bloom", Value::from(true)).unwrap();
    c.set(Layer::User, "audio.volume", Value::from(0.25))
        .unwrap();
    c.set(Layer::User, "ui.language", Value::from("es"))
        .unwrap();
    save_config(&c, Layer::User, &path).unwrap();
    let mut fresh = config();
    load_config(
        &mut fresh,
        Layer::User,
        "user.config.atl",
        &fs::read_to_string(&path).unwrap(),
        &Limits::default(),
    )
    .unwrap();
    for key in ["gfx.bloom", "audio.volume", "ui.language", "gfx.shadows"] {
        assert_eq!(fresh.get(key), c.get(key), "{key}");
    }
}

#[test]
fn saving_what_the_file_already_says_writes_nothing() {
    let dir = Scratch::new();
    let path = dir.file("user.config.atl");
    let mut c = config();
    c.set(Layer::User, "gfx.bloom", Value::from(true)).unwrap();
    assert!(save_config(&c, Layer::User, &path).unwrap());
    let before = fs::metadata(&path).unwrap().modified().unwrap();
    assert!(!save_config(&c, Layer::User, &path).unwrap(), "unchanged");
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
    c.set(Layer::User, "gfx.bloom", Value::from(false)).unwrap();
    assert!(
        save_config(&c, Layer::User, &path).unwrap(),
        "now it is the default again"
    );
}

#[test]
fn returning_to_the_defaults_empties_the_file_instead_of_leaving_old_values() {
    let dir = Scratch::new();
    let path = dir.file("user.config.atl");
    let mut c = config();
    c.set(Layer::User, "gfx.bloom", Value::from(true)).unwrap();
    save_config(&c, Layer::User, &path).unwrap();
    c.set(Layer::User, "gfx.bloom", Value::from(false)).unwrap();
    assert!(save_config(&c, Layer::User, &path).unwrap());
    let mut fresh = config();
    load_config(
        &mut fresh,
        Layer::User,
        "user.config.atl",
        &fs::read_to_string(&path).unwrap(),
        &Limits::default(),
    )
    .unwrap();
    assert_eq!(fresh.get_bool("gfx.bloom"), Some(false));
    assert!(fresh.layer_values(Layer::User).is_empty());
}

#[test]
fn nothing_to_save_and_no_file_creates_no_file() {
    let dir = Scratch::new();
    let path = dir.file("user.config.atl");
    assert!(!save_config(&config(), Layer::User, &path).unwrap());
    assert!(!path.exists());
}

#[test]
fn no_temporary_file_is_left_behind() {
    let dir = Scratch::new();
    let path = dir.file("user.config.atl");
    let mut c = config();
    for step in 0..5_i64 {
        c.set(Layer::User, "gfx.shadows", Value::from(step + 3))
            .unwrap();
        save_config(&c, Layer::User, &path).unwrap();
    }
    assert_eq!(files_in(&dir), ["user.config.atl"]);
}

#[test]
fn a_missing_folder_is_a_coded_error_that_names_the_path() {
    let dir = Scratch::new();
    let path = dir.file("no-such-folder").join("user.config.atl");
    let mut c = config();
    c.set(Layer::User, "gfx.bloom", Value::from(true)).unwrap();
    let error = save_config(&c, Layer::User, &path).unwrap_err().to_string();
    assert!(
        error.contains("FORMAT-0017") && error.contains("user.config.atl"),
        "{error}"
    );
}

#[test]
fn a_file_that_cannot_be_read_back_as_a_config_is_replaced() {
    let dir = Scratch::new();
    let path = dir.file("user.config.atl");
    fs::write(&path, "this is not a document").unwrap();
    let mut c = config();
    c.set(Layer::User, "gfx.bloom", Value::from(true)).unwrap();
    assert!(save_config(&c, Layer::User, &path).unwrap());
    assert!(fs::read_to_string(&path)
        .unwrap()
        .starts_with("//! atlas config 1"));
}

/// L-format-07: a file a person wrote keeps its comments, blank lines and order; only the
/// changed value differs.
#[test]
fn a_hand_written_file_keeps_its_comments_and_order() {
    let dir = Scratch::new();
    let path = dir.file("user.config.atl");
    let hand = "//! atlas config 1\n// My settings.\n{\n  // sound first, on purpose\n  audio: { volume: 0.25 },\n\n  gfx: {\n    bloom: true, // I like it\n  },\n}\n";
    fs::write(&path, hand).unwrap();
    let mut c = config();
    load_config(
        &mut c,
        Layer::User,
        "user.config.atl",
        hand,
        &Limits::default(),
    )
    .unwrap();
    assert!(
        !save_config(&c, Layer::User, &path).unwrap(),
        "nothing changed"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), hand);
    c.set(Layer::User, "audio.volume", Value::from(0.5))
        .unwrap();
    assert!(save_config(&c, Layer::User, &path).unwrap());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        hand.replace("0.25", "0.5")
    );
    c.set(Layer::User, "ui.language", Value::from("es"))
        .unwrap();
    c.set(Layer::User, "gfx.bloom", Value::from(false)).unwrap();
    assert!(save_config(&c, Layer::User, &path).unwrap());
    let expected = hand
        .replace("0.25", "0.5")
        .replace("  gfx: {\n    bloom: true, // I like it\n  },\n", "")
        .replace("},\n\n}", "},\n  ui: {\n    language: \"es\",\n  },\n\n}");
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
}
