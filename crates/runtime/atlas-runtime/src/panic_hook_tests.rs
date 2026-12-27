//! The panic hook of a runner: a panic on any thread of a game is a report and a message. The hook
//! belongs to a process, so each case runs in a process of its own, this test program started
//! again ([`process`]), and tells what it did in a file of its folder. The cases that play in a
//! window need the feature `window`: a runner without it refuses to play unless `--headless`
//! (code 2), and a headless run shows no message, so they are ignored there.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may unwrap and fail with a message"
)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use atlas_core::{AtlasError, Result};
use atlas_platform::{DialogKind, Dialogs, FakeDialogs};
use atlas_sim::{FailurePolicy, System};

use crate::content::tests::{manifest, pack_with, Folder, TWO};
use crate::project::{Project, ProjectRun, RunReport};
use crate::project_main::{run_loaded_reported, RunArgs};
use crate::runner_main::{play_process, run_runner, RunnerEnv};

/// What the process of a case does.
const PART: &str = "ATLAS_TEST_PART";
/// The folder of the case.
const PLACE: &str = "ATLAS_TEST_PLACE";

/// This test program as a process that runs only the ignored test `test`, doing `part` in `place`.
pub(crate) fn process(test: &str, part: &str, place: &Path) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([test, "--exact", "--ignored", "--nocapture"])
        .env(PART, part)
        .env(PLACE, place)
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    command
}

/// What this process is to do and where; none when the ignored test was started by hand.
pub(crate) fn asked() -> Option<(String, PathBuf)> {
    Some((std::env::var(PART).ok()?, std::env::var_os(PLACE)?.into()))
}

/// A thread of the game that panics with `words`; the thread that waits for it goes on.
fn lost_thread(words: &'static str) {
    let thread = std::thread::Builder::new().name("loader".to_owned());
    let thread = thread.spawn(move || panic!("{words}")).unwrap();
    assert!(thread.join().is_err());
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

/// A system that does `work` in the first tick, and ends the run when it panics.
fn first_tick(p: &mut Project, work: fn()) {
    let mut first = true;
    p.add(
        System::new("breaks", move |_| {
            if std::mem::take(&mut first) {
                work();
            }
            Ok(())
        })
        .policy(FailurePolicy::FailFast),
    );
}

/// The process of a case.
#[test]
#[ignore = "the process of another test"]
fn hooked() {
    let Some((part, place)) = asked() else { return };
    let mut env = RunnerEnv {
        exe: place.join("keeper.exe"),
        user_base: Ok(place.join("user")),
    };
    let fake = FakeDialogs::new();
    fake.answer(Some(Vec::new()));
    fake.answer(Some(Vec::new()));
    let mut dialogs = Dialogs::new(fake.clone());
    let setup = |p: &mut Project| match part.as_str() {
        "worker" | "denied" => first_tick(p, || lost_thread("torn page")),
        "ends" => first_tick(p, || panic!("the last page")),
        "many" => first_tick(p, || {
            for _ in 0..9 {
                lost_thread("torn page");
            }
            panic!("the last page");
        }),
        "load" | "library" => panic!("no first page"),
        _ => {}
    };
    if part == "denied" {
        std::fs::write(place.join("user"), "a file").unwrap();
    }
    let mut text = String::new();
    let code = if part == "library" {
        let mine = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&mine);
        std::panic::set_hook(Box::new(move |_| seen.store(true, Ordering::Relaxed)));
        env.user_base = Ok(place.join("user"));
        let args = ["--headless".to_owned()];
        let code = run_runner(&args, &env, &mut dialogs, setup, &mut |_| {});
        assert!(mine.load(Ordering::Relaxed), "the hook of the host is kept");
        code
    } else {
        play_process(&[], &env, &mut dialogs, setup, no_window, &mut |_| {})
    };
    for request in fake.requests() {
        let DialogKind::Message { text: said } = request.kind else {
            panic!("{:?}", request.kind);
        };
        text.push_str(&said);
        text.push_str("\n====\n");
    }
    std::fs::write(place.join("seen.txt"), format!("{code}\n{text}")).unwrap();
}

/// What the process of a case left.
struct Seen {
    folder: Folder,
    code: u8,
    messages: Vec<String>,
    /// What it said on standard error.
    errors: String,
}

impl Seen {
    fn of(part: &str) -> Self {
        // A folder a person may well have: a space and an accent.
        let folder = Folder::new(&format!("hook á {part}")); // lang-ignore
        let builder = Folder::project(&format!("hook-{part}"), TWO);
        let pack = pack_with(builder.path(), manifest(&[]));
        std::fs::write(folder.path().join("keeper.atlaspack"), pack).unwrap();
        let ended = process("panic_hook_tests::hooked", part, folder.path())
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&ended.stderr).into_owned();
        assert!(ended.status.success(), "{part}: {errors}");
        let text = std::fs::read_to_string(folder.path().join("seen.txt")).unwrap();
        let (code, messages) = text.split_once('\n').unwrap();
        Self {
            code: code.parse().unwrap(),
            messages: messages
                .split_terminator("\n====\n")
                .map(str::to_owned)
                .collect(),
            errors,
            folder,
        }
    }

    /// The text of every report, oldest first.
    fn reports(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.folder.path().join("user/keeper/reports")) else {
            return Vec::new();
        };
        let mut folders: Vec<PathBuf> = entries.map(|e| e.unwrap().path()).collect();
        folders.sort();
        folders
            .iter()
            .map(|f| std::fs::read_to_string(f.join("report.txt")).unwrap())
            .collect()
    }

    /// The one message.
    #[track_caller]
    fn message(&self) -> &str {
        let [message] = self.messages.as_slice() else {
            panic!("one message: {:?}", self.messages);
        };
        message
    }
}

#[test]
#[cfg_attr(
    not(feature = "window"),
    ignore = "a runner without a window plays only headless"
)]
fn a_panic_on_a_worker_thread_writes_a_report() {
    let seen = Seen::of("worker");
    // The game went on: it ended well, and the person learns that a part of it did not.
    assert_eq!(seen.code, 0);
    let reports = seen.reports();
    let [report] = reports.as_slice() else {
        panic!("one report: {reports:?}");
    };
    assert!(
        report.contains("kind: panic\nreason: torn page\n"),
        "{report}"
    );
    let place = "place: thread `loader` at ";
    assert!(report.contains(place), "{report}");
    assert!(report.contains("panic_hook_tests.rs:"), "{report}");
    // The hook there was still says it on the console.
    assert!(seen.errors.contains("torn page"), "{}", seen.errors);
    let message = seen.message();
    let sentence = "A part of the game stopped working. A report was saved.\n\nReport: ";
    assert!(message.starts_with(sentence), "{message}");
    assert!(message.contains("reports"), "{message}");
}

#[test]
#[cfg_attr(
    not(feature = "window"),
    ignore = "a runner without a window plays only headless"
)]
fn a_panic_that_ends_the_game_is_a_report_and_one_message() {
    let seen = Seen::of("ends");
    assert_eq!(seen.code, 1);
    let reports = seen.reports();
    assert!(
        reports[0].contains("reason: the last page\n"),
        "{reports:?}"
    );
    let message = seen.message();
    let sentence = "The game stopped working. A report was saved.\n\nCode: ATL-";
    assert!(message.starts_with(sentence), "{message}");
    assert!(message.contains("\nReport: "), "{message}");
}

#[test]
#[cfg_attr(
    not(feature = "window"),
    ignore = "a runner without a window plays only headless"
)]
fn a_panic_while_loading_is_a_report_under_the_name_of_the_pack() {
    let seen = Seen::of("load");
    assert_eq!(seen.code, 2);
    assert!(seen.reports()[0].contains("reason: no first page\n"));
    let sentence = "The game stopped working. A report was saved.\n\nCode: ATL-CORE-0007";
    assert!(seen.message().starts_with(sentence), "{}", seen.message());
}

#[test]
#[cfg_attr(
    not(feature = "window"),
    ignore = "a runner without a window plays only headless"
)]
fn many_panics_write_a_few_reports_and_one_message() {
    let seen = Seen::of("many");
    let reports = seen.reports();
    let torn = reports.iter().filter(|r| r.contains("torn page")).count();
    assert_eq!(torn, 3, "{reports:?}");
    // What ended the run has a report of its own whatever came before.
    assert!(
        reports.last().unwrap().contains("the last page"),
        "{reports:?}"
    );
    assert_eq!(seen.messages.len(), 1);
}

#[test]
#[cfg_attr(
    not(feature = "window"),
    ignore = "a runner without a window plays only headless"
)]
fn a_panic_without_a_folder_to_write_still_shows_the_message() {
    let seen = Seen::of("denied");
    assert!(
        seen.message()
            .starts_with("A part of the game stopped working."),
        "{}",
        seen.message()
    );
    assert!(!seen.message().contains("report"), "{}", seen.message());
}

#[test]
#[cfg_attr(
    not(feature = "window"),
    ignore = "a runner without a window plays only headless"
)]
fn a_run_without_a_panic_leaves_nothing() {
    let seen = Seen::of("well");
    assert_eq!((seen.code, seen.messages.len()), (0, 0));
    assert!(seen.reports().is_empty());
}

#[test]
fn the_hook_is_installed_by_runner_main_only() {
    let seen = Seen::of("library");
    assert_eq!(seen.code, 2);
    assert!(seen.reports().is_empty(), "a library writes no report");
}

#[test]
fn a_panic_reported_by_the_hook_is_not_reported_twice() {
    let folder = Folder::new("twice");
    let tail = Arc::new(atlas_core::LogTail::new(4));
    let reports = Arc::new(crate::report::Reports::new(folder.path(), 20, tail));
    let panics = crate::report::PanicReports::default();
    panics.write_to(Arc::clone(&reports));
    let (result, written) = crate::report::guarded(&reports, Some(&panics), || -> Result<()> {
        panics.note("torn page", "thread `main` at page.rs:1");
        std::panic::resume_unwind(Box::new("torn page"));
    });
    assert!(matches!(result, Err(AtlasError::Internal(_))));
    assert_eq!(written, panics.folder());
    let left = std::fs::read_dir(written.unwrap().parent().unwrap()).unwrap();
    assert_eq!(left.count(), 1);
}
