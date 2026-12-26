//! What the scripts add to a save: a capture and a load in memory of `samples/third-person`, of
//! a game with one script that holds 10 000 values in each language, and of one whose script
//! holds none. The size of the section `scripts` is printed first. Reported, not gated
//! (save-games design 19.4).
//!
//! A project that does not start leaves its benchmark empty.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use atlas_runtime::{run_project, ProjectRun};

/// How many values the script holds.
const VALUES: usize = 10_000;

/// The games measured.
const GAMES: [&str; 4] = ["none", "as_10000", "lua_10000", "third_person"];

fn main() {
    for game in GAMES {
        let bytes = Game::start(game).and_then(|mut game| {
            game.run.save_slot("size").ok()?;
            let text = std::fs::read_to_string(game.folder.join("project.atl")).ok()?;
            let manifest = atlas_project::Manifest::parse("project.atl", &text).ok()?;
            let slots =
                atlas_save::SaveSlots::new(game.folder.join(".atlas/saves"), &manifest.name)
                    .with_id(manifest.id.as_deref().unwrap_or_default());
            let save = slots.read("size").ok()?;
            Some(save.file.section("scripts").map_or(0, <[u8]>::len))
        });
        println!("{game}: {bytes:?} bytes of script state");
    }
    divan::main();
}

/// A run of a project in the temporary folder, removed on drop.
struct Game {
    run: ProjectRun,
    folder: PathBuf,
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if !from.is_dir() {
            std::fs::copy(from, to)?;
        } else if entry.file_name() != ".atlas" {
            copy(&from, &to)?;
        }
    }
    Ok(())
}

/// The script of `game` and its file.
fn script(game: &str) -> (&'static str, String) {
    match game {
        "as_10000" => {
            let mut text = String::new();
            for i in 0..VALUES {
                let _ = writeln!(text, "double v{i} = {i}.25;");
            }
            text.push_str("void tick() { v0 += 1.0; }\n");
            ("values.as", text)
        }
        "lua_10000" => (
            "values.lua",
            format!(
                "access = {{}}\nv = {{}}\nfor i = 1, {VALUES} do v[i] = i + 0.25 end\n\
                 function tick() v[1] = v[1] + 1.0 end\n"
            ),
        ),
        _ => ("none.as", "void tick() {}\n".to_owned()),
    }
}

impl Game {
    fn start(game: &str) -> Option<Self> {
        let folder =
            std::env::temp_dir().join(format!("atlas-bench-{game}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        if game == "third_person" {
            let sample =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples/third-person");
            copy(&sample, &folder).ok()?;
        } else {
            std::fs::create_dir_all(folder.join("scripts")).ok()?;
            std::fs::create_dir_all(folder.join("scenes")).ok()?;
            let project = "//! atlas project 1\n{ name: \"bench\", engine_api: \"0.1..0.2\", \
                           trust: \"full\", entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n";
            std::fs::write(folder.join("project.atl"), project).ok()?;
            std::fs::write(folder.join("settings.atl"), "//! atlas settings 1\n{}\n").ok()?;
            let scene = "//! atlas scene 1\n{ entities: [] }\n";
            std::fs::write(folder.join("scenes/main.atl"), scene).ok()?;
            let (file, text) = script(game);
            std::fs::write(folder.join("scripts").join(file), text).ok()?;
        }
        let mut run = match run_project(&folder, |_| {}) {
            Ok(run) => run,
            Err(error) => {
                println!("{game}: {error}");
                return None;
            }
        };
        for _ in 0..3 {
            run.step().ok()?;
        }
        Some(Self { run, folder })
    }
}

/// The state of the run in memory.
#[divan::bench(args = GAMES)]
fn capture(bencher: divan::Bencher<'_, '_>, game: &str) {
    if let Some(game) = Game::start(game) {
        bencher.bench_local(|| game.run.capture_state().is_ok());
    }
}

/// A load of it.
#[divan::bench(args = GAMES)]
fn restore(bencher: divan::Bencher<'_, '_>, game: &str) {
    if let Some(mut game) = Game::start(game) {
        if let Ok(state) = game.run.capture_state() {
            bencher.bench_local(|| game.run.restore_state(&state).is_ok());
        }
    }
}

/// A tick: the scripts are only locked by their systems, whatever they hold.
#[divan::bench(args = GAMES)]
fn tick(bencher: divan::Bencher<'_, '_>, game: &str) {
    if let Some(mut game) = Game::start(game) {
        bencher.bench_local(|| game.run.step().is_ok());
    }
}
