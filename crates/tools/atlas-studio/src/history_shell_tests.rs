//! History in the Studio shell: autosave journals every command of the person and of agents,
//! a crash leaves work that the next open offers (Recover, Discard), a damaged autosave is a
//! coded refusal, versions are saved and restored with a confirmation; and agents edit live.

use std::path::Path;
use std::time::Duration;

use atlas_command::Actor;
use atlas_platform::Key as PKey;

use crate::history::record::EditRecord;
use crate::project::{obj, text};
use crate::session::Session;
use crate::session::ThemeChoice;
use crate::shell::Studio;
use crate::strings::Lang;
use crate::studio_support::{components, options, Rig, CTRL, FRAME, SCENE, SHIFT};

fn journal(dir: &Path) -> Vec<EditRecord> {
    let path = dir.join(".atlas/autosave/journal.log");
    atlas_history::Journal::read_all(&path)
        .unwrap()
        .records
        .iter()
        .skip(1)
        .map(|r| EditRecord::decode(r).unwrap())
        .collect()
}

/// A second Studio session over the same folder (the first one crashed or closed).
fn reopen(dir: &Path) -> Session<Studio> {
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_components(components());
    s.app_mut().open(dir).unwrap();
    for _ in 0..3 {
        s.frame(&[], FRAME);
    }
    s
}

fn codes(s: &Studio) -> Vec<String> {
    s.shared()
        .diagnostics
        .iter()
        .map(|d| d.code.clone())
        .collect()
}

fn scene_text(s: &Studio) -> String {
    s.shared()
        .project
        .as_ref()
        .unwrap()
        .scene()
        .unwrap()
        .text()
        .to_owned()
}

fn agent_rename(r: &mut Rig, id: &str, name: &str) -> atlas_core::Result<()> {
    let agent = Actor::agent("helper").unwrap();
    let p = r.s.app_mut().shared_mut().project.as_mut().unwrap();
    p.grant_edit(&agent);
    p.run_as(
        &agent,
        "scene.entity.rename",
        obj(&[("id", text(id)), ("name", text(name))]),
    )
    .map(|_| ())
}

#[test]
fn every_command_of_the_person_and_of_agents_is_journalled_with_its_actor() {
    let mut r = Rig::new("hs-journal");
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    agent_rename(&mut r, "ent_alpha", "Agent").unwrap();
    r.settle();
    let records = journal(r.dir.path());
    let actors: Vec<(String, String)> = records
        .iter()
        .flat_map(|rec| {
            rec.entries
                .iter()
                .map(|e| (e.actor.clone(), e.command.clone()))
        })
        .collect();
    assert_eq!(
        actors,
        [
            ("person:studio".to_owned(), "scene.entity.delete".to_owned()),
            ("agent:helper".to_owned(), "scene.entity.rename".to_owned()),
        ]
    );
    assert_eq!(
        records.last().unwrap().hash,
        atlas_history::Hash::of(r.scene_text().as_bytes())
    );
}

#[test]
fn a_crash_leaves_work_that_the_next_open_offers_and_recover_writes_it() {
    let mut r = Rig::new("hs-recover");
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    r.settle();
    let edited = r.scene_text();
    let Rig { s, dir } = r;
    drop(s); // a crash: the session never ends its history
    let mut s = reopen(dir.path());
    assert_eq!(scene_text(s.app()), SCENE, "the saved file opens");
    assert!(s.app().shared().recovery.is_some(), "the work is offered");
    s.app_mut().recover_for_tests();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("scenes/main.atl")).unwrap(),
        edited
    );
    assert_eq!(scene_text(s.app()), edited);
    assert!(s.app().shared().recovery.is_none());
    let names: Vec<String> = s
        .app()
        .shared()
        .versions
        .iter()
        .map(|v| v.name.clone())
        .collect();
    assert_eq!(
        names,
        ["State before recovery"],
        "the saved files were kept as a version"
    );
    drop(s);
    let s = reopen(dir.path());
    assert!(
        s.app().shared().recovery.is_none(),
        "nothing newer than the files now"
    );
}

#[test]
fn discard_drops_the_work_and_leaves_the_files() {
    let mut r = Rig::new("hs-discard");
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    r.settle();
    let Rig { s, dir } = r;
    drop(s);
    let mut s = reopen(dir.path());
    assert!(s.app().shared().recovery.is_some());
    s.app_mut().discard_for_tests();
    assert!(s.app().shared().recovery.is_none());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("scenes/main.atl")).unwrap(),
        SCENE
    );
    s.app_mut().close_project();
    drop(s);
    assert!(reopen(dir.path()).app().shared().recovery.is_none());
}

#[test]
fn a_damaged_autosave_is_a_coded_refusal_until_discarded() {
    let r = Rig::new("hs-damaged");
    let Rig { s, dir } = r;
    drop(s);
    {
        let mut auto = atlas_history::Autosave::open(dir.path(), 3).unwrap();
        auto.begin_session().unwrap();
        let mut docs = std::collections::BTreeMap::new();
        docs.insert("scenes/main.atl".to_owned(), vec![0xff, 0xfe, 0x00]);
        auto.photo(&docs).unwrap();
    }
    let mut s = reopen(dir.path());
    assert!(
        codes(s.app()).contains(&"ATL-STUDIO-0002".to_owned()),
        "{:?}",
        codes(s.app())
    );
    assert!(s.app().shared().recovery.is_some(), "kept until Discard");
    s.app_mut().recover_for_tests();
    assert_eq!(
        scene_text(s.app()),
        SCENE,
        "nothing to recover from damaged data"
    );
    s.app_mut().discard_for_tests();
    assert!(s.app().shared().recovery.is_none());
}

#[test]
fn autosave_photographs_after_the_idle_time_of_input() {
    let mut r = Rig::new("hs-photo");
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    let photos = r.dir.path().join(".atlas/autosave/photos");
    let count = || std::fs::read_dir(&photos).map_or(0, Iterator::count);
    assert_eq!(count(), 0);
    r.s.frame(&[], Duration::from_secs(6));
    r.s.frame(&[], FRAME);
    assert_eq!(count(), 1, "a photo after 5 s idle");
}

#[test]
fn versions_are_saved_listed_and_restored_with_a_confirmation() {
    let mut r = Rig::new("hs-versions");
    r.key(PKey::Char('S'), &[CTRL, SHIFT]);
    assert_eq!(r.studio().shared().versions.len(), 1);
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    r.key(PKey::Char('S'), &[CTRL]);
    let v1 = r.studio().shared().versions[0].id.to_string();
    let args = obj(&[("version", text(&v1))]);
    r.click_row("ent_alpha", &[]);
    r.key(PKey::Delete, &[]);
    r.s.app_mut().restore_for_tests(&args);
    assert!(
        r.studio().shared().armed_restore.is_some(),
        "armed, not restored"
    );
    r.s.app_mut().restore_for_tests(&args);
    assert!(
        codes(r.studio()).contains(&"ATL-STUDIO-0003".to_owned()),
        "unsaved changes"
    );
    r.key(PKey::Char('Z'), &[CTRL]);
    r.s.app_mut().restore_for_tests(&args);
    r.s.app_mut().restore_for_tests(&args);
    assert_eq!(
        r.scene_text(),
        SCENE,
        "the first version holds the original scene"
    );
    let names: Vec<String> = r
        .studio()
        .shared()
        .versions
        .iter()
        .map(|v| v.name.clone())
        .collect();
    assert_eq!(names[0], format!("Restored from {}", &v1[..8]));
    assert!(
        names.contains(&"State before restore".to_owned()) || names.len() >= 3,
        "{names:?}"
    );
}

#[test]
fn an_agent_edit_reaches_the_hierarchy_inspector_and_viewport_within_one_frame() {
    let mut r = Rig::new("hs-live");
    r.click_row("ent_gamma", &[]);
    let generation = r.studio().shared().view.generation();
    agent_rename(&mut r, "ent_gamma", "Live").unwrap();
    r.s.frame(&[], FRAME);
    assert!(Studio::hierarchy_names(r.tree()).contains(&"Live".to_owned()));
    let inspector = r.panel(crate::panels::inspector::ID).unwrap();
    let name_field = r.under(
        inspector,
        &[
            crate::panels::inspector::HEAD,
            crate::panels::inspector::NAME_ROW,
        ],
    );
    let shown = name_field
        .and_then(|n| r.studio().fields_text_for_tests(r.tree(), n))
        .unwrap_or_default();
    assert_eq!(
        shown, "Live",
        "the inspector of the selected entity follows"
    );
    assert_ne!(
        r.studio().shared().view.generation(),
        generation,
        "the viewport is dirty"
    );
}

#[test]
fn the_studio_undoes_its_own_step_and_never_the_agents() {
    let mut r = Rig::new("hs-undo");
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    agent_rename(&mut r, "ent_alpha", "Agent").unwrap();
    r.settle();
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(r.entity_count(), 4, "the Studio's delete is undone");
    assert_eq!(
        r.entity_name("ent_alpha").as_deref(),
        Some("Agent"),
        "the agent's rename stays"
    );
}

#[test]
fn an_agent_claim_refuses_the_studio_edit_with_its_code_in_the_console() {
    let mut r = Rig::new("hs-claim");
    let agent = Actor::agent("helper").unwrap();
    {
        let p = r.s.app_mut().shared_mut().project.as_mut().unwrap();
        p.grant_edit(&agent);
        p.run_as(
            &agent,
            "scene.claim",
            obj(&[
                ("id", text("ent_gamma")),
                ("ms", atlas_reflect::Value::Int(60_000)),
            ]),
        )
        .unwrap();
    }
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    assert_eq!(r.entity_count(), 4, "refused");
    assert!(
        codes(r.studio()).contains(&"ATL-PROJECT-0018".to_owned()),
        "{:?}",
        codes(r.studio())
    );
}
