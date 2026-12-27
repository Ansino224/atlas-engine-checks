//! The content sources of a run: a folder and a pack read the same files through one interface,
//! a pack reads nothing from the disk, a run of a pack ends where the run of its folder ends, and
//! the runner contract (checks, user data folder, exit codes).

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use atlas_assets::{EntryKind, PackManifest, PackReader, PackWriter};
use atlas_sim::{FailurePolicy, System};

use crate::content::{
    io_error, read_text, user_base_folder, ContentSource, FolderSource, PackSource, Writes,
    RUN_FEATURES,
};
use crate::project::{run_project, run_source};
use crate::runner_main::{run_runner, RunnerEnv};

/// A temporary folder, removed on drop.
pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-content-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// A project named `keeper` with `entities` in its entry scene.
    pub(crate) fn project(tag: &str, entities: &str) -> Self {
        let folder = Self::new(tag);
        folder.write(
            "project.atl",
            "//! atlas project 1\n{ name: \"keeper\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        );
        folder.write("settings.atl", "//! atlas settings 1\n{}\n");
        folder.write(
            "scenes/main.atl",
            &format!("//! atlas scene 1\n{{\n  entities: [\n{entities}  ],\n}}\n"),
        );
        folder
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) const TWO: &str =
    "    { id: \"ent_alpha\", transform: { position: [0.0, 1.0, 0.0] } },\n    \
                   { id: \"ent_bravo\", transform: { position: [3.0, 0.0, 2.0] } },\n";

/// Moves every placed entity along x at one metre a second.
const MOVER: &str = "void tick(LocalTransform& transform) { transform.translation.x += dt(); }\n";

/// Saves the slot `one` after the second tick.
#[cfg(feature = "scripts")]
const SAVER: &str =
    "int runs = 0;\nvoid tick() { runs += 1; if (runs == 2) { save_slot(\"one\"); } }\n";

pub(crate) fn manifest(features: &[&str]) -> PackManifest {
    PackManifest {
        engine_version: "0.1.0".to_owned(),
        entry_scene: "scenes/main.atl".to_owned(),
        seed: 1,
        tick_rate: 60,
        features: features.iter().map(|f| (*f).to_owned()).collect(),
    }
}

/// Every file of `dir` (not under `.atlas`), relative with `/`.
fn files(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name() == ".atlas" {
                continue;
            }
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), base, out);
            } else {
                let relative = entry.path().strip_prefix(base).unwrap().to_owned();
                out.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// The pack of every file of the project in `dir`, with `manifest`.
pub(crate) fn pack_with(dir: &Path, manifest: PackManifest) -> Vec<u8> {
    let mut writer = PackWriter::new(manifest);
    for file in files(dir) {
        let bytes = std::fs::read(dir.join(&file)).unwrap();
        writer.add(&file, EntryKind::Other, bytes).unwrap();
    }
    writer.finish().unwrap()
}

fn pack_source(dir: &Path) -> PackSource {
    PackSource::open("game.atlaspack", pack_with(dir, manifest(&[]))).unwrap()
}

fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

#[test]
fn folder_and_pack_sources_read_the_same_files() {
    let folder = Folder::project("same", TWO);
    folder.write("scripts/mover.as", MOVER);
    folder.write("scripts/deep/spin.lua", "-- nothing\n");
    let pack = pack_source(folder.path());
    let disk = FolderSource::new(folder.path());
    let sources: [&dyn ContentSource; 2] = [&disk, &pack];
    let [a, b] = sources.map(|s| {
        let mut opened = Vec::new();
        s.open("scripts/mover.as")
            .unwrap()
            .read_to_end(&mut opened)
            .unwrap();
        (
            s.read("scenes/main.atl").unwrap(),
            s.size("scripts/mover.as").unwrap(),
            opened,
            s.files_under("scripts").unwrap(),
            s.files_under("nothing").unwrap(),
        )
    });
    assert_eq!(a, b);
    assert_eq!(a.3, ["scripts/deep/spin.lua", "scripts/mover.as"]);
    assert_eq!(a.1, MOVER.len() as u64);
    assert!(a.4.is_empty());
}

#[test]
fn pack_source_reads_nothing_from_the_disk() {
    let folder = Folder::project("disk", TWO);
    let pack = pack_source(folder.path());
    // Written after the pack: the folder has it, the pack does not.
    folder.write("late.txt", "late");
    assert_eq!(pack.folder(), None);
    let missing = pack.read("late.txt").unwrap_err();
    assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
    assert!(pack.describe("late.txt").contains("game.atlaspack"));
    assert_eq!(
        pack.read("project.atl").unwrap(),
        std::fs::read(folder.path().join("project.atl")).unwrap()
    );
    assert_eq!(
        FolderSource::new(folder.path()).folder(),
        Some(folder.path())
    );
}

/// `bytes` with one bit changed in the last byte stored for the entry `path`.
pub(crate) fn damage(mut bytes: Vec<u8>, path: &str) -> Vec<u8> {
    let at = {
        let reader = PackReader::open("whole", &bytes).unwrap();
        let entry = reader.entries().find(|e| e.path == path).unwrap();
        usize::try_from(entry.offset + entry.stored).unwrap() - 1
    };
    bytes[at] ^= 1;
    bytes
}

/// The pack opens; the damaged entry is refused when it is read and keeps its code, and its size
/// and the other entries are still given.
#[test]
fn a_damaged_entry_of_a_pack_source_is_refused_with_its_code() {
    let folder = Folder::project("damaged", TWO);
    let whole = pack_with(folder.path(), manifest(&[]));
    let path = "scenes/main.atl";
    let pack = PackSource::open("game.atlaspack", damage(whole, path)).unwrap();
    let error = pack.read(path).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert_eq!(code(&io_error(&pack, path, &error)), "ATL-PACK-0003");
    assert_eq!(code(&read_text(&pack, path).unwrap_err()), "ATL-PACK-0003");
    let size = std::fs::metadata(folder.path().join(path)).unwrap().len();
    assert_eq!(pack.size(path).unwrap(), size);
    assert!(pack.read("project.atl").is_ok());
    let missing = pack.read("none.atl").unwrap_err();
    assert_eq!(
        code(&io_error(&pack, "none.atl", &missing)),
        "ATL-PROJECT-0005"
    );
}

#[test]
fn run_of_a_pack_equals_run_of_the_folder() {
    let folder = Folder::project("equal", TWO);
    folder.write("scripts/mover.as", MOVER);
    let user = Folder::new("equal-user");
    let mut on_disk = run_project(folder.path(), |_| {}).unwrap();
    let source: Arc<dyn ContentSource> = Arc::new(pack_source(folder.path()));
    let mut packed = run_source(source, &Writes::User(user.path().to_owned()), |_| {}).unwrap();
    assert_eq!(packed.started_line(), on_disk.started_line());
    assert_eq!(
        packed.diagnostic_lines().unwrap(),
        on_disk.diagnostic_lines().unwrap()
    );
    for _ in 0..30 {
        on_disk.step().unwrap();
        packed.step().unwrap();
    }
    let (a, b) = (on_disk.report().unwrap(), packed.report().unwrap());
    assert_eq!(a, b);
    assert_eq!(a.ticks, 30);
}

#[cfg(feature = "scripts")]
#[test]
fn pack_run_writes_saves_to_the_user_folder_only() {
    let folder = Folder::project("saves", TWO);
    folder.write("scripts/saver.as", SAVER);
    let source: Arc<dyn ContentSource> = Arc::new(pack_source(folder.path()));
    let user = Folder::new("saves-user");
    let mut run = run_source(source, &Writes::User(user.path().to_owned()), |_| {}).unwrap();
    for _ in 0..3 {
        run.step().unwrap();
    }
    assert!(user.path().join("keeper/saves").is_dir());
    assert!(!folder.path().join(".atlas").exists());
}

#[test]
fn pack_source_checks_features_and_tick_rate() {
    let folder = Folder::project("checks", TWO);
    let check = |manifest: PackManifest| {
        PackSource::open("game.atlaspack", pack_with(folder.path(), manifest))
            .unwrap()
            .check_runtime()
    };
    assert!(check(manifest(RUN_FEATURES)).is_ok());
    assert_eq!(
        code(&check(manifest(&["warp-drive"])).unwrap_err()),
        "ATL-PACK-0005"
    );
    let seed = PackManifest {
        seed: 7,
        ..manifest(&[])
    };
    assert!(check(seed).is_ok(), "the run takes the pack's seed");
    for (tick_rate, taken) in [(1, true), (30, true), (480, true), (481, false)] {
        let checked = check(PackManifest {
            tick_rate,
            ..manifest(&[])
        });
        let code = checked.err().map(|e| code(&e));
        let refused = (!taken).then(|| "ATL-PACK-0010".to_owned());
        assert_eq!(code, refused, "{tick_rate} ticks a second");
    }
}

#[test]
fn user_folder_comes_from_the_environment() {
    let only = |name: &'static str, value: &'static str| {
        move |key: &str| (key == name).then(|| std::ffi::OsString::from(value))
    };
    let windows = cfg!(windows);
    if windows {
        assert_eq!(
            user_base_folder(&only("APPDATA", "C:\\Users\\a\\AppData\\Roaming")).unwrap(),
            PathBuf::from("C:\\Users\\a\\AppData\\Roaming")
        );
    } else {
        assert_eq!(
            user_base_folder(&only("XDG_DATA_HOME", "/data")).unwrap(),
            PathBuf::from("/data")
        );
        assert_eq!(
            user_base_folder(&only("HOME", "/home/a")).unwrap(),
            PathBuf::from("/home/a/.local/share")
        );
    }
    let none = user_base_folder(&|_: &str| None).unwrap_err();
    assert_eq!(code(&none), "ATL-PACK-0011");
    // A relative folder is not a user folder.
    let relative = if windows { "APPDATA" } else { "XDG_DATA_HOME" };
    assert!(user_base_folder(&only(relative, "relative")).is_err());
}

/// Runs the runner over `args` with the pack in `dir` and the user folder `user`.
fn runner(
    args: &[&str],
    exe: &Path,
    user: &Path,
    setup: impl FnOnce(&mut crate::Project),
) -> (u8, Vec<String>) {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let env = RunnerEnv {
        exe: exe.to_owned(),
        user_base: Ok(user.to_owned()),
    };
    let mut lines = Vec::new();
    let mut dialogs = atlas_platform::Dialogs::default();
    let code = run_runner(&args, &env, &mut dialogs, setup, &mut |line| {
        lines.push(line);
    });
    (code, lines)
}

#[test]
fn runner_exit_codes() {
    let folder = Folder::project("codes", TWO);
    let dist = Folder::new("codes-dist");
    let user = Folder::new("codes-user");
    std::fs::write(
        dist.path().join("keeper.atlaspack"),
        pack_with(folder.path(), manifest(&[])),
    )
    .unwrap();
    let exe = dist.path().join("keeper.exe");
    let headless = ["--headless", "--frames", "3", "--result"];
    // 0: the pack beside the executable ran.
    let (ran, lines) = runner(&headless, &exe, user.path(), |_| {});
    assert_eq!(ran, 0, "{lines:?}");
    assert!(lines
        .last()
        .unwrap()
        .starts_with("atlas runner: 3 ticks, result "));
    // 1: the game failed after it started.
    let fails = |p: &mut crate::Project| {
        p.add(
            System::new("breaks", |_| {
                Err(atlas_core::AtlasError::Internal("broken".to_owned()))
            })
            .policy(FailurePolicy::FailFast),
        );
    };
    assert_eq!(runner(&headless, &exe, user.path(), fails).0, 1);
    // 2: it could not start.
    assert_eq!(runner(&["--frames"], &exe, user.path(), |_| {}).0, 2);
    let elsewhere = dist.path().join("other.exe");
    let (missing, lines) = runner(&headless, &elsewhere, user.path(), |_| {});
    assert_eq!(missing, 2);
    assert!(lines[0].starts_with("error: "), "{lines:?}");
    let env = RunnerEnv {
        exe: exe.clone(),
        user_base: Err("no folder".to_owned()),
    };
    let args: Vec<String> = headless.iter().map(|a| (*a).to_owned()).collect();
    assert_eq!(
        run_runner(
            &args,
            &env,
            &mut atlas_platform::Dialogs::default(),
            |_| {},
            &mut |_| {}
        ),
        2,
        "no user folder"
    );
}

#[test]
fn runner_version_names_the_engine_and_the_pack_version() {
    let user = Folder::new("version-user");
    let (code, lines) = runner(
        &["--version"],
        Path::new("nowhere.exe"),
        user.path(),
        |_| {},
    );
    assert_eq!(code, 0);
    assert_eq!(
        lines,
        [format!(
            "atlas runner {}, pack version {}",
            env!("CARGO_PKG_VERSION"),
            atlas_assets::PACK_VERSION
        )]
    );
}

/// Only a folder run imports: the runner of an export opens nothing but a pack, so it links no
/// importer (L-runner-04).
#[test]
fn only_a_project_folder_brings_importers() {
    let folder = Folder::project("importers", TWO);
    assert!(pack_source(folder.path()).imports().is_none());
    assert!(FolderSource::new(folder.path()).imports().is_some());
}
