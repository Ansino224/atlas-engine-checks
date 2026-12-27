//! The own `.lnk` writer and reader (INS-3): what Windows' shell reads from our file (a
//! PowerShell child with `WScript.Shell` and `Shell.Application`, Windows only), the round trip,
//! the refused arguments and random bytes. Every shortcut is written into the test's own
//! temporary folder, never the Start menu.

use proptest::prelude::*;

use crate::test_support::TempDir;
use crate::Shortcut;

fn code<T>(result: atlas_core::Result<T>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(error) => error.code().to_string(),
    }
}

/// The Hub of a fixture install in `dir`: the target file exists, as it does after an install.
fn hub(dir: &std::path::Path, app_id: Option<&str>) -> Shortcut {
    let folder = dir.join("hub");
    std::fs::create_dir_all(&folder).unwrap();
    let target = folder.join("atlas-hub.exe");
    std::fs::write(&target, b"MZ not a real program").unwrap();
    Shortcut {
        target: target.to_str().unwrap().to_owned(),
        working_dir: folder.to_str().unwrap().to_owned(),
        icon_index: 0,
        app_id: app_id.map(str::to_owned),
    }
}

/// What the shell reads from the shortcut at `lnk`: target, working folder, icon location and
/// the `System.AppUserModel.ID` property, one per line.
#[cfg(windows)]
fn shell_reads(lnk: &std::path::Path) -> Vec<String> {
    let script = "$ErrorActionPreference = 'Stop'; \
        [Console]::OutputEncoding = [Text.Encoding]::UTF8; \
        $p = $env:ATLAS_TEST_LNK; \
        $s = (New-Object -ComObject WScript.Shell).CreateShortcut($p); \
        $s.TargetPath; $s.WorkingDirectory; $s.IconLocation; \
        $f = (New-Object -ComObject Shell.Application).NameSpace((Split-Path $p)).ParseName((Split-Path $p -Leaf)); \
        '' + $f.ExtendedProperty('System.AppUserModel.ID')";
    let output = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .env("ATLAS_TEST_LNK", lnk)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    text.lines().map(str::to_owned).collect()
}

#[cfg(windows)]
#[test]
fn shortcut_target_resolves_in_the_shell() {
    let dir = TempDir::new("shortcut-shell");
    // A folder name outside ASCII and with a space, as a person's profile folder may have.
    let home = dir.path().join("Pe\u{f1}a Atlas"); // lang-ignore: a folder name outside ASCII
    let shortcut = hub(&home, Some("AtlasEngine.Hub.Test"));
    let lnk = dir.path().join("Atlas Hub.lnk");
    shortcut.write(&lnk).unwrap();
    let read = shell_reads(&lnk);
    assert_eq!(read.first(), Some(&shortcut.target), "{read:?}");
    assert_eq!(read.get(1), Some(&shortcut.working_dir), "{read:?}");
    assert_eq!(
        read.get(2),
        Some(&format!("{},0", shortcut.target)),
        "{read:?}"
    );
    // Written again over itself, it still reads.
    shortcut.write(&lnk).unwrap();
    assert_eq!(Shortcut::read(&lnk).unwrap(), shortcut);
}

#[test]
fn shortcut_carries_the_app_id() {
    let dir = TempDir::new("shortcut-id");
    let shortcut = hub(dir.path(), Some("AtlasEngine.Hub.Test"));
    let lnk = dir.path().join("Atlas Hub.lnk");
    shortcut.write(&lnk).unwrap();
    let read = Shortcut::read(&lnk).unwrap();
    assert_eq!(read.app_id.as_deref(), Some("AtlasEngine.Hub.Test"));
    // The property key of System.AppUserModel.ID, {9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}, 5.
    let bytes = std::fs::read(&lnk).unwrap();
    let key = [
        0x55, 0x28, 0x4C, 0x9F, 0x79, 0x9F, 0x39, 0x4B, 0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5,
        0xF3,
    ];
    assert!(bytes.windows(16).any(|w| w == key));
    #[cfg(windows)]
    assert_eq!(
        shell_reads(&lnk).get(3).map(String::as_str),
        Some("AtlasEngine.Hub.Test")
    );
    // Without an id the file carries no property store.
    let plain = hub(dir.path(), None);
    let plain_lnk = dir.path().join("Plain.lnk");
    plain.write(&plain_lnk).unwrap();
    assert_eq!(Shortcut::read(&plain_lnk).unwrap().app_id, None);
    let plain_bytes = std::fs::read(&plain_lnk).unwrap();
    assert!(!plain_bytes.windows(16).any(|w| w == key));
    #[cfg(windows)]
    assert_eq!(shell_reads(&plain_lnk).get(3).map(String::as_str), Some(""));
}

#[test]
fn shortcut_header_is_the_documented_one() {
    let shortcut = Shortcut {
        target: r"C:\Atlas\hub\atlas-hub.exe".to_owned(),
        working_dir: r"C:\Atlas\hub".to_owned(),
        icon_index: 3,
        app_id: Some("AtlasEngine.Hub".to_owned()),
    };
    let bytes = shortcut.to_bytes().unwrap();
    assert_eq!(bytes, shortcut.to_bytes().unwrap(), "the same bytes twice");
    // HeaderSize 0x4C, then the shell link class {00021401-0000-0000-C000-000000000046}.
    assert_eq!(&bytes[..4], &[0x4C, 0, 0, 0]);
    assert_eq!(
        &bytes[4..20],
        &[1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46]
    );
    // HasLinkTargetIDList, HasLinkInfo, HasWorkingDir, HasIconLocation and IsUnicode.
    let flags = u32::from_le_bytes(bytes[20..24].try_into().unwrap());
    assert_eq!(flags, 0x01 | 0x02 | 0x10 | 0x40 | 0x80);
    // The icon index and SW_SHOWNORMAL.
    assert_eq!(i32::from_le_bytes(bytes[56..60].try_into().unwrap()), 3);
    assert_eq!(u32::from_le_bytes(bytes[60..64].try_into().unwrap()), 1);
    // The file ends with the terminal block.
    assert_eq!(&bytes[bytes.len() - 4..], &[0, 0, 0, 0]);
    assert_eq!(Shortcut::parse("Atlas Hub.lnk", &bytes).unwrap(), shortcut);
}

#[test]
fn shortcut_refuses_bad_arguments() {
    let good = Shortcut {
        target: r"C:\Atlas\hub\atlas-hub.exe".to_owned(),
        working_dir: r"C:\Atlas\hub".to_owned(),
        icon_index: 0,
        app_id: Some("AtlasEngine.Hub".to_owned()),
    };
    assert_eq!(code(good.to_bytes()), "ok");
    let long = format!(r"C:\{}", "a".repeat(257));
    assert_eq!(long.chars().count(), 260);
    for target in [
        r"hub\atlas-hub.exe",
        r"\\server\share\atlas-hub.exe",
        r"\Atlas\atlas-hub.exe",
        "C:atlas-hub.exe",
        "C:/Atlas/atlas-hub.exe",
        "C:\\Atlas\0\\atlas-hub.exe",
        "C:\\Atlas\n\\atlas-hub.exe",
        r"C:\Atlas\..\atlas-hub.exe",
        "1:\\atlas-hub.exe",
        "",
        &long,
    ] {
        let mut bad = good.clone();
        bad.target = target.to_owned();
        assert_eq!(code(bad.to_bytes()), "ATL-INSTALL-0012", "{target:?}");
        let mut bad = good.clone();
        bad.working_dir = target.to_owned();
        assert_eq!(code(bad.to_bytes()), "ATL-INSTALL-0012", "{target:?}");
    }
    let longest = format!(r"C:\{}", "a".repeat(256));
    let mut fits = good.clone();
    fits.target = longest;
    assert_eq!(code(fits.to_bytes()), "ok");
    // The long form of a path Windows gives back from `canonicalize` is taken as the plain one.
    let mut verbatim = good.clone();
    verbatim.target = r"\\?\C:\Atlas\hub\atlas-hub.exe".to_owned();
    assert_eq!(
        Shortcut::parse("x.lnk", &verbatim.to_bytes().unwrap())
            .unwrap()
            .target,
        good.target
    );
    let too_long_id = "A".repeat(128);
    for id in ["", "Atlas Engine.Hub", "Atlas\tHub", too_long_id.as_str()] {
        let mut bad = good.clone();
        bad.app_id = Some(id.to_owned());
        assert_eq!(code(bad.to_bytes()), "ATL-INSTALL-0012", "{id:?}");
    }
}

#[test]
fn shortcut_read_names_a_damaged_file() {
    let shortcut = Shortcut {
        target: r"D:\Tools\Atlas\hub\atlas-hub.exe".to_owned(),
        working_dir: r"D:\Tools\Atlas\hub".to_owned(),
        icon_index: 0,
        app_id: Some("AtlasEngine.Hub".to_owned()),
    };
    let bytes = shortcut.to_bytes().unwrap();
    assert_eq!(code(Shortcut::parse("x.lnk", &[])), "ATL-INSTALL-0013");
    assert_eq!(
        code(Shortcut::parse("x.lnk", &bytes[..40])),
        "ATL-INSTALL-0013"
    );
    let mut other_class = bytes.clone();
    other_class[4] ^= 1;
    assert_eq!(
        code(Shortcut::parse("x.lnk", &other_class)),
        "ATL-INSTALL-0013"
    );
    for cut in [77, 100, bytes.len() - 5, bytes.len() - 1] {
        assert_eq!(
            code(Shortcut::parse("x.lnk", &bytes[..cut])),
            "ATL-INSTALL-0013",
            "{cut}"
        );
    }
    let dir = TempDir::new("shortcut-missing");
    let missing = dir.path().join("none.lnk");
    assert_eq!(code(Shortcut::read(&missing)), "ATL-INSTALL-0007");
}

/// A path part the writer takes: letters, digits, spaces, dots and a few characters outside ASCII.
fn part() -> impl Strategy<Value = String> {
    "[A-Za-z0-9 ._\u{e9}\u{f1}\u{4e2d}-]{0,11}[A-Za-z0-9\u{e9}]" // lang-ignore: characters outside ASCII
}

fn path() -> impl Strategy<Value = String> {
    (
        proptest::char::range('A', 'Z'),
        proptest::collection::vec(part(), 0..6),
    )
        .prop_map(|(drive, parts)| {
            let mut text = format!("{drive}:\\");
            text.push_str(&parts.join("\\"));
            text
        })
        .prop_filter("not a dot part", |text| {
            !text.split('\\').any(|p| p == "." || p == "..")
        })
}

proptest! {
    /// Every shortcut the writer takes reads back equal, and its bytes are the same each time.
    #[test]
    fn shortcut_round_trips(
        target in path(),
        working_dir in path(),
        icon_index in any::<i32>(),
        app_id in proptest::option::of("[A-Za-z][A-Za-z0-9.]{0,40}"),
    ) {
        let shortcut = Shortcut { target, working_dir, icon_index, app_id };
        let bytes = shortcut.to_bytes().unwrap();
        prop_assert_eq!(Shortcut::parse("x.lnk", &bytes).unwrap(), shortcut.clone());
        prop_assert_eq!(shortcut.to_bytes().unwrap(), bytes);
    }

    /// Random bytes, and a valid shortcut with one byte changed or cut short, are read or
    /// refused with a code; the reader never panics.
    #[test]
    fn random_shortcut_bytes_never_panic(
        noise in proptest::collection::vec(any::<u8>(), 0..400),
        at in any::<usize>(),
        flip in 1u8..=255,
        cut in any::<usize>(),
    ) {
        let outcome = code(Shortcut::parse("x.lnk", &noise));
        prop_assert!(outcome == "ok" || outcome == "ATL-INSTALL-0013", "{}", outcome);
        let shortcut = Shortcut {
            target: r"C:\Atlas\hub\atlas-hub.exe".to_owned(),
            working_dir: r"C:\Atlas\hub".to_owned(),
            icon_index: 0,
            app_id: Some("AtlasEngine.Hub".to_owned()),
        };
        let mut bytes = shortcut.to_bytes().unwrap();
        let at = at % bytes.len();
        bytes[at] ^= flip;
        let outcome = code(Shortcut::parse("x.lnk", &bytes));
        prop_assert!(outcome == "ok" || outcome == "ATL-INSTALL-0013", "{}", outcome);
        let mut header = noise.clone();
        if header.len() >= 20 {
            header[..20].copy_from_slice(&bytes[..20]);
            let outcome = code(Shortcut::parse("x.lnk", &header));
            prop_assert!(outcome == "ok" || outcome == "ATL-INSTALL-0013", "{}", outcome);
        }
        bytes[at] ^= flip;
        let cut = cut % bytes.len();
        let outcome = code(Shortcut::parse("x.lnk", &bytes[..cut]));
        prop_assert_eq!(outcome, "ATL-INSTALL-0013");
    }
}
