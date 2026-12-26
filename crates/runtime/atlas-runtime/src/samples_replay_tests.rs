//! The scripts of a real project on the runner every language shares (SRT-3): the mannequin of
//! `samples/third-person`, whose scripts turn the camera, walk, jump and feed its animation
//! graph, takes at each of 520 ticks the pose of the sample's own golden replay `animate`, at
//! one and at four threads.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::collections::BTreeMap;
use std::path::Path;

use atlas_input::{ActionSample, TickInput};

use crate::project::{run_project, InputFeed};
use crate::run_state_tests::{entity, Folder};
use crate::Animator;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if !from.is_dir() {
            std::fs::copy(from, to).unwrap();
        } else if entry.file_name() != ".atlas" {
            copy(&from, &to);
        }
    }
}

/// The input of the scenario `animate` (`tests/animate.scenario.atl` of the sample).
fn input(tick: u64) -> TickInput {
    let mut input = TickInput::new(tick);
    let mut press = |name: &str, value: f64, pressed: bool, released: bool| {
        let down = value != 0.0;
        let sample = ActionSample {
            value,
            down,
            pressed,
            released,
        };
        input.actions.insert(name.to_owned(), sample);
    };
    let walk = match tick {
        180..240 => 0.5,
        240..380 => 1.0,
        _ => 0.0,
    };
    match tick {
        60..180 => press("look_x", 1.0, tick == 60, false),
        180 => press("look_x", 0.0, false, true),
        300 | 420 => press("jump", 1.0, true, false),
        301 | 421 => press("jump", 0.0, false, true),
        _ => {}
    }
    if walk > 0.0 {
        press("move_y", walk, tick == 180, false);
        input.vectors.insert("move".to_owned(), [0.0, walk]);
    } else if tick == 380 {
        press("move_y", 0.0, false, true);
    }
    input
}

#[test]
fn samples_replay_the_same_on_the_shared_runner() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples/third-person");
    let text = std::fs::read_to_string(sample.join("tests/replays/animate.atl")).unwrap();
    let value = |line: &str| {
        let value = line.trim().strip_prefix("value: ")?.trim_end_matches(',');
        value.parse::<u64>().ok()
    };
    let golden: Vec<u64> = text.lines().filter_map(value).collect();
    assert_eq!(golden.len(), 520, "one pose for each tick");
    let folder = Folder::new("", &[]);
    copy(&sample, folder.path());
    for threads in [1, 4] {
        let mut run = run_project(folder.path(), |project| {
            project.threads(threads);
        })
        .unwrap();
        let ticks: BTreeMap<u64, TickInput> = (0..520).map(|tick| (tick, input(tick))).collect();
        run.input = InputFeed::Replay(ticks);
        let mannequin = entity(&run, "ent_mannequin1");
        for (tick, pose) in golden.iter().enumerate() {
            run.step().unwrap();
            let world = &run.host().sim().world;
            let now = world.get::<Animator>(mannequin).unwrap().pose_hash;
            assert_eq!(now, *pose, "{threads} threads, tick {}", tick + 1);
        }
    }
}

/// `scripts/platform.as` of the sample in the other language of the engine.
const PLATFORM: &str = "\
#! atlas script 1
## The moving platform: from z = 6 to z = 2 in four seconds and back, for ever.

const FROM_Z = 6.0
const TO_Z = 2.0
const SECONDS = 4.0

## How far along the way: 0 at FROM_Z and 1 at TO_Z.
shared var along = 0.0
shared var way = 1.0

system move_platform(var place: LocalTransform, with CollisionLayers):
    along += way * dt / SECONDS
    if along >= 1.0:
        along = 2.0 - along
        way = -1.0
    if along <= 0.0:
        along = -along
        way = 1.0
    place.translation.z = FROM_Z + (TO_Z - FROM_Z) * along
";

#[test]
fn an_ats_system_moves_like_the_as_one() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples/third-person");
    let hashes_of = |ats: bool, threads: usize| {
        let folder = Folder::new("", &[]);
        copy(&sample, folder.path());
        if ats {
            std::fs::remove_file(folder.path().join("scripts/platform.as")).unwrap();
            std::fs::write(folder.path().join("scripts/platform.ats"), PLATFORM).unwrap();
        }
        let mut run = run_project(folder.path(), |project| {
            project.threads(threads);
        })
        .unwrap();
        run.input = InputFeed::Replay((0..520).map(|tick| (tick, input(tick))).collect());
        // The hash a replay is checked with. The one of a save also has the name of the script.
        let mut world = || {
            run.step().unwrap();
            run.world_hash().unwrap()
        };
        (0..520).map(|_| world()).collect::<Vec<u64>>()
    };
    let golden = hashes_of(false, 1);
    // The platform does move: a world without its script is another one.
    assert_ne!(golden[0], golden[519]);
    for threads in [1, 2, 4, 8] {
        assert!(hashes_of(true, threads) == golden, "{threads} threads");
    }
}
