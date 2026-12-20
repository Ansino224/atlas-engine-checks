//! An exported game draws its models (EXP-C1) and plays its animations (EXP-C2): the pack of the
//! sample `samples/third-person` has the imported mannequin, its skeleton and the clips its graph
//! names, and no source of them, and a run of the pack is the run of the project folder.
//!
//! The comparison: both runs play the input of the sample's scenario `animate` and are drawn
//! through the path of a scenario's pictures (`Capturer`, on the software adapter) at the same
//! ticks and size, and must be equal in every byte; the pose hash of every animator is equal at
//! every tick.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::any::TypeId;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use atlas_assets::{EntryKind, PackReader};
use atlas_audio::{SoundBook, SoundCommands, SoundHandle};
use atlas_cli::export::{export_project_checked, export_project_with, ExportOptions};
use atlas_runtime::capture::{is_no_adapter, Adapter, Capturer, Gpu};
use atlas_runtime::{
    run_source, Animator, ContentSource, FolderSource, PackSource, ProjectRun, SceneId, Writes,
};
use atlas_test::{Scenario, StepKind};

use crate::export::{copy_dir, Temp};

/// The project name of the sample.
const GAME: &str = "third-person";
/// The size of the pictures.
const SIZE: (u32, u32) = (480, 270);
/// The ticks of the pictures without input.
const TICKS: [u64; 3] = [0, 1, 45];

/// The export of the sample in `temp`: the bytes of its pack.
fn exported(temp: &Temp) -> Vec<u8> {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples/third-person");
    let dir = temp.path("sample");
    copy_dir(&sample, &dir);
    let report = export_project_with(&dir, &temp.preset("dist"), &temp.engine()).unwrap();
    let pack = format!("{GAME}.atlaspack");
    assert!(
        report.files.iter().any(|(name, _)| *name == pack),
        "{:?}",
        report.files
    );
    std::fs::read(temp.path("dist").join(pack)).unwrap()
}

/// The sample copied to `name` with `from` in its scene written as `to`.
fn changed(temp: &Temp, name: &str, from: &str, to: &str) -> Arc<dyn ContentSource> {
    let dir = temp.path(name);
    copy_dir(&temp.path("sample"), &dir);
    let scene = dir.join("scenes/course.atl");
    let text = std::fs::read_to_string(&scene).unwrap();
    assert!(text.contains(from), "{from}");
    std::fs::write(&scene, text.replace(from, to)).unwrap();
    Arc::new(FolderSource::new(&dir))
}

/// The scenario of the sample that walks and jumps.
fn scenario(temp: &Temp) -> Scenario {
    let file = temp.path("sample/tests/animate.scenario.atl");
    Scenario::from_atl("animate", &std::fs::read_to_string(file).unwrap()).unwrap()
}

/// A run of `source` on `threads` threads that plays `input` when there is one.
fn run_of(
    temp: &Temp,
    source: Arc<dyn ContentSource>,
    threads: usize,
    input: Option<&Scenario>,
) -> ProjectRun {
    let writes = Writes::User(temp.path("user"));
    let mut run = run_source(source, &writes, |p| {
        p.threads(threads);
    })
    .unwrap();
    if let Some(scenario) = input {
        run.replay(&scenario.recording().unwrap()).unwrap();
    }
    run
}

/// The pictures of a run of `source` at the ticks `ticks`, which are in order.
fn pictures(
    temp: &Temp,
    source: Arc<dyn ContentSource>,
    gpu: &Arc<Gpu>,
    ticks: &[u64],
    input: Option<&Scenario>,
) -> Vec<Vec<u8>> {
    let mut run = run_of(temp, source, 1, input);
    let mut capturer = Capturer::new(&run, Arc::clone(gpu)).unwrap();
    let mut out = Vec::new();
    for &tick in ticks {
        while run.ticks() < tick {
            run.step().unwrap();
        }
        out.push(capturer.picture(&run, SIZE).unwrap().rgba().to_vec());
    }
    out
}

/// The software adapter, or `None` with a line when there is none.
fn software() -> Option<Arc<Gpu>> {
    match Adapter::Software.open() {
        Ok(gpu) => Some(Arc::new(gpu)),
        Err(error) => {
            assert!(is_no_adapter(&error), "{error}");
            eprintln!("skipping the GPU half: {error}");
            None
        }
    }
}

/// The pixels that differ between two pictures.
fn differing(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    let pairs = a.chunks_exact(4).zip(b.chunks_exact(4));
    pairs.filter(|(x, y)| x != y).count()
}

#[test]
fn exported_third_person_draws_the_mannequin() {
    let temp = Temp::new("draws_the_mannequin");
    let pack = exported(&temp);
    // The exported game itself runs, with a line for no model.
    let user = temp.path("data");
    std::fs::create_dir_all(&user).unwrap();
    let output = Command::new(temp.path(&format!("dist/{GAME}.exe")))
        .args(["--headless", "--frames", "2", "--result"])
        .current_dir(&user)
        .env("APPDATA", &user)
        .env("XDG_DATA_HOME", &user)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(output.status.success(), "{stdout}");
    assert!(!stdout.contains("ATL-DRAW-"), "{stdout}");

    let Some(gpu) = software() else {
        return;
    };
    let packed: Arc<dyn ContentSource> = Arc::new(PackSource::open("game", pack).unwrap());
    let packed = pictures(&temp, packed, &gpu, &TICKS, None);
    let folder = Arc::new(FolderSource::new(&temp.path("sample")));
    let folder = pictures(&temp, folder, &gpu, &TICKS, None);
    for ((tick, a), b) in TICKS.iter().zip(&packed).zip(&folder) {
        assert_eq!(differing(a, b), 0, "pixels of the picture at tick {tick}");
    }
    // The mannequin is in the picture: without its model another is drawn.
    let mesh = "Mesh: { path: \"models/mannequin.glb\"";
    let marker = changed(&temp, "marker", mesh, "Mesh: { path: \"models/none.glb\"");
    let marker = pictures(&temp, marker, &gpu, &TICKS, None);
    let pixels: Vec<usize> = packed
        .iter()
        .zip(&marker)
        .map(|(a, b)| differing(a, b))
        .collect();
    assert!(
        pixels.iter().any(|n| *n > 200),
        "the mannequin changes {pixels:?} pixels"
    );
}

/// The pictures of the walk and the jump of the scenario, and those of a run whose animators play
/// nothing, which are others.
#[test]
fn exported_third_person_plays_its_clips() {
    let temp = Temp::new("plays_its_clips");
    let pack = exported(&temp);
    let scenario = scenario(&temp);
    let ticks: Vec<u64> = scenario
        .steps
        .iter()
        .filter_map(|step| match &step.kind {
            StepKind::Capture(capture) => Some(capture.tick),
            _ => None,
        })
        .collect();
    assert_eq!(ticks.len(), 2, "the walk and the jump");
    let packed: Arc<dyn ContentSource> = Arc::new(PackSource::open("game", pack).unwrap());
    let mut run = run_of(&temp, Arc::clone(&packed), 1, Some(&scenario));
    let lines = run.diagnostic_lines().unwrap();
    for code in ["ATL-PACK-0012", "ATL-ANIM-"] {
        assert!(!lines.iter().any(|l| l.contains(code)), "{lines:?}");
    }
    let Some(gpu) = software() else {
        return;
    };
    let packed = pictures(&temp, packed, &gpu, &ticks, Some(&scenario));
    let folder = Arc::new(FolderSource::new(&temp.path("sample")));
    let folder = pictures(&temp, folder, &gpu, &ticks, Some(&scenario));
    for ((tick, a), b) in ticks.iter().zip(&packed).zip(&folder) {
        assert_eq!(differing(a, b), 0, "pixels of the picture at tick {tick}");
    }
    let still = changed(
        &temp,
        "still",
        "graph: \"anims/locomotion.atl\"",
        "graph: \"\"",
    );
    let still = pictures(&temp, still, &gpu, &ticks, Some(&scenario));
    for ((tick, a), b) in ticks.iter().zip(&packed).zip(&still) {
        let pixels = differing(a, b);
        assert!(
            pixels > 50,
            "the pose changes {pixels} pixels at tick {tick}"
        );
    }
}

/// The scene id and the pose hash of every animator.
fn poses(run: &ProjectRun) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    run.host().sim().world.for_each_chunk_view(|chunk| {
        let ids = chunk
            .column(TypeId::of::<SceneId>())
            .and_then(|c| c.downcast_ref::<Vec<SceneId>>());
        let animators = chunk
            .column(TypeId::of::<Animator>())
            .and_then(|c| c.downcast_ref::<Vec<Animator>>());
        if let (Some(ids), Some(animators)) = (ids, animators) {
            let rows = ids.iter().zip(animators);
            out.extend(rows.map(|(id, animator)| (id.0.clone(), animator.pose_hash)));
        }
    });
    out.sort();
    out
}

#[test]
fn exported_poses_equal_the_folder_run_every_tick() {
    let temp = Temp::new("poses_equal");
    let pack = exported(&temp);
    let scenario = scenario(&temp);
    let source: Arc<dyn ContentSource> = Arc::new(PackSource::open("game", pack).unwrap());
    let folder: Arc<dyn ContentSource> = Arc::new(FolderSource::new(&temp.path("sample")));
    for threads in [1, 4] {
        let mut packed = run_of(&temp, Arc::clone(&source), threads, Some(&scenario));
        let mut on_disk = run_of(&temp, Arc::clone(&folder), threads, Some(&scenario));
        assert_eq!(
            packed.diagnostic_lines().unwrap(),
            on_disk.diagnostic_lines().unwrap()
        );
        let mut seen = std::collections::BTreeSet::new();
        for tick in 1..=scenario.total_ticks() {
            packed.step().unwrap();
            on_disk.step().unwrap();
            let found = poses(&packed);
            assert_eq!(found, poses(&on_disk), "tick {tick}, {threads} threads");
            assert_eq!(found.len(), 2, "{found:?}");
            seen.extend(found.into_iter().map(|(_, hash)| hash));
        }
        assert!(seen.len() > 200, "{} poses", seen.len());
        assert_eq!(
            packed.diagnostic_lines().unwrap(),
            on_disk.diagnostic_lines().unwrap()
        );
        assert_eq!(
            packed.report().unwrap().hash,
            on_disk.report().unwrap().hash
        );
    }
}

/// `atlas export --strict --verify` of the sample: the pack shows all of it and runs to the
/// result of its folder.
#[test]
fn exported_third_person_is_strict_and_verified() {
    let temp = Temp::new("strict_verified");
    let dir = temp.path("sample");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples/third-person"),
        &dir,
    );
    let options = ExportOptions {
        strict: true,
        verify: true,
    };
    let report =
        export_project_checked(&dir, &temp.preset("dist"), &temp.engine(), &options).unwrap();
    assert!(report.verified.is_some());
    assert!(report.not_shown.is_empty(), "{:?}", report.not_shown);
    assert!(!report.lines().iter().any(|l| l.contains("ATL-EXPORT-0010")));
}

/// What a run of `source` plays in the sample's scenario of the footsteps: the tick and the clip of
/// each play, and the mix.
fn footsteps(
    temp: &Temp,
    source: Arc<dyn ContentSource>,
    threads: usize,
) -> (Vec<(u64, u32)>, Vec<f32>) {
    let file = temp.path("sample/tests/footsteps.scenario.atl");
    let text = std::fs::read_to_string(file).unwrap();
    let scenario = Scenario::from_atl("footsteps", &text).unwrap();
    let mut run = run_of(temp, source, threads, Some(&scenario));
    run.hear_offline().unwrap();
    let (mut played, mut last) = (Vec::new(), 0);
    for tick in 0..scenario.total_ticks() {
        run.step().unwrap();
        let resources = &run.host().sim().resources;
        let now = resources.get::<SoundCommands>().unwrap().last().0;
        let book = resources.get::<SoundBook>().unwrap();
        for handle in last + 1..=now {
            played.push((tick, book.clip(SoundHandle(handle)).unwrap()));
        }
        last = now;
    }
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.is_empty(), "{lines:?}");
    (played, run.heard().unwrap().to_vec())
}

/// No entity of the sample has a source: the feet are what the settings list, and the pack has the
/// asset and the cooked sounds it chooses among.
#[test]
fn exported_sample_plays_its_footsteps() {
    let temp = Temp::new("plays_its_footsteps");
    let pack = exported(&temp);
    let scene = std::fs::read_to_string(temp.path("sample/scenes/course.atl")).unwrap();
    assert!(!scene.contains("AudioSource"), "no silent source");
    let reader = PackReader::open("game", &pack).unwrap();
    let sounds: Vec<(&str, EntryKind)> = reader
        .entries()
        .filter(|e| e.path.starts_with("sounds/"))
        .map(|e| (e.path.as_str(), e.kind))
        .collect();
    assert_eq!(
        sounds,
        [
            ("sounds/footsteps.atl", EntryKind::Document),
            ("sounds/impact.wav.sound", EntryKind::CookedSound),
            ("sounds/step.wav.sound", EntryKind::CookedSound),
        ]
    );
    let packed: Arc<dyn ContentSource> = Arc::new(PackSource::open("game", pack).unwrap());
    let folder: Arc<dyn ContentSource> = Arc::new(FolderSource::new(&temp.path("sample")));
    let one = footsteps(&temp, Arc::clone(&folder), 1);
    // 11 since fix-gravity (2026-12-11): the jump lands after 0.75 s instead of 1.05 s, so the
    // walk after the landing plays one more step.
    assert_eq!(one.0.len(), 11, "{:?}", one.0);
    assert!(one.0.iter().any(|(_, clip)| *clip == 1), "{:?}", one.0);
    assert!(one.1.iter().any(|s| s.abs() > 0.01), "the feet are heard");
    for (source, threads) in [(&packed, 1), (&packed, 4), (&folder, 4)] {
        let found = footsteps(&temp, Arc::clone(source), threads);
        assert_eq!(found.0, one.0, "{threads} threads");
        assert!(found.1 == one.1, "the mix at {threads} threads");
    }
}

#[test]
fn pack_holds_no_gltf_or_png() {
    let temp = Temp::new("no_gltf_or_png");
    let pack = exported(&temp);
    let reader = PackReader::open("game", &pack).unwrap();
    let mut products = Vec::new();
    for entry in reader.entries() {
        let path = entry.path.to_ascii_lowercase();
        for ending in [".glb", ".gltf", ".png", ".jpg", ".jpeg", ".bin"] {
            assert!(!path.ends_with(ending), "{path}");
        }
        assert_ne!(entry.kind, EntryKind::Mesh, "{path}");
        assert_ne!(entry.kind, EntryKind::Texture, "{path}");
        if matches!(
            entry.kind,
            EntryKind::Model | EntryKind::Skeleton | EntryKind::Clip
        ) {
            products.push(entry.path.clone());
        }
    }
    assert_eq!(
        products,
        [
            "models/mannequin.glb.Idle.clip",
            "models/mannequin.glb.Jump.clip",
            "models/mannequin.glb.Walk.clip",
            "models/mannequin.glb.model",
            "models/mannequin.glb.skeleton",
            "models/rock.glb.model",
        ]
    );
    // Nor their first bytes anywhere in the file.
    for mark in [&b"glTF\x02\0\0\0"[..], b"\x89PNG\r\n", b"\xff\xd8\xff\xe0"] {
        assert!(!pack.windows(mark.len()).any(|w| w == mark), "{mark:?}");
    }
}
