//! The log calls of `.as` and Lua scripts (LOG-6, log-levels section 7): the same lines from
//! both languages, under `game`; a line the filter drops is never formatted; a script keeps 256
//! lines a tick and the rest give one warning; logging never changes the world hash. Written
//! before the code.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_script_as::GameValue;

use crate::project::{run_project, ProjectRun};

/// A temporary project folder with `settings` and `files` (path, text), removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(settings: &str, files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-script-log-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let settings = format!("//! atlas settings 1\n{settings}\n");
        let base = [
            (
                "project.atl",
                "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \
                 \"full\", entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
            ),
            ("settings.atl", settings.as_str()),
            (
                "scenes/main.atl",
                "//! atlas scene 1\n{ entities: [ { id: \"ent_floor\", transform: { position: \
                 [0.0, -1.0, 0.0] } } ] }\n",
            ),
        ];
        for (path, text) in base.iter().chain(files) {
            let full = dir.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, text).unwrap();
        }
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn start(folder: &Folder, threads: usize) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap()
}

/// The project's log: `info` and up, `game.ai` from `debug`.
const AI_DEBUG: &str = "{ log: { level: \"info\", categories: [\"game.ai=debug\"] } }";

/// Every level, with and without a category, and `log_enabled`.
const TALK_AS: &str = "void tick(const LocalTransform& t) {
    log_trace(\"a trace\");
    log_debug(\"ai\", \"a debug line\");
    log_info(\"hello: world\");
    log_warning(\"ai.path\", \"careful\");
    log_error(\"broken\");
    value_set_bool(\"debug_on\", log_enabled(\"debug\"));
    value_set_bool(\"ai_debug\", log_enabled(\"debug\", \"ai\"));
}
";

/// The same in Lua.
const TALK_LUA: &str = "access = { reads = { \"LocalTransform\" } }
function tick(e)
    log_trace(\"a trace\")
    log_debug(\"ai\", \"a debug line\")
    log_info(\"hello: world\")
    log_warning(\"ai.path\", \"careful\")
    log_error(\"broken\")
    value_set_bool(\"debug_on\", log_enabled(\"debug\"))
    value_set_bool(\"ai_debug\", log_enabled(\"debug\", \"ai\"))
end
";

/// A category that is not a category name.
const BAD_AS: &str = "void tick() {
    log_info(\"Loud\", \"text\");
}
";

/// The same in Lua.
const BAD_LUA: &str = "access = {}
function tick()
    log_info(\"Loud\", \"text\")
end
";

fn flag(run: &ProjectRun, name: &str) -> Option<bool> {
    match run.game_state()?.value(name)? {
        GameValue::Bool(b) => Some(b),
        GameValue::Number(_) => None,
    }
}

/// The lines of one tick of a project with the script `file`, with the file's name as `<file>`.
fn talk(file: &str, text: &str) -> (Vec<String>, Option<bool>, Option<bool>) {
    let folder = Folder::new(AI_DEBUG, &[(file, text)]);
    let mut run = start(&folder, 1);
    run.diagnostic_lines().unwrap();
    run.step().unwrap();
    let lines = run
        .diagnostic_lines()
        .unwrap()
        .into_iter()
        .map(|l| l.replace(file, "<file>"))
        .collect();
    (lines, flag(&run, "debug_on"), flag(&run, "ai_debug"))
}

#[test]
fn as_and_lua_log_the_same_lines() {
    let (as_lines, debug_on, ai_debug) = talk("scripts/talk.as", TALK_AS);
    let (lua_lines, lua_debug_on, lua_ai_debug) = talk("scripts/talk.lua", TALK_LUA);
    assert_eq!(as_lines, lua_lines);
    let kept: Vec<(&str, &str)> = vec![
        (
            "debug[game.ai]: tick ",
            " script <file> entity ent_floor: a debug line",
        ),
        (
            "info[game]: tick ",
            " script <file> entity ent_floor: hello: world",
        ),
        (
            "warning[game.ai.path]: tick ",
            " script <file> entity ent_floor: careful",
        ),
        (
            "error[game]: tick ",
            " script <file> entity ent_floor: broken",
        ),
    ];
    assert_eq!(as_lines.len(), kept.len(), "{as_lines:#?}");
    for (line, (head, tail)) in as_lines.iter().zip(&kept) {
        assert!(line.starts_with(head) && line.ends_with(tail), "{line}");
    }
    // `game` keeps `info` and up; `game.ai` keeps `debug`.
    assert_eq!((debug_on, ai_debug), (Some(false), Some(true)));
    assert_eq!((lua_debug_on, lua_ai_debug), (Some(false), Some(true)));
    // A run line names its level and category as the log tail reads them.
    let read = atlas_core::LogLine::run_line(0, &as_lines[2]);
    assert_eq!(read.level, atlas_core::Severity::Warning);
    assert_eq!(read.category, "game.ai.path");

    // A name that is not a category fails the call the same way in both.
    for (file, text) in [("scripts/bad.as", BAD_AS), ("scripts/bad.lua", BAD_LUA)] {
        let folder = Folder::new("{}", &[(file, text)]);
        let mut run = start(&folder, 1);
        run.step().unwrap();
        let lines = run.diagnostic_lines().unwrap();
        assert!(
            lines.iter().any(|l| l.contains("ATL-SCR-0014")),
            "{file}: {lines:#?}"
        );
        assert!(!lines.iter().any(|l| l.ends_with(": text")), "{lines:#?}");
    }
}

/// A hundred debug lines and one information line each tick.
const CHATTY_AS: &str = "void tick() {
    for (int i = 0; i < 100; i++) {
        log_debug(\"noise\");
    }
    log_info(\"kept\");
}
";

/// The same in Lua.
const CHATTY_LUA: &str = "access = {}
function tick()
    for i = 1, 100 do
        log_debug(\"noise\")
    end
    log_info(\"kept\")
end
";

#[test]
fn a_filtered_script_line_is_never_formatted() {
    for (file, text) in [
        ("scripts/chatty.as", CHATTY_AS),
        ("scripts/chatty.lua", CHATTY_LUA),
    ] {
        let folder = Folder::new("{}", &[(file, text)]);
        let mut run = start(&folder, 1);
        for _ in 0..3 {
            run.step().unwrap();
        }
        assert_eq!(crate::script_log::formatted(&run), 3, "{file}");
        let lines = run.diagnostic_lines().unwrap();
        let kept = lines.iter().filter(|l| l.ends_with(": kept")).count();
        assert_eq!(kept, 3, "{lines:#?}");
        assert!(!lines.iter().any(|l| l.contains("noise")), "{lines:#?}");
    }
}

/// Three hundred lines in one tick.
const FLOOD_AS: &str = "void tick() {
    for (int i = 0; i < 300; i++) {
        log_info(\"again\");
    }
}
";

/// The same in Lua.
const FLOOD_LUA: &str = "access = {}
function tick()
    for i = 1, 300 do
        log_info(\"again\")
    end
end
";

#[test]
fn the_cap_warns_once_per_tick() {
    for (file, text) in [
        ("scripts/flood.as", FLOOD_AS),
        ("scripts/flood.lua", FLOOD_LUA),
    ] {
        let folder = Folder::new("{}", &[(file, text)]);
        let mut run = start(&folder, 1);
        run.diagnostic_lines().unwrap();
        for _ in 0..2 {
            run.step().unwrap();
            let lines = run.diagnostic_lines().unwrap();
            let kept = lines.iter().filter(|l| l.ends_with(": again")).count();
            assert_eq!(kept, 256, "{file}");
            let warned: Vec<&String> = lines
                .iter()
                .filter(|l| l.contains("ATL-SCR-0017"))
                .collect();
            assert_eq!(warned.len(), 1, "{file}: {warned:#?}");
            assert!(
                warned[0].starts_with("atlas run: warning: tick "),
                "{}",
                warned[0]
            );
            assert!(warned[0].contains(" 44 "), "{}", warned[0]);
            assert!(warned[0].contains(file), "{}", warned[0]);
            // The warning comes after the lines it counts.
            assert_eq!(lines.last(), Some(warned[0]), "{file}");
        }
    }
}

/// Moves the entity each tick, with a log line for each move when `logs`.
fn mover(logs: bool) -> [(&'static str, String); 2] {
    let (line_as, line_lua) = if logs {
        (
            "    log_info(\"moved\");\n    log_debug(\"path\", \"details\");\n",
            "    log_info(\"moved\")\n    log_debug(\"path\", \"details\")\n",
        )
    } else {
        ("", "")
    };
    [
        (
            "scripts/mover.as",
            format!("void tick(LocalTransform& t) {{\n    t.translation.x += 1.0;\n{line_as}}}\n"),
        ),
        (
            "scripts/drift.lua",
            format!(
                "access = {{ writes = {{ \"LocalTransform\" }} }}\nfunction tick(e)\n    \
                 e.LocalTransform.translation.y = e.LocalTransform.translation.y + 0.5\n\
                 {line_lua}end\n"
            ),
        ),
    ]
}

#[test]
fn log_calls_do_not_change_the_world_hash() {
    let hash = |logs: bool, settings: &str, threads: usize| {
        let files = mover(logs);
        let files: Vec<(&str, &str)> = files.iter().map(|(f, t)| (*f, t.as_str())).collect();
        let folder = Folder::new(settings, &files);
        let mut run = start(&folder, threads);
        for _ in 0..5 {
            run.step().unwrap();
        }
        let lines = run.diagnostic_lines().unwrap();
        assert!(!lines.iter().any(|l| l.contains("ATL-")), "{lines:#?}");
        (run.report().unwrap().hash, lines.len())
    };
    let (quiet, none) = hash(false, "{}", 1);
    assert_eq!(none, 0);
    for (settings, threads) in [
        ("{}", 1),
        ("{}", 4),
        ("{ log: { level: \"trace\" } }", 1),
        ("{ log: { level: \"error\" } }", 4),
    ] {
        let (logged, _) = hash(true, settings, threads);
        assert_eq!(logged, quiet, "{settings} at {threads} threads");
    }
    // The lines were written where the level keeps them.
    assert_eq!(hash(true, "{ log: { level: \"trace\" } }", 1).1, 20);
}
