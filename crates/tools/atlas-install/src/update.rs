//! `atlas update` and `atlas update --rollback` (INS-9, sections 7.4 and 7.5 of the beta installer
//! design).
//!
//! An update fetches the payload the check found into `update/`, checks the whole file, then runs
//! the install of INS-4 on it: the release is made beside the others and becomes the default by one
//! rename of `installed.atl`, the last step. Nothing installed is changed or removed. A rollback is
//! the same install of the release before, which is still there.
//!
//! The journal names the step before it begins. Killed anywhere, the install works as it stands,
//! with the old release or the new one, and the next run finishes the step, or undoes it when what
//! it needs is damaged. Both refuse while a Hub, a Studio or another update of the install runs.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use atlas_core::{err, AtlasError, Result};

use crate::download::{check_payload, download, PIECE};
use crate::errors::{ATLAS_RUNNING, BAD_ROOT, FILE_CHANGED, NO_PREVIOUS};
use crate::fetch::{Fetch, SignIn};
use crate::hub::{kept, release_is_whole};
use crate::install::{
    check_target, derived_groups, prepare, run_as, InstallRequest, Installed, Made, Places, Step,
    HUB_EXE, STAGING,
};
use crate::install_source::Opened;
use crate::installed::version_order;
use crate::journal::{aside_path, close, remove_file, Journal, Stage};
use crate::manifest::{version_ok, Group, Keep, Manifest, RelPath, MANIFEST_FILE};
use crate::running::{refuse_running, RunningLock};
use crate::scan::{Registry, Watch};
use crate::sentinel::{check_root, io_error, new_install_id, path_key, write_atomic};
use crate::source::{check_for_updates, installed, Available, UpdateCheck};
use crate::uninstall::{read_manifest, remove_groups, UninstallRequest, STATE_DIR};

/// The payload while it is fetched, under the install folder.
const DOWNLOAD_FILE: &str = "update/download.zip"; // fixed: in the folder of work in progress, design section 3
/// What the running check calls an update.
const SHOWN: &str = "an Atlas update"; // fixed: the text of its lock file

/// The install to update, and what its registrations carry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateRequest {
    /// Where it is.
    pub places: Places,
    /// The Hub's `AppUserModelID`, as [`InstallRequest::app_id`].
    pub app_id: String,
    /// The publisher Settings > Apps shows.
    pub publisher: String,
    /// Today, `yyyy-mm-dd`.
    pub date: String,
    /// State folders besides the install's own in which a Hub or a Studio may hold its running
    /// lock ([`crate::person_states`]).
    pub states: Vec<PathBuf>,
}

/// What an update did.
#[derive(Debug)]
pub struct Update {
    /// The release that is the default now; `None` when nothing changed.
    pub installed: Option<Installed>,
    /// Whether that only ended what a killed update or rollback had begun. The sources were then
    /// not asked.
    pub finished: bool,
    /// Why what a killed run had begun could not be finished and was undone, if so.
    pub undone: Option<AtlasError>,
    /// What the sources answered, if they were asked.
    pub check: Option<UpdateCheck>,
}

/// The points at which a test stops a run as if the process were killed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    Journal,
    Downloaded,
    Apply,
    #[cfg_attr(not(test), expect(dead_code, reason = "only a test stops a run"))]
    Install(Step),
    Installed,
}

/// How a test runs an update.
pub(crate) struct Probe {
    /// Where it stops.
    pub(crate) stop: Option<Stop>,
    /// The bytes fetched at a time.
    pub(crate) piece: u64,
}

/// What a run found of the one before it.
enum Recovered {
    Nothing,
    Finished(Stage, Installed),
    Undone(AtlasError),
}

impl UpdateRequest {
    fn root(&self) -> &Path {
        &self.places.root
    }

    /// The install of the release at `source`.
    fn install_of(&self, source: PathBuf, date: String) -> InstallRequest {
        InstallRequest {
            source,
            places: self.places.clone(),
            app_id: self.app_id.clone(),
            publisher: self.publisher.clone(),
            date,
            install_id: new_install_id(),
            adopt: false,
            take_association: false,
        }
    }

    /// Refuses while anything else of Atlas runs.
    fn refuse_others(&self) -> Result<()> {
        let mut states = vec![self.root().join(STATE_DIR)];
        states.extend(self.states.iter().cloned());
        refuse_running(&states, Some(std::process::id()))
    }

    /// Makes the folders of work in progress, caches and settings again that an uninstall of those
    /// groups removed, listed in the manifest before they are made.
    fn restore_folders(&self) -> Result<()> {
        let target = check_target(&self.places, false)?;
        let manifest = read_manifest(self.root())?;
        let mut groups = manifest.groups().to_vec();
        for derived in derived_groups()? {
            if groups.iter().all(|entries| entries.group != derived.group) {
                groups.push(derived);
            }
        }
        if groups.len() > manifest.groups().len() {
            let text = Manifest::new(groups)?.to_text()?;
            write_atomic(&self.root().join(MANIFEST_FILE), &text)?;
        }
        let asked = self.install_of(PathBuf::new(), self.date.clone());
        prepare(&asked, &target, &mut Made::default())
    }

    /// Checks that there is an install in order and that nothing else of it runs, which others
    /// see from the lock given for as long as it is held.
    fn alone(&self) -> Result<RunningLock> {
        installed(self.root())?;
        check_root(self.root())?;
        self.restore_folders()?;
        let lock = RunningLock::hold(&self.root().join(STATE_DIR), SHOWN)?;
        self.refuse_others()?;
        Ok(lock)
    }
}

/// The folder of the release `version`, and whether it is there.
fn release_dir(root: &Path, version: &str) -> Result<(PathBuf, bool)> {
    let path = RelPath::new("engines")?.child(version)?.on(root);
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_dir() => Ok((path, true)),
        Ok(_) => {
            let reason = format!("engines/{version} is a file or a link");
            Err(err!(BAD_ROOT, reason = reason))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok((path, false)),
        Err(error) => Err(io_error("read", &path, &error)),
    }
}

/// Forgets a download and its journal.
fn discard(root: &Path) -> Result<()> {
    remove_file(&root.join(DOWNLOAD_FILE))?;
    close(root)
}

/// Checks that the release at `source` is the one the channel named.
fn check_release(source: &Path, journal: &Journal) -> Result<()> {
    let opened = Opened::open(source)?;
    let text = atlas_history::sha256(opened.text.as_bytes());
    if opened.release.version == journal.version && text == journal.release_sha256 {
        return Ok(());
    }
    let reason = "it is another release than channel.atl names";
    let (name, file) = ("release.atl", &journal.version);
    Err(err!(
        FILE_CHANGED,
        name = name,
        file = file,
        reason = reason
    ))
}

/// Carries out the step `journal` is at, from the release's folder when it is there and else from
/// the download; then forgets the download and the journal.
fn finish(
    request: &UpdateRequest,
    journal: &Journal,
    registry: &mut dyn Registry,
    stop: Option<Stop>,
) -> Result<Option<Installed>> {
    let root = request.root();
    let (folder, there) = release_dir(root, &journal.version)?;
    let source = if there {
        folder
    } else {
        let download = root.join(DOWNLOAD_FILE);
        check_payload(&download, journal.size, &journal.sha256)?;
        download
    };
    let back = journal.stage == Stage::Rollback;
    if !back {
        check_release(&source, journal)?;
    }
    let state = installed(root)?;
    let before = state.releases.iter().find(|r| r.version == journal.version);
    let date = before.map_or_else(|| request.date.clone(), |r| r.date.clone());
    let within = match stop {
        Some(Stop::Install(at)) => Some(at),
        _ => None,
    };
    let asked = request.install_of(source, date);
    let Some(done) = run_as(&asked, registry, within, &mut |_| {}, back)? else {
        return Ok(None);
    };
    if stop == Some(Stop::Installed) {
        return Ok(None);
    }
    discard(root)?;
    Ok(Some(done))
}

/// Takes back what the step `journal` had begun and puts the default release's Hub and entries in
/// order again. A release that is the default already is taken back only when a file of it is
/// damaged, and then only when another release is whole.
fn undo(request: &UpdateRequest, journal: &Journal, registry: &mut dyn Registry) -> Result<()> {
    let root = request.root();
    let version = journal.version.as_str();
    let whole = release_is_whole(root, &read_manifest(root)?, version);
    if installed(root)?.default_release.as_deref() == Some(version)
        && (whole || !leave(request, version, registry)?)
    {
        return discard(root);
    }
    if journal.stage != Stage::Rollback {
        take_back(request, version, whole, registry)?;
    }
    restore_default(request, registry)?;
    discard(root)
}

/// Makes another release the default because a file of `version` is damaged: the one the kept Hub
/// names, else the newest that is whole. `false` when there is none.
fn leave(request: &UpdateRequest, version: &str, registry: &mut dyn Registry) -> Result<bool> {
    let root = request.root();
    let manifest = read_manifest(root)?;
    let before = kept(&manifest).map(|(version, _)| version);
    let mut others = installed(root)?.releases;
    others.retain(|r| r.version != version && release_is_whole(root, &manifest, &r.version));
    let best = others.into_iter().max_by(|a, b| {
        let kept = |v: &str| before == Some(v);
        let newer = || version_order(&a.version, &b.version);
        kept(&a.version).cmp(&kept(&b.version)).then_with(newer)
    });
    let Some(release) = best else {
        return Ok(false);
    };
    let (folder, _) = release_dir(root, &release.version)?;
    let asked = request.install_of(folder, release.date);
    run_as(&asked, registry, None, &mut |_| {}, true)?;
    Ok(true)
}

/// Removes what an update made of the release `version`, which is not the default: the files the
/// manifest lists, unless it was installed before and is `whole`, and its staged files.
fn take_back(
    request: &UpdateRequest,
    version: &str,
    whole: bool,
    registry: &mut dyn Registry,
) -> Result<()> {
    let root = request.root();
    let group = Group::Release(version.to_owned());
    let manifest = read_manifest(root)?;
    let listed = manifest.groups().iter().any(|e| e.group == group);
    let before = installed(root)?
        .releases
        .iter()
        .any(|r| r.version == version);
    if listed && !(before && whole) {
        // Only what the manifest lists goes: a folder of that name Atlas did not make stays.
        let others = manifest.groups().iter().map(|e| e.group.clone());
        let keep = others
            .filter(|g| *g != group)
            .fold(Keep::nothing(), Keep::with);
        let removal = UninstallRequest {
            root: root.to_path_buf(),
            keep,
            projects: Vec::new(),
            traces: Watch::default(),
            states: Vec::new(),
        };
        remove_groups(&removal, registry, &mut |_| {})?;
    }
    let work = RelPath::new(STAGING)?.child(version)?.on(root);
    match fs::remove_dir_all(&work) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(io_error("remove", &work, &error)),
        _ => Ok(()),
    }
}

/// Installs the default release over itself: its Hub and its entries are in order again.
fn restore_default(request: &UpdateRequest, registry: &mut dyn Registry) -> Result<()> {
    let root = request.root();
    let state = installed(root)?;
    let default = state.default_release.as_deref();
    let mut releases = state.releases.iter();
    if let Some(release) = releases.find(|r| Some(r.version.as_str()) == default) {
        let (folder, _) = release_dir(root, &release.version)?;
        let asked = request.install_of(folder, release.date.clone());
        run_as(&asked, registry, None, &mut |_| {}, false)?;
    }
    Ok(())
}

/// Puts the install in order after a journal that cannot be read: what it named is lost with it.
/// An update that had begun shows as a release the manifest lists and `installed.atl` does not, or
/// as files staged for one.
fn recover_unnamed(request: &UpdateRequest, registry: &mut dyn Registry) -> Result<()> {
    let root = request.root();
    let state = installed(root)?;
    let mut begun = Vec::new();
    for entries in read_manifest(root)?.groups() {
        match &entries.group {
            Group::Release(v) if state.releases.iter().all(|r| r.version != *v) => {
                begun.push(v.clone());
            }
            _ => {}
        }
    }
    let work = RelPath::new(STAGING)?.on(root);
    let staged = fs::read_dir(&work).map_err(|error| io_error("read", &work, &error))?;
    for entry in staged {
        let entry = entry.map_err(|error| io_error("read", &work, &error))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if version_ok(&name) && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            begun.push(name);
        }
    }
    for version in begun {
        take_back(request, &version, true, registry)?;
    }
    restore_default(request, registry)
}

/// Finishes or undoes what a killed run left. A download stays: it goes on where it stopped.
fn recover(request: &UpdateRequest, registry: &mut dyn Registry) -> Result<Recovered> {
    let Ok(journal) = Journal::read(request.root()) else {
        recover_unnamed(request, registry)?;
        discard(request.root())?;
        return Ok(Recovered::Nothing);
    };
    let begun = |journal: &Journal| matches!(journal.stage, Stage::Apply | Stage::Rollback);
    let Some(journal) = journal.filter(begun) else {
        return Ok(Recovered::Nothing);
    };
    match finish(request, &journal, registry, None) {
        Ok(Some(done)) => Ok(Recovered::Finished(journal.stage, done)),
        Ok(None) => Ok(Recovered::Nothing),
        Err(error) => undo(request, &journal, registry).map(|()| Recovered::Undone(error)),
    }
}

/// Removes the Hub an earlier update set aside; refuses while it still runs.
fn clear_aside(root: &Path) -> Result<()> {
    let Some(journal) = Journal::read(root)?.filter(|journal| journal.aside) else {
        return Ok(());
    };
    if remove_file(&aside_path(root)).is_err() {
        let running = "the Atlas Hub of before the last update";
        return Err(err!(ATLAS_RUNNING, running = running));
    }
    if journal.stage == Stage::Done {
        return close(root);
    }
    Journal {
        aside: false,
        ..journal
    }
    .write(root)
}

/// Updates the install of `request` to the release its sources offer, when that is newer than the
/// default one (section 7.4). A run that was killed is finished or undone first; when it is
/// finished, that is all this one does.
///
/// # Errors
/// `ATL-INSTALL-0016` while something of Atlas runs; `0017` and `0020` as [`check_for_updates`];
/// `0021` and `0019` when the payload cannot be fetched (the part that came is kept); `0010` when
/// it is not the one `channel.atl` names; what [`crate::install()`] refuses. The default release
/// is then the one it was.
pub fn update(
    request: &UpdateRequest,
    web: &mut dyn Fetch,
    sign_in: &mut dyn SignIn,
    registry: &mut dyn Registry,
) -> Result<Update> {
    let probe = Probe {
        stop: None,
        piece: PIECE,
    };
    update_until(request, web, sign_in, registry, &probe)?.ok_or_else(stopped)
}

/// Only a test stops a run.
fn stopped() -> AtlasError {
    err!(BAD_ROOT, reason = "the update stopped")
}

/// [`update`], stopping without any clean-up at `probe.stop` as a killed process would.
pub(crate) fn update_until(
    request: &UpdateRequest,
    web: &mut dyn Fetch,
    sign_in: &mut dyn SignIn,
    registry: &mut dyn Registry,
    probe: &Probe,
) -> Result<Option<Update>> {
    let root = request.root();
    let _lock = request.alone()?;
    let mut done = Update {
        installed: None,
        finished: false,
        undone: None,
        check: None,
    };
    match recover(request, registry)? {
        Recovered::Finished(_, installed) => {
            done.installed = Some(installed);
            done.finished = true;
            return Ok(Some(done));
        }
        Recovered::Undone(error) => done.undone = Some(error),
        Recovered::Nothing => {}
    }
    clear_aside(root)?;
    let check = check_for_updates(root, web, sign_in)?;
    let default = installed(root)?.default_release;
    let newer = |offer: &&Available| {
        default
            .as_ref()
            .is_none_or(|default| version_order(&offer.entry.version, default).is_gt())
    };
    let Some(offer) = check.offered.as_ref().filter(newer) else {
        if check.offered.is_some() {
            discard(root)?;
        }
        done.check = Some(check);
        return Ok(Some(done));
    };
    let mut journal = Journal::fetching(&offer.entry);
    let there = release_dir(root, &journal.version)?.1;
    if !there && !fetch_release(root, offer, &journal, web, sign_in, probe)? {
        return Ok(None);
    }
    // One may have opened while the payload came.
    request.refuse_others()?;
    journal.stage = Stage::Apply;
    let installed = carry_out(request, &journal, registry, probe.stop)?;
    done.check = Some(check);
    Ok(installed.map(|installed| {
        done.installed = Some(installed);
        done
    }))
}

/// Fetches the payload of `offer`, the one `journal` names, and checks it whole. A payload that is
/// not the one named is removed; a part of one is kept for the next run. `false` when a test stops
/// it.
fn fetch_release(
    root: &Path,
    offer: &Available,
    journal: &Journal,
    web: &mut dyn Fetch,
    sign_in: &mut dyn SignIn,
    probe: &Probe,
) -> Result<bool> {
    if Journal::read(root)?.as_ref() != Some(journal) {
        discard(root)?;
    }
    journal.write(root)?;
    if probe.stop == Some(Stop::Journal) {
        return Ok(false);
    }
    let to = root.join(DOWNLOAD_FILE);
    if let Err(error) = download(offer, &to, probe.piece, web, sign_in) {
        if !to.exists() {
            discard(root)?;
        }
        return Err(error);
    }
    Ok(probe.stop != Some(Stop::Downloaded))
}

/// Writes `journal` and carries out its step; undone again when it fails.
fn carry_out(
    request: &UpdateRequest,
    journal: &Journal,
    registry: &mut dyn Registry,
    stop: Option<Stop>,
) -> Result<Option<Installed>> {
    journal.write(request.root())?;
    if stop == Some(Stop::Apply) {
        return Ok(None);
    }
    finish(request, journal, registry, stop).inspect_err(|_| {
        // What cannot be undone now is undone by the next run: the journal stays.
        let _ = undo(request, journal, registry);
    })
}

/// Makes the release before the last update the default again, with its Hub (section 7.4). It goes
/// back once; the newer release stays installed.
///
/// # Errors
/// `ATL-INSTALL-0022` when there is no release to go back to, `0016` while something of Atlas
/// runs, `0017` without an install, `0010` when the release before is damaged. The default release
/// is then the one it was.
pub fn rollback(request: &UpdateRequest, registry: &mut dyn Registry) -> Result<Installed> {
    rollback_until(request, registry, None)?.ok_or_else(stopped)
}

/// [`rollback`], stopping without any clean-up at `stop` as a killed process would.
pub(crate) fn rollback_until(
    request: &UpdateRequest,
    registry: &mut dyn Registry,
    stop: Option<Stop>,
) -> Result<Option<Installed>> {
    let root = request.root();
    let _lock = request.alone()?;
    if let Recovered::Finished(Stage::Rollback, done) = recover(request, registry)? {
        return Ok(Some(done));
    }
    clear_aside(root)?;
    let manifest = read_manifest(root)?;
    let Some((version, _)) = kept(&manifest) else {
        let reason = "no update was made, or it was taken back already";
        return Err(err!(NO_PREVIOUS, reason = reason));
    };
    let releases = installed(root)?.releases;
    if releases.iter().all(|release| release.version != version) {
        let reason = format!("the release {version} was uninstalled");
        return Err(err!(NO_PREVIOUS, reason = reason));
    }
    let journal = Journal::new(Stage::Rollback, version);
    carry_out(request, &journal, registry, stop)
}

/// Removes the old Hub program that the last update set aside because it was running, when the
/// Hub `exe` starts: that file and nothing else, and only once the update is done. Returns whether
/// it removed one.
///
/// # Errors
/// `ATL-INSTALL-0007` when the file cannot be removed (it may still run), or when the install's
/// own files cannot be read.
pub fn remove_old_hub(exe: &Path) -> Result<bool> {
    let Some(root) = exe.parent().and_then(Path::parent) else {
        return Ok(false);
    };
    let key = |path: &Path| path_key(&path.to_string_lossy());
    if key(exe) != key(&RelPath::new(HUB_EXE)?.on(root)) {
        return Ok(false);
    }
    check_root(root)?;
    let done = Journal::read(root)?.is_some_and(|j| j.stage == Stage::Done && j.aside);
    let aside = aside_path(root);
    if !done || !aside.exists() {
        return Ok(false);
    }
    remove_file(&aside).map(|()| true)
}
