//! A resource a project's native code puts in a run and declares neither as saved nor as made
//! again refuses the save by its type name, and the slot keeps its earlier save (SV-3,
//! save-games design 19.5). The type is of this test crate, not of an engine crate.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::PathBuf;

use atlas_runtime::project::run_project;
use atlas_sim::System;

/// What a project's own system keeps, declared nowhere.
struct Hidden(u32);

/// A temporary project with one entity, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-undeclared-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"keeper\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(
            dir.join("scenes/main.atl"),
            "//! atlas scene 1\n{ entities: [ { id: \"ent_alone1\", transform: {} } ] }\n",
        )
        .unwrap();
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A system that puts `Hidden` in the run at its third tick.
fn hider() -> System {
    System::new("hider", |ctx| {
        if ctx.tick == 2 {
            ctx.resources.insert(Hidden(7));
        }
        if let Some(hidden) = ctx.resources.get_mut::<Hidden>() {
            hidden.0 += 1;
        }
        Ok(())
    })
}

#[test]
fn an_undeclared_resource_refuses_the_save() {
    let folder = Folder::new("refused");
    let mut run = run_project(&folder.0, |p| {
        p.add(hider());
    })
    .unwrap();
    run.step().unwrap();
    run.save_slot("slot").unwrap();
    for _ in 0..4 {
        run.step().unwrap();
    }
    let error = run.save_slot("slot").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SAVE-0011");
    let text = error.to_string();
    for part in ["undeclared::Hidden", "save_resource", "fresh_resource"] {
        assert!(text.contains(part), "{part} in {text}");
    }
    // The slot keeps the earlier save.
    run.load_slot("slot").unwrap();
    assert_eq!(run.host().sim().tick(), 1);
    // The state hash of a run that never saves is there all the same.
    run.state_hash().unwrap();
}

#[test]
fn a_declared_resource_lets_the_save_go() {
    let folder = Folder::new("declared");
    let mut run = run_project(&folder.0, |p| {
        p.fresh_resource::<Hidden>("rebuilt by the system hider");
        p.add(hider());
    })
    .unwrap();
    for _ in 0..5 {
        run.step().unwrap();
    }
    run.save_slot("slot").unwrap();
}

/// The copy of the start holds no resource the system makes later, so a restart would leave it as
/// it is: it is refused with a line that names it, and the game goes on (ATS-22).
#[cfg(feature = "scripts")]
#[test]
fn an_undeclared_resource_refuses_a_restart() {
    let restarts = "int seen = 0;\nvoid tick(LocalTransform& t) {\n    seen += 1;\n    \
                    t.translation.x += 1;\n    if (seen == 5) { restart_game(); }\n}\n";
    for declared in [false, true] {
        let folder = Folder::new(if declared { "again" } else { "goes-on" });
        std::fs::create_dir_all(folder.0.join("scripts")).unwrap();
        std::fs::write(folder.0.join("scripts/game.as"), restarts).unwrap();
        let mut run = run_project(&folder.0, |p| {
            if declared {
                p.fresh_resource::<Hidden>("rebuilt by the system hider");
            }
            p.add(hider());
        })
        .unwrap();
        for _ in 0..5 {
            run.step().unwrap();
        }
        let said = run.diagnostic_lines().unwrap().join("\n");
        let resources = &run.host().sim().resources;
        assert_eq!(resources.get::<Hidden>().is_some(), !declared, "{said}");
        assert_eq!(said.contains("ATL-SAVE-0011"), !declared, "{said}");
        assert_eq!(run.host().sim().tick(), if declared { 0 } else { 5 });
    }
}

/// A chosen save does not hold the resource, but its load starts the run again and cannot say what
/// the start of the resource is: both are refused (SV-5).
#[test]
fn an_undeclared_resource_refuses_a_chosen_save_and_its_load() {
    let folder = Folder::new("chosen");
    std::fs::write(
        folder.0.join("saves.atl"),
        "//! atlas save_kinds 1\n{ kinds: [ { name: \"spot\", load: \"restart\", \
         entities: [ { id: \"ent_alone1\", keep: [\"LocalTransform\"] } ] } ] }\n",
    )
    .unwrap();
    let mut run = run_project(&folder.0, |p| {
        p.add(hider());
    })
    .unwrap();
    run.step().unwrap();
    run.save_slot_as("slot", "spot").unwrap();
    for _ in 0..4 {
        run.step().unwrap();
    }
    for error in [
        run.save_slot_as("slot", "spot").unwrap_err(),
        run.load_slot("slot").unwrap_err(),
    ] {
        assert_eq!(error.code().to_string(), "ATL-SAVE-0011");
        assert!(error.to_string().contains("undeclared::Hidden"), "{error}");
    }
    assert!(!run.run_from_save(), "a refused load changes nothing");
}
