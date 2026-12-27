//! The play controller over a fake run process, and one real run of the `atlas` binary
//! (ignored by default: it needs the binary built).

use std::path::{Path, PathBuf};
use std::time::Duration;

use atlas_core::Result;

use super::fakes::HANG;
pub(crate) use super::fakes::{fake, FakeLauncher, Shared};
use super::process::{accept, Answer};
use super::view::ViewAddress;
use super::{
    copy_project, CopyProgress, CopySource, Exit, Launcher, Play, PlayEvent, PlayMode, PlayOutput,
    PlayState, Prepared, GRACE,
};
use crate::task::Cancel;

#[test]
fn play_separate_window_passes_window_and_control() {
    let folder = Path::new("copy");
    let words = |mode| -> Vec<String> {
        super::run_args(folder, mode)
            .iter()
            .map(|w| w.to_string_lossy().into_owned())
            .collect()
    };
    assert_eq!(
        words(PlayMode::Window),
        ["run", "copy", "--window", "--control"]
    );
    assert_eq!(words(PlayMode::Headless), ["run", "copy", "--control"]);
    assert_eq!(words(PlayMode::Game), ["run", "copy", "--control"]);
    let view: Vec<String> = super::view_args(&ViewAddress::new("127.0.0.1:4000", "ab".repeat(16)))
        .iter()
        .map(|w| w.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        view,
        ["--view", "127.0.0.1:4000", "--view-token", &"ab".repeat(16)]
    );
    // The Game panel is the default (studio-ux-v2 PT-3), and Play hands the chosen mode to the
    // launcher.
    let (mut play, f) = fake();
    assert_eq!(play.mode(), PlayMode::Game);
    play.set_mode(PlayMode::Window);
    play.request(PlayEvent::Play, &mut copy);
    play.set_mode(PlayMode::Headless);
    f.borrow_mut().exit = Some(Exit::Code(0));
    play.tick(FRAME);
    assert_eq!(play.state(), PlayState::Stopped);
    play.request(PlayEvent::Play, &mut copy);
    assert_eq!(f.borrow().modes, [PlayMode::Window, PlayMode::Headless]);
}

#[test]
fn play_mode_is_saved_per_project() {
    let base = std::env::temp_dir().join(format!("atlas-studio-play-mode-{}", std::process::id()));
    let (a, b) = (base.join("a"), base.join("b"));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    assert_eq!(super::load_mode(&a), PlayMode::Game, "nothing saved");
    super::save_mode(&a, PlayMode::Headless).unwrap();
    assert_eq!(super::load_mode(&a), PlayMode::Headless);
    assert_eq!(super::load_mode(&b), PlayMode::Game, "another project");
    super::save_mode(&a, PlayMode::Window).unwrap();
    assert_eq!(super::load_mode(&a), PlayMode::Window);
    // Maximise on play is saved beside the mode, and each keeps the other.
    assert!(!super::load_maximise(&a));
    super::save_maximise(&a, true).unwrap();
    assert!(super::load_maximise(&a) && !super::load_maximise(&b));
    assert_eq!(super::load_mode(&a), PlayMode::Window);
    super::save_mode(&a, PlayMode::Game).unwrap();
    assert!(super::load_maximise(&a));
    assert_eq!(super::load_mode(&a), PlayMode::Game);
    super::save_mode(&a, PlayMode::Window).unwrap();
    // A damaged file or another version is the default, never an error.
    let file = a.join(super::MODE_FILE);
    for text in [
        "atlas-play 2\nmode headless\n",
        "atlas-play 1\nmode fullscreen\n",
        "",
    ] {
        std::fs::write(&file, text).unwrap();
        assert_eq!(super::load_mode(&a), PlayMode::Game, "{text:?}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the shape of the prepare callback"
)]
fn copy() -> Result<Prepared> {
    Ok(PathBuf::from("copy").into())
}

const FRAME: Duration = Duration::from_millis(16);

fn codes(out: &[PlayOutput]) -> Vec<String> {
    out.iter()
        .filter_map(|o| match o {
            PlayOutput::Problem(e) => Some(e.code().to_string()),
            PlayOutput::Line(_) | PlayOutput::Progress(_) | PlayOutput::PausedOnError(_) => None,
        })
        .collect()
}

fn started(play: &mut Play, f: &Shared) {
    assert!(play.request(PlayEvent::Play, &mut copy).is_empty());
    assert_eq!(play.state(), PlayState::Starting);
    f.borrow_mut()
        .pending
        .push("atlas run: started p scene scenes/main.atl entities 2".into());
    let out = play.tick(FRAME);
    assert!(matches!(&out[0], PlayOutput::Line(l) if l.starts_with("atlas run: started")));
    assert_eq!(play.state(), PlayState::Running);
}

#[test]
fn play_launches_on_the_copy_and_the_first_line_means_running() {
    let (mut play, f) = fake();
    started(&mut play, &f);
    assert_eq!(f.borrow().launched, [PathBuf::from("copy")]);
    assert_eq!(f.borrow().alive, 1);
    assert!(play.request(PlayEvent::Play, &mut copy).is_empty());
    assert_eq!(
        f.borrow().launched.len(),
        1,
        "Play while running starts nothing"
    );
}

#[test]
fn pause_step_and_resume_send_their_lines() {
    let (mut play, f) = fake();
    started(&mut play, &f);
    play.request(PlayEvent::Step, &mut copy);
    assert!(
        f.borrow().sent.is_empty(),
        "Step while running does nothing"
    );
    play.request(PlayEvent::Pause, &mut copy);
    assert_eq!(play.state(), PlayState::Paused);
    play.request(PlayEvent::Step, &mut copy);
    play.request(PlayEvent::Step, &mut copy);
    play.request(PlayEvent::Play, &mut copy);
    assert_eq!(play.state(), PlayState::Running);
    assert_eq!(f.borrow().sent, ["pause", "step", "step", "resume"]);
}

#[test]
fn stop_closes_the_input_and_a_clean_exit_is_stopped_without_a_problem() {
    let (mut play, f) = fake();
    started(&mut play, &f);
    play.request(PlayEvent::Stop, &mut copy);
    assert_eq!(play.state(), PlayState::Stopping);
    assert!(f.borrow().closed);
    f.borrow_mut().exit = Some(Exit::Code(0));
    let out = play.tick(FRAME);
    assert!(codes(&out).is_empty());
    assert_eq!(play.state(), PlayState::Stopped);
    assert_eq!(f.borrow().alive, 0);
    assert!(!f.borrow().killed);
}

#[test]
fn a_stop_during_the_start_stops_it() {
    let (mut play, f) = fake();
    play.request(PlayEvent::Play, &mut copy);
    assert_eq!(play.state(), PlayState::Starting);
    play.request(PlayEvent::Stop, &mut copy);
    assert_eq!(play.state(), PlayState::Stopping);
    assert!(f.borrow().closed);
    // A started line that arrives late does not make it run again.
    f.borrow_mut().pending.push("atlas run: started p".into());
    play.tick(FRAME);
    assert_eq!(play.state(), PlayState::Stopping);
}

#[test]
fn a_crash_is_a_coded_error_with_the_exit_code_and_the_last_line() {
    let (mut play, f) = fake();
    started(&mut play, &f);
    f.borrow_mut().pending.push("error: something broke".into());
    f.borrow_mut().exit = Some(Exit::Code(3));
    let out = play.tick(FRAME);
    assert_eq!(play.state(), PlayState::Crashed);
    let problem = out
        .iter()
        .find_map(|o| match o {
            PlayOutput::Problem(e) => Some(e.to_string()),
            PlayOutput::Line(_) | PlayOutput::Progress(_) | PlayOutput::PausedOnError(_) => None,
        })
        .unwrap();
    assert!(problem.starts_with("ATL-RUN-0002"), "{problem}");
    assert!(problem.contains("exit code 3"), "{problem}");
    assert!(problem.contains("error: something broke"), "{problem}");
    // Play again after a crash launches a new run.
    play.request(PlayEvent::Play, &mut copy);
    assert_eq!(play.state(), PlayState::Starting);
    assert_eq!(f.borrow().launched.len(), 2);
}

#[test]
fn a_run_that_ignores_stop_is_killed_exactly_at_the_end_of_the_grace() {
    let (mut play, f) = fake();
    started(&mut play, &f);
    play.request(PlayEvent::Stop, &mut copy);
    // The frame that asks; the grace starts with the next one.
    play.tick(Duration::ZERO);
    let almost = GRACE.saturating_sub(Duration::from_millis(1));
    assert!(play.tick(almost).is_empty());
    assert!(!f.borrow().killed, "not before the grace ends");
    let out = play.tick(Duration::from_millis(1));
    assert!(f.borrow().killed, "at the grace");
    assert_eq!(codes(&out), ["ATL-RUN-0003"]);
    assert_eq!(play.state(), PlayState::Stopping);
    let out = play.tick(FRAME);
    assert!(
        codes(&out).is_empty(),
        "reported once, and a kill after Stop is no crash"
    );
    assert_eq!(play.state(), PlayState::Stopped);
    assert_eq!(f.borrow().alive, 0);
}

#[test]
fn a_run_that_answered_the_stop_is_not_killed_while_its_process_ends() {
    let (mut play, f) = fake();
    started(&mut play, &f);
    play.request(PlayEvent::Stop, &mut copy);
    f.borrow_mut()
        .pending
        .push("atlas run: stopped at tick 9".into());
    // The process takes longer than the grace to end: a busy machine tears it down slowly
    // (measured 0.26 to 0.78 s for a test binary on a quiet one, 2026-12-07).
    let out = play.tick(GRACE * 2);
    assert!(codes(&out).is_empty(), "it answered: {:?}", codes(&out));
    assert!(!f.borrow().killed);
    assert_eq!(play.state(), PlayState::Stopping);
    f.borrow_mut().exit = Some(Exit::Code(0));
    let out = play.tick(FRAME);
    assert!(codes(&out).is_empty(), "{:?}", codes(&out));
    assert_eq!(play.state(), PlayState::Stopped);
}

#[test]
fn a_run_that_answered_but_never_ends_is_killed_at_the_end_of_its_ending() {
    let (mut play, f) = fake();
    started(&mut play, &f);
    play.request(PlayEvent::Stop, &mut copy);
    play.tick(GRACE / 2);
    f.borrow_mut()
        .pending
        .push("atlas run: stopped at tick 9".into());
    // The ending counts from the frame after the one that brings the answer.
    play.tick(FRAME);
    play.tick(super::ENDING.saturating_sub(Duration::from_millis(1)));
    assert!(!f.borrow().killed, "not before the ending is over");
    let out = play.tick(Duration::from_millis(1));
    assert!(f.borrow().killed, "at the end of the ending");
    assert_eq!(codes(&out), ["ATL-RUN-0003"]);
    let PlayOutput::Problem(problem) = &out[0] else {
        panic!("{out:?}")
    };
    let ms = super::ENDING.as_millis().to_string();
    assert!(problem.to_string().contains(&ms), "{problem}");
    play.tick(FRAME);
    assert_eq!(play.state(), PlayState::Stopped);
}

/// The frame that takes the press on Stop has the time since the frame before it: after a stall
/// (a loaded machine) that is longer than the grace, and none of it was the run's.
#[test]
fn a_stall_before_the_stop_is_no_part_of_the_grace() {
    let (mut play, f) = fake();
    started(&mut play, &f);
    play.request(PlayEvent::Stop, &mut copy);
    let out = play.tick(GRACE * 3);
    assert!(!f.borrow().killed, "it was asked in this frame");
    assert_eq!(codes(&out), Vec::<String>::new());
    play.tick(GRACE.saturating_sub(Duration::from_millis(1)));
    assert!(!f.borrow().killed, "the whole grace is the run's");
    play.tick(Duration::from_millis(1));
    assert!(f.borrow().killed);
}

#[test]
fn a_run_that_answered_is_not_killed_under_load() {
    let (mut play, f) = fake();
    started(&mut play, &f);
    play.request(PlayEvent::Stop, &mut copy);
    play.tick(FRAME);
    f.borrow_mut()
        .pending
        .push("atlas run: stopped at tick 9".into());
    // The frame that reads the answer comes late: its time passed before the answer was seen.
    let out = play.tick(super::ENDING * 3);
    assert!(!f.borrow().killed, "it answered: {:?}", codes(&out));
    assert_eq!(play.state(), PlayState::Stopping);
    f.borrow_mut().exit = Some(Exit::Code(0));
    play.tick(FRAME);
    assert_eq!(play.state(), PlayState::Stopped);
}

#[test]
fn a_stopped_line_before_a_stop_is_no_answer() {
    let (mut play, f) = fake();
    started(&mut play, &f);
    f.borrow_mut()
        .pending
        .push("atlas run: stopped at tick 9".into());
    play.tick(FRAME);
    play.request(PlayEvent::Stop, &mut copy);
    play.tick(Duration::ZERO);
    play.tick(GRACE);
    assert!(f.borrow().killed, "the grace still holds");
}

#[test]
fn a_launch_that_fails_is_a_crash_with_its_own_code() {
    let mut play = Play::new(GRACE);
    let out = play.request(PlayEvent::Play, &mut copy);
    assert_eq!(play.state(), PlayState::Crashed);
    assert_eq!(codes(&out), ["ATL-RUN-0001"]);
    let (mut play, f) = fake();
    f.borrow_mut().fail = true;
    let out = play.request(PlayEvent::Play, &mut copy);
    assert_eq!(codes(&out), ["ATL-RUN-0001"]);
    let mut bad = || -> Result<Prepared> {
        Err(atlas_core::err!(
            atlas_cli::errors::RUN_START,
            reason = "no copy"
        ))
    };
    let (mut play, _f) = fake();
    let out = play.request(PlayEvent::Play, &mut bad);
    assert_eq!(codes(&out), ["ATL-RUN-0001"]);
    assert_eq!(play.state(), PlayState::Crashed);
}

/// A controller whose runner answers `answer` from the start.
fn refused(answer: Answer) -> (Play, Shared, Vec<PlayOutput>) {
    let shared = Shared::default();
    shared.borrow_mut().answer = Some(answer);
    let mut play = Play::new(GRACE);
    play.set_launcher(Box::new(FakeLauncher(shared.clone())));
    let out = play.tick(FRAME);
    (play, shared, out)
}

#[test]
fn play_disabled_when_runner_protocol_older() {
    let old = format!("atlas 0.0.1 run-protocol {}", atlas_cli::RUN_PROTOCOL - 1);
    for answer in [
        Answer::Line(old),
        Answer::Line(String::new()),
        Answer::Failed("permission denied".into()),
        Answer::Missing,
    ] {
        let (mut play, f, out) = refused(answer.clone());
        assert_eq!(
            codes(&out),
            ["ATL-RUN-0005"],
            "{answer:?}: said once, at start"
        );
        assert_eq!(play.state().key(), "unavailable", "{answer:?}");
        assert!(play.request(PlayEvent::Play, &mut copy).is_empty());
        assert!(f.borrow().launched.is_empty(), "{answer:?}: nothing runs");
        assert!(
            codes(&play.tick(FRAME)).is_empty(),
            "not repeated every frame"
        );
        let asked = f.borrow().checks;
        let again = play.tick(super::RECHECK);
        assert!(codes(&again).is_empty(), "nor when asked again");
        assert_eq!(f.borrow().checks, asked + 1, "asked again after RECHECK");
        assert_eq!(play.state().key(), "unavailable");
    }
    let line = format!("atlas 9.9.9 run-protocol {}", atlas_cli::RUN_PROTOCOL);
    assert_eq!(
        accept(Path::new("atlas"), &Answer::Line(line)).unwrap(),
        atlas_cli::RUN_PROTOCOL
    );
    let e = accept(
        Path::new("old/atlas"),
        &Answer::Line("atlas 0.1.0 run-protocol 0".into()),
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("old/atlas") && e.contains("run protocol 0"),
        "{e}"
    );
}

#[test]
fn play_checks_runner_before_each_press() {
    let (mut play, f) = fake();
    let at_start = f.borrow().checks;
    assert_eq!(at_start, 1, "asked once when it is set");
    started(&mut play, &f);
    assert_eq!(f.borrow().checks, 2, "asked before the press");
    f.borrow_mut().stops_on_close = true;
    play.request(PlayEvent::Stop, &mut copy);
    play.tick(FRAME);
    assert_eq!(play.state(), PlayState::Stopped);
    // The runner was replaced by an older build while the Studio was open.
    f.borrow_mut().answer = Some(Answer::Line("atlas 0.0.1".into()));
    let out = play.request(PlayEvent::Play, &mut copy);
    assert_eq!(f.borrow().checks, 3);
    assert_eq!(codes(&out), ["ATL-RUN-0005"]);
    assert_eq!(play.state().key(), "unavailable");
    assert_eq!(f.borrow().launched.len(), 1, "the second press ran nothing");
    // Still old when asked again: nothing new is said.
    assert!(codes(&play.tick(super::RECHECK)).is_empty());
    // Rebuilt: the runner is asked again and Play comes back.
    f.borrow_mut().answer = None;
    play.tick(super::RECHECK);
    assert_eq!(play.state(), PlayState::Stopped);
    started(&mut play, &f);
    assert_eq!(f.borrow().launched.len(), 2);
    // A later crash reports its own exit, not an old refusal.
    f.borrow_mut().exit = Some(Exit::Code(3));
    assert_eq!(codes(&play.tick(FRAME)), ["ATL-RUN-0002"]);
}

#[test]
fn a_missing_runner_file_is_named_and_a_real_probe_never_waits_for_it() {
    let exe = std::env::temp_dir()
        .join(format!("atlas-studio-no-runner-{}", std::process::id()))
        .join("atlas.exe");
    let answer = super::process::probe(&exe, super::process::PROBE_TIMEOUT, &Cancel::default());
    assert_eq!(answer, Answer::Missing);
    let mut play = Play::new(GRACE);
    play.set_launcher(Box::new(super::ProcessLauncher::new(exe.clone())));
    let out = play.tick(FRAME);
    let text = out
        .iter()
        .find_map(|o| match o {
            PlayOutput::Problem(e) => Some(e.to_string()),
            PlayOutput::Line(_) | PlayOutput::Progress(_) | PlayOutput::PausedOnError(_) => None,
        })
        .unwrap_or_default();
    assert!(text.starts_with("ATL-RUN-0005"), "{text}");
    assert!(text.contains("does not exist"), "{text}");
}

/// A program that starts, says nothing and does not end.
fn hanging() -> std::process::Command {
    let mut command = if cfg!(windows) {
        std::process::Command::new("waitfor")
    } else {
        std::process::Command::new("sleep")
    };
    if cfg!(windows) {
        let signal = format!("AtlasHangingRunner{}", std::process::id());
        command.args(["/t", "600", &signal]);
    } else {
        command.arg("600");
    }
    command
}

#[test]
fn a_hanging_runner_is_ended() {
    use super::process::first_line;
    // The question returns only once the process is gone.
    let bound = Duration::from_millis(200);
    let answer = first_line(&mut hanging(), bound, &Cancel::default());
    assert_eq!(answer, Answer::Silent);
    // Stop, or the end of the Studio, does not wait for the bound.
    let cancel = Cancel::default();
    cancel.cancel();
    let from = std::time::Instant::now();
    assert_eq!(first_line(&mut hanging(), HANG, &cancel), Answer::Silent);
    assert!(from.elapsed() < HANG);
}

/// A probe that notes each question in a file beside the runner and answers by the runner's
/// first byte: `n` is a current runner, anything else an old one.
fn counting_probe(exe: &Path, _timeout: Duration, _cancel: &Cancel) -> Answer {
    let log = exe.with_extension("asked");
    let mut asked = std::fs::read(&log).unwrap_or_default();
    asked.push(b'.');
    std::fs::write(&log, asked).unwrap();
    match std::fs::read(exe).unwrap_or_default().first() {
        Some(b'n') => Answer::Line(format!(
            "atlas 9.9.9 run-protocol {}",
            atlas_cli::RUN_PROTOCOL
        )),
        _ => Answer::Line("atlas 0.1.0 run-protocol 0".into()),
    }
}

#[test]
fn play_asks_the_runner_its_version_only_when_its_file_changed() {
    // `atlas --version` is a process started and waited for on the interface's thread (170 to
    // 370 ms measured on Play): an unchanged runner that already answered is not asked again.
    let dir = std::env::temp_dir().join(format!("atlas-studio-probe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("atlas.exe");
    let asked = || std::fs::read(exe.with_extension("asked")).map_or(0, |a| a.len());
    std::fs::write(&exe, b"new").unwrap();
    let mut launcher = super::ProcessLauncher::with_probe(exe.clone(), counting_probe);
    let ask = Cancel::default();
    launcher.check(&ask).unwrap();
    launcher.check(&ask).unwrap();
    launcher.check(&ask).unwrap();
    assert_eq!(asked(), 1, "an unchanged runner is asked once");
    // Replaced by an older build (another length): asked again, and refused.
    std::fs::write(&exe, b"old build").unwrap();
    assert!(launcher.check(&ask).is_err());
    assert_eq!(asked(), 2);
    // A refusal is never kept: the next Play asks again.
    assert!(launcher.check(&ask).is_err());
    assert_eq!(asked(), 3);
    // Rebuilt: asked, accepted, then left alone.
    std::fs::write(&exe, b"new build again").unwrap();
    launcher.check(&ask).unwrap();
    launcher.check(&ask).unwrap();
    assert_eq!(asked(), 4);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Own xorshift generator (no dependency).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn random_controls_and_process_events_never_reach_an_illegal_state() {
    for seed in 1..=16_u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let (mut play, f) = fake();
        for step in 0..400 {
            let before = play.state();
            match rng.next() % 9 {
                0 => drop(play.request(PlayEvent::Play, &mut copy)),
                1 => drop(play.request(PlayEvent::Pause, &mut copy)),
                2 => drop(play.request(PlayEvent::Step, &mut copy)),
                3 => drop(play.request(PlayEvent::Stop, &mut copy)),
                4 => f.borrow_mut().pending.push("atlas run: started x".into()),
                5 => {
                    let code = i32::try_from(rng.next() % 3).unwrap();
                    if f.borrow().alive > 0 {
                        f.borrow_mut().exit = Some(Exit::Code(code));
                    }
                }
                6 => f.borrow_mut().fail = rng.next().is_multiple_of(4),
                7 => drop(play.tick(Duration::from_millis(rng.next() % 900))),
                _ => drop(play.tick(FRAME)),
            }
            let f = f.borrow();
            let state = play.state();
            assert_eq!(
                f.alive,
                usize::from(state.is_live()),
                "seed {seed} step {step}: {state:?} and {} processes",
                f.alive
            );
            if state == PlayState::Running || state == PlayState::Paused {
                assert!(
                    before != PlayState::Stopped && before != PlayState::Crashed,
                    "seed {seed} step {step}: {before:?} -> {state:?} skipped the start"
                );
            }
        }
    }
}

/// The copy of the project at `root` with `documents` over it.
pub(crate) fn copy_of(root: &Path, documents: &[(&str, &str)]) -> PathBuf {
    let text = |(p, t): &(&str, &str)| ((*p).to_owned(), (*t).to_owned());
    let source = CopySource {
        root: root.to_path_buf(),
        documents: documents.iter().map(text).collect(),
    };
    let made = copy_project(&source, &CopyProgress::default()).unwrap();
    made.expect("nothing cancels it")
}

#[test]
fn the_copy_holds_the_manifest_and_the_scene_as_given() {
    let dir = std::env::temp_dir().join(format!("atlas-studio-copy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let documents = [
        ("project.atl", "manifest text"),
        ("scenes/main.atl", "scene text"),
    ];
    let out = copy_of(&dir, &documents);
    assert_eq!(out, dir.join(".atlas/play"));
    assert_eq!(
        std::fs::read_to_string(out.join("project.atl")).unwrap(),
        "manifest text"
    );
    assert_eq!(
        std::fs::read_to_string(out.join("scenes/main.atl")).unwrap(),
        "scene text"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A real run of the `atlas` binary of this target folder (`cargo build -p atlas-cli` first):
/// play, pause, step, resume and stop a project in a child process, headless, launched at
/// the press and on a thread of its own.
#[test]
#[ignore = "needs the atlas binary built in the same target folder"]
fn a_real_run_plays_pauses_and_stops_in_a_child_process() {
    let exe = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join(format!("atlas{}", std::env::consts::EXE_SUFFIX));
    let dir = std::env::temp_dir().join(format!("atlas-studio-real-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    atlas_project::create_project(&dir).unwrap();
    for background in [false, true] {
        real_run(&exe, &dir, background);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn real_run(exe: &Path, dir: &Path, background: bool) {
    let mut play = Play::new(GRACE);
    play.set_launcher(Box::new(super::ProcessLauncher::new(exe.to_path_buf())));
    play.set_background(background);
    play.set_mode(PlayMode::Headless);
    let mut prepare = || Ok(dir.to_path_buf().into());
    play.request(PlayEvent::Play, &mut prepare);
    let mut lines = Vec::new();
    let wait = |play: &mut Play, want: PlayState, lines: &mut Vec<String>| {
        for _ in 0..500 {
            for o in play.tick(FRAME) {
                if let PlayOutput::Line(l) = o {
                    lines.push(l);
                }
            }
            if play.state() == want {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("never reached {want:?}: {lines:?}");
    };
    wait(&mut play, PlayState::Running, &mut lines);
    play.request(PlayEvent::Pause, &mut prepare);
    play.request(PlayEvent::Step, &mut prepare);
    play.request(PlayEvent::Play, &mut prepare);
    play.request(PlayEvent::Stop, &mut prepare);
    wait(&mut play, PlayState::Stopped, &mut lines);
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("atlas run: paused at tick")),
        "{lines:?}"
    );
    let last = lines.last().unwrap();
    assert!(
        last.contains(" ticks, ") && last.contains(" entities, result "),
        "{lines:?}"
    );
}
