//! The cooked sounds of a project on disk (L-import-15): a folder run and an export share them in
//! the project's cache outside the project, and a damaged cache is cooked again and repaired.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use atlas_assets::PackReader;
use atlas_audio::{encode_wav16, Clip};
use atlas_history::Hash;
use atlas_import::{cooked_product, SoundCache};
use atlas_runtime::{run_source, FolderSource, Writes};

use crate::export::{clean_project, export_project_with};
use crate::export_tests::{files_under, Rig};
use crate::sound_cache::{sound_cache, ActionSounds};
use crate::testutil::Scratch;

fn wav(frames: usize) -> Vec<u8> {
    let samples = (0..frames).map(|n| (n % 100) as f32 / 200.0).collect();
    encode_wav16(&Clip::new(48_000, 1, samples).unwrap())
}

/// A project that preloads two sounds, one of them with settings.
fn rig() -> Rig {
    let rig = Rig::new();
    rig.scratch.write(
        "game/settings.atl",
        "//! atlas settings 1\n{ audio: { preload: [\"sounds/a.wav\", \"sounds/b.wav\"] } }\n",
    );
    rig.scratch.write(
        "game/sounds/a.wav.atl",
        "//! atlas import 1\n{ sound: { gain_db: -6.0 } }\n",
    );
    for (file, frames) in [("a", 4_800), ("b", 9_600)] {
        std::fs::write(
            rig.project().join(format!("sounds/{file}.wav")),
            wav(frames),
        )
        .unwrap();
    }
    rig
}

/// The cache of the project of `rig`, as a run and an export open it.
fn cache(rig: &Rig) -> ActionSounds {
    sound_cache(&rig.project(), &rig.engine().cache_base).unwrap()
}

/// A cache that keeps in memory what it is given.
#[derive(Debug, Default)]
struct Given(Mutex<Vec<(Hash, Vec<u8>)>>);

impl SoundCache for Given {
    fn get(&self, _: &Hash) -> Option<Vec<u8>> {
        None
    }

    fn put(&self, key: &Hash, entry: &[u8]) {
        self.0.lock().unwrap().push((*key, entry.to_vec()));
    }
}

/// What a run asks of a cache.
#[derive(Debug)]
struct Counted {
    cache: ActionSounds,
    found: Mutex<Vec<bool>>,
}

impl SoundCache for Counted {
    fn get(&self, key: &Hash) -> Option<Vec<u8>> {
        let entry = self.cache.get(key);
        self.found.lock().unwrap().push(entry.is_some());
        entry
    }

    fn put(&self, key: &Hash, bytes: &[u8]) {
        self.cache.put(key, bytes);
    }
}

/// Loads a folder run over the cache; whether each sound was found in it.
fn run(rig: &Rig) -> Vec<bool> {
    let counted = Arc::new(Counted {
        cache: cache(rig),
        found: Mutex::default(),
    });
    let sounds = Arc::clone(&counted) as Arc<dyn SoundCache>;
    let source = FolderSource::new(&rig.project()).with_sounds(sounds);
    run_source(Arc::new(source), &Writes::Project, |_| {}).unwrap();
    let found = counted.found.lock().unwrap().clone();
    found
}

fn pack(rig: &Rig, out: &str) -> Vec<u8> {
    export_project_with(&rig.project(), &rig.preset(out), &rig.engine()).unwrap();
    std::fs::read(rig.out(out).join("fall.atlaspack")).unwrap()
}

fn objects(rig: &Rig) -> Vec<PathBuf> {
    let root = cache(rig).folder().join("objects");
    files_under(&root)
        .into_iter()
        .map(|f| root.join(f))
        .collect()
}

#[test]
fn export_and_folder_run_share_the_entry() {
    let rig = rig();
    assert_eq!(run(&rig), [false, false], "cold");
    assert_eq!(run(&rig), [true, true], "warm");
    let made = objects(&rig);
    assert_eq!(made.len(), 2);
    let warm = pack(&rig, "warm");
    assert_eq!(objects(&rig), made, "the export found both");
    // The other way round, and the bytes are the ones of an export with no entry.
    clean_project(&rig.project(), &rig.engine().cache_base).unwrap();
    assert!(!cache(&rig).folder().exists(), "`atlas clean` empties it");
    let cold = pack(&rig, "cold");
    assert_eq!(objects(&rig), made, "the same entries");
    assert_eq!(run(&rig), [true, true], "the run found both");
    assert!(cold == warm, "the same pack");
    // Nothing is in the project, whose `.atlas` is not made by a load.
    assert!(!rig.project().join(".atlas").exists());
}

#[test]
fn an_export_packs_the_entry_it_finds() {
    let rig = rig();
    let given = Arc::new(Given::default());
    let sounds = Arc::clone(&given) as Arc<dyn SoundCache>;
    let source = FolderSource::new(&rig.project()).with_sounds(sounds);
    run_source(Arc::new(source), &Writes::Project, |_| {}).unwrap();
    let given = given.0.lock().unwrap().clone();
    let product = |n: usize| given[n].1.strip_prefix(given[n].0.as_bytes()).unwrap();
    // The product of `b` under the key of `a`: what is packed shows that the cache was read.
    let entry = [given[0].0.as_bytes().as_slice(), product(1)].concat();
    cache(&rig).put(&given[0].0, &entry);
    let pack = pack(&rig, "dist");
    let reader = PackReader::open("fall.atlaspack", &pack).unwrap();
    assert_eq!(reader.entry("sounds/a.wav.sound").unwrap(), product(1));
}

#[test]
fn a_damaged_cache_gives_the_same_pack_and_is_repaired() {
    let rig = rig();
    let plain = pack(&rig, "cold");
    let table = cache(&rig).folder().join("actions.txt");
    let damage: [(&str, &dyn Fn()); 5] = [
        ("an object", &|| {
            for object in objects(&rig) {
                let mut bytes = std::fs::read(&object).unwrap();
                let last = bytes.len() - 1;
                bytes[last] ^= 1;
                std::fs::write(&object, bytes).unwrap();
            }
        }),
        ("no object", &|| {
            for object in objects(&rig) {
                std::fs::remove_file(object).unwrap();
            }
        }),
        ("the table", &|| std::fs::write(&table, "nonsense").unwrap()),
        ("a binary table", &|| {
            std::fs::write(&table, [0xff, 0xfe, 0]).unwrap();
        }),
        ("a table of swapped outputs", &|| {
            let text = std::fs::read_to_string(&table).unwrap();
            let mut lines = text.lines();
            let head = lines.next().unwrap();
            let rows: Vec<Vec<&str>> = lines.map(|l| l.split('\t').collect()).collect();
            let text = format!(
                "{head}\n{}\t{}\n{}\t{}\n",
                rows[0][0], rows[1][1], rows[1][0], rows[0][1]
            );
            std::fs::write(&table, text).unwrap();
        }),
    ];
    for (n, (what, damage)) in damage.into_iter().enumerate() {
        damage();
        assert_eq!(run(&rig).len(), 2, "{what}: the run loads");
        assert_eq!(run(&rig), [true, true], "{what}: repaired");
        damage();
        assert!(pack(&rig, &format!("out{n}")) == plain, "{what}: the pack");
        assert_eq!(run(&rig), [true, true], "{what}: repaired by the export");
    }
}

#[test]
fn a_cache_that_cannot_be_written_is_no_error() {
    let scratch = Scratch::new();
    scratch.write("file", "in the way");
    let sounds = ActionSounds::new(&scratch.path().join("file"));
    let bytes = wav(480);
    let plain = cooked_product("a.wav", &bytes, None, None).unwrap();
    for _ in 0..2 {
        assert_eq!(
            cooked_product("a.wav", &bytes, None, Some(&sounds)).unwrap(),
            plain
        );
    }
}

#[test]
fn a_look_makes_no_folder_and_a_project_without_a_manifest_has_no_cache() {
    let scratch = Scratch::new();
    let folder = scratch.path().join("none");
    assert!(ActionSounds::new(&folder).get(&Hash::of(b"x")).is_none());
    assert!(!folder.exists());
    assert!(sound_cache(Path::new(scratch.path()), &folder).is_none());
}
