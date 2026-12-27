//! A failure of an exported game as the person sees it: one message with a plain sentence, the
//! code and the log, over the fake dialogs, and the log file of a run in a temporary user folder.
//! No window is opened and the real user folder is never touched.

use std::path::PathBuf;

use atlas_core::{err, AtlasError, LogLine, Result};
use atlas_platform::{DialogKind, DialogRequest, Dialogs, FakeDialogs};
use atlas_rhi::errors::{
    DEVICE_LOST, DEVICE_REQUEST_FAILED, NO_ADAPTER, PIPELINE_FAILED, SHADER_INVALID,
    SURFACE_FAILED, VALIDATION,
};
use atlas_sim::{FailurePolicy, System};

use crate::content::tests::{manifest, pack_with, Folder, TWO};
use crate::project::{Project, ProjectRun, RunReport};
use crate::project_main::{run_loaded_reported, RunArgs};
use crate::runner_main::{
    parse_runner_args, run_parsed, run_runner, wants_pack, RunnerArgs, RunnerEnv, NATIVE_EXPORT,
};
use crate::shown_failure::{open_log, KEEP_LOGS, LOG_BYTES};

/// An exported game in a folder of its own: `keeper.exe` with its pack, and a user folder.
struct Game {
    dist: Folder,
    user: Folder,
    builder: Folder,
    fake: FakeDialogs,
}

/// What a run of the game gave.
struct Seen {
    code: u8,
    lines: Vec<String>,
    messages: Vec<DialogRequest>,
}

/// The person closes every message at once.
fn closing() -> FakeDialogs {
    let fake = FakeDialogs::new();
    for _ in 0..4 {
        fake.answer(Some(Vec::new()));
    }
    fake
}

/// Plays three ticks without a window, for a run that asks for one.
fn no_window(
    run: ProjectRun,
    _: &RunArgs,
    out: &mut dyn FnMut(String),
) -> Result<Option<RunReport>> {
    let args = RunArgs {
        frames: Some(3),
        ..RunArgs::default()
    };
    run_loaded_reported(run, &args, &mut || None, &mut |_| {}, out)
}

/// What a project says to keep the log of every run.
const LOGS: &str = "reports: { log_every_run: true }"; // fixed: the fields of a test's project

/// A system that ends the run in its first tick.
fn fails(p: &mut Project) {
    p.add(
        System::new("breaks", |_| Err(AtlasError::Internal("broken".to_owned())))
            .policy(FailurePolicy::FailFast),
    );
}

impl Game {
    fn new(tag: &str) -> Self {
        Self::asking(tag, "")
    }

    /// A game whose project settings are `fields`.
    fn asking(tag: &str, fields: &str) -> Self {
        let builder = Folder::project(&format!("{tag}-builder"), TWO);
        builder.write(
            "settings.atl",
            &format!("//! atlas settings 1\n{{ {fields} }}\n"),
        );
        let game = Self {
            dist: Folder::new(&format!("{tag}-dist")),
            user: Folder::new(&format!("{tag}-user")),
            builder,
            fake: closing(),
        };
        std::fs::write(game.pack(), pack_with(game.builder.path(), manifest(&[]))).unwrap();
        game
    }

    fn pack(&self) -> PathBuf {
        self.dist.path().join("keeper.atlaspack")
    }

    fn logs(&self) -> PathBuf {
        self.user.path().join("keeper").join("logs")
    }

    fn env(&self) -> RunnerEnv {
        RunnerEnv {
            exe: self.dist.path().join("keeper.exe"),
            user_base: Ok(self.user.path().to_owned()),
        }
    }

    /// The game started by the person, its window replaced by `play`.
    fn started(
        &self,
        setup: impl FnOnce(&mut Project),
        play: impl FnOnce(ProjectRun, &RunArgs, &mut dyn FnMut(String)) -> Result<Option<RunReport>>,
    ) -> Seen {
        self.run_as(&RunnerArgs::default(), setup, play)
    }

    fn run_as(
        &self,
        args: &RunnerArgs,
        setup: impl FnOnce(&mut Project),
        play: impl FnOnce(ProjectRun, &RunArgs, &mut dyn FnMut(String)) -> Result<Option<RunReport>>,
    ) -> Seen {
        let mut lines = Vec::new();
        let mut dialogs = Dialogs::new(self.fake.clone());
        let code = run_parsed(args, &self.env(), &mut dialogs, setup, play, &mut |line| {
            lines.push(line);
        });
        Seen {
            code,
            lines,
            messages: self.fake.requests(),
        }
    }

    /// The game started from a command line.
    fn command(&self, args: &[&str], setup: impl FnOnce(&mut Project)) -> Seen {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let mut lines = Vec::new();
        let mut dialogs = Dialogs::new(self.fake.clone());
        let code = run_runner(&args, &self.env(), &mut dialogs, setup, &mut |line| {
            lines.push(line);
        });
        Seen {
            code,
            lines,
            messages: self.fake.requests(),
        }
    }

    /// The game as a native project's own binary started with `args`, an export when `exported`;
    /// `None` when it takes the project's own command line.
    fn native(&self, args: &[&str], exported: bool) -> Option<Seen> {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        wants_pack(&args, &self.env().exe, exported)
            .then(|| self.run_as(&parse_runner_args(&args).unwrap(), |_| {}, no_window))
    }

    /// The names of the logs, sorted.
    fn log_names(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.logs()) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// The text of the logs.
    fn log(&self) -> String {
        let read = |name: &String| std::fs::read_to_string(self.logs().join(name)).unwrap();
        self.log_names().iter().map(read).collect()
    }

    /// Asserts that `seen` is one message: the game's name, `sentence`, `code` and the log.
    #[track_caller]
    fn assert_message(&self, seen: &Seen, sentence: &str, code: &str) {
        assert_eq!(seen.messages.len(), 1, "{:?}", seen.lines);
        let log = self.logs().join(&self.log_names()[0]);
        let expected = DialogRequest {
            kind: DialogKind::Message {
                text: format!("{sentence}\n\nCode: {code}\nLog: {}", log.display()),
            },
            title: "keeper".to_owned(),
            start: None,
            filters: Vec::new(),
        };
        assert_eq!(seen.messages[0], expected);
        assert!(self.log().contains(code), "{}", self.log());
    }
}

#[test]
fn missing_pack_shows_a_message() {
    let game = Game::new("missing");
    std::fs::remove_file(game.pack()).unwrap();
    let seen = game.started(|_| {}, no_window);
    assert_eq!(seen.code, 2);
    game.assert_message(
        &seen,
        "The game cannot start: its data file is missing.",
        "ATL-PROJECT-0005",
    );
}

#[test]
fn a_damaged_and_a_newer_pack_show_their_code() {
    let whole = std::fs::read(Game::new("whole").pack()).unwrap();
    let damaged = "The game cannot start: its data file is damaged.";
    let mut newer = whole.clone();
    newer[8..12].copy_from_slice(&(atlas_assets::PACK_VERSION + 1).to_le_bytes());
    let mut changed = whole.clone();
    let inside = changed.windows(9).position(|w| w == b"ent_alpha").unwrap();
    changed[inside] ^= 1;
    let cases = [
        (b"not a pack".to_vec(), damaged, "ATL-PACK-0001"),
        (whole[..whole.len() - 1].to_vec(), damaged, "ATL-PACK-0002"),
        (changed, damaged, "ATL-PACK-0003"),
        (
            newer,
            "The game cannot start: its data file needs a newer version of the game.",
            "ATL-FORMAT-0007",
        ),
        (
            pack_with(
                Folder::project("warp", TWO).path(),
                manifest(&["warp-drive"]),
            ),
            "The game cannot start.",
            "ATL-PACK-0005",
        ),
    ];
    for (bytes, sentence, code) in cases {
        let game = Game::new("refused");
        std::fs::write(game.pack(), bytes).unwrap();
        let seen = game.started(|_| {}, no_window);
        assert_eq!(seen.code, 2, "{code}");
        game.assert_message(&seen, sentence, code);
    }
}

/// The game of a person whose window ends with `error`: the graphics message and the exit code.
fn graphics(tag: &str, error: AtlasError) -> u8 {
    let code = error.code().to_string();
    let game = Game::new(tag);
    let seen = game.started(
        |_| {},
        |_, args, _| {
            assert!(args.window, "the person's run is a window run");
            Err(error)
        },
    );
    game.assert_message(
        &seen,
        "The game cannot use the graphics of this computer.",
        &code,
    );
    seen.code
}

#[test]
fn no_adapter_is_exit_code_2_with_the_graphics_message() {
    assert_eq!(graphics("adapter", err!(NO_ADAPTER, reason = "none")), 2);
}

#[test]
fn a_device_below_the_baseline_shows_the_graphics_message() {
    let below = err!(DEVICE_REQUEST_FAILED, reason = "a limit is too low");
    assert_eq!(graphics("baseline", below), 2);
}

#[test]
fn a_refused_pipeline_shader_or_surface_shows_the_graphics_message() {
    let pipeline = err!(PIPELINE_FAILED, label = "lit", reason = "refused");
    let shader = err!(SHADER_INVALID, label = "lit", message = "refused");
    let surface = err!(SURFACE_FAILED, reason = "no colour format");
    assert_eq!(graphics("pipeline", pipeline), 2);
    assert_eq!(graphics("shader", shader), 2);
    assert_eq!(graphics("surface", surface), 2);
}

/// A game that drew and lost its card for good had started.
#[test]
fn a_device_lost_for_good_shows_the_graphics_message() {
    assert_eq!(graphics("lost", err!(DEVICE_LOST, reason = "gone")), 1);
    let wrong = err!(VALIDATION, message = "a bad draw");
    assert_eq!(graphics("validation", wrong), 1);
}

#[test]
fn an_error_that_ends_the_run_shows_a_message() {
    let game = Game::new("ends");
    let seen = game.started(fails, no_window);
    assert_eq!(seen.code, 1);
    assert_eq!(seen.messages.len(), 1);
    let DialogKind::Message { text } = &seen.messages[0].kind else {
        panic!("{:?}", seen.messages);
    };
    assert!(text.starts_with("The game stopped because of an error.\n\nCode: ATL-"));
    assert!(
        text.contains(
            "
Log: "
        ),
        "{text}"
    );
    // The run's own lines and the one that ended it are in the log.
    let log = game.log();
    assert!(log.contains("broken"), "{log}");
    assert!(log.contains("atlas run: report "), "{log}");
}

#[test]
fn a_panic_while_loading_shows_a_message() {
    let game = Game::new("panic");
    let seen = game.started(|_| panic!("torn"), no_window);
    assert_eq!(seen.code, 2);
    game.assert_message(&seen, "The game cannot start.", "ATL-CORE-0007");
    assert!(game.log().contains("torn"));
}

#[test]
fn a_run_that_ends_well_shows_nothing() {
    let game = Game::new("well");
    let seen = game.started(|_| {}, no_window);
    assert_eq!((seen.code, seen.messages.len()), (0, 0));
}

#[test]
fn headless_and_verify_never_show_a_window() {
    let game = Game::new("quiet");
    let verify = ["--headless", "--frames", "3", "--result"];
    assert_eq!(game.command(&verify, |_| {}).code, 0);
    assert_eq!(game.command(&verify, fails).code, 1);
    std::fs::remove_file(game.pack()).unwrap();
    for (args, code) in [
        (&["--headless"][..], 2),
        (&verify, 2),
        // A run with a number of frames is a tool's.
        (&["--frames", "3"], 2),
        // Not a run.
        (&["--no-such-option"], 2),
        (&["--version"], 0),
    ] {
        let seen = game.command(args, |_| {});
        assert_eq!(seen.code, code, "{args:?}");
        assert!(seen.messages.is_empty(), "{args:?}");
    }
    let tool = RunnerArgs {
        frames: Some(3),
        ..RunnerArgs::default()
    };
    assert!(game.run_as(&tool, |_| {}, no_window).messages.is_empty());
}

#[test]
fn log_is_in_the_user_folder_and_bounded() {
    let game = Game::asking("bounded", LOGS);
    let seen = game.started(
        |_| {},
        |run, args, out| {
            // A window run gives its diagnostics to the run's tail, not to `out`.
            run.tail
                .as_ref()
                .unwrap()
                .push(LogLine::run_line(0, "from the window"));
            no_window(run, args, out)
        },
    );
    assert_eq!(seen.code, 0);
    let log = game.log();
    let head = format!("atlas runner {}, pack version ", env!("CARGO_PKG_VERSION"));
    assert!(log.starts_with(&head), "{log}");
    assert!(log.contains("from the window"), "{log}");
    for line in &seen.lines {
        assert!(log.contains(line.as_str()), "{line} is not in {log}");
    }
    // Only the log is written, and only under the user folder.
    assert_eq!(std::fs::read_dir(game.dist.path()).unwrap().count(), 1);
    assert_eq!(std::fs::read_dir(game.user.path()).unwrap().count(), 1);
    // The file of a run that says too much stays under its limit.
    let mut file = open_log(&Ok(game.user.path().to_owned()), "keeper").unwrap();
    let line = "a game that says the same thing over and over ".repeat(20);
    for _ in 0..2 * LOG_BYTES / line.len() as u64 {
        file.line(&line);
    }
    let bytes: u64 = std::fs::read_dir(game.logs())
        .unwrap()
        .map(|e| e.unwrap().metadata().unwrap().len())
        .sum();
    assert!(bytes <= LOG_BYTES + log.len() as u64, "{bytes}");
    assert!(bytes > LOG_BYTES / 4);
}

#[test]
fn two_runs_keep_the_last_logs_only() {
    let game = Game::asking("keep", LOGS);
    std::fs::create_dir_all(game.logs()).unwrap();
    let put = |name: &str| std::fs::write(game.logs().join(name), "x").unwrap();
    for n in 1..=KEEP_LOGS + 2 {
        put(&format!("2020010{n}T000000Z-7.log"));
        put(&format!("2020010{n}T000000Z-7.1.log"));
    }
    put("notes.log");
    for _ in 0..2 {
        assert_eq!(game.started(|_| {}, no_window).code, 0);
    }
    let names = game.log_names();
    let stems: std::collections::BTreeSet<&str> = names
        .iter()
        .filter(|n| n.as_str() != "notes.log")
        .map(|n| n.split('.').next().unwrap())
        .collect();
    assert!(
        names.contains(&"notes.log".to_owned()),
        "not a log of a run"
    );
    assert_eq!(stems.len(), KEEP_LOGS, "{names:?}");
    assert!(
        !stems.last().unwrap().starts_with("2020"),
        "the new log stays"
    );
    assert!(!stems.contains("20200101T000000Z-7"), "the oldest goes");
    let newest = format!("2020010{}T000000Z-7", KEEP_LOGS + 2);
    assert!(stems.contains(newest.as_str()), "the newest stays");
}

#[test]
fn a_folder_that_cannot_be_written_does_not_stop_the_game() {
    for blocked in ["keeper", "keeper/logs"] {
        let game = Game::new("blocked");
        let file = game.user.path().join(blocked);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "in the way").unwrap();
        assert_eq!(game.started(|_| {}, no_window).code, 0, "{blocked}");
        // A failure is still shown, without a log to name.
        std::fs::remove_file(game.pack()).unwrap();
        let seen = game.started(|_| {}, no_window);
        assert_eq!(
            seen.messages[0].kind,
            DialogKind::Message {
                text: "The game cannot start: its data file is missing.\n\n\
                       Code: ATL-PROJECT-0005"
                    .to_owned()
            }
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "in the way");
    }
}

#[test]
fn no_user_folder_shows_a_message_without_a_log() {
    let game = Game::new("nouser");
    let env = RunnerEnv {
        user_base: Err("`APPDATA` is not set".to_owned()),
        ..game.env()
    };
    let mut dialogs = Dialogs::new(game.fake.clone());
    let args = RunnerArgs::default();
    let code = run_parsed(&args, &env, &mut dialogs, |_| {}, no_window, &mut |_| {});
    assert_eq!(code, 2);
    assert_eq!(
        game.fake.requests()[0].kind,
        DialogKind::Message {
            text: "The game cannot start.\n\nCode: ATL-PACK-0011".to_owned()
        }
    );
}

#[cfg(feature = "scripts")]
#[test]
fn the_log_has_no_builder_path() {
    let game = Game::new("private");
    game.builder.write(
        "scripts/wrong.as",
        "void tick() { int a = 0; int b = 1 / a; }\n",
    );
    std::fs::write(game.pack(), pack_with(game.builder.path(), manifest(&[]))).unwrap();
    game.started(fails, no_window);
    let seen = game.started(|_| panic!("torn"), no_window);
    assert_eq!(seen.messages.len(), 2);
    // An error keeps the engine's source line it was made at, which is the builder's.
    game.started(|_| {}, |_, _, _| Err(err!(NO_ADAPTER, reason = "none")));
    // A script that does not compile is refused with its place in the project.
    game.builder.write("scripts/wrong.as", "void tick( {\n");
    std::fs::write(game.pack(), pack_with(game.builder.path(), manifest(&[]))).unwrap();
    game.started(|_| {}, no_window);
    let log = game.log().replace('\\', "/");
    assert!(log.contains("scripts/wrong.as byte 10"), "{log}");
    for place in [
        game.builder.path(),
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")),
    ] {
        let place = place.display().to_string().replace('\\', "/");
        assert!(!log.contains(&place), "{place} is in {log}");
    }
    assert!(!log.contains(".rs:"), "{log}");
}

#[test]
fn a_dialog_that_cannot_be_shown_does_not_change_the_exit_code() {
    let game = Game::new("nodialog");
    std::fs::remove_file(game.pack()).unwrap();
    let mut dialogs = Dialogs::default();
    let args = RunnerArgs::default();
    let code = run_parsed(
        &args,
        &game.env(),
        &mut dialogs,
        |_| {},
        no_window,
        &mut |_| {},
    );
    assert_eq!(code, 2);
    assert!(game.log().contains("ATL-PLATFORM-0006"), "{}", game.log());
}

#[test]
fn a_native_export_without_its_pack_shows_the_message() {
    let game = Game::new("native-missing");
    std::fs::remove_file(game.pack()).unwrap();
    let seen = game.native(&[], true).expect("an export plays a pack");
    assert_eq!(seen.code, 2);
    game.assert_message(
        &seen,
        "The game cannot start: its data file is missing.",
        "ATL-PROJECT-0005",
    );
}

#[test]
fn a_native_export_with_a_damaged_pack_shows_its_code() {
    let damaged = "The game cannot start: its data file is damaged.";
    let game = Game::new("native-damaged");
    let whole = std::fs::read(game.pack()).unwrap();
    std::fs::write(game.pack(), &whole[..whole.len() - 1]).unwrap();
    let seen = game.native(&[], true).expect("an export plays a pack");
    assert_eq!(seen.code, 2);
    game.assert_message(&seen, damaged, "ATL-PACK-0002");
    // Something in its place that is no file.
    let game = Game::new("native-folder");
    std::fs::remove_file(game.pack()).unwrap();
    std::fs::create_dir(game.pack()).unwrap();
    let seen = game.native(&[], true).expect("an export plays a pack");
    game.assert_message(&seen, "The game cannot start.", "ATL-PROJECT-0005");
}

#[test]
fn headless_native_export_without_its_pack_prints_and_shows_nothing() {
    let game = Game::new("native-quiet");
    std::fs::remove_file(game.pack()).unwrap();
    for args in [&["--headless"][..], &["--frames", "3"]] {
        let seen = game.native(args, true).expect("an export plays a pack");
        assert_eq!(seen.code, 2, "{args:?}");
        assert!(seen.messages.is_empty(), "{args:?}");
        assert!(
            seen.lines[0].starts_with("error: ") && seen.lines[0].contains("ATL-PROJECT-0005"),
            "{:?}",
            seen.lines
        );
    }
}

#[test]
fn a_development_run_of_a_native_project_is_not_an_export() {
    const { assert!(!NATIVE_EXPORT, "this is no exported build") };
    let game = Game::new("native-development");
    let folder = game.builder.path().display().to_string();
    let pack = game.pack().display().to_string();
    // With a pack beside the binary it plays it, as it always did; a folder is a run of it, and
    // so it is for an export (its check runs the folder too).
    for exported in [false, true] {
        assert_eq!(game.native(&[], exported).unwrap().code, 0);
        assert!(game.native(&[&folder], exported).is_none());
        assert!(game.native(&[&folder, "--frames", "3"], exported).is_none());
    }
    // Without one it is the project's own command line, unless `--pack` names one.
    std::fs::rename(game.pack(), game.dist.path().join("other.atlaspack")).unwrap();
    let pack = pack.replace("keeper.atlaspack", "other.atlaspack");
    assert!(game.native(&[], false).is_none());
    assert!(game.native(&["--headless"], false).is_none());
    assert!(game.native(&[&folder], false).is_none());
    assert!(game.native(&[&folder], true).is_none());
    assert_eq!(game.native(&["--pack", &pack], false).unwrap().code, 0);
}

/// The GPU errors a game survived are nobody's message at a normal close, but they fail the runs
/// of a tool (`atlas export --verify`, `--frames`).
#[test]
fn only_a_persons_run_survives_gpu_errors() {
    let game = Game::new("a-persons");
    for (args, a_persons) in [
        (RunnerArgs::default(), true),
        (
            RunnerArgs {
                frames: Some(3),
                ..RunnerArgs::default()
            },
            false,
        ),
        (
            RunnerArgs {
                headless: true,
                ..RunnerArgs::default()
            },
            false,
        ),
    ] {
        let mut seen = None;
        let play = |run: ProjectRun, args: &RunArgs, out: &mut dyn FnMut(String)| {
            seen = Some(run.a_persons);
            no_window(run, args, out)
        };
        assert_eq!(game.run_as(&args, |_| {}, play).code, 0);
        assert_eq!(seen, Some(a_persons), "{args:?}");
    }
    let own = crate::project::run_project(game.builder.path(), |_| {}).unwrap();
    assert!(
        !own.a_persons,
        "a run of the project's folder is a creator's"
    );
}

/// RR-26: a run that ended well leaves no file and no folder; one that failed, or said an error,
/// leaves its log.
#[test]
fn a_clean_run_leaves_no_log_unless_the_project_asks() {
    let game = Game::new("clean");
    assert_eq!(game.started(|_| {}, no_window).code, 0);
    assert_eq!(std::fs::read_dir(game.user.path()).unwrap().count(), 0);
    // The log is there while the game runs, for what may end it.
    let seen = game.started(
        |_| {},
        |run, args, out| {
            assert!(run.tail.as_ref().unwrap().log_path().unwrap().is_file());
            no_window(run, args, out)
        },
    );
    assert_eq!(seen.code, 0);
    let said = game.started(
        |_| {},
        |run, args, out| {
            let line = "atlas run: error: tick 1 ATL-RUN-0004 it broke";
            run.tail.as_ref().unwrap().push(LogLine::run_line(0, line));
            no_window(run, args, out)
        },
    );
    assert_eq!(said.code, 0);
    assert!(game.log().contains("ATL-RUN-0004"), "{}", game.log());
    std::fs::remove_dir_all(game.logs()).unwrap();
    assert_eq!(game.started(fails, no_window).code, 1);
    assert!(game.log().contains("broken"), "{}", game.log());
    let asks = Game::asking("clean-kept", LOGS);
    assert_eq!(asks.started(|_| {}, no_window).code, 0);
    assert_eq!(asks.log_names().len(), 1);
}

/// RR-26: the log of a game with an id is in the folder of the id, also when its pack is refused
/// after its project was read; the message has the name.
#[test]
fn the_log_of_a_game_with_an_id_is_in_the_folder_of_the_id() {
    let game = Game::new("id");
    game.builder.write(
        "project.atl",
        "//! atlas project 1\n{ name: \"keeper\", id: \"keeper-0123\", engine_api: \"0.1..0.2\", \
         trust: \"full\", entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
    );
    for (features, code) in [(&[][..], 1), (&["warp-drive"][..], 2)] {
        std::fs::write(
            game.pack(),
            pack_with(game.builder.path(), manifest(features)),
        )
        .unwrap();
        let seen = game.started(fails, no_window);
        assert_eq!(seen.code, code);
        assert_eq!(seen.messages.last().unwrap().title, "keeper");
        let folder = game.user.path().join("keeper-0123");
        assert_eq!(std::fs::read_dir(folder.join("logs")).unwrap().count(), 1);
        std::fs::remove_dir_all(folder).unwrap();
        assert!(!game.user.path().join("keeper").exists());
    }
}
