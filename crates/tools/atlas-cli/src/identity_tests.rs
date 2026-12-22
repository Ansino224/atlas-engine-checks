//! The identity of an export: the defaults, what `export.atl` sets, the version information and
//! the manifest, and the refusals that write nothing.

use atlas_image::Image;
use atlas_project::{BuildProfile, GameIdentity, GameVersion, Preset};
use proptest::prelude::*;

use super::{version_texts, MANIFEST_TEXT};
use crate::export::{exit_code, export_project_with};
use crate::export_tests::Rig;
use crate::pe;
use crate::pe_edit::{checksum, edit, Subsystem};
use crate::pe_resources::{read, Id, Resource, GROUP_ICON, ICON, MANIFEST, VERSION};

fn of_kind(bytes: &[u8], kind: u16) -> Vec<Resource> {
    read(bytes)
        .unwrap()
        .into_iter()
        .filter(|r| r.kind == Id::Number(kind))
        .collect()
}

fn exported(rig: &Rig, preset: &Preset) -> Vec<u8> {
    let report = export_project_with(&rig.project(), preset, &rig.engine()).unwrap();
    std::fs::read(report.out.join("fall.exe")).unwrap()
}

fn texts(exe: &[u8]) -> Vec<(String, String)> {
    version_texts(&of_kind(exe, VERSION)[0].bytes).unwrap()
}

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn an_export_without_an_identity_takes_the_project() {
    let rig = Rig::new();
    let exe = exported(&rig, &rig.preset("dist"));
    assert_eq!(
        texts(&exe),
        pairs(&[
            ("FileDescription", "fall"),
            ("FileVersion", "0.1.0"),
            ("InternalName", "fall"),
            ("OriginalFilename", "fall.exe"),
            ("ProductName", "fall"),
            ("ProductVersion", "0.1.0"),
        ])
    );
    assert_eq!(of_kind(&exe, ICON).len(), 6);
    assert_eq!(of_kind(&exe, GROUP_ICON).len(), 1);
    assert_eq!(of_kind(&exe, MANIFEST)[0].bytes, MANIFEST_TEXT.as_bytes());
    assert_eq!(pe::read(&exe).unwrap().subsystem, 2);
    assert_eq!(checksum(&exe), Some(pe::read(&exe).unwrap().checksum));
}

#[test]
fn the_identity_of_the_preset_is_written() {
    let rig = Rig::new();
    let picture = Image::new(256, 256, [5, 6, 7, 255].repeat(256 * 256)).unwrap();
    std::fs::create_dir_all(rig.project().join("art")).unwrap();
    std::fs::write(
        rig.project().join("art/icon.png"),
        picture.to_png().unwrap(),
    )
    .unwrap();
    let preset = Preset {
        identity: GameIdentity {
            icon: Some("art/icon.png".to_owned()),
            company: Some("Acme".to_owned()),
            copyright: Some("\u{a9} 2026 Acme".to_owned()), // lang-ignore
            product: Some("Fall Game".to_owned()),
            version: GameVersion::parse("1.2.3.4"),
        },
        ..rig.preset("dist")
    };
    let report = export_project_with(&rig.project(), &preset, &rig.engine()).unwrap();
    assert!(
        !report.unused.contains(&"art/icon.png".to_owned()),
        "the icon is used: {:?}",
        report.unused
    );
    let exe = std::fs::read(report.out.join("fall.exe")).unwrap();
    assert_eq!(
        texts(&exe),
        pairs(&[
            ("CompanyName", "Acme"),
            ("FileDescription", "Fall Game"),
            ("FileVersion", "1.2.3.4"),
            ("InternalName", "fall"),
            ("LegalCopyright", "\u{a9} 2026 Acme"), // lang-ignore
            ("OriginalFilename", "fall.exe"),
            ("ProductName", "Fall Game"),
            ("ProductVersion", "1.2.3.4"),
        ])
    );
    assert_eq!(of_kind(&exe, ICON)[0].bytes[40..44], [7, 6, 5, 255]);
    // The numbers Windows compares: the signature, then the two halves of each version.
    let version = &of_kind(&exe, VERSION)[0].bytes;
    let word = |at: usize| u32::from_le_bytes(version[at..at + 4].try_into().unwrap());
    assert_eq!(word(40), 0xfeef_04bd);
    for at in [48, 56] {
        assert_eq!((word(at), word(at + 4)), (0x0001_0002, 0x0003_0004));
    }
    assert_eq!(
        usize::from(u16::from_le_bytes([version[0], version[1]])),
        version.len()
    );
}

#[test]
fn a_debug_export_stays_a_console_program() {
    let rig = Rig::new();
    for (profile, subsystem) in [
        (BuildProfile::Debug, 3),
        (BuildProfile::Profiling, 2),
        (BuildProfile::Release, 2),
    ] {
        let preset = Preset {
            profile,
            ..rig.preset(profile.key())
        };
        let exe = exported(&rig, &preset);
        assert_eq!(pe::read(&exe).unwrap().subsystem, subsystem, "{profile:?}");
        assert_eq!(of_kind(&exe, GROUP_ICON).len(), 1, "{profile:?}");
    }
}

#[test]
fn an_executable_with_its_own_icon_keeps_it() {
    let rig = Rig::new();
    let own = |kind: u16| Resource {
        kind: Id::Number(kind),
        name: Id::Number(5),
        language: 0,
        bytes: b"own".to_vec(),
    };
    let runner = rig.engine().runner;
    let bytes = std::fs::read(&runner).unwrap();
    let bytes = edit(&bytes, Subsystem::Console, &[own(ICON), own(GROUP_ICON)]).unwrap();
    std::fs::write(&runner, bytes).unwrap();
    let exe = exported(&rig, &rig.preset("dist"));
    assert_eq!(of_kind(&exe, ICON), [own(ICON)]);
    assert_eq!(of_kind(&exe, GROUP_ICON), [own(GROUP_ICON)]);
    assert_eq!(of_kind(&exe, MANIFEST).len(), 1);
}

#[test]
fn a_refused_identity_writes_nothing() {
    let rig = Rig::new();
    let with_icon = |icon: &str| Preset {
        identity: GameIdentity {
            icon: Some(icon.to_owned()),
            ..GameIdentity::default()
        },
        ..rig.preset("dist")
    };
    rig.scratch.write("game/art/text.dat", "not a picture");
    std::fs::write(rig.project().join("art/big.dat"), vec![0; (8 << 20) + 1]).unwrap();
    for (icon, why) in [
        ("art/gone.png", "ATL-ASSET"),
        ("art/text.dat", "PNG or JPEG"),
        ("art/big.dat", "ATL-ASSET"),
        ("art", "ATL-ASSET"),
    ] {
        let error =
            export_project_with(&rig.project(), &with_icon(icon), &rig.engine()).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-EXPORT-0014", "{error}");
        assert!(error.to_string().contains(why), "{why}: {error}");
        assert_eq!(exit_code(&error), 1, "the project is at fault");
    }
    std::fs::write(rig.engine().runner, b"MZ stand-in runner").unwrap();
    let error =
        export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0013", "{error}");
    assert_eq!(exit_code(&error), 2);
    assert!(!rig.out("dist").exists());
}

#[test]
fn the_manifest_says_what_the_design_asks() {
    for part in [
        "<dpiAwareness xmlns=\"http://schemas.microsoft.com/SMI/2016/WindowsSettings\">PerMonitorV2, PerMonitor</dpiAwareness>",
        "<activeCodePage xmlns=\"http://schemas.microsoft.com/SMI/2019/WindowsSettings\">UTF-8</activeCodePage>",
        "name=\"Microsoft.Windows.Common-Controls\" version=\"6.0.0.0\"",
        "<requestedExecutionLevel level=\"asInvoker\" uiAccess=\"false\"/>",
        "<supportedOS Id=\"{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}\"/>",
    ] {
        assert!(MANIFEST_TEXT.contains(part), "{part}");
    }
}

#[test]
fn manifest_asks_for_long_paths() {
    let ask = "<longPathAware xmlns=\"http://schemas.microsoft.com/SMI/2016/WindowsSettings\">true</longPathAware>";
    let settings = MANIFEST_TEXT
        .split_once("<windowsSettings>")
        .and_then(|(_, rest)| rest.split_once("</windowsSettings>"));
    assert!(settings.is_some_and(|(inside, _)| inside.contains(ask)));
}

proptest! {
    #[test]
    fn damaged_version_information_never_panics(
        cut in 0_usize..700,
        edits in prop::collection::vec((0_usize..700, any::<u16>()), 0..8),
    ) {
        let identity = super::Identity {
            file: "fall.exe",
            name: "fall",
            company: Some("Acme"),
            copyright: None,
            product: "Fall",
            version: "1.2",
            file_version: "1.2",
            parts: [1, 2, 0, 0],
        };
        let mut bytes = super::version_information(&identity);
        prop_assert!(version_texts(&bytes).is_some());
        let last = bytes.len() - 2;
        for (at, value) in edits {
            let at = at.min(last);
            bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
        }
        let _ = version_texts(&bytes);
        let _ = version_texts(&bytes[..cut.min(bytes.len())]);
    }
}
