//! Lua scripts and the game interface (L-script-lua-09): the data project of `tests/ui_project`
//! with its `.as` script replaced by `tests/lua_extra/menu.lua`, which reads `ui_event` and calls
//! `ui_show` and `ui_hide` as the `.as` script does.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(clippy::float_cmp, reason = "the places are whole metres")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_replay::Recording;

use crate::project::{run_project, ProjectRun};

/// The fixture project, file by file: the interface project with the Lua menu script.
const PROJECT: [(&str, &str); 6] = [
    (
        "project.atl",
        include_str!("../tests/ui_project/project.atl"),
    ),
    (
        "settings.atl",
        include_str!("../tests/ui_project/settings.atl"),
    ),
    (
        "scenes/main.atl",
        include_str!("../tests/ui_project/scenes/main.atl"),
    ),
    (
        "ui/menu.atl",
        include_str!("../tests/ui_project/ui/menu.atl"),
    ),
    ("ui/hud.atl", include_str!("../tests/ui_project/ui/hud.atl")),
    (
        "scripts/menu.lua",
        include_str!("../tests/lua_extra/menu.lua"),
    ),
];

/// A copy of the fixture project, removed on drop.
struct Game(PathBuf);

impl Game {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-lua-ui-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (path, text) in PROJECT {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn run(&self) -> ProjectRun {
        run_project(self.path(), |_| {}).unwrap()
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The place of the moved entity, `ent_player1`.
fn place(run: &mut ProjectRun) -> [f64; 3] {
    run.places()
        .unwrap()
        .into_iter()
        .find(|(name, _)| name == "ent_player1")
        .unwrap()
        .1
}

/// One tick with the commands `pressed` (button events and actions) of the interface.
fn step(run: &mut ProjectRun, pressed: &[&str]) {
    let commands: Vec<String> = pressed.iter().map(|c| (*c).to_owned()).collect();
    run.ui_press(&commands);
    run.step().unwrap();
}

fn visible(run: &ProjectRun, screen: &str) -> bool {
    run.ui_state().unwrap().visible(screen)
}

#[test]
fn lua_script_shows_and_hides_a_screen() {
    let game = Game::new();
    let mut run = game.run();
    run.record();
    assert!(visible(&run, "menu") && visible(&run, "hud"));
    step(&mut run, &["ui:start"]);
    assert!(!visible(&run, "menu"), "the script hid the menu");
    assert!(visible(&run, "hud"));
    step(&mut run, &["jump"]);
    assert!(visible(&run, "menu"), "the script showed the menu again");
    // A call that fails asks for nothing: the HUD it hid before failing stays.
    step(&mut run, &["fail"]);
    assert!(visible(&run, "hud"), "a failed call changes no screen");
    // `ui_show` of an unknown screen is false: z never moved.
    assert_eq!(place(&mut run), [1.0, 1.0, 0.0]);
    // The screens follow the recorded input: a replay ends in the same place and state.
    let recording = Recording::from_atl(&run.take_recording().unwrap().to_atl().unwrap()).unwrap();
    let mut replay = game.run();
    replay.replay(&recording).unwrap();
    for _ in 0..3 {
        replay.step().unwrap();
    }
    assert_eq!(replay.report().unwrap(), run.report().unwrap());
    assert!(visible(&replay, "menu") && visible(&replay, "hud"));
}

#[test]
fn lua_script_raises_a_ui_event() {
    let game = Game::new();
    let mut run = game.run();
    step(&mut run, &[]);
    assert_eq!(place(&mut run), [0.0, 0.0, 0.0], "no click, no event");
    step(&mut run, &["ui:start"]);
    assert_eq!(
        place(&mut run),
        [0.0, 1.0, 0.0],
        "the script read the event"
    );
    // An event lasts one tick; a plain action of the same name is not an event.
    step(&mut run, &[]);
    step(&mut run, &["start"]);
    assert_eq!(place(&mut run), [0.0, 1.0, 0.0]);
}
