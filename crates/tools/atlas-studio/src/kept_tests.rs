//! A person's file is never lost to a write over it (L-studio-74): a file of the person or the
//! project that does not read in this version (damaged, or written by a newer Studio) is kept
//! aside as `<file>.bad` before the Studio writes over it, and a second one as `<file>.bad2`.

use std::path::{Path, PathBuf};

use crate::commands;
use crate::layouts;
use crate::session::{Session, ThemeChoice};
use crate::shell::{Studio, CAMERA_FILE, LAYOUT_FILE};
use crate::strings::Lang;
use crate::studio_support::{components, options, Folder, Rig, FRAME, SCENE};

const DAMAGED_DOCK: &str = "atlas-dock 2\nnonsense\n";
const NEWER_DOCK: &str = "atlas-dock 9\nsplit h 0.5\n";

fn aside(file: &Path, n: u32) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(if n == 1 {
        ".bad".to_owned()
    } else {
        format!(".bad{n}")
    });
    PathBuf::from(name)
}

fn read(file: &Path) -> String {
    std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

fn put(file: &Path, text: &str) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn open(dir: &Path) -> Session<Studio> {
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_components(components());
    s.app_mut().open(dir).unwrap();
    s.settle();
    s
}

fn run(s: &mut Session<Studio>, id: &str, args: &[(&str, &str)]) {
    let args: Vec<(&str, atlas_reflect::Value)> = args
        .iter()
        .map(|(k, v)| (*k, atlas_reflect::Value::Str((*v).to_owned())))
        .collect();
    let args = crate::project::obj(&args);
    s.app_mut().shared_mut().run(id, args).unwrap();
    s.frame(&[], FRAME);
    s.frame(&[], FRAME);
}

#[test]
fn a_damaged_person_layout_is_kept_aside_and_a_second_one_beside_it() {
    let dir = Folder::project("kept-layout", SCENE);
    let file = dir.path().join(LAYOUT_FILE);
    put(&file, DAMAGED_DOCK);
    let mut s = open(dir.path());
    run(&mut s, "studio.panel.toggle.console", &[]);
    assert_eq!(
        read(&aside(&file, 1)),
        DAMAGED_DOCK,
        "kept before the write"
    );
    assert!(read(&file).starts_with("atlas-dock 2\n"), "{}", read(&file));
    drop(s);
    put(&file, NEWER_DOCK);
    let mut s = open(dir.path());
    run(&mut s, "studio.panel.toggle.console", &[]);
    assert_eq!(read(&aside(&file, 1)), DAMAGED_DOCK, "the first copy stays");
    assert_eq!(read(&aside(&file, 2)), NEWER_DOCK, "a newer one beside it");
    run(&mut s, "studio.panel.toggle.console", &[]);
    assert!(!aside(&file, 3).exists(), "a file that reads is not kept");
}

#[test]
fn the_hierarchy_look_keeps_a_damaged_layout_aside_once() {
    let dir = Folder::project("kept-look", SCENE);
    let file = dir.path().join(LAYOUT_FILE);
    put(&file, DAMAGED_DOCK);
    let mut s = open(dir.path());
    s.app_mut().shared_mut().toggle_marks();
    assert_eq!(read(&aside(&file, 1)), DAMAGED_DOCK);
    s.app_mut().shared_mut().toggle_marks();
    assert!(
        !aside(&file, 2).exists(),
        "the damaged dock is not written again"
    );
    assert!(!read(&file).contains("nonsense"), "{}", read(&file));
}

#[test]
fn damaged_project_and_named_layouts_are_kept_aside() {
    let dir = Folder::project("kept-named", SCENE);
    let project = dir.path().join(layouts::PROJECT_LAYOUT_FILE);
    let named = dir.path().join(layouts::NAMED_FILE);
    put(&project, "{ dock: 3");
    put(&named, "//! atlas layout 9\n{ named: [] }\n");
    let mut s = open(dir.path());
    run(&mut s, commands::LAYOUT_SAVE_PROJECT, &[]);
    run(&mut s, commands::LAYOUT_REMOVE, &[("name", "gone")]);
    assert_eq!(read(&aside(&project, 1)), "{ dock: 3");
    assert_eq!(
        read(&aside(&named, 1)),
        "//! atlas layout 9\n{ named: [] }\n"
    );
    assert!(layouts::parse_project("p", &read(&project)).is_ok());
    assert!(layouts::parse_named("n", &read(&named)).is_ok());
}

#[test]
fn newer_hidden_and_locked_files_are_kept_aside() {
    let mut r = Rig::new("kept-hidden");
    let root = r.dir.path().to_path_buf();
    let hidden = root.join(crate::shared::HIDDEN_FILE);
    let locked = root.join(crate::shared::LOCKED_FILE);
    put(&hidden, "atlas-hidden 9\nent_alpha scenes/main.atl\n");
    put(&locked, "atlas-locked 9\nent_alpha scenes/main.atl\n");
    r.s.app_mut().shared_mut().toggle_hidden("ent_gamma");
    r.s.app_mut().shared_mut().toggle_locked("ent_gamma");
    let kept = read(&aside(&hidden, 1));
    assert_eq!(kept, "atlas-hidden 9\nent_alpha scenes/main.atl\n");
    let kept = read(&aside(&locked, 1));
    assert_eq!(kept, "atlas-locked 9\nent_alpha scenes/main.atl\n");
    assert!(read(&hidden).starts_with("atlas-hidden 1\n"));
}

#[test]
fn damaged_preferences_and_recent_lists_are_kept_aside() {
    let dir = Folder::project("kept-prefs", SCENE);
    let prefs = dir.path().join("state").join(crate::prefs::PREFS_FILE);
    let recent = dir
        .path()
        .join("state")
        .join(crate::start::recent::RECENT_FILE);
    put(&prefs, "//! atlas prefs 9\n{ theme: \"new\" }\n");
    put(&recent, "//! atlas recent 1\n{ projects: 3 }\n");
    crate::prefs::Prefs::default().save(&prefs).unwrap();
    crate::start::recent::RecentProjects::default()
        .save(&recent)
        .unwrap();
    assert_eq!(
        read(&aside(&prefs, 1)),
        "//! atlas prefs 9\n{ theme: \"new\" }\n"
    );
    assert_eq!(
        read(&aside(&recent, 1)),
        "//! atlas recent 1\n{ projects: 3 }\n"
    );
}

#[test]
fn the_folded_folders_and_the_run_mode_keep_a_damaged_file_aside() {
    let dir = Folder::project("kept-others", SCENE);
    let root = dir.path();
    let folded = root.join(crate::panels::files::list::FOLDED_FILE);
    let mode = root.join(crate::play::mode::MODE_FILE);
    put(&folded, "atlas-folded 9\nassets\n");
    put(&mode, "\u{0}\u{1}");
    let none = std::collections::BTreeSet::new();
    crate::panels::files::list::save_folded(root, &none).unwrap();
    crate::play::mode::save_mode(root, crate::play::mode::PlayMode::Window).unwrap();
    assert_eq!(read(&aside(&folded, 1)), "atlas-folded 9\nassets\n");
    assert_eq!(read(&aside(&mode, 1)), "\u{0}\u{1}");
}

#[test]
fn an_empty_file_is_written_over_without_a_copy() {
    let dir = Folder::project("kept-empty", SCENE);
    let mode = dir.path().join(crate::play::mode::MODE_FILE);
    put(&mode, " \n");
    crate::play::mode::save_mode(dir.path(), crate::play::mode::PlayMode::Window).unwrap();
    assert!(!aside(&mode, 1).exists());
    assert!(read(&mode).starts_with("atlas-play 1\n"));
}

#[test]
fn the_last_scene_and_the_camera_keep_a_damaged_file_aside() {
    let dir = Folder::project("kept-scene", SCENE);
    let scene = dir.path().join(".atlas/studio-scene.atl");
    let camera = dir.path().join(CAMERA_FILE);
    put(&scene, "atlas-open-scene 9\nscenes/main.atl\n");
    put(&camera, "atlas-camera 9\n");
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_components(components());
    let show = crate::open::Show::Scene("scenes/main.atl".into());
    s.app_mut().open_showing(dir.path(), &show).unwrap();
    s.settle();
    s.app_mut().save();
    assert_eq!(
        read(&aside(&scene, 1)),
        "atlas-open-scene 9\nscenes/main.atl\n"
    );
    assert_eq!(read(&aside(&camera, 1)), "atlas-camera 9\n");
}
