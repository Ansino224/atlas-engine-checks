//! The project commands through the dispatcher.

use atlas_command::{Actor, Detail, Dispatcher, Grants, HostKind, Registry, Request, Tier};
use atlas_reflect::Value;

use crate::testutil::Scratch;
use crate::{register, ProjectHost};

fn dispatcher() -> Dispatcher<ProjectHost> {
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    Dispatcher::new(registry, HostKind::Headless)
}

fn text(s: &str) -> Value {
    Value::Str(s.to_owned())
}

fn open_args(path: &std::path::Path) -> Value {
    Value::Struct(vec![("path".into(), text(&path.to_string_lossy()))])
}

fn none() -> Value {
    Value::Struct(vec![])
}

#[test]
fn project_commands_registered_with_correct_tiers() {
    let d = dispatcher();
    let found: Vec<(String, Tier, bool)> = ["project.open", "project.save", "project.state"]
        .iter()
        .map(|id| {
            let hit = d.find(id, Detail::Names, 1);
            assert_eq!(hit[0].id, *id);
            (hit[0].id.clone(), hit[0].tier, hit[0].remote)
        })
        .collect();
    assert_eq!(
        found,
        vec![
            ("project.open".to_owned(), Tier::Read, true),
            ("project.save".to_owned(), Tier::Edit, true),
            ("project.state".to_owned(), Tier::Read, true),
        ]
    );
}

#[test]
fn open_state_save_flow_and_grants() {
    let dir = Scratch::project("arena");
    let mut d = dispatcher();
    let mut host = ProjectHost::default();
    let ana = Actor::person("ana").unwrap();
    let closed = d
        .run(&mut host, &ana, &Request::new("project.state", none()))
        .unwrap();
    assert_eq!(closed.value.field("open"), Some(&Value::Bool(false)));
    d.set_default_grants(Grants::read_only());
    let opened = d
        .run(
            &mut host,
            &ana,
            &Request::new("project.open", open_args(dir.path())),
        )
        .unwrap();
    assert_eq!(opened.value.field("name"), Some(&text("arena")));
    assert_eq!(opened.value.field("revision"), Some(&Value::Int(0)));
    let state = d
        .run(&mut host, &ana, &Request::new("project.state", none()))
        .unwrap();
    assert_eq!(state.value.field("open"), Some(&Value::Bool(true)));
    assert_eq!(state.value.field("dirty"), Some(&Value::Bool(false)));
    let denied = d
        .run(&mut host, &ana, &Request::new("project.save", none()))
        .unwrap_err();
    assert_eq!(denied.code().to_string(), "ATL-CMD-0005");
    d.set_default_grants(Grants::read_only().with(Tier::Edit));
    let saved = d
        .run(&mut host, &ana, &Request::new("project.save", none()))
        .unwrap();
    assert_eq!(saved.value.field("saved"), Some(&Value::Bool(false)));
    assert_eq!(saved.undo, None, "save is not undoable");
    let hash = host.session.as_ref().unwrap().content_hash().to_string();
    assert_eq!(state.value.field("hash"), Some(&text(&hash)));
    let again = d
        .run(
            &mut host,
            &ana,
            &Request::new("project.open", open_args(dir.path())),
        )
        .unwrap_err();
    assert_eq!(again.code().to_string(), "ATL-PROJECT-0007");
    let mut empty = ProjectHost::default();
    let err = d
        .run(&mut empty, &ana, &Request::new("project.save", none()))
        .unwrap_err();
    assert_eq!(err.code().to_string(), "ATL-PROJECT-0006");
}

#[test]
fn open_reports_a_locked_project() {
    let dir = Scratch::project("arena");
    let _held = crate::Session::open(dir.path()).unwrap();
    let mut d = dispatcher();
    let mut host = ProjectHost::default();
    let ana = Actor::person("ana").unwrap();
    let err = d
        .run(
            &mut host,
            &ana,
            &Request::new("project.open", open_args(dir.path())),
        )
        .unwrap_err();
    assert_eq!(err.code().to_string(), "ATL-PROJECT-0003");
    assert!(host.session.is_none());
}

#[test]
fn every_command_registers_a_title_key_in_the_l10n_style_and_its_category() {
    let d = dispatcher();
    let mut shortcuts = Vec::new();
    let mut count = 0;
    for spec in d.specs() {
        count += 1;
        let shown = &spec.presentation;
        let key = shown.title_key.as_deref().unwrap_or_default();
        assert_eq!(key, format!("cmd.{}", spec.id));
        // atlas-l10n: lowercase letters, digits and underscores, separated by dots.
        assert!(
            key.split('.').all(|part| !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')),
            "{key}"
        );
        let category = spec.id.split('.').next().unwrap();
        assert_eq!(shown.category.as_deref(), Some(category), "{}", spec.id);
        assert!(
            ["project", "scene", "settings"].contains(&category),
            "{category}"
        );
        assert_eq!((&shown.icon, &shown.when), (&None, &None), "{}", spec.id);
        if let Some(chord) = &shown.default_shortcut {
            shortcuts.push((spec.id.as_str(), chord.as_str()));
        }
    }
    assert!(count >= 20, "{count}");
    assert_eq!(
        shortcuts,
        [
            ("scene.entity.copy", "Ctrl+C"),
            ("scene.entity.delete", "Delete"),
            ("scene.entity.duplicate", "Ctrl+D"),
            ("scene.entity.paste", "Ctrl+V"),
            ("scene.entity.rename", "F2"),
            ("scene.redo", "Ctrl+Shift+Z"),
        ]
    );
}

#[test]
fn save_if_dirty_writes_only_a_changed_project() {
    use crate::scene_rig::{text, Rig, SCENE_PATH};
    let mut rig = Rig::new();
    let path = rig.dir.path().join(SCENE_PATH);
    let before = std::fs::read_to_string(&path).unwrap();
    assert!(!rig.host.save_if_dirty().unwrap(), "nothing changed");
    rig.run("scene.entity.create", &[("name", text("Tower"))])
        .unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before, "unsaved");
    assert!(rig.host.save_if_dirty().unwrap());
    assert!(std::fs::read_to_string(&path).unwrap().contains("Tower"));
    assert!(!rig.host.save_if_dirty().unwrap(), "clean again");
    assert!(
        !ProjectHost::default().save_if_dirty().unwrap(),
        "no project"
    );
}
