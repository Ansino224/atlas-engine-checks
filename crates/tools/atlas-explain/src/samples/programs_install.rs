//! Sample programs, group install: domain INSTALL (the install files, the uninstall plan, the
//! leftover scan and the payload zip of `atlas-install`). The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_install::{
    check_for_updates, check_root, install, refuse_if_running, rollback, GhCli, Group,
    GroupEntries, InstallRequest, InstalledState, Keep, Manifest, MemoryRegistry, Places, RelPath,
    Release, RunningLock, Sentinel, Shortcut, SignIn, Source, Sources, UpdateCheck, UpdateRequest,
    WebFetch, ZipLimits, ZipReader, ZipWriter,
};
use std::io::Cursor;

/// A payload of one stored file, `bin/tool.exe`.
fn tool_payload() -> Option<Vec<u8>> {
    let mut zip = ZipWriter::new("atlas-0.1.0-beta.1.zip", Cursor::new(Vec::new()));
    let name = RelPath::new("bin/tool.exe").ok()?;
    zip.add(&name, &mut &b"the tool's bytes"[..]).ok()?;
    zip.finish().ok().map(Cursor::into_inner)
}

pub(super) fn install_0008() -> AtlasError {
    let bytes = Cursor::new(b"a text file, not a zip".to_vec());
    ZipReader::open("atlas-0.1.0-beta.1.zip", bytes, ZipLimits::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn install_0009() -> AtlasError {
    let mut zip = ZipWriter::new("atlas-0.1.0-beta.1.zip", Cursor::new(Vec::new()));
    let Ok(name) = RelPath::new("notes.txt") else {
        return unexpected();
    };
    if zip.add(&name, &mut &b"first"[..]).is_err() {
        return unexpected();
    }
    zip.add(&name, &mut &b"second"[..])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn install_0010() -> AtlasError {
    let Some(mut bytes) = tool_payload() else {
        return unexpected();
    };
    // The data starts after the 30-byte local header and the 12-byte name.
    bytes[42] ^= 0x20;
    let limits = ZipLimits::default();
    let Ok(mut zip) = ZipReader::open("atlas-0.1.0-beta.1.zip", Cursor::new(bytes), limits) else {
        return unexpected();
    };
    zip.extract(0, &mut Vec::new())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn install_0011() -> AtlasError {
    let Some(bytes) = tool_payload() else {
        return unexpected();
    };
    let limits = ZipLimits {
        max_entry: 8,
        ..ZipLimits::default()
    };
    ZipReader::open("atlas-0.1.0-beta.1.zip", Cursor::new(bytes), limits)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn install_0001() -> AtlasError {
    // `installed.atl` read where the manifest was expected.
    let text = "//! atlas installed 1\n{ groups: [] }\n";
    Manifest::parse("install-manifest.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn install_0002() -> AtlasError {
    RelPath::new("../Documents/notes.txt")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn install_0003() -> AtlasError {
    // A folder Atlas did not install into: it has no `.atlas-root`.
    let folder = std::env::temp_dir().join("atlas-sample-install-plain");
    if std::fs::create_dir_all(&folder).is_err() {
        return unexpected();
    }
    check_root(&folder).err().unwrap_or_else(unexpected)
}

pub(super) fn install_0004() -> AtlasError {
    let folder = std::env::temp_dir().join("atlas-sample-install-project");
    let made = std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(folder.join("project.atl"), "x"));
    if made.is_err() {
        return unexpected();
    }
    check_root(&folder).err().unwrap_or_else(unexpected)
}

pub(super) fn install_0005() -> AtlasError {
    check_root(Path::new("/")).err().unwrap_or_else(unexpected)
}

pub(super) fn install_0006() -> AtlasError {
    Keep::parse("settings,projects")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn install_0012() -> AtlasError {
    // A path relative to the current folder: a shortcut names its program by a full path.
    let shortcut = Shortcut {
        target: r"hub\atlas-hub.exe".to_owned(),
        working_dir: "hub".to_owned(),
        icon_index: 0,
        app_id: Some("AtlasEngine.Hub".to_owned()),
    };
    shortcut.to_bytes().err().unwrap_or_else(unexpected)
}

pub(super) fn install_0013() -> AtlasError {
    Shortcut::parse("Atlas Hub.lnk", b"[InternetShortcut]")
        .err()
        .unwrap_or_else(unexpected)
}

/// A request to install `source` into `root`, with places of the sample's own.
fn install_request(root: &Path, source: &Path) -> InstallRequest {
    let base = root.parent().unwrap_or(root);
    InstallRequest {
        source: source.to_path_buf(),
        places: Places {
            root: root.to_path_buf(),
            start_menu: base.join("Start Menu"),
            uninstall_key: r"HKCU\Software\AtlasEngineSample\Uninstall".to_owned(),
            classes_key: r"HKCU\Software\AtlasEngineSample\Classes".to_owned(),
            system_folders: Vec::new(),
            user_folders: Vec::new(),
        },
        app_id: "AtlasEngine.Hub".to_owned(),
        publisher: "Atlas Engine".to_owned(),
        date: "2026-12-07".to_owned(),
        install_id: "0123456789abcdef0123456789abcdef".to_owned(),
        adopt: false,
        take_association: false,
    }
}

pub(super) fn install_0014() -> AtlasError {
    // A development build already wrote `state` into the install folder, without a sentinel.
    let root = std::env::temp_dir()
        .join("atlas-sample-install-adopt")
        .join("Atlas");
    if std::fs::create_dir_all(root.join("state")).is_err() {
        return unexpected();
    }
    let request = install_request(&root, &root.join("payload.zip"));
    install(&request, &mut MemoryRegistry::new())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn install_0015() -> AtlasError {
    // The release 0.1.0 is installed, and the folder given now holds another 0.1.0.
    let base = std::env::temp_dir().join("atlas-sample-install-differs");
    let root = base.join("Atlas");
    let source = base.join("release");
    let hub: &[u8] = b"MZ the hub";
    let Ok(path) = RelPath::new("hub/atlas-hub.exe") else {
        return unexpected();
    };
    let release = Release {
        version: "0.1.0".to_owned(),
        channel: "beta".to_owned(),
        date: "2026-12-07".to_owned(),
        files: vec![atlas_install::FileEntry {
            path,
            size: hub.len() as u64,
            sha256: atlas_history::sha256(hub),
        }],
    };
    let (Ok(text), Ok(sentinel)) = (
        release.to_text(),
        Sentinel::new("0123456789abcdef0123456789abcdef", &root).and_then(|s| s.to_text()),
    ) else {
        return unexpected();
    };
    let installed = root.join("engines").join("0.1.0");
    let made = std::fs::create_dir_all(&installed)
        .and_then(|()| std::fs::create_dir_all(source.join("hub")))
        .and_then(|()| std::fs::write(source.join("hub").join("atlas-hub.exe"), hub))
        .and_then(|()| std::fs::write(root.join(".atlas-root"), sentinel))
        .and_then(|()| std::fs::write(installed.join("release.atl"), "another release"))
        .and_then(|()| std::fs::write(source.join("release.atl"), text));
    if made.is_err() {
        return unexpected();
    }
    let request = install_request(&root, &source);
    install(&request, &mut MemoryRegistry::new())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn install_0016() -> AtlasError {
    // The Atlas Hub holds its running lock in the state folder while the uninstall checks it.
    let state = std::env::temp_dir()
        .join("atlas-sample-install-running")
        .join("state");
    let Ok(hub) = RunningLock::hold(&state, "Atlas Hub") else {
        return unexpected();
    };
    let error = refuse_if_running(&state).err().unwrap_or_else(unexpected);
    drop(hub);
    error
}

pub(super) fn install_0017() -> AtlasError {
    Sources::read(std::path::Path::new("a-folder-without-atlas"))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn install_0018() -> AtlasError {
    Source::new("github", "atlas-engine")
        .err()
        .unwrap_or_else(unexpected)
}

/// A computer without the GitHub command line.
fn no_gh() -> GhCli {
    GhCli::named("a-gh-that-is-not-installed")
}

pub(super) fn install_0019() -> AtlasError {
    no_gh().token().err().unwrap_or_else(unexpected)
}

/// An update check of an install with no release, under the folder `name`, with `sources`.
fn checked(name: &str, sources: Vec<Source>) -> Option<Result<UpdateCheck, AtlasError>> {
    let root = std::env::temp_dir().join(name);
    let state = InstalledState {
        releases: Vec::new(),
        default_release: None,
        hub: "0.1.0-beta.1".to_owned(),
        sources: Vec::new(),
    };
    std::fs::create_dir_all(root.join("config")).ok()?;
    std::fs::write(root.join("installed.atl"), state.to_text().ok()?).ok()?;
    let list = Sources {
        sources,
        ..Sources::default()
    };
    list.write(&root).ok()?;
    Some(check_for_updates(&root, &mut WebFetch, &mut no_gh()))
}

pub(super) fn install_0020() -> AtlasError {
    checked("atlas-sample-update-no-source", Vec::new())
        .and_then(Result::err)
        .unwrap_or_else(unexpected)
}

pub(super) fn install_0021() -> AtlasError {
    // Without a sign-in nothing is sent: the source fails before the network.
    Source::new("github", "owner/atlas-engine")
        .ok()
        .and_then(|source| checked("atlas-sample-update-no-gh", vec![source]))
        .and_then(Result::ok)
        .and_then(|check| check.failed.into_iter().next())
        .unwrap_or_else(unexpected)
}

pub(super) fn install_0022() -> AtlasError {
    // An install that was never updated: its Hub group keeps no copy of a version before.
    let base = std::env::temp_dir().join("atlas-sample-update-no-previous");
    let root = base.join("Atlas");
    let state = InstalledState {
        releases: Vec::new(),
        default_release: None,
        hub: "0.1.0-beta.1".to_owned(),
        sources: Vec::new(),
    };
    let manifest = Manifest::new(vec![GroupEntries::new(Group::Hub)]);
    let sentinel = Sentinel::new("0123456789abcdef0123456789abcdef", &root);
    let (Ok(state), Ok(manifest), Ok(sentinel)) = (
        state.to_text(),
        manifest.and_then(|m| m.to_text()),
        sentinel.and_then(|s| s.to_text()),
    ) else {
        return unexpected();
    };
    // What an earlier run left goes first; on the first one there is nothing.
    let _ = std::fs::remove_dir_all(&base);
    let made = std::fs::create_dir_all(&root)
        .and_then(|()| std::fs::write(root.join(".atlas-root"), sentinel))
        .and_then(|()| std::fs::write(root.join("installed.atl"), state))
        .and_then(|()| std::fs::write(root.join("install-manifest.atl"), manifest));
    if made.is_err() {
        return unexpected();
    }
    let request = UpdateRequest {
        places: install_request(&root, &root).places,
        app_id: "AtlasEngine.Hub".to_owned(),
        publisher: "Atlas Engine".to_owned(),
        date: "2026-12-12".to_owned(),
        states: Vec::new(),
    };
    rollback(&request, &mut MemoryRegistry::new())
        .err()
        .unwrap_or_else(unexpected)
}
