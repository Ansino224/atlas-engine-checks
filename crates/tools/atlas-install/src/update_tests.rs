//! Tests of the update, its journal and the way back (INS-9, sections 7.4 and 7.5 of the beta
//! installer design). Every place is a folder of the test's own and the registry is a
//! `MemoryRegistry` under test keys; the source is a folder, so nothing is sent. A kill is a run
//! that stops between two steps without any clean-up. Windows only: an install writes a shortcut.

use std::fs;
use std::path::{Path, PathBuf};

use crate::install::Step;
use crate::install_tests::{assert_exact, payload, Machine, KEY, V1};
use crate::journal::JOURNAL_FILE;
use crate::running::RunningLock;
use crate::update::{rollback_until, update_until, Probe, Stop};
use crate::{
    read_release, rollback, scan, uninstall, update, Channel, ChannelEntry, Fetch, FetchError,
    FetchRequest, Fetched, Group, Keep, RegValue, Registry, SignIn, Source, Sources, Token,
    UninstallRequest, Update, UpdateRequest, CHANNEL_FILE,
};

pub(crate) const V2: &str = "0.1.0-beta.2";
pub(crate) const V3: &str = "0.1.0-beta.3";
pub(crate) const V4: &str = "0.1.0-beta.4";
const DOWNLOAD: &str = "update/download.zip";

/// The web and the sign-in, which a folder source never asks for.
struct Nobody;

impl Fetch for Nobody {
    fn get(&mut self, _: &FetchRequest<'_>) -> Result<Fetched, FetchError> {
        panic!("the web was asked")
    }
}

impl SignIn for Nobody {
    fn token(&mut self) -> atlas_core::Result<Token> {
        panic!("the sign-in was asked")
    }
}

/// The folder source of `machine`.
pub(crate) fn offers(machine: &Machine) -> PathBuf {
    machine.dir.path().join("offers")
}

/// Offers `version` as `atlas-ci beta` does: the channel file at the top, the payload in the
/// folder of its version.
pub(crate) fn offer(machine: &Machine, version: &str) {
    let inside = offers(machine).join(version);
    fs::create_dir_all(&inside).unwrap();
    let zip = payload(machine.dir.path(), version);
    let name = format!("atlas-{version}.zip");
    fs::copy(&zip, inside.join(&name)).unwrap();
    let bytes = fs::read(&zip).unwrap();
    let text = read_release(&zip).unwrap().to_text().unwrap();
    write_channel(
        machine,
        ChannelEntry {
            channel: "beta".to_owned(),
            version: version.to_owned(),
            payload: name,
            size: bytes.len() as u64,
            sha256: atlas_history::sha256(&bytes),
            release_sha256: atlas_history::sha256(text.as_bytes()),
        },
    );
}

fn write_channel(machine: &Machine, entry: ChannelEntry) {
    let channel = Channel {
        channels: vec![entry],
    };
    let text = channel.to_text().unwrap();
    fs::write(offers(machine).join(CHANNEL_FILE), text).unwrap();
}

fn offered(machine: &Machine) -> ChannelEntry {
    let text = fs::read_to_string(offers(machine).join(CHANNEL_FILE)).unwrap();
    let mut channel = Channel::parse(CHANNEL_FILE, &text).unwrap();
    channel.channels.remove(0)
}

/// A machine with the release V1 installed and the folder source set.
pub(crate) fn machine(name: &str) -> Machine {
    let mut machine = Machine::new(name);
    let zip = payload(machine.dir.path(), V1);
    machine.install(&zip).unwrap();
    let mut sources = Sources::default();
    let place = offers(&machine);
    sources
        .add(Source::new("folder", place.to_str().unwrap()).unwrap())
        .unwrap();
    sources.write(&machine.root).unwrap();
    machine
}

pub(crate) fn request(machine: &Machine) -> UpdateRequest {
    UpdateRequest {
        places: machine.places(),
        app_id: "AtlasEngine.Hub".to_owned(),
        publisher: "Atlas Engine".to_owned(),
        date: "2026-12-12".to_owned(),
        states: Vec::new(),
    }
}

pub(crate) fn run(machine: &mut Machine) -> atlas_core::Result<Update> {
    let request = request(machine);
    update(&request, &mut Nobody, &mut Nobody, &mut machine.registry)
}

/// Updates until just after `stop`, as a process killed there.
pub(crate) fn kill(machine: &mut Machine, stop: Stop) {
    let request = request(machine);
    let probe = Probe {
        stop: Some(stop),
        piece: 64,
    };
    let registry = &mut machine.registry;
    let stopped = update_until(&request, &mut Nobody, &mut Nobody, registry, &probe).unwrap();
    assert!(stopped.is_none(), "{stop:?} stops the run");
}

pub(crate) fn back(machine: &mut Machine) -> atlas_core::Result<crate::Installed> {
    let request = request(machine);
    rollback(&request, &mut machine.registry)
}

pub(crate) fn code<T>(result: atlas_core::Result<T>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(error) => error.code().to_string(),
    }
}

pub(crate) fn hub(machine: &Machine) -> String {
    fs::read_to_string(machine.root.join("hub/atlas-hub.exe")).unwrap()
}

/// The files in `hub/`, sorted.
pub(crate) fn hubs(machine: &Machine) -> Vec<String> {
    let entries = fs::read_dir(machine.root.join("hub")).unwrap();
    let mut names: Vec<String> = entries
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Every file of `folder` with its bytes, sorted by name.
pub(crate) fn tree(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(dir) = folders.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push((path.clone(), fs::read(&path).unwrap()));
            }
        }
    }
    files.sort();
    files
}

/// The install works as it stands, with no repair: the default release is whole and the Hub is
/// the one of one of `versions`. It holds at every moment, also between the steps of an update.
pub(crate) fn assert_works(machine: &Machine, versions: &[&str], at: &str) {
    let default = machine.installed().default_release.unwrap();
    assert!(versions.contains(&default.as_str()), "{at}: {default}");
    let group = Group::Release(default);
    let manifest = machine.manifest();
    let release = manifest.groups().iter().find(|e| e.group == group).unwrap();
    for file in &release.files {
        let bytes = fs::read(file.path.on(&machine.root)).unwrap();
        assert_eq!(atlas_history::sha256(&bytes), file.sha256, "{at}");
    }
    let hub = hub(machine);
    let known = versions.iter().any(|v| hub == format!("MZ hub {v}"));
    assert!(known, "{at}: {hub}");
}

/// The install is exactly the one of `version`, with nothing of an update left but the Hub
/// `kept` to go back to.
pub(crate) fn assert_at(machine: &Machine, version: &str, kept: Option<&str>, at: &str) {
    assert_works(machine, &[version], at);
    assert_exact(machine);
    assert_eq!(machine.installed().hub, version, "{at}");
    let mut names = vec!["atlas-hub.exe".to_owned()];
    names.extend(kept.map(|v| format!("atlas-hub.{v}.exe")));
    names.sort();
    assert_eq!(hubs(machine), names, "{at}");
    let work: Vec<PathBuf> = fs::read_dir(machine.root.join("update"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| !p.ends_with(".atlas-root"))
        .collect();
    assert!(work.is_empty(), "{at}: {work:?}");
    assert_eq!(
        machine.registry.value(KEY, "DisplayVersion").unwrap(),
        Some(RegValue::Text(version.to_owned())),
        "{at}"
    );
}

pub(crate) fn stops() -> Vec<Stop> {
    let mut stops = vec![Stop::Journal, Stop::Downloaded, Stop::Apply];
    stops.extend(Step::ALL.map(Stop::Install));
    stops.push(Stop::Installed);
    stops
}

/// Whether a run killed at `stop` had a whole, checked download and began to install it.
pub(crate) fn applying(stop: Stop) -> bool {
    !matches!(stop, Stop::Journal | Stop::Downloaded)
}

#[test]
fn update_installs_beside_and_removes_nothing() {
    let mut machine = machine("update-beside");
    let settings = machine.root.join("config").join("preferences.atl");
    fs::write(&settings, "mine").unwrap();
    let mut releases = Vec::new();
    let mut before = V1;
    for version in [V2, V3, V4] {
        let folder = machine.root.join("engines").join(before);
        releases.push((folder.clone(), tree(&folder)));
        offer(&machine, version);
        let done = run(&mut machine).unwrap();
        assert_eq!(done.installed.unwrap().version, version);
        assert!(!done.finished && done.undone.is_none());
        for (folder, files) in &releases {
            assert_eq!(&tree(folder), files, "{} is as it was", folder.display());
        }
        assert_at(&machine, version, Some(before), version);
        before = version;
    }
    let releases = machine.installed().releases;
    let versions: Vec<&str> = releases.iter().map(|r| r.version.as_str()).collect();
    assert_eq!(versions, [V1, V2, V3, V4]);
    // The same offer again changes nothing.
    let all = tree(&machine.root);
    let done = run(&mut machine).unwrap();
    assert!(done.installed.is_none());
    assert!(done.check.unwrap().offered.is_some());
    assert_eq!(tree(&machine.root), all);
    assert_eq!(fs::read_to_string(&settings).unwrap(), "mine");
}

#[test]
fn killed_update_finishes_or_undoes_at_every_step() {
    for stop in stops() {
        let at = format!("{stop:?}");
        let mut machine = machine("killed-update");
        offer(&machine, V2);
        run(&mut machine).unwrap();
        offer(&machine, V3);
        kill(&mut machine, stop);
        assert_works(&machine, &[V2, V3], &at);
        let first = tree(&machine.root.join("engines").join(V1));
        if applying(stop) {
            // What is there finishes by itself: the source is gone.
            fs::remove_dir_all(offers(&machine)).unwrap();
        }
        let done = run(&mut machine).unwrap();
        assert_eq!(done.installed.unwrap().version, V3, "{at}");
        assert_eq!(done.finished, applying(stop), "{at}");
        assert_at(&machine, V3, Some(V2), &at);
        assert_eq!(tree(&machine.root.join("engines").join(V1)), first, "{at}");
        assert_eq!(back(&mut machine).unwrap().version, V2, "{at}");
        assert_at(&machine, V2, None, &at);
    }
}

#[test]
fn killed_update_without_its_download_is_undone() {
    for stop in stops() {
        let at = format!("{stop:?}");
        let mut machine = machine("undone-update");
        offer(&machine, V2);
        kill(&mut machine, stop);
        // The download is damaged after the kill, and there is no other.
        let download = machine.root.join(DOWNLOAD);
        if download.exists() {
            fs::write(&download, "damaged").unwrap();
        }
        fs::remove_dir_all(offers(&machine)).unwrap();
        let moved = machine.root.join("engines").join(V2).exists();
        let done = run(&mut machine).unwrap();
        if moved {
            // The release stood beside already: it needs no download.
            assert_eq!(done.installed.unwrap().version, V2, "{at}");
            assert_at(&machine, V2, Some(V1), &at);
            continue;
        }
        assert_eq!(done.undone.is_some(), applying(stop), "{at}");
        assert!(done.installed.is_none(), "{at}");
        assert_eq!(done.check.unwrap().failed.len(), 1, "{at}");
        assert_works(&machine, &[V1], &at);
        if applying(stop) {
            assert_at(&machine, V1, None, &at);
        }
        // The next offer installs as ever.
        offer(&machine, V3);
        assert_eq!(run(&mut machine).unwrap().installed.unwrap().version, V3);
        assert_at(&machine, V3, Some(V1), &at);
    }
}

#[test]
fn a_release_damaged_by_a_kill_is_undone() {
    for step in [
        Step::Moved,
        Step::ReadOnly,
        Step::HubKept,
        Step::Hub,
        Step::Key,
    ] {
        let at = format!("{step:?}");
        let mut machine = machine("damaged-update");
        offer(&machine, V2);
        kill(&mut machine, Stop::Install(step));
        let file = machine.root.join("engines").join(V2).join("atlas.exe");
        fs::remove_file(&file).unwrap();
        fs::write(&file, "half").unwrap();
        fs::remove_dir_all(offers(&machine)).unwrap();
        let done = run(&mut machine).unwrap();
        assert!(done.undone.is_some() && done.installed.is_none(), "{at}");
        assert!(!file.exists(), "{at}");
        assert_at(&machine, V1, None, &at);
    }
    // Killed after the switch and damaged then: the release before is the default again.
    let mut machine = machine("damaged-default");
    offer(&machine, V2);
    kill(&mut machine, Stop::Install(Step::State));
    let file = machine.root.join("engines").join(V2).join("atlas.exe");
    fs::remove_file(&file).unwrap();
    fs::write(&file, "half").unwrap();
    assert!(run(&mut machine).unwrap().undone.is_some());
    assert_at(&machine, V2, Some(V1), "made again");
}

#[test]
fn rollback_restores_default_and_hub() {
    let mut machine = machine("rollback");
    offer(&machine, V2);
    run(&mut machine).unwrap();
    let engines = tree(&machine.root.join("engines"));
    assert_eq!(hub(&machine), format!("MZ hub {V2}"));
    let done = back(&mut machine).unwrap();
    assert_eq!(done.version, V1);
    assert_at(&machine, V1, None, "rolled back");
    assert_eq!(tree(&machine.root.join("engines")), engines);
    let state = machine.installed();
    assert_eq!(state.releases.len(), 2);
    assert_eq!(state.releases[0].version, V1);
    assert_eq!(state.releases[0].date, "2026-12-07", "its own day");
    // Once only.
    let error = back(&mut machine).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0022", "{error}");
    assert_at(&machine, V1, None, "refused");
    // An update goes to the newer one again, from the disk.
    fs::remove_dir_all(offers(&machine).join(V2)).unwrap();
    let done = run(&mut machine).unwrap();
    assert_eq!(done.installed.unwrap().version, V2);
    assert_at(&machine, V2, Some(V1), "forward");
    assert_eq!(tree(&machine.root.join("engines")), engines);
}

#[test]
fn killed_rollback_finishes_at_every_step() {
    for stop in stops().into_iter().filter(|stop| applying(*stop)) {
        for by_update in [false, true] {
            let at = format!("{stop:?} {by_update}");
            let mut machine = machine("killed-rollback");
            offer(&machine, V2);
            run(&mut machine).unwrap();
            let request = request(&machine);
            let stopped = rollback_until(&request, &mut machine.registry, Some(stop)).unwrap();
            assert!(stopped.is_none(), "{at}");
            assert_works(&machine, &[V1, V2], &at);
            if by_update {
                // It ends what was asked, and does not go forward again in the same run.
                let done = run(&mut machine).unwrap();
                assert!(done.finished, "{at}");
                assert_eq!(done.installed.unwrap().version, V1, "{at}");
            } else {
                assert_eq!(back(&mut machine).unwrap().version, V1, "{at}");
            }
            assert_at(&machine, V1, None, &at);
        }
    }
}

#[test]
fn rollback_needs_the_release_before() {
    let mut alone = machine("rollback-none");
    assert_eq!(code(back(&mut alone)), "ATL-INSTALL-0022");
    offer(&alone, V2);
    run(&mut alone).unwrap();
    // The release before is uninstalled.
    let removal = UninstallRequest {
        root: alone.root.clone(),
        keep: Keep::parse(&format!("release/{V2},hub,caches,settings")).unwrap(),
        projects: Vec::new(),
        traces: alone.watch(),
        states: Vec::new(),
    };
    uninstall(&removal, &mut alone.registry).unwrap();
    let error = back(&mut alone).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0022");
    assert!(error.to_string().contains(V1), "{error}");
    assert_works(&alone, &[V2], "refused");
    // A release before that lost a file is not gone back to.
    let mut damaged = machine("rollback-damaged");
    offer(&damaged, V2);
    run(&mut damaged).unwrap();
    fs::remove_file(damaged.root.join("engines").join(V1).join("atlas.exe")).unwrap();
    assert_eq!(code(back(&mut damaged)), "ATL-INSTALL-0010");
    assert_works(&damaged, &[V2], "damaged");
    assert!(!damaged.root.join(JOURNAL_FILE).exists());
    // Nor does it stop the next update.
    offer(&damaged, V3);
    let done = run(&mut damaged).unwrap();
    assert_eq!(done.installed.unwrap().version, V3);
    assert_works(&damaged, &[V3], "updated");
}

#[test]
fn update_refuses_while_a_studio_runs() {
    let mut machine = machine("update-running");
    offer(&machine, V2);
    let before = tree(&machine.root);
    let own = machine.root.join("state");
    let person = machine.dir.path().join("person");
    for state in [&own, &person] {
        let studio = RunningLock::hold_as(state, 4242, "projects/game").unwrap();
        let hub = RunningLock::hold_as(state, 4243, "Atlas Hub").unwrap();
        let mut asked = request(&machine);
        asked.states = vec![own.clone(), person.clone()];
        let registry = &mut machine.registry;
        let error = update(&asked, &mut Nobody, &mut Nobody, registry).unwrap_err();
        let text = error.to_string();
        assert_eq!(error.code().to_string(), "ATL-INSTALL-0016", "{text}");
        assert!(text.contains("Atlas Hub, projects/game"), "{text}");
        assert_eq!(code(rollback(&asked, registry)), "ATL-INSTALL-0016");
        drop((studio, hub));
        assert_eq!(tree(&machine.root), before);
    }
    // Two updates at once: the other holds its own lock.
    let first = RunningLock::hold_as(&own, 4244, "an Atlas update").unwrap();
    let error = run(&mut machine).unwrap_err();
    assert!(error.to_string().contains("an Atlas update"), "{error}");
    drop(first);
    // The download is there when a Studio opens: it is kept, and nothing switches.
    kill(&mut machine, Stop::Downloaded);
    let studio = RunningLock::hold_as(&own, 4242, "projects/game").unwrap();
    assert_eq!(code(run(&mut machine)), "ATL-INSTALL-0016");
    assert_works(&machine, &[V1], "refused");
    drop(studio);
    assert_eq!(run(&mut machine).unwrap().installed.unwrap().version, V2);
    assert_at(&machine, V2, Some(V1), "after");
}

/// A web that opens a Studio while the payload comes.
struct Opens {
    state: PathBuf,
    payload: Vec<u8>,
    channel: Vec<u8>,
    studio: Option<RunningLock>,
}

impl Fetch for Opens {
    fn get(&mut self, request: &FetchRequest<'_>) -> Result<Fetched, FetchError> {
        let body = if request.url.ends_with("/9") {
            self.studio = RunningLock::hold_as(&self.state, 4242, "projects/game").ok();
            self.payload.clone()
        } else if request.url.ends_with("/7") {
            self.channel.clone()
        } else {
            format!(
                r#"[{{"tag_name":"v{V2}","draft":false,"assets":[
                    {{"name":"channel.atl","id":7}},{{"name":"atlas-{V2}.zip","id":9}}]}}]"#
            )
            .into_bytes()
        };
        Ok(Fetched {
            status: 200,
            location: None,
            range: None,
            body,
        })
    }
}

impl SignIn for Opens {
    fn token(&mut self) -> atlas_core::Result<Token> {
        Ok(Token::new("word").unwrap())
    }
}

#[test]
fn a_studio_opened_during_the_download_stops_the_switch() {
    let mut machine = machine("update-opened");
    offer(&machine, V2);
    let file = |path: PathBuf| fs::read(path).unwrap();
    let folder = offers(&machine);
    let mut web = Opens {
        state: machine.root.join("state"),
        payload: file(folder.join(V2).join(format!("atlas-{V2}.zip"))),
        channel: file(folder.join(CHANNEL_FILE)),
        studio: None,
    };
    let sources = Sources {
        sources: vec![Source::new("github", "owner/repo").unwrap()],
        ..Sources::default()
    };
    sources.write(&machine.root).unwrap();
    let asked = request(&machine);
    let mut person = Opens {
        state: PathBuf::new(),
        payload: Vec::new(),
        channel: Vec::new(),
        studio: None,
    };
    let error = update(&asked, &mut web, &mut person, &mut machine.registry).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0016", "{error}");
    assert_works(&machine, &[V1], "refused");
    assert_eq!(fs::read(machine.root.join(DOWNLOAD)).unwrap(), web.payload);
    // Closed again, the update needs no second download.
    web.studio = None;
    web.payload.clear();
    let done = update(&asked, &mut web, &mut person, &mut machine.registry).unwrap();
    assert_eq!(done.installed.unwrap().version, V2);
    assert!(web.studio.is_none(), "the payload was not asked for again");
    assert_at(&machine, V2, Some(V1), "after");
}

#[test]
fn a_payload_that_is_not_the_one_named_installs_nothing() {
    let mut machine = machine("hostile-payload");
    offer(&machine, V2);
    let good = offered(&machine);
    let zip = offers(&machine).join(V2).join(&good.payload);
    let before = tree(&machine.root);
    let mut refused = |entry: ChannelEntry, code_expected: Option<&str>| {
        write_channel(&machine, entry);
        let got = code(run(&mut machine));
        assert_ne!(got, "ok");
        if let Some(expected) = code_expected {
            assert_eq!(got, expected);
        }
        assert_eq!(tree(&machine.root), before);
    };
    // The release inside is another than the channel says.
    let entry = ChannelEntry {
        release_sha256: [7; 32],
        ..good.clone()
    };
    refused(entry, Some("ATL-INSTALL-0010"));
    // Its version is another than the channel says.
    let folder = zip.parent().unwrap().parent().unwrap().to_path_buf();
    fs::copy(&zip, folder.join(&good.payload)).unwrap();
    let entry = ChannelEntry {
        version: V3.to_owned(),
        ..good.clone()
    };
    refused(entry, Some("ATL-INSTALL-0010"));
    fs::remove_file(folder.join(&good.payload)).unwrap();
    // One byte changed.
    let mut bytes = fs::read(&zip).unwrap();
    bytes[40] ^= 1;
    fs::write(&zip, &bytes).unwrap();
    refused(good.clone(), Some("ATL-INSTALL-0010"));
    // Not a zip, though the channel names its hash.
    fs::write(&zip, "not a zip").unwrap();
    let entry = ChannelEntry {
        size: 9,
        sha256: atlas_history::sha256(b"not a zip"),
        ..good
    };
    refused(entry, None);
    assert_at(&machine, V1, None, "refused");
}

#[test]
fn a_folder_the_update_did_not_make_is_never_removed() {
    let mut machine = machine("foreign-folder");
    offer(&machine, V2);
    let foreign = machine.root.join("engines").join(V2);
    fs::create_dir(&foreign).unwrap();
    fs::write(foreign.join("notes.txt"), "mine").unwrap();
    for _ in 0..2 {
        assert_ne!(code(run(&mut machine)), "ok");
        let notes = fs::read_to_string(foreign.join("notes.txt")).unwrap();
        assert_eq!(notes, "mine");
        assert_works(&machine, &[V1], "refused");
    }
    assert!(!machine.root.join(JOURNAL_FILE).exists());
}

#[test]
fn a_damaged_journal_stops_nothing() {
    let mut machine = machine("damaged-journal");
    offer(&machine, V2);
    fs::write(machine.root.join(JOURNAL_FILE), "x").unwrap();
    fs::write(machine.root.join(DOWNLOAD), "part").unwrap();
    assert_eq!(run(&mut machine).unwrap().installed.unwrap().version, V2);
    assert_at(&machine, V2, Some(V1), "updated");
}

#[test]
fn another_offer_drops_the_download_before() {
    let mut machine = machine("other-offer");
    offer(&machine, V2);
    kill(&mut machine, Stop::Downloaded);
    // Half of it came: the rest follows.
    let download = machine.root.join(DOWNLOAD);
    let half = fs::read(&download).unwrap();
    fs::write(&download, &half[..half.len() / 2]).unwrap();
    run(&mut machine).unwrap();
    assert_at(&machine, V2, Some(V1), "resumed");
    offer(&machine, V3);
    kill(&mut machine, Stop::Downloaded);
    offer(&machine, V4);
    run(&mut machine).unwrap();
    assert_at(&machine, V4, Some(V2), "the newer one");
    assert_eq!(machine.installed().releases.len(), 3);
}

#[test]
fn the_scan_is_empty_after_updates_and_an_uninstall() {
    let mut machine = machine("update-uninstall");
    for version in [V2, V3] {
        offer(&machine, version);
        run(&mut machine).unwrap();
    }
    // Keeping one release, the entry in Settings > Apps names what stays.
    let mut removal = UninstallRequest {
        root: machine.root.clone(),
        keep: Keep::parse(&format!("release/{V1},hub,caches,settings")).unwrap(),
        projects: Vec::new(),
        traces: machine.watch(),
        states: Vec::new(),
    };
    uninstall(&removal, &mut machine.registry).unwrap();
    assert_eq!(
        machine.registry.value(KEY, "DisplayVersion").unwrap(),
        Some(RegValue::Text(V1.to_owned()))
    );
    removal.keep = Keep::nothing();
    let done = uninstall(&removal, &mut machine.registry).unwrap();
    assert!(done.finished() && done.plan.left.is_empty(), "{done:?}");
    assert!(!machine.root.exists());
    assert!(machine.registry.is_empty());
    let found = scan(&machine.root, None, &machine.registry, &machine.watch()).unwrap();
    assert_eq!(found, []);
}

#[test]
fn update_needs_an_install() {
    let mut machine = Machine::new("update-nothing");
    assert_eq!(code(run(&mut machine)), "ATL-INSTALL-0017");
    assert_eq!(code(back(&mut machine)), "ATL-INSTALL-0017");
    assert!(!machine.root.exists());
}

#[test]
fn an_update_makes_the_folders_of_removed_groups_again() {
    for version in [V1, V2] {
        let mut machine = machine("update-no-caches");
        let mut removal = UninstallRequest {
            root: machine.root.clone(),
            keep: Keep::parse("releases,hub").unwrap(),
            projects: Vec::new(),
            traces: machine.watch(),
            states: Vec::new(),
        };
        uninstall(&removal, &mut machine.registry).unwrap();
        assert!(!machine.root.join("update").exists());
        // The sources went with the settings.
        assert_eq!(code(run(&mut machine)), "ATL-INSTALL-0020");
        assert_exact(&machine);
        let place = offers(&machine);
        let source = Source::new("folder", place.to_str().unwrap()).unwrap();
        let sources = Sources {
            sources: vec![source],
            ..Sources::default()
        };
        sources.write(&machine.root).unwrap();
        offer(&machine, version);
        run(&mut machine).unwrap();
        assert_at(&machine, version, (version == V2).then_some(V1), version);
        removal.keep = Keep::nothing();
        uninstall(&removal, &mut machine.registry).unwrap();
        assert!(!machine.root.exists());
    }
}
