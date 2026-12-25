//! The export presets of a project (`export.atl`), the content globs and the cache folder
//! outside the project (build-system design, sections 6, 6.1 and EX-4).

use std::path::Path;

use atlas_core::Result;

use crate::export_preset::{
    cache_folder, export_preset, export_presets_of, export_presets_text, glob_matches, included,
    project_cache, BuildProfile, ExportTarget, Package, Preset, DEFAULT_PRESET, EXPORT_FILE,
};
use crate::testutil::Scratch;
use crate::GameIdentity;

fn code<T: std::fmt::Debug>(result: Result<T>) -> String {
    result.unwrap_err().code().to_string()
}

fn presets(body: &str) -> Result<Vec<Preset>> {
    export_presets_of(EXPORT_FILE, &format!("//! atlas export 1\n{body}\n"))
}

/// The key a refusal of `ATL-PROJECT-0031` names (the quoted text after "at").
fn refused_at(body: &str) -> String {
    let error = presets(body).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0031", "{error}");
    let text = error.to_string();
    let start = text.find("at `").unwrap() + 4;
    let end = start + text[start..].find('`').unwrap();
    text[start..end].to_owned()
}

#[test]
fn a_full_preset_reads_every_field() {
    let read = presets(
        "{ presets: [ { name: \"Windows x64\", target: \"windows-x64\", profile: \"debug\", out: \"dist/win\", include: [\"extra/**\"], exclude: [\"extra/big/*.png\"], symbols: true, notices: true } ] }",
    )
    .unwrap();
    assert_eq!(
        read,
        vec![Preset {
            name: "Windows x64".to_owned(),
            target: ExportTarget::WindowsX64,
            profile: BuildProfile::Debug,
            out: Some("dist/win".to_owned()),
            include: vec!["extra/**".to_owned()],
            exclude: vec!["extra/big/*.png".to_owned()],
            symbols: true,
            notices: true,
            identity: GameIdentity::default(),
            log: crate::LogSettings::default(),
            package: Package::Folder,
            sign: false,
        }]
    );
}

#[test]
fn a_minimal_preset_takes_the_defaults() {
    let read = presets("{ presets: [ { name: \"web\", target: \"web\" } ] }").unwrap();
    assert_eq!(read.len(), 1);
    let preset = &read[0];
    assert_eq!(preset.target, ExportTarget::Web);
    assert_eq!(preset.profile, BuildProfile::Release);
    assert_eq!(preset.out, None);
    assert!(preset.include.is_empty() && preset.exclude.is_empty());
    assert!(!preset.symbols);
    assert!(!preset.notices);
}

#[test]
fn every_target_and_profile_has_its_key() {
    for (key, target) in [
        ("windows-x64", ExportTarget::WindowsX64),
        ("windows-arm64", ExportTarget::WindowsArm64),
        ("web", ExportTarget::Web),
    ] {
        assert_eq!(target.key(), key);
        assert_eq!(ExportTarget::from_key(key), Some(target));
    }
    assert_eq!(ExportTarget::from_key("linux-x64"), None);
    assert_eq!(ExportTarget::from_key("windows-x86"), None);
    for (key, profile) in [
        ("debug", BuildProfile::Debug),
        ("profiling", BuildProfile::Profiling),
        ("release", BuildProfile::Release),
    ] {
        assert_eq!(profile.key(), key);
        assert_eq!(BuildProfile::from_key(key), Some(profile));
    }
    assert_eq!(BuildProfile::from_key("Release"), None);
}

#[test]
fn presets_round_trip_through_their_text() {
    let list = vec![
        Preset::default(),
        Preset {
            name: "Debug build".to_owned(),
            target: ExportTarget::WindowsArm64,
            profile: BuildProfile::Profiling,
            out: Some("out/debug".to_owned()),
            include: vec!["a/*.png".to_owned(), "b/**".to_owned()],
            exclude: vec!["b/skip?.atl".to_owned()],
            symbols: true,
            notices: false,
            identity: GameIdentity::default(),
            log: crate::LogSettings::default(),
            package: Package::Zip,
            sign: true,
        },
        Preset {
            name: "With notices".to_owned(),
            notices: true,
            ..Preset::default()
        },
    ];
    let text = export_presets_text(&list).unwrap();
    assert!(text.starts_with("//! atlas export 2\n"), "{text}");
    assert_eq!(export_presets_of(EXPORT_FILE, &text).unwrap(), list);
}

#[test]
fn the_default_preset_is_windows_x64_release() {
    let preset = Preset::default();
    assert_eq!(preset.name, DEFAULT_PRESET);
    assert_eq!(DEFAULT_PRESET, "Windows x64");
    assert_eq!(preset.target, ExportTarget::WindowsX64);
    assert_eq!(preset.profile, BuildProfile::Release);
    assert_eq!(preset.out, None);
    assert!(!preset.symbols);
    assert!(!preset.notices);
}

#[test]
fn bad_presets_are_refused_with_the_key() {
    for (body, key) in [
        ("{ presets: \"x\" }", "presets"),
        ("{ presets: [] }", "presets"),
        (
            "{ other: 1, presets: [ { name: \"a\", target: \"web\" } ] }",
            "other",
        ),
        ("{ presets: [ 1 ] }", "presets[0]"),
        ("{ presets: [ { target: \"web\" } ] }", "presets[0].name"),
        (
            "{ presets: [ { name: \"\", target: \"web\" } ] }",
            "presets[0].name",
        ),
        (
            "{ presets: [ { name: 3, target: \"web\" } ] }",
            "presets[0].name",
        ),
        ("{ presets: [ { name: \"a\" } ] }", "presets[0].target"),
        (
            "{ presets: [ { name: \"a\", target: \"mars\" } ] }",
            "presets[0].target",
        ),
        (
            "{ presets: [ { name: \"a\", target: \"web\", profile: \"fast\" } ] }",
            "presets[0].profile",
        ),
        (
            "{ presets: [ { name: \"a\", target: \"web\", out: \"\" } ] }",
            "presets[0].out",
        ),
        (
            "{ presets: [ { name: \"a\", target: \"web\", out: 1 } ] }",
            "presets[0].out",
        ),
        (
            "{ presets: [ { name: \"a\", target: \"web\", symbols: \"yes\" } ] }",
            "presets[0].symbols",
        ),
        (
            "{ presets: [ { name: \"a\", target: \"web\", notices: \"yes\" } ] }",
            "presets[0].notices",
        ),
        (
            "{ presets: [ { name: \"a\", target: \"web\", notices: 1 } ] }",
            "presets[0].notices",
        ),
        (
            "{ presets: [ { name: \"a\", target: \"web\", include: \"*\" } ] }",
            "presets[0].include",
        ),
        (
            "{ presets: [ { name: \"a\", target: \"web\", include: [1] } ] }",
            "presets[0].include[0]",
        ),
        (
            "{ presets: [ { name: \"a\", target: \"web\", exclude: [\"../x\"] } ] }",
            "presets[0].exclude[0]",
        ),
        (
            "{ presets: [ { name: \"a\", target: \"web\", exclude: [\"/abs\"] } ] }",
            "presets[0].exclude[0]",
        ),
        (
            "{ presets: [ { name: \"a\", target: \"web\", exclude: [\"a\\\\b\"] } ] }",
            "presets[0].exclude[0]",
        ),
        (
            "{ presets: [ { name: \"a\", target: \"web\", exclude: [\"a//b\"] } ] }",
            "presets[0].exclude[0]",
        ),
        (
            "{ presets: [ { name: \"a\", target: \"web\", exclude: [\"\"] } ] }",
            "presets[0].exclude[0]",
        ),
        (
            "{ presets: [ { name: \"a\", target: \"web\", colour: 1 } ] }",
            "presets[0].colour",
        ),
        (
            "{ presets: [ { name: \"a\", target: \"web\" }, { name: \"a\", target: \"web\" } ] }",
            "presets[1].name",
        ),
    ] {
        assert_eq!(refused_at(body), key, "{body}");
    }
    let long = "n".repeat(65);
    let body = format!("{{ presets: [ {{ name: \"{long}\", target: \"web\" }} ] }}");
    assert_eq!(refused_at(&body), "presets[0].name");
    let at_limit = "n".repeat(64);
    let body = format!("{{ presets: [ {{ name: \"{at_limit}\", target: \"web\" }} ] }}");
    assert_eq!(presets(&body).unwrap()[0].name, at_limit);
    let control = "{ presets: [ { name: \"a\\tb\", target: \"web\" } ] }";
    assert_eq!(refused_at(control), "presets[0].name");
}

#[test]
fn another_document_type_and_a_newer_version_are_refused() {
    let other = "//! atlas settings 1\n{ presets: [ { name: \"a\", target: \"web\" } ] }\n";
    assert_eq!(
        code(export_presets_of(EXPORT_FILE, other)),
        "ATL-PROJECT-0031"
    );
    let newer = "//! atlas export 3\n{ presets: [ { name: \"a\", target: \"web\" } ] }\n";
    assert_eq!(
        code(export_presets_of(EXPORT_FILE, newer)),
        "ATL-FORMAT-0007"
    );
}

#[test]
fn a_project_without_export_atl_has_the_default_preset_only() {
    let dir = Scratch::new();
    assert_eq!(export_preset(dir.path(), None).unwrap(), Preset::default());
    assert_eq!(
        export_preset(dir.path(), Some(DEFAULT_PRESET)).unwrap(),
        Preset::default()
    );
    let error = export_preset(dir.path(), Some("Web")).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0032");
    assert!(error.to_string().contains("Windows x64"), "{error}");
}

#[test]
fn a_preset_is_found_by_name_and_the_first_is_the_default() {
    let dir = Scratch::new();
    let text = "//! atlas export 1\n{ presets: [ { name: \"Fast\", target: \"windows-x64\", profile: \"debug\" }, { name: \"Ship\", target: \"windows-x64\" } ] }\n";
    std::fs::write(dir.path().join(EXPORT_FILE), text).unwrap();
    assert_eq!(export_preset(dir.path(), None).unwrap().name, "Fast");
    assert_eq!(
        export_preset(dir.path(), Some("Ship")).unwrap().name,
        "Ship"
    );
    let error = export_preset(dir.path(), Some("Windows x64")).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0032");
    assert!(error.to_string().contains("Fast, Ship"), "{error}");
    std::fs::write(
        dir.path().join(EXPORT_FILE),
        "//! atlas export 1\n{ presets: 1 }\n",
    )
    .unwrap();
    assert_eq!(code(export_preset(dir.path(), None)), "ATL-PROJECT-0031");
}

/// A file from before 32-bit Windows was dropped (ADR 0049), one preset of each kind.
const WITH_X86: &str = "//! atlas export 2\n{ presets: [ { name: \"Old PCs\", target: \"windows-x86\", out: \"old\" }, { name: \"Ship\", target: \"windows-x64\", out: \"new\" }, { name: \"Arm\", target: \"windows-arm64\" } ] }\n";

#[test]
fn a_preset_for_32_bit_windows_is_refused_and_the_others_still_work() {
    let dir = Scratch::new();
    std::fs::write(dir.path().join(EXPORT_FILE), WITH_X86).unwrap();
    // The first preset is the default one, so it is refused with and without its name.
    for name in [None, Some("Old PCs")] {
        let error = export_preset(dir.path(), name).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0052", "{error}");
        let text = error.to_string();
        for part in ["windows-x86", "presets[0].target", "export.atl"] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(error.to_string().contains("use windows-x64"), "{error}");
    }
    let ship = export_preset(dir.path(), Some("Ship")).unwrap();
    assert_eq!(ship.target, ExportTarget::WindowsX64);
    assert_eq!(ship.out.as_deref(), Some("new"));
    let arm = export_preset(dir.path(), Some("Arm")).unwrap();
    assert_eq!(arm.target, ExportTarget::WindowsArm64);
    // A name of none lists every preset of the file, the refused one too.
    let error = export_preset(dir.path(), Some("Web")).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0032");
    assert!(error.to_string().contains("Old PCs, Ship, Arm"), "{error}");
}

/// The whole list is refused, never given without the preset: a program that writes the list back
/// cannot drop one.
#[test]
fn the_list_with_a_32_bit_preset_is_refused_not_shortened() {
    assert_eq!(
        code(export_presets_of(EXPORT_FILE, WITH_X86)),
        "ATL-PROJECT-0052"
    );
    // The file is still read whole: another fault or a name used twice is told as before.
    for (from, to, key) in [
        ("\"windows-arm64\"", "\"mars\"", "presets[2].target"),
        ("\"Arm\"", "\"Old PCs\"", "presets[2].name"),
    ] {
        let dir = Scratch::new();
        let text = WITH_X86.replace(from, to);
        std::fs::write(dir.path().join(EXPORT_FILE), text).unwrap();
        let error = export_preset(dir.path(), Some("Ship")).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0031", "{error}");
        assert!(error.to_string().contains(key), "{error}");
    }
}

/// What the Studio does with a project: open it, change it, save it.
#[test]
fn opening_and_saving_a_project_keeps_its_32_bit_preset() {
    let dir = Scratch::project("old");
    let file = dir.path().join(EXPORT_FILE);
    std::fs::write(&file, WITH_X86).unwrap();
    let mut session = crate::Session::open(dir.path()).unwrap();
    session.update(|m| m.name = "renamed".into()).unwrap();
    assert!(session.save().unwrap());
    drop(session);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), WITH_X86);
}

#[test]
fn globs_match_by_segment() {
    for (pattern, path, matches) in [
        ("scenes/main.atl", "scenes/main.atl", true),
        ("scenes/main.atl", "scenes/main.atlx", false),
        ("scenes/*.atl", "scenes/main.atl", true),
        ("scenes/*.atl", "scenes/sub/main.atl", false),
        ("scenes/*", "scenes", false),
        ("*.png", "a.png", true),
        ("*.png", "dir/a.png", false),
        ("**/*.png", "a.png", true),
        ("**/*.png", "dir/sub/a.png", true),
        ("dir/**", "dir/a", true),
        ("dir/**", "dir/a/b/c", true),
        ("dir/**", "dir", true),
        ("dir/**", "other/a", false),
        ("a/**/b", "a/b", true),
        ("a/**/b", "a/x/y/b", true),
        ("a/**/b", "a/x/y/c", false),
        ("?.atl", "a.atl", true),
        ("?.atl", "ab.atl", false),
        ("a*b*c", "abc", true),
        ("a*b*c", "axxbyyc", true),
        ("a*b*c", "axxbyy", false),
        ("*", "", false),
        ("a", "A", false),
    ] {
        assert_eq!(
            glob_matches(pattern, path),
            matches,
            "{pattern} against {path}"
        );
    }
}

#[test]
fn included_means_an_include_and_no_exclude() {
    let include = vec!["extra/**".to_owned()];
    let exclude = vec!["extra/big/*".to_owned()];
    assert!(included("extra/a.png", &include, &exclude));
    assert!(!included("extra/big/a.png", &include, &exclude));
    assert!(!included("other/a.png", &include, &exclude));
    assert!(!included("extra/a.png", &[], &exclude));
}

#[test]
fn the_cache_folder_is_per_project_and_profile_under_the_base() {
    let base = Path::new("C:/Users/u/AppData/Local/Atlas/cache");
    let here = Path::new("C:/games/fall");
    let there = Path::new("C:/games/fall-copy");
    let release = cache_folder(base, "fall", here, BuildProfile::Release);
    let debug = cache_folder(base, "fall", here, BuildProfile::Debug);
    assert_eq!(release.parent(), debug.parent());
    assert_eq!(release.parent().unwrap(), project_cache(base, "fall", here));
    assert!(release.ends_with("release") && debug.ends_with("debug"));
    assert!(release.starts_with(base));
    let project = project_cache(base, "fall", here);
    let folder = project.file_name().unwrap().to_string_lossy().into_owned();
    // The name, a dash and 16 hexadecimal digits of the folder's hash.
    let (name, id) = folder.split_once('-').unwrap();
    assert_eq!(name, "fall");
    assert_eq!(id.len(), 16);
    assert!(id.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
    // Two folders of the same name do not share a cache; the same folder always gets the same.
    assert_ne!(project, project_cache(base, "fall", there));
    assert_eq!(project, project_cache(base, "fall", here));
    assert_eq!(project.parent().unwrap(), base);
}

#[test]
fn an_export_file_that_cannot_be_read_is_an_io_error_not_the_default() {
    let dir = Scratch::new();
    std::fs::create_dir_all(dir.path().join(EXPORT_FILE)).unwrap();
    assert_eq!(code(export_preset(dir.path(), None)), "ATL-PROJECT-0005");
}

fn presets_v2(body: &str) -> Result<Vec<Preset>> {
    export_presets_of(EXPORT_FILE, &format!("//! atlas export 2\n{body}\n"))
}

/// Signing is yes or no in the project (EXP-H): the command, a key or a password live outside it,
/// so a preset that writes one is refused, and the canonical text holds only the switch.
#[test]
fn no_secret_in_export_atl() {
    let read = presets_v2(
        "{ presets: [ { name: \"Ship\", target: \"windows-x64\", package: \"zip\", sign: true } ] }",
    )
    .unwrap();
    assert!(read[0].sign);
    assert_eq!(read[0].package, Package::Zip);
    let text = export_presets_text(&read).unwrap();
    assert!(text.contains("sign: true"), "{text}");
    assert!(text.contains("package: \"zip\""), "{text}");
    assert_eq!(presets_v2(text.split_once('\n').unwrap().1).unwrap(), read);
    for refused in [
        "sign: \"signtool sign /f key.pfx /p hunter2 {file}\"",
        "sign: { command: \"signtool\" }",
        "sign_command: \"signtool\"",
        "password: \"hunter2\"",
        "package: \"tar\"",
        "package: true",
    ] {
        let body =
            format!("{{ presets: [ {{ name: \"Ship\", target: \"windows-x64\", {refused} }} ] }}");
        let error = presets_v2(&body).unwrap_err();
        assert_eq!(
            error.code().to_string(),
            "ATL-PROJECT-0031",
            "{refused}: {error}"
        );
        assert!(!error.to_string().contains("hunter2"), "{error}");
    }
    // The defaults: a folder, not signed; the text of such a preset names neither field.
    let plain = Preset::default();
    assert_eq!(plain.package, Package::Folder);
    assert!(!plain.sign);
    let text = export_presets_text(&[plain]).unwrap();
    assert!(
        !text.contains("sign") && !text.contains("package"),
        "{text}"
    );
    let folder = presets_v2(
        "{ presets: [ { name: \"Ship\", target: \"windows-x64\", package: \"folder\", sign: false } ] }",
    )
    .unwrap();
    assert_eq!(
        folder,
        [Preset {
            name: "Ship".to_owned(),
            ..Preset::default()
        }]
    );
    assert_eq!(Package::Folder.key(), "folder");
    assert_eq!(Package::Zip.key(), "zip");
    // Version 1 does not know them.
    assert_eq!(
        code(presets(
            "{ presets: [ { name: \"Ship\", target: \"windows-x64\", sign: true } ] }"
        )),
        "ATL-PROJECT-0031"
    );
}
