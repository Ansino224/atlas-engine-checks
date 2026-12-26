//! `atlas install --from <payload zip or release folder> [--root <folder>] [--yes]` (INS-4,
//! section 5 of the beta installer design): the command line over `atlas-install`. The places
//! (the install folder, the Start menu folder, the system and person's folders) come from the
//! environment and the registry is the current user's; the tests give their own of each.

use std::path::{Path, PathBuf};
use std::time::Duration;

use atlas_core::{err, Result};
use atlas_install::{
    Fetch, Group, InstallRequest, Keep, Places, Registry, SignIn, Source, Sources,
    UninstallRequest, UpdateCheck, Watch, CLASSES_KEY, MANIFEST_FILE, ROOT_NAME, UNINSTALL_KEY,
};

use crate::cli::{refused, Command, Outcome};
use crate::engine_identity::{Role, COMPANY};
use crate::errors::USAGE;

const USE: &str = "atlas install --from <payload zip or release folder> [--root <folder>] [--yes]"; // fixed: the usage line of the command
/// The Start menu's programs folder under `%APPDATA%` (section 5).
const START_MENU: [&str; 4] = ["Microsoft", "Windows", "Start Menu", "Programs"]; // fixed: section 5

/// The arguments of `atlas install`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallArgs {
    /// `--from`: the payload zip or release folder, relative to the current folder.
    pub from: PathBuf,
    /// `--root`: the install folder, relative to the current folder; `%LOCALAPPDATA%\Atlas Engine`
    /// without it.
    pub root: Option<PathBuf>,
    /// `--yes`: agree to adopt the folders a development build made.
    pub yes: bool,
}

/// Reads the arguments of `atlas install`.
pub(crate) fn parse(rest: &[&str]) -> Result<Command> {
    let (mut from, mut root, mut yes) = (None, None, false);
    let mut args = rest.iter().copied();
    while let Some(arg) = args.next() {
        match arg {
            "--from" | "--root" => {
                let Some(value) = args.next().filter(|v| !v.starts_with('-')) else {
                    return Err(err!(USAGE, reason = USE));
                };
                let slot = if arg == "--from" {
                    &mut from
                } else {
                    &mut root
                };
                if slot.replace(PathBuf::from(value)).is_some() {
                    return Err(err!(USAGE, reason = USE));
                }
            }
            "--yes" => yes = true,
            _ => return Err(err!(USAGE, reason = USE)),
        }
    }
    match from {
        Some(from) => Ok(Command::Install(InstallArgs { from, root, yes })),
        None => Err(err!(USAGE, reason = USE)),
    }
}

/// The places of an install from the environment `var`: the folder `root` (or
/// `%LOCALAPPDATA%\Atlas Engine`), the Start menu under `%APPDATA%`, the uninstall key, the person's
/// classes, the system folders and the person's own.
///
/// # Errors
/// `ATL-CLI-0001` when `APPDATA` is not set, or `LOCALAPPDATA` without `--root`.
pub(crate) fn places_from(
    root: Option<PathBuf>,
    var: &dyn Fn(&str) -> Option<String>,
) -> Result<Places> {
    let folder = |name: &str| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let needs = |name: &str| {
        err!(
            USAGE,
            reason = format!("{name} is not set; atlas install needs the person's folders")
        )
    };
    let local = folder("LOCALAPPDATA");
    let root = match (root, &local) {
        (Some(root), _) => root,
        (None, Some(local)) => local.join(ROOT_NAME),
        (None, None) => return Err(needs("LOCALAPPDATA")),
    };
    let app_data = folder("APPDATA").ok_or_else(|| needs("APPDATA"))?;
    let start_menu = START_MENU
        .iter()
        .fold(app_data.clone(), |path, part| path.join(part));
    let system_folders = [
        "SystemRoot",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
    ]
    .iter()
    .filter_map(|name| folder(name))
    .collect();
    let mut user_folders: Vec<PathBuf> = ["USERPROFILE"].iter().filter_map(|n| folder(n)).collect();
    user_folders.extend(local);
    user_folders.push(app_data);
    Ok(Places {
        root,
        start_menu,
        uninstall_key: UNINSTALL_KEY.to_owned(),
        classes_key: CLASSES_KEY.to_owned(),
        system_folders,
        user_folders,
    })
}

/// `atlas install` with the places, the registry and the date given: what the tests call.
pub(crate) fn install_with(
    cwd: &Path,
    args: &InstallArgs,
    places: Places,
    registry: &mut dyn Registry,
    date: &str,
) -> Outcome {
    let request = InstallRequest {
        source: cwd.join(&args.from),
        places,
        app_id: hub_app_id(),
        publisher: COMPANY.to_owned(),
        date: date.to_owned(),
        install_id: atlas_install::new_install_id(),
        adopt: args.yes,
        // Another program keeps `.atl`; the setup window offers the change.
        take_association: false,
    };
    match atlas_install::install(&request, registry) {
        Ok(installed) => {
            let root = request.places.root.display();
            let mut stdout = vec![format!(
                "atlas install: {} installed in {root}",
                installed.version
            )];
            stdout.extend(installed.adopted.iter().map(|f| format!("  adopted {f}")));
            stdout.push(format!("  Start menu: {}", installed.shortcut.display()));
            stdout.push(format!(
                "  Settings > Apps: {}",
                request.places.uninstall_key
            ));
            stdout.push(match &installed.association_kept {
                None => "  .atl files: open in Atlas".to_owned(),
                Some(owner) => {
                    format!("  .atl files: {owner} keeps them (the setup can change it)")
                }
            });
            Outcome {
                code: 0,
                stdout,
                stderr: Vec::new(),
            }
        }
        Err(error) => refused(&error),
    }
}

/// The Hub's `AppUserModelID`.
pub(crate) fn hub_app_id() -> String {
    let id = Role::Hub.entry().app_id;
    id.unwrap_or("AtlasEngine.Hub").to_owned()
}

/// The variables [`places_from`] reads.
const INSTALL_VARIABLES: [&str; 7] = [
    "LOCALAPPDATA",
    "APPDATA",
    "USERPROFILE",
    "SystemRoot",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramData",
]; // fixed: the folders of design section 5 step 1

/// The person's and the system's folders an install needs, read once from this process's
/// environment (the one reader of this concern): name and value of each variable that is set.
#[must_use]
pub fn process_install_variables() -> Vec<(&'static str, String)> {
    INSTALL_VARIABLES
        .iter()
        .filter_map(|name| std::env::var(name).ok().map(|value| (*name, value)))
        .collect()
}

/// `atlas install` on this machine: the person's folders, the current user's registry, today.
pub(crate) fn run(cwd: &Path, args: &InstallArgs) -> Outcome {
    let places = match machine_places(cwd, args.root.as_ref()) {
        Ok((places, _)) => places,
        Err(error) => return refused(&error),
    };
    let mut registry = atlas_install::SystemRegistry;
    install_with(cwd, args, places, &mut registry, &today())
}

/// Today, `yyyy-mm-dd`.
pub(crate) fn today() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    atlas_install::date_of(seconds)
}

const UNINSTALL_USE: &str =
    "atlas uninstall [--root <folder>] [--dry-run] [--keep <groups>] [--remove-settings] [--yes]"; // fixed: the usage line of the command
const DOCTOR_USE: &str = "atlas doctor --residue [--root <folder>]"; // fixed: the usage line of the command
/// How long the temporary copy waits for the program that started it to end.
const COPY_WAIT: Duration = Duration::from_mins(1); // fixed: far above a program's exit, short enough to report

/// The arguments of `atlas uninstall`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UninstallArgs {
    /// `--root`: the install folder; `%LOCALAPPDATA%\Atlas Engine` without it.
    pub root: Option<PathBuf>,
    /// `--dry-run`: print the plan, remove nothing.
    pub dry_run: bool,
    /// `--keep`: the groups that stay, as given (`releases`, `release/<version>`, `hub`,
    /// `caches`, `settings`).
    pub keep: String,
    /// `--remove-settings`: the settings and recent projects go too (they stay without it).
    pub remove_settings: bool,
    /// `--yes`: uninstall; without it the plan is printed and nothing is removed.
    pub yes: bool,
    /// `--from-copy <program>`: this is the temporary copy, started by that program.
    pub from_copy: Option<PathBuf>,
}

impl UninstallArgs {
    /// The groups that stay: the `--keep` list, with the settings unless `--remove-settings`.
    fn keep(&self) -> Result<Keep> {
        let keep = Keep::parse(&self.keep)?;
        Ok(if self.remove_settings {
            keep
        } else {
            keep.with(Group::Settings)
        })
    }

    /// The arguments again, for the temporary copy, with `--from-copy <exe>`.
    fn for_copy(&self, exe: &Path) -> Vec<String> {
        let mut args = vec!["uninstall".to_owned()];
        if let Some(root) = &self.root {
            args.extend(["--root".to_owned(), root.to_string_lossy().into_owned()]);
        }
        if !self.keep.is_empty() {
            args.extend(["--keep".to_owned(), self.keep.clone()]);
        }
        for (on, flag) in [
            (self.remove_settings, "--remove-settings"),
            (self.yes, "--yes"),
        ] {
            if on {
                args.push(flag.to_owned());
            }
        }
        args.extend(["--from-copy".to_owned(), exe.to_string_lossy().into_owned()]);
        args
    }
}

/// Reads the arguments of `atlas uninstall`.
pub(crate) fn parse_uninstall(rest: &[&str]) -> Result<Command> {
    let usage = || err!(USAGE, reason = UNINSTALL_USE);
    let mut parsed = UninstallArgs::default();
    let (mut keep, mut args) = (None, rest.iter().copied());
    while let Some(arg) = args.next() {
        match arg {
            "--root" | "--keep" | "--from-copy" => {
                let value = args
                    .next()
                    .filter(|v| !v.starts_with('-'))
                    .ok_or_else(usage)?;
                let taken = match arg {
                    "--root" => parsed.root.replace(PathBuf::from(value)).is_some(),
                    "--keep" => keep.replace(value.to_owned()).is_some(),
                    _ => parsed.from_copy.replace(PathBuf::from(value)).is_some(),
                };
                if taken {
                    return Err(usage());
                }
            }
            "--dry-run" => parsed.dry_run = true,
            "--remove-settings" => parsed.remove_settings = true,
            "--yes" => parsed.yes = true,
            _ => return Err(usage()),
        }
    }
    parsed.keep = keep.unwrap_or_default();
    let keeps_settings = Keep::parse(&parsed.keep)?.keeps(&Group::Settings);
    if parsed.remove_settings && keeps_settings {
        return Err(usage());
    }
    Ok(Command::Uninstall(parsed))
}

/// Reads the arguments of `atlas doctor --residue`: the install folder, if given.
pub(crate) fn parse_doctor(rest: &[&str]) -> Result<Command> {
    match rest {
        ["--residue"] => Ok(Command::Residue { root: None }),
        ["--residue", "--root", root] | ["--root", root, "--residue"] if !root.starts_with('-') => {
            Ok(Command::Residue {
                root: Some(PathBuf::from(root)),
            })
        }
        _ => Err(err!(USAGE, reason = DOCTOR_USE)),
    }
}

/// The uninstall `args` ask for of the install folder `root`; `states` are the person's state
/// folders ([`atlas_install::person_states`]).
///
/// # Errors
/// `ATL-CLI-0001` when `--keep` names no group.
pub(crate) fn uninstall_request(
    args: &UninstallArgs,
    root: &Path,
    states: Vec<PathBuf>,
    traces: Watch,
) -> Result<UninstallRequest> {
    Ok(UninstallRequest {
        root: root.to_path_buf(),
        keep: args.keep()?,
        projects: Vec::new(),
        traces,
        states,
    })
}

/// `atlas uninstall` on the install folder `root` with the person's state folders, the traces and
/// the registry given: what the tests call. Without `--yes` (or with `--dry-run`) it prints the
/// plan and removes nothing.
pub(crate) fn uninstall_with(
    args: &UninstallArgs,
    root: &Path,
    states: Vec<PathBuf>,
    traces: Watch,
    registry: &mut dyn Registry,
) -> Outcome {
    let request = match uninstall_request(args, root, states, traces) {
        Ok(request) => request,
        Err(error) => return refused(&error),
    };
    if args.dry_run || !args.yes {
        return match atlas_install::uninstall_plan(&request) {
            Ok(plan) => {
                let mut stdout: Vec<String> =
                    plan.dry_run_text(root).lines().map(str::to_owned).collect();
                if !args.dry_run {
                    stdout.push(
                        "atlas uninstall: nothing removed; run again with --yes to uninstall \
                         (settings and recent projects stay unless --remove-settings)"
                            .to_owned(),
                    );
                }
                Outcome {
                    code: u8::from(!args.dry_run),
                    stdout,
                    stderr: Vec::new(),
                }
            }
            Err(error) => refused(&error),
        };
    }
    let done = match atlas_install::uninstall(&request, registry) {
        Ok(done) => done,
        Err(error) => return refused(&error),
    };
    let mut stdout = vec![format!(
        "atlas uninstall: {} bytes removed from {}",
        done.plan.bytes,
        root.display()
    )];
    stdout.extend(
        done.plan
            .kept
            .iter()
            .map(|g| format!("  kept {}", g.name())),
    );
    stdout.extend(
        done.plan
            .left
            .iter()
            .map(|path| format!("  left {path} (not installed by Atlas)")),
    );
    stdout.extend(done.traces.iter().map(|trace| format!("  removed {trace}")));
    let mut stderr = Vec::new();
    if !done.finished() {
        stderr.push(
            "atlas uninstall: not finished; close what holds these files, then run it again"
                .to_owned(),
        );
        stderr.extend(
            done.locked
                .iter()
                .map(|locked| format!("  locked {locked}")),
        );
    }
    Outcome {
        code: u8::from(!done.finished()),
        stdout,
        stderr,
    }
}

/// `atlas doctor --residue` on the install folder `root`: the leftover scan with the install's
/// manifest, or with none when there is no install (contract 6.8).
pub(crate) fn residue_with(root: &Path, watch: &Watch, registry: &dyn Registry) -> Outcome {
    let manifest = if root.join(MANIFEST_FILE).exists() {
        match atlas_install::read_manifest(root) {
            Ok(manifest) => Some(manifest),
            Err(error) => return refused(&error),
        }
    } else {
        None
    };
    match atlas_install::scan(root, manifest.as_ref(), registry, watch) {
        Ok(findings) if findings.is_empty() => Outcome {
            code: 0,
            stdout: vec!["atlas doctor --residue: nothing left".to_owned()],
            stderr: Vec::new(),
        },
        Ok(findings) => Outcome {
            code: 1,
            stdout: findings.iter().map(ToString::to_string).collect(),
            stderr: Vec::new(),
        },
        Err(error) => refused(&error),
    }
}

/// The places and the watch of this machine, for `--root` given relative to `cwd`.
pub(crate) fn machine_places(cwd: &Path, root: Option<&PathBuf>) -> Result<(Places, Watch)> {
    let variables = process_install_variables();
    let var = |name: &str| {
        variables
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, value)| value.clone())
    };
    // Without --root: the install this program belongs to, else the default folder.
    let own = std::env::current_exe()
        .ok()
        .and_then(|exe| atlas_install::install_root_of(&exe));
    let places = places_from(root.map(|root| cwd.join(root)).or(own), &var)?;
    let app_data = PathBuf::from(var("APPDATA").unwrap_or_default());
    let watch = Watch::of(&places, &app_data);
    Ok((places, watch))
}

const SOURCE_USE: &str = "atlas source add folder <path> | add github <owner>/<repo> | list | remove <n> [--root <folder>]"; // fixed: the usage line of the command
const UPDATE_USE: &str = "atlas update [--check | --rollback] [--root <folder>]"; // fixed: the usage line of the command

/// What `atlas source` does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceAction {
    /// `add <kind> <place>`: a source at the end of the list.
    Add {
        /// `folder` or `github`.
        kind: String,
        /// The folder, relative to the current one, or `owner/repo`.
        place: String,
    },
    /// `list`: the sources with their numbers.
    List,
    /// `remove <n>`: the source of that number, counted from 1.
    Remove(usize),
}

/// The arguments of `atlas source`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceArgs {
    /// What to do.
    pub action: SourceAction,
    /// `--root`: the install folder; `%LOCALAPPDATA%\Atlas Engine` without it.
    pub root: Option<PathBuf>,
}

/// Reads the arguments of `atlas source`.
pub(crate) fn parse_source(rest: &[&str]) -> Result<Command> {
    let usage = || err!(USAGE, reason = SOURCE_USE);
    let (words, root) = split_root(rest).ok_or_else(usage)?;
    let action = match words {
        ["add", kind @ ("folder" | "github"), place] => SourceAction::Add {
            kind: (*kind).to_owned(),
            place: (*place).to_owned(),
        },
        ["list"] => SourceAction::List,
        ["remove", number] => SourceAction::Remove(number.parse().map_err(|_| usage())?),
        _ => return Err(usage()),
    };
    Ok(Command::Source(SourceArgs { action, root }))
}

/// Takes a `--root <folder>` at the end off `rest`.
fn split_root<'a, 'b>(rest: &'a [&'b str]) -> Option<(&'a [&'b str], Option<PathBuf>)> {
    match rest {
        [words @ .., "--root", root] if !root.starts_with('-') => {
            Some((words, Some(PathBuf::from(root))))
        }
        words if words.iter().any(|word| word.starts_with("--root")) => None,
        words => Some((words, None)),
    }
}

/// Reads the arguments of `atlas update`.
pub(crate) fn parse_update(rest: &[&str]) -> Result<Command> {
    match split_root(rest) {
        Some((["--check"], root)) => Ok(Command::UpdateCheck { root }),
        Some((words @ ([] | ["--rollback"]), root)) => Ok(Command::Update {
            rollback: !words.is_empty(),
            root,
        }),
        _ => Err(err!(USAGE, reason = UPDATE_USE)),
    }
}

/// `atlas source` on the install in `root`: what the tests call.
pub(crate) fn source_with(cwd: &Path, root: &Path, action: &SourceAction) -> Outcome {
    match change_sources(cwd, root, action) {
        Ok(stdout) => Outcome {
            code: 0,
            stdout,
            stderr: Vec::new(),
        },
        Err(error) => refused(&error),
    }
}

fn change_sources(cwd: &Path, root: &Path, action: &SourceAction) -> Result<Vec<String>> {
    let mut list = Sources::read(root)?;
    Ok(match action {
        SourceAction::Add { kind, place } => {
            let full = (kind == "folder")
                .then(|| std::path::absolute(cwd.join(place)).ok())
                .flatten();
            let place = full.map_or(place.clone(), |p| p.to_string_lossy().into_owned());
            let source = Source::new(kind, &place)?;
            let line = format!("atlas source add: {source}");
            list.add(source)?;
            list.write(root)?;
            vec![line]
        }
        SourceAction::List if list.sources.is_empty() => {
            vec!["atlas source list: no update source is set".to_owned()]
        }
        SourceAction::List => (1..)
            .zip(&list.sources)
            .map(|(number, source)| format!("  {number}. {source}"))
            .collect(),
        SourceAction::Remove(number) => {
            let source = list.remove(*number)?;
            list.write(root)?;
            vec![format!("atlas source remove: {source}")]
        }
    })
}

/// `atlas update --check` on the install in `root`, with the web and the sign-in given: what the
/// tests call. Nothing is downloaded or changed.
pub(crate) fn update_check_with(
    root: &Path,
    web: &mut dyn Fetch,
    sign_in: &mut dyn SignIn,
) -> Outcome {
    let check = match atlas_install::check_for_updates(root, web, sign_in) {
        Ok(check) => check,
        Err(error) => return refused(&error),
    };
    let installed = shown(&check.installed);
    let stdout = match (check.update(), &check.offered) {
        (Some(update), _) => vec![format!(
            "atlas update --check: {} is available from {} (installed: {installed})",
            update.entry.version, update.source
        )],
        (None, Some(_)) => vec![format!("atlas update --check: up to date ({installed})")],
        (None, None) => Vec::new(),
    };
    Outcome {
        code: if check.offered.is_some() { 0 } else { 2 },
        stdout,
        stderr: failures(&check),
    }
}

/// A version for a line: `none` for no release.
pub(crate) fn shown(version: &str) -> &str {
    match version {
        "" => "none",
        version => version,
    }
}

/// A line for each source that did not answer.
pub(crate) fn failures(check: &UpdateCheck) -> Vec<String> {
    let failed = check.failed.iter();
    failed.map(|error| format!("error: {error}")).collect()
}

/// `atlas source` on this machine.
pub(crate) fn run_source(cwd: &Path, args: &SourceArgs) -> Outcome {
    match machine_places(cwd, args.root.as_ref()) {
        Ok((places, _)) => source_with(cwd, &places.root, &args.action),
        Err(error) => refused(&error),
    }
}

/// `atlas update --check` on this machine: GitHub over HTTPS with the person's own `gh`.
pub(crate) fn run_update_check(cwd: &Path, root: Option<&PathBuf>) -> Outcome {
    match machine_places(cwd, root) {
        Ok((places, _)) => update_check_with(
            &places.root,
            &mut atlas_install::WebFetch,
            &mut atlas_install::GhCli::default(),
        ),
        Err(error) => refused(&error),
    }
}

/// Whether the program `exe` lies inside the install folder `root` (it must then run from a
/// copy to be removed).
fn inside(exe: &Path, root: &Path) -> bool {
    let key = |path: &Path| path.to_string_lossy().replace('\\', "/").to_lowercase();
    let root = key(root);
    key(exe)
        .strip_prefix(root.trim_end_matches('/'))
        .is_some_and(|rest| rest.starts_with('/'))
}

/// The hand-over of section 6 step 3: a program `exe` inside the install folder starts a copy
/// of itself with `start` and ends, after the check of step 1, so that it refuses itself, with
/// its exit code, while a Hub or a Studio runs. `None` when this program does the work.
pub(crate) fn copy_first(
    args: &UninstallArgs,
    request: &UninstallRequest,
    exe: Option<&Path>,
    start: &mut dyn FnMut(&Path) -> Result<PathBuf>,
) -> Option<Outcome> {
    let copies = args.yes && !args.dry_run && args.from_copy.is_none();
    let exe = exe.filter(|exe| copies && inside(exe, &request.root))?;
    let started = atlas_install::uninstall_check(request).and_then(|()| start(exe));
    Some(match started {
        Ok(copy) => Outcome {
            code: 0,
            stdout: vec![format!(
                "atlas uninstall: continuing from a temporary copy, {}",
                copy.display()
            )],
            stderr: Vec::new(),
        },
        Err(error) => refused(&error),
    })
}

/// `atlas uninstall` on this machine. A program inside the install folder copies itself to the
/// temporary folder and lets the copy finish (section 6 step 3); the copy waits for it to end,
/// uninstalls, and leaves the removal of its own folder to a detached system command.
pub(crate) fn run_uninstall(cwd: &Path, args: &UninstallArgs) -> Outcome {
    let (places, watch) = match machine_places(cwd, args.root.as_ref()) {
        Ok(found) => found,
        Err(error) => return refused(&error),
    };
    let variables = process_install_variables();
    let local = variables.into_iter().find(|(n, _)| *n == "LOCALAPPDATA");
    let local = local.filter(|(_, value)| !value.is_empty());
    let local = local.map(|(_, value)| PathBuf::from(value));
    let states = atlas_install::person_states(local.as_deref());
    let request = match uninstall_request(args, &places.root, states, watch) {
        Ok(request) => request,
        Err(error) => return refused(&error),
    };
    let exe = std::env::current_exe().ok();
    let mut start = |exe: &Path| -> Result<PathBuf> {
        let copy = atlas_install::copy_to_temp(exe, &std::env::temp_dir())?;
        atlas_install::start_copy(&copy, &args.for_copy(exe), cwd).map(|()| copy)
    };
    if let Some(outcome) = copy_first(args, &request, exe.as_deref(), &mut start) {
        return outcome;
    }
    if let Some(parent) = &args.from_copy {
        let _ = atlas_install::wait_for_exit(parent, COPY_WAIT);
    }
    let outcome = uninstall_with(
        args,
        &places.root,
        request.states,
        request.traces,
        &mut atlas_install::SystemRegistry,
    );
    if args.from_copy.is_some() {
        if let Some(folder) = exe.as_ref().and_then(|exe| exe.parent()) {
            let _ = atlas_install::clean_up_later(folder);
        }
    }
    outcome
}

/// `atlas doctor --residue` on this machine.
pub(crate) fn run_residue(cwd: &Path, root: Option<&PathBuf>) -> Outcome {
    match machine_places(cwd, root) {
        Ok((places, watch)) => residue_with(&places.root, &watch, &atlas_install::SystemRegistry),
        Err(error) => refused(&error),
    }
}

#[cfg(all(test, windows))]
#[path = "install_place_tests.rs"]
mod place_tests;
#[cfg(test)]
#[path = "install_commands_tests.rs"]
mod tests;
