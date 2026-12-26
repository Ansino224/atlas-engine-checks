//! The steps of a project's world (MV-7a): the group of the world counts them, a pause does not.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use atlas_sim::{System, WORLD_STEPS};

use crate::game_state::GameState;
use crate::project::run_project;

/// The folder of a project with an empty scene, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-steps-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (path, text) in [
            (
                "project.atl",
                "//! atlas project 1\n{ name: \"steps\", engine_api: \"0.1..0.2\", \
                 trust: \"full\", entry_scene: \"main.atl\", \
                 settings: \"settings.atl\" }\n",
            ),
            ("settings.atl", "//! atlas settings 1\n{}\n"),
            ("main.atl", "//! atlas scene 1\n{\n  entities: [],\n}\n"),
        ] {
            std::fs::write(dir.join(path), text).unwrap();
        }
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_paused_project_runs_no_step_of_its_world() {
    let folder = Folder::new("paused");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let watch = |seen: &Arc<Mutex<Vec<_>>>| {
        let seen = Arc::clone(seen);
        System::new("watch", move |ctx| {
            let world = (ctx.world.step(), ctx.world.runs_step());
            seen.lock().unwrap().push((ctx.tick, world));
            Ok(())
        })
    };
    // Even a system that comes before the others of the game finds the step counted.
    let mut run = run_project(&folder.0, |project| {
        project.add_always(watch(&seen).priority(i32::MAX));
    })
    .unwrap();
    let pause = |run: &mut crate::ProjectRun, on: bool| {
        let mut state = GameState::default();
        state.pause_game(on);
        run.host.sim_mut().resources.insert(state);
    };
    for tick in 0..9 {
        // A pause asked for holds from the next tick; the new state of tick 6 is not paused.
        match tick {
            2 => pause(&mut run, true),
            6 => pause(&mut run, false),
            _ => {}
        }
        run.step().unwrap();
    }
    let steps = [0, 1, 2, 2, 2, 2, 3, 4, 5];
    let runs = |tick| !(3..6).contains(&tick);
    let expected: Vec<_> = (0..)
        .zip(steps)
        .map(|(tick, step)| (tick, (step, runs(tick))))
        .collect();
    assert_eq!(*seen.lock().unwrap(), expected);
    assert_eq!(run.systems(), 1, "the count is not a system of the project");
    let clock = run.host.sim_mut().clock();
    let counted = clock.systems.iter().find(|s| s.name == WORLD_STEPS);
    assert_eq!(counted.unwrap().runs, 6, "what a save keeps of it");
}
