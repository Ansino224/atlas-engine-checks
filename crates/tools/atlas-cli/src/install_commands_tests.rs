//! Tests of `atlas install` (INS-4). Every place is a folder of the test's own and the registry
//! is a `MemoryRegistry` under a test key: no test installs into the person's profile, Start menu
//! or uninstall key.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use atlas_install::{
    write_payload, Channel, ChannelEntry, Fetch, FetchError, FetchRequest, Fetched,
    InstalledRelease, InstalledState, MemoryRegistry, Places, RegValue, Registry, RelPath, Release,
    SignIn, Token, Watch, ZipWriter,
};

use super::{
    inside, install_with, places_from, residue_with, source_with, uninstall_with,
    update_check_with, InstallArgs, SourceAction, SourceArgs, UninstallArgs,
};
use crate::testutil::Scratch;
use crate::update_commands::{rollback_with, update_request, update_with};
use crate::{execute, parse_args, Command};

/// As [`KEY`].
const CLASSES: &str = r"HKCU\Software\AtlasEngineTest\Classes";
const KEY: &str = r"HKCU\Software\AtlasEngineTest\Uninstall\AtlasEngine";
const VERSION: &str = "0.1.0-beta.1";

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// A payload zip of one release, written under `dir`.
fn payload(dir: &Path) -> PathBuf {
    payload_of(dir, VERSION)
}

/// [`payload`] of the release `version`.
fn payload_of(dir: &Path, version: &str) -> PathBuf {
    let folder = dir.join("release");
    let files = [
        ("hub/atlas-hub.exe", &b"MZ hub"[..]),
        ("atlas.exe", &b"MZ command line"[..]),
    ];
    for (path, bytes) in files {
        let full = RelPath::new(path).unwrap().on(&folder);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, bytes).unwrap();
    }
    let zip_path = dir.join(format!("atlas-{version}.zip"));
    let mut zip = ZipWriter::new("payload", File::create(&zip_path).unwrap());
    let release = Release {
        version: version.to_owned(),
        channel: "beta".to_owned(),
        date: "2026-12-07".to_owned(),
        files: Vec::new(),
    };
    let paths: Vec<RelPath> = files
        .iter()
        .map(|(p, _)| RelPath::new(p).unwrap())
        .collect();
    write_payload(&mut zip, &folder, release, &paths).unwrap();
    zip.finish().unwrap();
    zip_path
}

/// The places of a machine of the test's own under `dir`.
pub(super) fn places(dir: &Path) -> Places {
    let start_menu = dir.join("Start Menu");
    fs::create_dir_all(&start_menu).unwrap();
    fs::create_dir_all(dir.join("Local")).unwrap();
    Places {
        root: dir.join("Local").join("Atlas"),
        start_menu,
        uninstall_key: KEY.to_owned(),
        classes_key: CLASSES.to_owned(),
        system_folders: vec![dir.join("Windows")],
        user_folders: vec![dir.join("Local")],
    }
}

#[test]
fn install_command_parses() {
    assert_eq!(
        parse_args(&args(&[
            "install", "--from", "a.zip", "--root", "r", "--yes"
        ]))
        .unwrap(),
        Command::Install(InstallArgs {
            from: "a.zip".into(),
            root: Some("r".into()),
            yes: true,
        })
    );
    assert_eq!(
        parse_args(&args(&["install", "--from", "dist"])).unwrap(),
        Command::Install(InstallArgs {
            from: "dist".into(),
            root: None,
            yes: false,
        })
    );
    for bad in [
        &["install"][..],
        &["install", "--from"],
        &["install", "--root", "r"],
        &["install", "--from", "a", "--from", "b"],
        &["install", "--from", "a", "--quiet"],
        &["install", "a.zip"],
    ] {
        let error = parse_args(&args(bad)).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-CLI-0001", "{bad:?}");
    }
}

#[test]
fn install_places_follow_the_environment() {
    let var = |name: &str| {
        let value = match name {
            "LOCALAPPDATA" => r"C:\Users\p\AppData\Local",
            "APPDATA" => r"C:\Users\p\AppData\Roaming",
            "USERPROFILE" => r"C:\Users\p",
            "SystemRoot" => r"C:\Windows",
            "ProgramFiles" => r"C:\Program Files",
            "ProgramData" => "",
            _ => return None,
        };
        Some(value.to_owned())
    };
    let places = places_from(None, &var).unwrap();
    assert_eq!(
        places.root,
        Path::new(r"C:\Users\p\AppData\Local").join("Atlas Engine")
    );
    assert_eq!(
        places.start_menu,
        Path::new(r"C:\Users\p\AppData\Roaming")
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
    );
    assert_eq!(places.uninstall_key, atlas_install::UNINSTALL_KEY);
    assert_eq!(
        places.system_folders,
        [
            PathBuf::from(r"C:\Windows"),
            PathBuf::from(r"C:\Program Files")
        ]
    );
    assert_eq!(
        places.user_folders,
        [
            PathBuf::from(r"C:\Users\p"),
            PathBuf::from(r"C:\Users\p\AppData\Local"),
            PathBuf::from(r"C:\Users\p\AppData\Roaming"),
        ]
    );
    let given = places_from(Some(PathBuf::from(r"D:\Tools\Atlas")), &var).unwrap();
    assert_eq!(given.root, PathBuf::from(r"D:\Tools\Atlas"));
    let none = |_: &str| None;
    let error = places_from(None, &none).unwrap_err();
    assert!(error.to_string().contains("LOCALAPPDATA"), "{error}");
    let error = places_from(Some(PathBuf::from("r")), &none).unwrap_err();
    assert!(error.to_string().contains("APPDATA"), "{error}");
}

#[cfg(windows)]
#[test]
fn install_command_installs_into_the_given_places() {
    let scratch = Scratch::new();
    let zip = payload(scratch.path());
    let places = places(scratch.path());
    let root = places.root.clone();
    let link = places.start_menu.join("Atlas Hub.lnk");
    let mut registry = MemoryRegistry::new();
    let args = InstallArgs {
        from: "atlas-0.1.0-beta.1.zip".into(),
        root: None,
        yes: false,
    };
    let outcome = install_with(scratch.path(), &args, places, &mut registry, "2026-12-07");
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert_eq!(
        outcome.stdout,
        [
            format!("atlas install: {VERSION} installed in {}", root.display()),
            format!("  Start menu: {}", link.display()),
            format!("  Settings > Apps: {KEY}"),
            "  .atl files: open in Atlas".to_owned(),
        ]
    );
    assert!(zip.is_file());
    assert!(root
        .join("engines")
        .join(VERSION)
        .join("atlas.exe")
        .is_file());
    assert!(link.is_file());
    assert_eq!(
        registry.value(KEY, "Publisher").unwrap(),
        Some(RegValue::Text("Atlas Engine".to_owned()))
    );
}

#[test]
fn install_command_asks_before_adopting() {
    let scratch = Scratch::new();
    payload(scratch.path());
    let places = places(scratch.path());
    fs::create_dir_all(places.root.join("state")).unwrap();
    let mut registry = MemoryRegistry::new();
    let args = InstallArgs {
        from: "atlas-0.1.0-beta.1.zip".into(),
        root: None,
        yes: false,
    };
    let outcome = install_with(scratch.path(), &args, places, &mut registry, "2026-12-07");
    assert_eq!(outcome.code, 2, "{outcome:?}");
    assert!(
        outcome.stderr[0].contains("ATL-INSTALL-0014"),
        "{outcome:?}"
    );
    assert!(registry.is_empty());
}

#[test]
fn help_and_capabilities_name_install() {
    let help = execute(&args(&["help"]), &std::env::temp_dir());
    assert!(
        help.stdout
            .iter()
            .any(|l| l.starts_with("  install --from")),
        "{help:?}"
    );
    let caps = execute(&args(&["capabilities"]), &std::env::temp_dir());
    assert!(caps.stdout.iter().any(|l| l == "install"), "{caps:?}");
}

#[test]
fn uninstall_and_doctor_commands_parse() {
    assert_eq!(
        parse_args(&args(&["uninstall"])).unwrap(),
        Command::Uninstall(UninstallArgs::default())
    );
    assert_eq!(
        parse_args(&args(&[
            "uninstall",
            "--root",
            "r",
            "--dry-run",
            "--keep",
            "caches,release/0.1.0",
            "--remove-settings",
            "--yes",
            "--from-copy",
            "a.exe",
        ]))
        .unwrap(),
        Command::Uninstall(UninstallArgs {
            root: Some("r".into()),
            dry_run: true,
            keep: "caches,release/0.1.0".to_owned(),
            remove_settings: true,
            yes: true,
            from_copy: Some("a.exe".into()),
        })
    );
    assert_eq!(
        parse_args(&args(&["doctor", "--residue", "--root", "r"])).unwrap(),
        Command::Residue {
            root: Some("r".into())
        }
    );
    assert_eq!(
        parse_args(&args(&["doctor", "--residue"])).unwrap(),
        Command::Residue { root: None }
    );
    for (bad, code) in [
        (&["uninstall", "--root"][..], "ATL-CLI-0001"),
        (&["uninstall", "--keep", "a", "--keep", "b"], "ATL-CLI-0001"),
        (&["uninstall", "--quiet"], "ATL-CLI-0001"),
        (
            &["uninstall", "--keep", "settings", "--remove-settings"],
            "ATL-CLI-0001",
        ),
        (&["uninstall", "--keep", "everything"], "ATL-INSTALL-0006"),
        (&["doctor"], "ATL-CLI-0001"),
        (&["doctor", "--residue", "--root"], "ATL-CLI-0001"),
    ] {
        let error = parse_args(&args(bad)).unwrap_err();
        assert_eq!(error.code().to_string(), code, "{bad:?}");
    }
    let copy = UninstallArgs {
        root: Some("r".into()),
        keep: "caches".to_owned(),
        yes: true,
        ..UninstallArgs::default()
    };
    let again = copy.for_copy(Path::new("atlas.exe"));
    let again: Vec<&str> = again.iter().map(String::as_str).collect();
    assert_eq!(
        again,
        [
            "uninstall",
            "--root",
            "r",
            "--keep",
            "caches",
            "--yes",
            "--from-copy",
            "atlas.exe"
        ]
    );
    let back = parse_args(&args(&again)).unwrap();
    assert_eq!(
        back,
        Command::Uninstall(UninstallArgs {
            from_copy: Some("atlas.exe".into()),
            ..copy
        })
    );
}

#[test]
fn program_inside_the_install_folder_runs_from_a_copy() {
    let root = Path::new(r"C:\Users\p\AppData\Local\Atlas");
    assert!(inside(
        &root.join("engines").join("0.1.0").join("atlas.exe"),
        root
    ));
    assert!(inside(
        Path::new(r"c:\users\P\appdata\local\atlas\hub\atlas-hub.exe"),
        root
    ));
    assert!(!inside(
        Path::new(r"C:\Users\p\AppData\Local\Atlas-old\atlas.exe"),
        root
    ));
    assert!(!inside(Path::new(r"D:\Atlas\target\debug\atlas.exe"), root));
}

/// Installs the payload under `dir` into places of its own; returns the places and the watch.
#[cfg(windows)]
fn installed(dir: &Path, registry: &mut MemoryRegistry) -> (Places, atlas_install::Watch) {
    installed_in(dir, places(dir), registry)
}

/// [`installed`] into `places`.
#[cfg(windows)]
pub(super) fn installed_in(
    dir: &Path,
    places: Places,
    registry: &mut MemoryRegistry,
) -> (Places, atlas_install::Watch) {
    payload(dir);
    let args = InstallArgs {
        from: "atlas-0.1.0-beta.1.zip".into(),
        root: None,
        yes: false,
    };
    let outcome = install_with(dir, &args, places.clone(), registry, "2026-12-11");
    assert_eq!(outcome.code, 0, "{outcome:?}");
    let watch = Watch::of(&places, &dir.join("Roaming"));
    (places, watch)
}

#[cfg(windows)]
#[test]
fn uninstall_without_yes_prints_the_plan_and_removes_nothing() {
    let scratch = Scratch::new();
    let mut registry = MemoryRegistry::new();
    let (places, watch) = installed(scratch.path(), &mut registry);
    let before = registry.clone();
    let outcome = uninstall_with(
        &UninstallArgs::default(),
        &places.root,
        Vec::new(),
        watch.clone(),
        &mut registry,
    );
    assert_eq!(outcome.code, 1, "{outcome:?}");
    assert!(outcome
        .stdout
        .iter()
        .any(|l| l == "remove file hub/atlas-hub.exe (6 bytes)"));
    assert!(outcome.stdout.iter().any(|l| l == "keep group settings"));
    assert!(outcome.stdout.last().unwrap().contains("--yes"));
    assert_eq!(registry, before);
    let residue = residue_with(&places.root, &watch, &registry);
    assert_eq!(residue.stdout, ["atlas doctor --residue: nothing left"]);
    assert_eq!(residue.code, 0);
}

#[cfg(windows)]
#[test]
fn uninstall_command_keeps_settings_unless_asked() {
    let scratch = Scratch::new();
    let mut registry = MemoryRegistry::new();
    let (places, watch) = installed(scratch.path(), &mut registry);
    let prefs = places.root.join("config").join("preferences.atl");
    fs::write(&prefs, "prefs").unwrap();
    let yes = UninstallArgs {
        yes: true,
        ..UninstallArgs::default()
    };
    let outcome = uninstall_with(&yes, &places.root, Vec::new(), watch.clone(), &mut registry);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert!(outcome.stdout.iter().any(|l| l == "  kept settings"));
    assert_eq!(fs::read_to_string(&prefs).unwrap(), "prefs");
    assert!(registry.is_empty(), "{registry:?}");
    let residue = residue_with(&places.root, &watch, &registry);
    assert_eq!(residue.code, 0, "{residue:?}");

    let all = UninstallArgs {
        yes: true,
        remove_settings: true,
        ..UninstallArgs::default()
    };
    let outcome = uninstall_with(&all, &places.root, Vec::new(), watch.clone(), &mut registry);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert!(!places.root.exists());
    let residue = residue_with(&places.root, &watch, &registry);
    assert_eq!(residue.stdout, ["atlas doctor --residue: nothing left"]);
}

#[test]
fn doctor_reports_what_is_left() {
    let scratch = Scratch::new();
    let root = scratch.path().join("Atlas");
    fs::create_dir_all(root.join("cache")).unwrap();
    let places = places(scratch.path());
    let watch = Watch::of(&places, &scratch.path().join("Roaming"));
    let mut registry = MemoryRegistry::new();
    registry.set(KEY, "DisplayName", "Atlas Engine");
    let residue = residue_with(&root, &watch, &registry);
    assert_eq!(residue.code, 1, "{residue:?}");
    assert_eq!(
        residue.stdout,
        [
            "left cache".to_owned(),
            format!("registry left {KEY} value DisplayName"),
        ]
    );
}

#[test]
fn help_and_capabilities_name_uninstall_and_doctor() {
    let help = execute(&args(&["help"]), &std::env::temp_dir());
    for start in ["  uninstall [--root", "  doctor --residue"] {
        assert!(help.stdout.iter().any(|l| l.starts_with(start)), "{help:?}");
    }
    let caps = execute(&args(&["capabilities"]), &std::env::temp_dir());
    for name in ["uninstall", "doctor --residue"] {
        assert!(caps.stdout.iter().any(|l| l == name), "{caps:?}");
    }
}

#[test]
fn source_and_update_commands_parse() {
    let source = |action: SourceAction, root: Option<&str>| {
        Command::Source(SourceArgs {
            action,
            root: root.map(PathBuf::from),
        })
    };
    let add = |kind: &str, place: &str| SourceAction::Add {
        kind: kind.to_owned(),
        place: place.to_owned(),
    };
    for (line, command) in [
        (
            &["source", "add", "folder", "dist", "--root", "r"][..],
            source(add("folder", "dist"), Some("r")),
        ),
        (
            &["source", "add", "github", "owner/repo"],
            source(add("github", "owner/repo"), None),
        ),
        (&["source", "list"], source(SourceAction::List, None)),
        (
            &["source", "remove", "2"],
            source(SourceAction::Remove(2), None),
        ),
        (&["update", "--check"], Command::UpdateCheck { root: None }),
        (
            &["update"],
            Command::Update {
                rollback: false,
                root: None,
            },
        ),
        (
            &["update", "--rollback", "--root", "r"],
            Command::Update {
                rollback: true,
                root: Some("r".into()),
            },
        ),
        (
            &["update", "--check", "--root", "r"],
            Command::UpdateCheck {
                root: Some("r".into()),
            },
        ),
    ] {
        assert_eq!(parse_args(&args(line)).unwrap(), command, "{line:?}");
    }
    for bad in [
        &["source"][..],
        &["source", "add"],
        &["source", "add", "folder"],
        &["source", "add", "--root", "r"],
        &["source", "list", "x"],
        &["source", "remove"],
        &["source", "remove", "x"],
        &["source", "list", "--root"],
        &["source", "list", "--root", "--x"],
        &["update", "--check", "x"],
        &["update", "--check", "--rollback"],
        &["update", "--yes"],
        &["update", "--root"],
    ] {
        let error = parse_args(&args(bad)).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-CLI-0001", "{bad:?}");
    }
}

/// GitHub as a place that must not be asked, and a person who is not signed in.
struct Nobody;

impl Fetch for Nobody {
    fn get(&mut self, _: &FetchRequest<'_>) -> Result<Fetched, FetchError> {
        panic!("the web was asked")
    }
}

impl SignIn for Nobody {
    fn token(&mut self) -> atlas_core::Result<Token> {
        Err(atlas_core::err!(
            atlas_install::errors::NOT_SIGNED_IN,
            reason = "`gh` is not installed"
        ))
    }
}

#[test]
fn update_check_reports_the_first_source_that_answers() {
    let scratch = Scratch::new();
    let root = scratch.path().join("Atlas");
    let source = |line: &SourceAction| source_with(scratch.path(), &root, line);
    let add = |kind: &str, place: &str| SourceAction::Add {
        kind: kind.to_owned(),
        place: place.to_owned(),
    };
    // Without an install there is nowhere to keep a source.
    let outcome = source(&add("github", "owner/repo"));
    assert_eq!((outcome.code, root.exists()), (2, false), "{outcome:?}");
    let state = InstalledState {
        releases: vec![InstalledRelease {
            version: VERSION.to_owned(),
            folder: RelPath::new("engines/0.1.0-beta.1").unwrap(),
            date: "2026-12-12".to_owned(),
        }],
        default_release: None,
        hub: VERSION.to_owned(),
        sources: Vec::new(),
    };
    scratch.write("Atlas/installed.atl", &state.to_text().unwrap());
    fs::create_dir(root.join("config")).unwrap();
    let outcome = update_check_with(&root, &mut Nobody, &mut Nobody);
    assert_eq!(outcome.code, 2);
    assert!(
        outcome.stderr[0].contains("ATL-INSTALL-0020"),
        "{outcome:?}"
    );
    assert_eq!(
        source(&SourceAction::List).stdout,
        ["atlas source list: no update source is set"]
    );

    assert_eq!(source(&add("github", "owner/repo")).code, 0);
    let outcome = update_check_with(&root, &mut Nobody, &mut Nobody);
    assert_eq!((outcome.code, outcome.stdout.len()), (2, 0), "{outcome:?}");
    assert!(outcome.stderr[0].contains("gh auth login"), "{outcome:?}");

    // A folder given relative to the current one is kept as a full path.
    let offer = |version: &str| {
        let channel = Channel {
            channels: vec![ChannelEntry {
                channel: "beta".to_owned(),
                version: version.to_owned(),
                payload: "atlas.zip".to_owned(),
                size: 10,
                sha256: [0; 32],
                release_sha256: [0; 32],
            }],
        };
        scratch.write("dist/beta/channel.atl", &channel.to_text().unwrap());
    };
    offer("0.1.0-beta.2");
    let folder = scratch.path().join("dist").join("beta");
    assert_eq!(source(&add("folder", "dist/beta")).code, 0);
    let listed = source(&SourceAction::List).stdout;
    assert_eq!(listed[0], "  1. github owner/repo");
    let place = listed[1].strip_prefix("  2. folder ").unwrap();
    assert_eq!(Path::new(place), folder);

    let outcome = update_check_with(&root, &mut Nobody, &mut Nobody);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert_eq!(
        outcome.stdout,
        [format!(
            "atlas update --check: 0.1.0-beta.2 is available from folder {place} (installed: {VERSION})"
        )]
    );
    assert!(
        outcome.stderr[0].contains("github owner/repo"),
        "{outcome:?}"
    );

    let outcome = source(&SourceAction::Remove(1));
    assert_eq!(outcome.stdout, ["atlas source remove: github owner/repo"]);
    offer(VERSION);
    let outcome = update_check_with(&root, &mut Nobody, &mut Nobody);
    assert_eq!(
        (outcome.code, outcome.stdout, outcome.stderr.len()),
        (
            0,
            vec![format!("atlas update --check: up to date ({VERSION})")],
            0
        )
    );
}

/// The folder source and the install tell the same story through the command line: update, up to
/// date, refused while a Studio runs, back, back again refused.
#[cfg(windows)]
#[test]
fn update_and_rollback_say_what_they_did() {
    const NEXT: &str = "0.1.0-beta.2";
    let scratch = Scratch::new();
    let mut registry = MemoryRegistry::new();
    let (places, watch) = installed(scratch.path(), &mut registry);
    let root = places.root.clone();
    let local = scratch.path().join("Person");
    let request = update_request(
        places,
        Some(local.to_string_lossy().into_owned()),
        "2026-12-12".to_owned(),
    );
    let states = [local.join("Atlas Engine"), local.join("Atlas")].map(|f| f.join("state"));
    assert_eq!(request.states, states);
    assert_eq!(request.app_id, "AtlasEngine.Hub");
    let update =
        |registry: &mut MemoryRegistry| update_with(&request, &mut Nobody, &mut Nobody, registry);
    let none = update(&mut registry);
    assert_eq!(none.code, 2);
    assert!(none.stderr[0].contains("ATL-INSTALL-0020"), "{none:?}");

    // The next release, as `atlas-ci beta` leaves it: its payload in the folder of its version.
    let zip = fs::read(payload_of(scratch.path(), NEXT)).unwrap();
    let release = atlas_install::read_release(&scratch.path().join("atlas-0.1.0-beta.2.zip"));
    let release = release.unwrap().to_text().unwrap();
    let channel = Channel {
        channels: vec![ChannelEntry {
            channel: "beta".to_owned(),
            version: NEXT.to_owned(),
            payload: "atlas-0.1.0-beta.2.zip".to_owned(),
            size: zip.len() as u64,
            sha256: atlas_history::sha256(&zip),
            release_sha256: atlas_history::sha256(release.as_bytes()),
        }],
    };
    let offers = scratch.path().join("dist").join("beta");
    fs::create_dir_all(offers.join(NEXT)).unwrap();
    fs::write(offers.join("channel.atl"), channel.to_text().unwrap()).unwrap();
    fs::write(offers.join(NEXT).join("atlas-0.1.0-beta.2.zip"), zip).unwrap();
    let add = SourceAction::Add {
        kind: "folder".to_owned(),
        place: "dist/beta".to_owned(),
    };
    assert_eq!(source_with(scratch.path(), &root, &add).code, 0);

    let state = local.join("Atlas").join("state");
    fs::create_dir_all(state.join("running")).unwrap();
    let held = state.join("running").join("4242.lock");
    fs::write(&held, "projects/game").unwrap();
    let lock = File::open(&held).unwrap();
    lock.lock_shared().unwrap();
    let busy = update(&mut registry);
    assert_eq!(busy.code, 2);
    assert!(busy.stderr[0].contains("projects/game"), "{busy:?}");
    drop(lock);

    let done = update(&mut registry);
    assert_eq!(done.code, 0, "{done:?}");
    assert_eq!(
        done.stdout,
        ["atlas update: 0.1.0-beta.2 is installed and in use"]
    );
    assert_eq!(
        update(&mut registry).stdout,
        ["atlas update: up to date (0.1.0-beta.2)"]
    );
    let back = rollback_with(&request, &mut registry);
    assert_eq!(
        back.stdout,
        [format!(
            "atlas update --rollback: {VERSION} is in use again"
        )]
    );
    let again = rollback_with(&request, &mut registry);
    assert_eq!(again.code, 2);
    assert!(again.stderr[0].contains("ATL-INSTALL-0022"), "{again:?}");
    assert_eq!(residue_with(&root, &watch, &registry).code, 0);
}
