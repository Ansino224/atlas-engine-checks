//! The crash watcher over real processes: this test program started again is the game that ends
//! badly, and the fake dialogs are the person. No window is opened and no real user folder is used.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use atlas_platform::{DialogKind, Dialogs, FakeDialogs};

use crate::content::tests::{manifest, pack_with, Folder, TWO};
use crate::panic_hook_tests::{asked, process};
use crate::runner_main::{parse_runner_args, RunnerArgs, RunnerEnv};
use crate::watcher::{self, crash_name, game_command, wanted, watch, Ear, Place, CRASH_CODES};

/// How long a test waits for a process before it calls it hung: a guard, never a speed claim.
const HANG: Duration = Duration::from_mins(5);

/// Waits until `done`, at most [`HANG`].
#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < HANG, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Calls itself until the stack ends.
#[expect(unconditional_recursion, reason = "the stack must overflow")]
fn deep(n: u64) -> u64 {
    let pad = std::hint::black_box([n; 64]);
    deep(n + 1) + pad[7]
}

/// Says that this process runs, for as long as the file is held.
fn alive(place: &Path) -> std::fs::File {
    let alive = std::fs::File::create(place.join("alive")).unwrap();
    alive.lock().unwrap();
    std::fs::write(place.join("ready"), "").unwrap();
    alive
}

/// The process of a case: the game, and in `watcher` the watcher of one.
#[test]
#[ignore = "the process of another test"]
fn game() {
    let Some((part, place)) = asked() else { return };
    let say = |line: &str| std::io::stderr().write_all(line.as_bytes()).unwrap();
    match part.as_str() {
        "stack" => {
            watcher::tell(("keeper", "keeper-1"), 20, Some(Path::new("run.log")));
            say("about to fall\n");
            std::hint::black_box(deep(1));
        }
        "memory" => drop(std::hint::black_box(vec![1_u8; usize::MAX / 2])),
        "abort" => std::process::abort(),
        // The game said it itself, then broke again on the way out.
        "shown" => {
            watcher::tell(("keeper", "keeper"), 20, None);
            watcher::tell_shown();
            std::process::abort();
        }
        "beats" | "watched" => {
            watcher::start_beats();
            let _alive = alive(&place);
            std::thread::sleep(HANG);
        }
        // What a game starts may live longer than it, with the same standard error.
        "leaves" => {
            let mut other = process("watcher::tests::game", "stays", &place);
            drop(other.spawn().unwrap());
            std::process::exit(7);
        }
        "stays" => {
            let _alive = alive(&place);
            until("the test ends", || place.join("end").exists());
        }
        "watcher" => {
            let game = process("watcher::tests::game", "watched", &place);
            let mut dialogs = Dialogs::new(FakeDialogs::new());
            let _ = watch(game, &at(&place), &mut dialogs, std::io::sink());
        }
        "says" => {
            let args: Vec<_> = std::env::args_os().collect();
            std::fs::write(place.join("args"), format!("{args:?}")).unwrap();
        }
        code => std::process::exit(code.parse().unwrap()),
    }
}

/// A person's game of the pack `keeper`, its data under `folder`.
fn at(folder: &Path) -> Place {
    Place {
        user_base: Ok(folder.join("datos de ñ")), // lang-ignore
        game: "keeper".to_owned(),
        folder: "keeper".to_owned(),
        person: true,
    }
}

/// What was heard of a watched game.
struct Heard(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Heard {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What the watcher of a game did.
struct Seen {
    code: i32,
    messages: Vec<String>,
    errors: String,
    folder: Folder,
}

impl Seen {
    fn of(part: &str) -> Self {
        Self::with(part, |_, _| {})
    }

    fn with(part: &str, before: impl FnOnce(&Path, &mut Place)) -> Self {
        let folder = Folder::new(&format!("watch {}", part.replace('-', "m")));
        let mut place = at(folder.path());
        before(folder.path(), &mut place);
        let fake = FakeDialogs::new();
        fake.answer(Some(Vec::new()));
        fake.answer(Some(Vec::new()));
        let heard = Arc::default();
        let code = watch(
            process("watcher::tests::game", part, folder.path()),
            &place,
            &mut Dialogs::new(fake.clone()),
            Heard(Arc::clone(&heard)),
        )
        .unwrap();
        let messages = fake
            .requests()
            .into_iter()
            .map(|request| match request.kind {
                DialogKind::Message { text } => text,
                other => panic!("{other:?}"),
            })
            .collect();
        let errors = String::from_utf8(heard.lock().unwrap().clone()).unwrap();
        Self {
            code,
            messages,
            errors,
            folder,
        }
    }

    /// The report folders.
    fn reports(&self) -> Vec<PathBuf> {
        let base = self.folder.path().join("datos de ñ"); // lang-ignore
        let of = |game: &str| std::fs::read_dir(base.join(game).join("reports"));
        // The folder a game told (RR-26), or that of its pack.
        let entries = ["keeper", "keeper-1"].map(of).into_iter().flatten();
        entries.flatten().map(|e| e.unwrap().path()).collect()
    }

    /// The text of `file` in the one report.
    #[track_caller]
    fn report(&self, file: &str) -> String {
        let reports = self.reports();
        let [report] = reports.as_slice() else {
            panic!("one report: {reports:?} {}", self.errors);
        };
        std::fs::read_to_string(report.join(file)).unwrap()
    }
}

#[test]
fn a_child_that_overflows_its_stack_gets_a_report_and_a_message() {
    let seen = Seen::with("stack", |folder, _| {
        let logs = folder.join("datos de ñ/keeper-1/logs"); // lang-ignore
        std::fs::create_dir_all(&logs).unwrap();
        let lines: Vec<String> = (0..400).map(|n| format!("line {n}")).collect();
        std::fs::write(logs.join("run.log"), lines.join("\n") + "\n").unwrap();
    });
    assert!(crash_name(seen.code).is_some(), "{:#x}", seen.code);
    let report = seen.report("report.txt");
    assert!(report.starts_with("kind: crash\nreason: "), "{report}");
    if cfg!(windows) {
        assert_eq!(seen.code.cast_unsigned(), 0xC000_00FD);
        let reason = "reason: stack overflow (0xC00000FD)\n";
        assert!(report.contains(reason), "{report}");
    }
    assert!(report.contains("engine: atlas "), "{report}");
    let errors = seen.report("errors.txt");
    assert!(errors.contains("about to fall\n"), "{errors}");
    assert!(errors.contains("has overflowed its stack"), "{errors}");
    let log = seen.report("log.txt");
    assert!(log.starts_with("line 200\n"), "{log}");
    assert!(log.ends_with("line 399\n"), "{log}");
    let [message] = seen.messages.as_slice() else {
        panic!("one message: {:?}", seen.messages);
    };
    let sentence = "The game stopped working. A report was saved.\n\nCode: ";
    assert!(message.starts_with(sentence), "{message}");
    let folder = seen.reports()[0].display().to_string();
    assert!(
        message.ends_with(&format!("\nReport: {folder}")),
        "{message}"
    );
    // Who started it from a console reads the same, and none of the watcher's own bytes.
    assert!(seen.errors.contains("about to fall\n"), "{}", seen.errors);
    assert!(
        seen.errors.contains("error: the game stopped working: "),
        "{}",
        seen.errors
    );
    let own = |c: char| c == '\0' || c == '\u{1}';
    assert!(!seen.errors.contains(own), "{:?}", seen.errors);
}

#[test]
fn an_out_of_memory_child_shows_the_memory_message() {
    let seen = Seen::of("memory");
    let sentence = "The game ran out of memory. A report was saved.\n\nCode: ";
    assert_eq!(seen.messages.len(), 1);
    assert!(
        seen.messages[0].starts_with(sentence),
        "{:?}",
        seen.messages
    );
    assert!(seen
        .report("report.txt")
        .contains("reason: out of memory, "));
    assert!(seen.report("errors.txt").contains("memory allocation of "));
}

#[test]
fn an_abort_before_the_game_says_its_name_is_reported_under_the_pack() {
    let seen = Seen::of("abort");
    assert_eq!(seen.messages.len(), 1);
    assert!(seen.report("report.txt").contains("kind: crash"));
    assert_eq!(seen.report("log.txt"), "");
}

#[test]
fn a_clean_end_writes_no_report() {
    let seen = Seen::of("0");
    assert_eq!((seen.code, seen.messages.len()), (0, 0));
    assert!(seen.reports().is_empty());
    assert!(!seen.folder.path().join("datos de ñ").exists()); // lang-ignore
}

#[test]
fn the_watcher_passes_the_exit_code_through() {
    for code in [1, 2, 77] {
        let seen = Seen::of(&code.to_string());
        assert_eq!((seen.code, seen.messages.len()), (code, 0));
        assert!(seen.reports().is_empty());
    }
}

/// The task manager, a closed console and a hung game the person ends.
#[cfg(windows)]
#[test]
fn a_game_ended_by_the_person_is_not_a_crash() {
    for code in [0xC000_013A_u32, 0xCFFF_FFFF, 0xFFFF_FFFF, 0x4001_0004] {
        let seen = Seen::of(&code.cast_signed().to_string());
        assert_eq!(seen.code.cast_unsigned(), code);
        assert!(seen.messages.is_empty() && seen.reports().is_empty());
    }
}

#[test]
fn ends_have_names() {
    for (code, name) in CRASH_CODES {
        let said = crash_name(code.cast_signed()).unwrap();
        assert_eq!(said, format!("{name} (0x{code:08X})"));
    }
    let unknown = crash_name(0xC123_4567_u32.cast_signed());
    assert_eq!(unknown.unwrap(), "a system error (0xC1234567)");
    assert_eq!(crash_name(0x7FFF_FFFF), None);
    assert!(crash_name(i32::MIN).is_some());
}

#[test]
fn a_failure_the_game_showed_is_not_shown_again() {
    let seen = Seen::of("shown");
    assert!(seen.messages.is_empty(), "{:?}", seen.messages);
    assert!(seen.report("report.txt").contains("kind: crash"));
}

#[test]
fn a_folder_that_cannot_be_written_leaves_the_message_and_the_code() {
    let seen = Seen::with("abort", |folder, place| {
        std::fs::write(folder.join("file"), "").unwrap();
        place.user_base = Ok(folder.join("file"));
    });
    assert!(crash_name(seen.code).is_some());
    assert!(seen.messages[0].starts_with("The game stopped working.\n\nCode: "));
    assert!(!seen.messages[0].contains("Report"), "{:?}", seen.messages);
    let none = Seen::with("abort", |_, place| {
        place.user_base = Err("no folder".to_owned());
    });
    assert_eq!(none.messages.len(), 1);
}

#[test]
fn a_run_of_a_tool_shows_no_message() {
    let seen = Seen::with("abort", |_, place| place.person = false);
    assert!(seen.messages.is_empty());
    assert!(seen.report("report.txt").contains("kind: crash"));
}

#[test]
fn what_a_game_started_does_not_hold_its_watcher() {
    let seen = Seen::of("leaves");
    assert_eq!(seen.code, 7);
    // It is gone before the folder it looks at is.
    let folder = seen.folder.path();
    until("it starts", || folder.join("ready").exists());
    let alive = std::fs::File::open(folder.join("alive")).unwrap();
    assert!(alive.try_lock().is_err(), "it outlived the game");
    std::fs::write(folder.join("end"), "").unwrap();
    until("it ends", || alive.try_lock().is_ok());
}

/// A tool that ends the program it started (the task manager, a launcher, the Studio) ends the
/// game with it.
#[test]
fn a_game_ends_when_its_watcher_is_ended() {
    let folder = Folder::new("watch tree");
    let mut watcher = process("watcher::tests::game", "watcher", folder.path());
    let mut watcher = watcher.stderr(std::process::Stdio::null()).spawn().unwrap();
    until("the game starts", || folder.path().join("ready").exists());
    let alive = std::fs::File::open(folder.path().join("alive")).unwrap();
    assert!(alive.try_lock().is_err(), "the game runs");
    watcher.kill().unwrap();
    watcher.wait().unwrap();
    until("the game ends", || alive.try_lock().is_ok());
}

#[test]
fn a_game_is_started_as_its_watcher_was() {
    let folder = Folder::new("juego ñandú"); // lang-ignore
    let exe = folder
        .path()
        .join(format!("el juego ñ{}", std::env::consts::EXE_SUFFIX)); // lang-ignore
    std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    let given = ["--pack", "datos de ñ/a \"b\".atlaspack", ""]; // lang-ignore
    let command = game_command(&exe, given.iter().map(std::ffi::OsString::from));
    assert_eq!(command.get_program(), exe.as_os_str());
    let args: Vec<_> = command.get_args().map(|a| a.to_str().unwrap()).collect();
    assert_eq!(args, [given[0], given[1], given[2], "--watched"]);
    // The path of the program with spaces and accents starts.
    let mut test = Command::new(&exe);
    test.args(["watcher::tests::game", "--exact", "--ignored"])
        .envs(
            process("", "says", folder.path())
                .get_envs()
                .map(|(k, v)| (k, v.unwrap())),
        )
        .stdout(std::process::Stdio::null());
    let code = watch(
        test,
        &at(folder.path()),
        &mut Dialogs::default(),
        std::io::sink(),
    );
    assert_eq!(code.unwrap(), 0);
    let args = std::fs::read_to_string(folder.path().join("args")).unwrap();
    assert!(args.contains("el juego"), "{args}");
}

#[test]
fn only_a_game_a_person_plays_is_watched() {
    let folder = Folder::new("wanted");
    let builder = Folder::project("wanted-project", TWO);
    let pack = folder.path().join("keeper.atlaspack");
    let write = |settings: &str| {
        builder.write(
            "settings.atl",
            &format!("//! atlas settings 1\n{settings}\n"),
        );
        std::fs::write(&pack, pack_with(builder.path(), manifest(&[]))).unwrap();
    };
    let of = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        wanted(&parse_runner_args(&args).unwrap(), &pack)
    };
    write("{}");
    for (args, watched) in [
        (&[][..], true),
        (&["--headless"], false),
        (&["--frames", "3"], false),
        (&["--version"], false),
        (&["--watched"], false),
        (&["--no-watch"], false),
        (&["--headless", "--watch"], true),
        (&["--watch", "--watched"], false),
        (&["--watch", "--version"], false),
    ] {
        assert_eq!(of(args), watched, "{args:?}");
    }
    write("{ runtime: { crash_watcher: false } }");
    assert!(!of(&[]), "the project says no");
    assert!(of(&["--watch"]), "the command line says more");
    // What cannot be read is the game's to say: it is watched.
    std::fs::write(&pack, "not a pack").unwrap();
    assert!(of(&[]));
    std::fs::remove_file(&pack).unwrap();
    assert!(of(&[]));
}

#[test]
fn the_game_is_named_by_its_pack_until_it_says_its_name() {
    let env = RunnerEnv {
        exe: PathBuf::from("dist/Mi juego.exe"),
        user_base: Ok(PathBuf::from("user")),
    };
    assert_eq!(Place::of(&RunnerArgs::default(), &env).game, "Mi juego");
    assert!(Place::of(&RunnerArgs::default(), &env).person);
    let args = RunnerArgs {
        pack: Some(PathBuf::from("a/b.atlaspack")),
        headless: true,
        ..RunnerArgs::default()
    };
    let place = Place::of(&args, &env);
    assert_eq!((place.game.as_str(), place.person), ("b", false));
    assert_eq!(place.folder, "b", "no pack to read an id of");
}

#[test]
fn what_a_game_tells_its_watcher_is_taken_out_of_what_it_says() {
    let name = "Mi juego ñ"; // lang-ignore
    let mut bytes = b"one\0 ".to_vec();
    bytes.extend(watcher::told(
        (name, "mi-juego-1"),
        7,
        Some(Path::new("x/run 1.log")),
    )); // lang-ignore
    bytes.extend_from_slice(b"two\n\0\0three");
    // However the pipe cuts it.
    for cut in 0..=bytes.len() {
        let mut ear = Ear::default();
        let mut own = ear.hear(&bytes[..cut]);
        own.extend(ear.hear(&bytes[cut..]));
        assert_eq!(own, b"one two\nthree", "cut at {cut}");
        let told = ear.game().unwrap();
        assert_eq!((told.name.as_str(), told.keep), (name, 7));
        assert_eq!(told.folder, "mi-juego-1");
        assert_eq!(told.log.as_deref(), Some("run 1.log"));
        assert!(!ear.shown());
        assert_eq!(ear.last_words(), "one two\nthree");
    }
}

#[test]
fn a_game_that_says_a_lot_keeps_its_last_whole_lines() {
    let mut ear = Ear::default();
    for n in 0..20_000 {
        ear.hear(format!("line {n}\n").as_bytes());
    }
    let last = ear.last_words();
    assert!(last.ends_with("line 19998\nline 19999\n"), "{last}");
    assert!(last.starts_with("line "), "{last}");
    assert!((4096..=8192).contains(&last.len()), "{}", last.len());
    // A message that never ends is dropped, and the game is heard again after it.
    ear.hear(&[1]);
    ear.hear(&vec![b'x'; 100_000]);
    assert!(ear.game().is_none());
    assert_eq!(ear.hear(b"\nback\n"), b"back\n");
}
