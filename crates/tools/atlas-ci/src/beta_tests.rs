//! Tests of `atlas-ci beta` (INS-6) on a fixture build: a fake toolchain writes small programs and
//! the leftovers a real release build leaves (symbols, dependency files, libraries, incremental
//! folders) and marks a stamp by appending its role, so the release folder, the payload, the
//! setup and the channel file are checked without a release build.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use atlas_install::{
    Channel, Release, SetupTrailer, ZipLimits, ZipReader, CHANNEL_FILE, RELEASE_FILE, TRAILER_LEN,
};

use crate::beta::{
    check_clean, check_installs, check_version, make, workspace_version, Toolchain, PROGRAMS,
};
use crate::test_support::Fixture;

const V1: &str = "0.1.0-beta.1";

/// A toolchain that builds nothing real.
#[derive(Default)]
struct Fake {
    builds: usize,
    stamps: Vec<(String, String)>,
    fail_stamp: bool,
    checked: Vec<Vec<String>>,
    dirty: Option<&'static str>,
}

/// What a check finds in the fixture: the folder of a builder.
const BUILDER: &[u8] = b"c:/users/ana";

impl Toolchain for Fake {
    fn build(&mut self, root: &Path) -> Result<PathBuf, String> {
        self.builds += 1;
        let dir = root.join("target").join("release");
        let put = |rel: &str, bytes: &[u8]| {
            let path = dir.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        };
        for (program, _) in PROGRAMS {
            put(program, format!("exe:{program}").as_bytes());
        }
        for leftover in [
            "atlas_studio.pdb",
            "atlas-studio.d",
            "atlas.exp",
            "atlas.lib",
            "deps/libatlas_core.rlib",
            "incremental/atlas_studio-1/s-1/query-cache.bin",
            "build/atlas-studio-1/output",
            ".fingerprint/atlas-studio-1/bin",
        ] {
            put(leftover, b"leftover");
        }
        Ok(dir)
    }

    fn stamp(&mut self, exe: &Path, role: &str, version: &str) -> Result<(), String> {
        if self.fail_stamp {
            return Err("the stamp failed".to_owned());
        }
        let mut bytes = fs::read(exe).map_err(|e| e.to_string())?;
        bytes.extend_from_slice(format!("|{role} {version}").as_bytes());
        fs::write(exe, bytes).map_err(|e| e.to_string())?;
        let name = exe.file_name().unwrap().to_string_lossy().into_owned();
        self.stamps.push((name, role.to_owned()));
        Ok(())
    }

    fn check(&mut self, paths: &[PathBuf]) -> Result<(), String> {
        let mut read = Vec::new();
        for path in paths {
            let files = if path.is_dir() {
                crate::beta::walk(path)?
                    .iter()
                    .map(|f| path.join(f))
                    .collect()
            } else {
                vec![path.clone()]
            };
            for file in files {
                let bytes = fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
                let name = file.file_name().unwrap().to_string_lossy().into_owned();
                let holds = bytes.windows(BUILDER.len()).any(|w| w == BUILDER);
                if holds || self.dirty.is_some_and(|dirty| name.starts_with(dirty)) {
                    return Err(format!("{}: it names a folder", file.display()));
                }
                read.push(name);
            }
        }
        self.checked.push(read);
        Ok(())
    }

    fn samples(&mut self, _root: &Path) -> Result<Vec<String>, String> {
        Ok(vec![
            "samples/demo/project.atl".to_owned(),
            "samples/demo/scenes/main.atl".to_owned(),
            "samples/native/Cargo.toml".to_owned(),
            "samples/native/project.atl".to_owned(),
        ])
    }
}

/// A repository with a workspace version, the licence documents and a sample (with a Studio
/// autosave folder that is not tracked).
fn repo() -> Fixture {
    Fixture::new()
        .with(
            "Cargo.toml",
            "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .with("LICENSE.md", "# Atlas Engine Licence\n")
        .with("docs/THIRD-PARTY-LICENCES.md", "# Third-party licences\n")
        .with(
            "docs/reference/third-party-licence-texts.txt",
            "MIT licence text\n",
        )
        .with("samples/demo/project.atl", "//! atlas project 1\n{}\n")
        .with("samples/demo/scenes/main.atl", "//! atlas scene 1\n{}\n")
        .with("samples/demo/.atlas/autosave.atl", "autosave\n")
        // a crate of its own needs the engine's source: never in a release
        .with("samples/native/Cargo.toml", "[package]\n")
        .with("samples/native/project.atl", "//! atlas project 1\n{}\n")
}

fn version_dir(root: &Path, version: &str) -> PathBuf {
    root.join("dist").join("beta").join(version)
}

/// Every entry of the payload of `version`, by name.
fn payload(root: &Path, version: &str) -> BTreeMap<String, Vec<u8>> {
    let path = version_dir(root, version).join(format!("atlas-{version}.zip"));
    let file = fs::File::open(&path).unwrap();
    let mut zip = ZipReader::open("payload", file, ZipLimits::default()).unwrap();
    let names: Vec<String> = zip
        .entries()
        .iter()
        .map(|e| e.name.as_str().to_owned())
        .collect();
    let mut out = BTreeMap::new();
    for (index, name) in names.into_iter().enumerate() {
        let mut bytes = Vec::new();
        zip.extract(index, &mut bytes).unwrap();
        out.insert(name, bytes);
    }
    out
}

/// Every file under `root` but `target/`, with its bytes, by its `/` path.
fn snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if rel == "target" {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.insert(rel, fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn payload_holds_only_the_allow_list() {
    let fixture = repo();
    make(fixture.root(), V1, "2026-12-11", &mut Fake::default()).unwrap();
    let names: Vec<String> = payload(fixture.root(), V1).into_keys().collect();
    assert_eq!(
        names,
        [
            "THIRD-PARTY-NOTICES.txt",
            "atlas-mcp.exe",
            "atlas-runner.exe",
            "atlas-studio.exe",
            "atlas.exe",
            "hub/atlas-hub.exe",
            "release.atl",
            "runners/windows-arm64/atlas-runner.exe",
            "runners/windows-x86/atlas-runner.exe",
            "samples/demo/project.atl",
            "samples/demo/scenes/main.atl",
        ]
    );
    let allowed: Vec<String> = names
        .iter()
        .filter(|n| *n != RELEASE_FILE)
        .cloned()
        .collect();
    assert_eq!(check_clean(&allowed), Ok(()));
    for leftover in [
        "atlas_studio.pdb",
        "atlas-studio.d",
        "atlas.exp",
        "atlas.lib",
        "deps/libatlas_core.rlib",
        "incremental/atlas_studio-1/s-1/query-cache.bin",
        "samples/demo/.atlas/autosave.atl",
        "samples/demo/notes.pdb",
        "samples/demo/target/debug/x.exe",
        "readme.txt",
        "samples/README.md",
        "hub/other.exe",
    ] {
        let mut list = allowed.clone();
        list.push(leftover.to_owned());
        let refused = check_clean(&list).unwrap_err();
        assert!(refused.contains(leftover), "{leftover}: {refused}");
    }
}

#[test]
fn version_must_be_a_prerelease_of_the_workspace() {
    for good in ["0.1.0-beta.1", "0.1.0-beta.2", "0.1.0-beta.65535"] {
        assert_eq!(check_version(good, "0.1.0"), Ok(()), "{good}");
    }
    for bad in [
        "0.1.0",
        "0.2.0-beta.1",
        "0.1.1-beta.1",
        "0.1.0-rc.1",
        "0.1.0-beta",
        "0.1.0-beta.0",
        "0.1.0-beta.01",
        "0.1.0-beta.65536",
        "0.1.0-beta.1.2",
        "0.1.0-beta.x",
        "",
    ] {
        assert!(check_version(bad, "0.1.0").is_err(), "{bad}");
    }
    let manifest = "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.3.2\"\n\n[workspace.dependencies]\nx = { version = \"1.0.0\" }\n";
    assert_eq!(workspace_version(manifest).as_deref(), Some("0.3.2"));
    assert_eq!(
        workspace_version("[package]\nversion = \"9.9.9\"\n").as_deref(),
        None
    );
    let fixture = repo();
    let mut fake = Fake::default();
    assert!(make(fixture.root(), "0.2.0-beta.1", "2026-12-11", &mut fake).is_err());
    assert_eq!(fake.builds, 0, "a refused version builds nothing");
    assert!(!fixture.root().join("dist").exists());
}

#[test]
fn existing_version_is_refused() {
    let fixture = repo();
    make(fixture.root(), V1, "2026-12-11", &mut Fake::default()).unwrap();
    let before = snapshot(fixture.root());
    let mut fake = Fake::default();
    let refused = make(fixture.root(), V1, "2026-12-11", &mut fake).unwrap_err();
    assert!(refused.contains("exists"), "{refused}");
    assert_eq!(fake.builds, 0, "a refused version builds nothing");
    assert_eq!(snapshot(fixture.root()), before);
}

#[test]
fn hub_copy_is_stamped_atlas_hub() {
    let fixture = repo();
    let mut fake = Fake::default();
    make(fixture.root(), V1, "2026-12-11", &mut fake).unwrap();
    let files = payload(fixture.root(), V1);
    let text = |name: &str| String::from_utf8(files[name].clone()).unwrap();
    assert_eq!(
        text("hub/atlas-hub.exe"),
        "exe:atlas-studio.exe|hub 0.1.0-beta.1"
    );
    assert_eq!(
        text("atlas-studio.exe"),
        "exe:atlas-studio.exe|studio 0.1.0-beta.1"
    );
    assert_eq!(text("atlas.exe"), "exe:atlas.exe|cli 0.1.0-beta.1");
    assert_eq!(text("atlas-mcp.exe"), "exe:atlas-mcp.exe");
    assert_eq!(text("atlas-runner.exe"), "exe:atlas-runner.exe");
    let roles: Vec<&str> = fake.stamps.iter().map(|(_, role)| role.as_str()).collect();
    assert_eq!(roles.iter().filter(|r| **r == "hub").count(), 1);

    let release = Release::parse(RELEASE_FILE, &text(RELEASE_FILE)).unwrap();
    assert_eq!(release.version, V1);
    assert_eq!(release.channel, "beta");
    assert_eq!(release.date, "2026-12-11");

    let dir = version_dir(fixture.root(), V1);
    let zip = fs::read(dir.join(format!("atlas-{V1}.zip"))).unwrap();
    let setup = fs::read(dir.join(format!("AtlasSetup-{V1}.exe"))).unwrap();
    let stamped_setup = b"exe:atlas-studio.exe|setup 0.1.0-beta.1";
    assert_eq!(&setup[..stamped_setup.len()], stamped_setup);
    let trailer = SetupTrailer::parse(&setup).unwrap();
    assert_eq!(trailer.length, zip.len() as u64);
    assert_eq!(trailer.sha256, atlas_history::sha256(&zip));
    assert_eq!(
        &setup[stamped_setup.len()..setup.len() - TRAILER_LEN],
        &zip[..]
    );

    let channel_text = fs::read_to_string(dir.join(CHANNEL_FILE)).unwrap();
    let channel = Channel::parse(CHANNEL_FILE, &channel_text).unwrap();
    let beta = channel.newest("beta").unwrap();
    assert_eq!(beta.version, V1);
    assert_eq!(beta.payload, format!("atlas-{V1}.zip"));
    assert_eq!(beta.size, zip.len() as u64);
    assert_eq!(beta.sha256, atlas_history::sha256(&zip));
    assert_eq!(
        beta.release_sha256,
        atlas_history::sha256(&files[RELEASE_FILE])
    );
}

#[test]
fn nothing_is_written_outside_dist() {
    let fixture = repo();
    let before = snapshot(fixture.root());
    let made = make(fixture.root(), V1, "2026-12-11", &mut Fake::default()).unwrap();
    let after = snapshot(fixture.root());
    let changed: Vec<&String> = after
        .iter()
        .filter(|(path, bytes)| before.get(*path) != Some(*bytes))
        .map(|(path, _)| path)
        .collect();
    assert_eq!(
        changed,
        [
            "dist/beta/0.1.0-beta.1/AtlasSetup-0.1.0-beta.1.exe",
            "dist/beta/0.1.0-beta.1/atlas-0.1.0-beta.1.zip",
            "dist/beta/0.1.0-beta.1/channel.atl",
            "dist/beta/channel.atl",
        ]
    );
    assert!(before.keys().all(|path| after.contains_key(path)));
    assert!(
        !fixture.root().join("target").join("beta").exists(),
        "the staging folder is removed"
    );
    let named: Vec<PathBuf> = made.iter().map(|p| p.path.clone()).collect();
    let dir = version_dir(fixture.root(), V1);
    assert_eq!(
        named,
        [
            dir.join(CHANNEL_FILE),
            dir.join(format!("atlas-{V1}.zip")),
            dir.join(format!("AtlasSetup-{V1}.exe")),
        ]
    );
    for product in &made {
        let bytes = fs::read(&product.path).unwrap();
        assert_eq!(product.size, bytes.len() as u64);
        assert_eq!(product.sha256, atlas_history::sha256(&bytes));
    }
}

/// A payload the installer refuses never becomes a product (2026-12-12: beta.2 was built and
/// could not be installed, L-install-16).
#[test]
fn a_payload_that_does_not_install_is_no_product() {
    let fixture = repo();
    let made = make(fixture.root(), V1, "2026-12-11", &mut Fake::default()).unwrap();
    let zip = &made[1].path;
    let scratch = fixture.root().join("trial");
    assert_eq!(check_installs(zip, &scratch, V1, "2026-12-11"), Ok(()));
    assert!(!scratch.exists(), "the trial install is removed");
    fs::write(zip, b"not a zip").unwrap();
    let refused = check_installs(zip, &scratch, V1, "2026-12-11").unwrap_err();
    assert!(refused.contains("does not install"), "{refused}");
    assert!(!scratch.exists());
}

#[test]
fn a_failed_run_leaves_no_version_folder() {
    let fixture = repo();
    let before = snapshot(fixture.root());
    let mut fake = Fake {
        fail_stamp: true,
        ..Fake::default()
    };
    let refused = make(fixture.root(), V1, "2026-12-11", &mut fake).unwrap_err();
    assert!(refused.contains("the stamp failed"), "{refused}");
    assert_eq!(snapshot(fixture.root()), before);
    assert!(!fixture.root().join("target").join("beta").exists());
}

#[test]
fn the_folder_source_copy_follows_the_newest() {
    let fixture = repo();
    let top = fixture.root().join("dist").join("beta").join(CHANNEL_FILE);
    let newest = |path: &Path| {
        let text = fs::read_to_string(path).unwrap();
        Channel::parse(CHANNEL_FILE, &text).unwrap().channels[0]
            .version
            .clone()
    };
    make(
        fixture.root(),
        "0.1.0-beta.2",
        "2026-12-11",
        &mut Fake::default(),
    )
    .unwrap();
    assert_eq!(newest(&top), "0.1.0-beta.2");
    make(
        fixture.root(),
        "0.1.0-beta.1",
        "2026-12-11",
        &mut Fake::default(),
    )
    .unwrap();
    assert_eq!(
        newest(&top),
        "0.1.0-beta.2",
        "an older build keeps the newest"
    );
    make(
        fixture.root(),
        "0.1.0-beta.10",
        "2026-12-11",
        &mut Fake::default(),
    )
    .unwrap();
    assert_eq!(newest(&top), "0.1.0-beta.10", "by number, not by text");
}

#[test]
fn the_command_needs_a_version_before_it_locks_or_builds() {
    let fixture = repo();
    for args in [
        Vec::new(),
        vec!["--version".to_owned()],
        vec!["--version".to_owned(), "--x".to_owned()],
        vec!["0.1.0-beta.1".to_owned()],
    ] {
        let refused = crate::beta::run(&fixture.repo(), &args).unwrap_err();
        assert!(refused.starts_with("usage: atlas-ci beta"), "{refused}");
    }
    assert!(!fixture.root().join("dist").exists());
}

#[test]
fn a_late_failure_removes_the_version_folder() {
    let fixture = repo();
    // A folder where the folder source's channel.atl goes: the last write fails.
    fs::create_dir_all(fixture.root().join("dist/beta").join(CHANNEL_FILE)).unwrap();
    let refused = make(fixture.root(), V1, "2026-12-11", &mut Fake::default()).unwrap_err();
    assert!(refused.contains("cannot write"), "{refused}");
    assert!(!version_dir(fixture.root(), V1).exists());
    assert!(!fixture.root().join("target").join("beta").exists());
}

/// Everything handed out is read for what must not be in it (L-ci-59): the release folder and the
/// setup's program before the products are made, then the three products.
#[test]
fn every_file_handed_out_is_checked() {
    let fixture = repo();
    let mut fake = Fake::default();
    make(fixture.root(), V1, "2026-12-11", &mut fake).unwrap();
    assert_eq!(
        fake.checked,
        [
            vec![
                "THIRD-PARTY-NOTICES.txt",
                "atlas-mcp.exe",
                "atlas-runner.exe",
                "atlas-studio.exe",
                "atlas.exe",
                "atlas-hub.exe",
                "atlas-runner.exe",
                "atlas-runner.exe",
                "project.atl",
                "main.atl",
                "AtlasSetup-0.1.0-beta.1.exe",
            ],
            vec![
                "atlas-0.1.0-beta.1.zip",
                "AtlasSetup-0.1.0-beta.1.exe",
                "channel.atl",
            ],
        ]
    );
}

#[test]
fn a_file_with_a_fault_is_named_and_makes_no_product() {
    let fixture = repo();
    make(fixture.root(), V1, "2026-12-11", &mut Fake::default()).unwrap();
    let v2 = "0.1.0-beta.2";
    let refused_with = |fake: &mut Fake, file: &str| {
        let before = snapshot(fixture.root());
        let refused = make(fixture.root(), v2, "2026-12-11", fake).unwrap_err();
        assert!(refused.contains(file), "{file}: {refused}");
        assert_eq!(
            snapshot(fixture.root()),
            before,
            "no product, and the folder source still names the last one"
        );
    };
    for dirty in ["atlas-hub.exe", "atlas-0.1.0", "AtlasSetup", "channel.atl"] {
        let mut fake = Fake {
            dirty: Some(dirty),
            ..Fake::default()
        };
        refused_with(&mut fake, dirty);
    }
    fixture.write(
        "samples/demo/project.atl",
        b"//! atlas project 1\n{ from: \"c:/users/ana/x\" }\n",
    );
    refused_with(&mut Fake::default(), "project.atl");
}

#[test]
fn the_release_programs_and_the_check_come_from_the_one_home_of_the_flags() {
    let build = crate::beta::build_command(Path::new("t"), Path::new("t/out"));
    assert_eq!(
        build.args.join(" "),
        "run --locked -p atlas-cli --example release_engine -- build t t/out beta"
    );
    let check = crate::beta::check_command(&[PathBuf::from("a b"), PathBuf::from("c")]);
    let last: Vec<&str> = check
        .args
        .iter()
        .rev()
        .take(3)
        .map(String::as_str)
        .collect();
    assert_eq!(last, ["c", "a b", "check"]);
    assert!(check.args.iter().any(|a| a == "release_engine"));
}
