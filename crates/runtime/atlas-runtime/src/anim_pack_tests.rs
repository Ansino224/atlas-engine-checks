//! Animation of a run of a pack (EXP-C2): the clips and graphs of its products play as those of the
//! folder, and a product that is not there or not whole is a line of the run, not a failure.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::any::TypeId;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use atlas_assets::{clip_path, EntryKind, PackManifest, PackWriter};
use atlas_import::{GltfImporter, ImportSettings, Imported, Importer, ModelAsset};
use atlas_scene_render::animation::{encode_clip, encode_skeleton};

use crate::anim::Animator;
use crate::content::tests::damage;
use crate::content::{ContentSource, FolderSource, PackSource, Writes};
use crate::project::{run_source, ProjectRun};

const RIG: &str = include_str!("../tests/data/rig.gltf");
const MODEL: &str = "models/rig.gltf";
const GRAPH: &str = "//! atlas anim_graph 1\n{ parameters: [], states: [ { name: \"wave\", clip: \"Wave\" }, { name: \"walk\", clip: \"Walk\", speed: 0.5 } ], transitions: [ { from: \"wave\", to: \"walk\", when: [], exit_time: 0.5, fade: 0.2 } ] }\n";

/// A scene whose animators play `clips`, and the graph when asked.
fn scene(clips: &[&str], graph: bool) -> String {
    let clips = clips.iter().map(|clip| (*clip, ""));
    let plays = clips.chain(graph.then_some(("", "anims/g.atl")));
    let entities: Vec<String> = plays
        .enumerate()
        .map(|(i, (clip, graph))| {
            format!(
                "{{ id: \"ent_dancer{i}\", transform: {{ position: [0.0, 0.0, 0.0] }}, Animator: {{                  skeleton: \"{MODEL}\", clip: \"{clip}\", graph: \"{graph}\", speed: 1.0, time: 0.0,                  playing: true, looping: true, pose_hash: 0 }} }},
"
            )
        })
        .collect();
    let entities = entities.concat();
    format!("//! atlas scene 1\n{{ entities: [\n{entities}] }}\n")
}

type Files = BTreeMap<String, (EntryKind, Vec<u8>)>;

/// The documents of a project with `scene`.
fn documents(scene: &str) -> Files {
    let project = "//! atlas project 1\n{ name: \"dancer\", engine_api: \"0.1..0.2\", trust: \
                   \"full\", entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n";
    [
        ("project.atl", EntryKind::Document, project),
        (
            "settings.atl",
            EntryKind::Document,
            "//! atlas settings 1\n{}\n",
        ),
        ("scenes/main.atl", EntryKind::Scene, scene),
        ("anims/g.atl", EntryKind::Document, GRAPH),
    ]
    .into_iter()
    .map(|(path, kind, text)| (path.to_owned(), (kind, text.as_bytes().to_vec())))
    .collect()
}

fn model() -> ModelAsset {
    let imported = GltfImporter::default()
        .import(RIG.as_bytes(), &ImportSettings::default())
        .unwrap();
    let Imported::Model(model) = imported else {
        unreachable!("the rig is a model")
    };
    model
}

/// The files of a pack with `scene` and the products of `clips`.
fn products(scene: &str, clips: &[&str]) -> Files {
    let mut files = documents(scene);
    let model = model();
    let bones = atlas_import::model_bones(&model, MODEL).unwrap();
    files.insert(
        format!("{MODEL}.skeleton"),
        (EntryKind::Skeleton, encode_skeleton(&bones)),
    );
    for clip in clips {
        let tracks = atlas_import::model_tracks(&model, MODEL, clip).unwrap();
        files.insert(
            clip_path(MODEL, clip),
            (EntryKind::Clip, encode_clip(bones.len(), &tracks)),
        );
    }
    files
}

fn pack_bytes(files: &Files) -> Vec<u8> {
    let mut writer = PackWriter::new(PackManifest {
        engine_version: "0.1.0".to_owned(),
        entry_scene: "scenes/main.atl".to_owned(),
        seed: crate::project::RUN_SEED,
        tick_rate: crate::project::RATE_HZ,
        features: Vec::new(),
    });
    for (path, (kind, bytes)) in files {
        writer.add(path, *kind, bytes.clone()).unwrap();
    }
    writer.finish().unwrap()
}

fn source(bytes: Vec<u8>) -> Arc<dyn ContentSource> {
    Arc::new(PackSource::open("game.atlaspack", bytes).unwrap())
}

fn pack(files: &Files) -> Arc<dyn ContentSource> {
    source(pack_bytes(files))
}

/// A folder of the test, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(tag: &str) -> Self {
        let name = format!("atlas-runtime-anim-pack-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(folder: &Folder, source: Arc<dyn ContentSource>, threads: usize) -> ProjectRun {
    run_source(source, &Writes::User(folder.0.join("user")), |p| {
        p.threads(threads);
    })
    .unwrap()
}

/// The pose hashes of the animators, in the order of the world.
fn poses(run: &ProjectRun) -> Vec<u64> {
    let mut out = Vec::new();
    run.host().sim().world.for_each_chunk_view(|chunk| {
        let found = chunk
            .column(TypeId::of::<Animator>())
            .and_then(|c| c.downcast_ref::<Vec<Animator>>());
        out.extend(found.into_iter().flatten().map(|a| a.pose_hash));
    });
    out
}

#[test]
fn a_pack_plays_the_clips_and_the_graph_of_its_products() {
    let scene = scene(&["Walk", "Wave", "Walk"], true);
    let temp = Folder::new("plays");
    let dir = temp.0.join("game");
    let mut files = documents(&scene);
    files.insert(MODEL.to_owned(), (EntryKind::Mesh, RIG.as_bytes().to_vec()));
    for (path, (_, bytes)) in &files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    for threads in [1, 4] {
        let source = pack(&products(&scene, &["Walk", "Wave"]));
        let mut packed = run(&temp, source, threads);
        let mut on_disk = run(&temp, Arc::new(FolderSource::new(&dir)), threads);
        assert_eq!(packed.diagnostic_lines().unwrap(), [""; 0]);
        let mut seen = std::collections::BTreeSet::new();
        for tick in 0..90 {
            packed.step().unwrap();
            on_disk.step().unwrap();
            let found = poses(&packed);
            assert_eq!(found, poses(&on_disk), "tick {tick}");
            assert_eq!(found.len(), 4);
            seen.extend(found);
        }
        assert!(seen.len() > 90, "{} poses", seen.len());
        assert_eq!(packed.diagnostic_lines().unwrap(), [""; 0]);
    }
}

/// The warning lines of a pack of `files`, whose run steps all the same.
fn lines(tag: &str, files: &Files) -> Vec<String> {
    let temp = Folder::new(tag);
    let mut run = run(&temp, pack(files), 1);
    let lines = run.diagnostic_lines().unwrap();
    run.step().unwrap();
    assert!(poses(&run).contains(&0), "one plays nothing");
    lines
}

/// A clip and a skeleton changed after the export say so, not that they were never imported.
#[test]
fn a_damaged_animation_product_keeps_its_code() {
    let scene = scene(&["Walk"], false);
    let whole = pack_bytes(&products(&scene, &["Walk"]));
    for entry in ["models/rig.gltf.Walk.clip", "models/rig.gltf.skeleton"] {
        let temp = Folder::new("damaged-product");
        let mut run = run(&temp, source(damage(whole.clone(), entry)), 1);
        let lines = run.diagnostic_lines().unwrap();
        assert!(lines[0].contains("ATL-PACK-0003"), "{lines:?}");
        assert!(lines[0].contains(entry), "{lines:?}");
    }
}

#[test]
fn a_product_that_is_not_in_the_pack_is_one_warning_and_the_others_play() {
    let scene = scene(&["Walk", "Wave"], false);
    let found = lines("missing-clip", &products(&scene, &["Walk"]));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("ATL-PACK-0012"), "{found:?}");
    assert!(found[0].contains("models/rig.gltf.Wave.clip"), "{found:?}");
    // A pack of an older version has no animation product at all.
    let mut files = products(&scene, &["Walk"]);
    files.retain(|_, (kind, _)| !matches!(kind, EntryKind::Skeleton | EntryKind::Clip));
    let found = lines("missing-all", &files);
    assert_eq!(found.len(), 2, "{found:?}");
    for line in found {
        assert!(line.contains("ATL-PACK-0012"), "{line}");
        assert!(line.contains("`models/rig.gltf`"), "{line}");
    }
    // A graph of which one clip is missing plays nothing.
    let scene = self::scene(&[], true);
    let found = lines("missing-graph-clip", &products(&scene, &["Walk"]));
    assert!(found[0].contains("ATL-PACK-0012"), "{found:?}");
    // Nor does one without its document.
    let mut files = products(&scene, &["Walk", "Wave"]);
    files.remove("anims/g.atl");
    let found = lines("missing-graph", &files);
    assert!(found[0].contains("anims/g.atl"), "{found:?}");
}

#[test]
fn a_damaged_animation_product_is_one_warning() {
    let scene = scene(&["Walk"], false);
    for (entry, end) in [
        ("models/rig.gltf.skeleton", 40),
        ("models/rig.gltf.Walk.clip", 40),
    ] {
        let mut files = products(&scene, &["Walk"]);
        files.get_mut(entry).unwrap().1.truncate(end);
        let found = lines("damaged", &files);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("ATL-PACK-0013"), "{found:?}");
        assert!(found[0].contains(entry), "{found:?}");
    }
}
