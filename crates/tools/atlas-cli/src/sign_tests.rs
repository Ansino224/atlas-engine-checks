//! The signing hook and the zip of an export (EXP-H). The signing program of these tests is this
//! test executable itself, which runs [`fake_signer`] alone: no shell and no program of the machine.

use std::path::{Path, PathBuf};

use atlas_install::{ZipLimits, ZipReader};
use atlas_jobs::JobSystem;
use atlas_project::{Package, Preset};

use super::{command_words, partial_name, write_zip, FILE_MARK};
use crate::export::{export_project_with, Engine};
use crate::export_tests::{files_under, Rig};

/// What the fake signer appends to the file it signs, before the arguments it was given.
const SIGNATURE: &[u8] = b"\nsigned-by-the-test\n";

/// The words after the path that make [`fake_signer`] fail.
const FAIL: &str = "refuse-to-sign";

/// The words after the path that make [`fake_signer`] leave a file that is no executable.
const BREAK: &str = "break-the-file";

/// The signing command that runs [`fake_signer`] of this executable on the file, with `extra`
/// after it.
fn signer(extra: &str) -> String {
    let me = std::env::current_exe().unwrap();
    format!(
        "\"{}\" --exact --ignored --nocapture sign::tests::fake_signer {FILE_MARK} {extra}",
        me.display()
    )
}

fn signing(rig: &Rig, extra: &str) -> Engine {
    Engine {
        sign_command: Some(signer(extra)),
        ..rig.engine()
    }
}

fn signed_preset(rig: &Rig, out: &str) -> Preset {
    Preset {
        sign: true,
        ..rig.preset(out)
    }
}

/// The signing program of the tests: appends [`SIGNATURE`] and its arguments after the file to the
/// executable it is given, or fails when they hold [`FAIL`]. Alone it finds no file and does
/// nothing.
#[test]
#[ignore = "the signing program the sign tests run; alone it does nothing"]
fn fake_signer() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(at) = args
        .iter()
        .position(|a| is_executable(a) && Path::new(a).is_file())
    else {
        return;
    };
    let after = &args[at + 1..];
    assert!(!after.iter().any(|a| a == FAIL), "the signer refuses");
    if after.iter().any(|a| a == BREAK) {
        std::fs::write(&args[at], b"MZ").unwrap();
        return;
    }
    let mut bytes = std::fs::read(&args[at]).unwrap();
    bytes.extend_from_slice(SIGNATURE);
    bytes.extend_from_slice(after.join("\n").as_bytes());
    std::fs::write(&args[at], bytes).unwrap();
}

#[test]
fn sign_runs_after_every_edit() {
    let rig = Rig::new();
    let plain = export_project_with(&rig.project(), &rig.preset("plain"), &rig.engine()).unwrap();
    assert!(!plain.notes().iter().any(|n| n.contains("signed")));
    let report = export_project_with(
        &rig.project(),
        &signed_preset(&rig, "dist"),
        &signing(&rig, ""),
    )
    .unwrap();
    let edited = std::fs::read(rig.out("plain/fall.exe")).unwrap();
    let signed = std::fs::read(rig.out("dist/fall.exe")).unwrap();
    // The signed file is the executable with every edit (identity, checksum) and the signature
    // after them: nothing edited it after the signer.
    let mut expected = edited.clone();
    expected.extend_from_slice(SIGNATURE);
    assert_eq!(signed, expected);
    assert!(!crate::pe_resources::read(&edited).unwrap().is_empty());
    let notes = report.notes();
    assert!(
        notes
            .iter()
            .any(|n| n.contains("signed") && n.contains(super::SIGN_VARIABLE)),
        "{notes:?}"
    );
    assert!(
        notes.iter().any(|n| n.contains("1 passed")),
        "the signer's output is in the report: {notes:?}"
    );
    // The zip holds the signed executable.
    let zipped = Preset {
        package: Package::Zip,
        ..signed_preset(&rig, "zipped")
    };
    export_project_with(&rig.project(), &zipped, &signing(&rig, "")).unwrap();
    let zip = rig.out("zipped/fall-0.1.0-windows-x64.zip");
    let mut reader = ZipReader::open(
        "zip",
        std::fs::File::open(&zip).unwrap(),
        ZipLimits::default(),
    )
    .unwrap();
    let index = reader.find("fall.exe").unwrap();
    let mut inside = Vec::new();
    reader.extract(index, &mut inside).unwrap();
    assert_eq!(inside, expected);
    // Nothing is left in the cache.
    assert!(no_executable_under(&rig.scratch.path().join("cache")));
}

/// Whether `path` names an `.exe`.
fn is_executable(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

/// Whether no `.exe` is under `dir`.
fn no_executable_under(dir: &Path) -> bool {
    files_under(dir).iter().all(|f| !is_executable(f))
}

#[test]
fn the_sign_command_runs_without_a_shell() {
    let rig = Rig::new();
    let marker = format!("shell-{}.txt", std::process::id());
    let extra = format!("& echo text > {marker} | more ; %PATH% $HOME");
    export_project_with(
        &rig.project(),
        &signed_preset(&rig, "dist"),
        &signing(&rig, &extra),
    )
    .unwrap();
    let signed = std::fs::read(rig.out("dist/fall.exe")).unwrap();
    let text = String::from_utf8_lossy(&signed);
    let given = text.rsplit_once("signed-by-the-test\n").unwrap().1;
    // Every word reached the program as it was typed: nothing was run, redirected or expanded.
    assert_eq!(
        given.split('\n').collect::<Vec<_>>(),
        [
            "&",
            "echo",
            "text",
            ">",
            marker.as_str(),
            "|",
            "more",
            ";",
            "%PATH%",
            "$HOME"
        ]
    );
    let made: Vec<PathBuf> = [rig.scratch.path().to_path_buf(), PathBuf::from(".")]
        .iter()
        .map(|d| d.join(&marker))
        .filter(|p| p.exists())
        .collect();
    assert_eq!(made, Vec::<PathBuf>::new());
    assert!(!files_under(rig.scratch.path())
        .iter()
        .any(|f| f.ends_with(&marker)));
}

#[test]
fn a_failed_signature_leaves_no_executable() {
    let rig = Rig::new();
    let error = export_project_with(
        &rig.project(),
        &signed_preset(&rig, "dist"),
        &signing(&rig, FAIL),
    )
    .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0016", "{error}");
    assert!(error.to_string().contains("fall.exe"), "{error}");
    assert!(!rig.out("dist").exists(), "nothing is written");
    assert!(no_executable_under(&rig.scratch.path().join("cache")));
    // A signer that leaves no executable of the target.
    let error = export_project_with(
        &rig.project(),
        &signed_preset(&rig, "dist"),
        &signing(&rig, BREAK),
    )
    .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0016", "{error}");
    assert!(error.to_string().contains("no executable"), "{error}");
    assert!(!rig.out("dist").exists(), "nothing is written");
    // A program that does not start, and a command without the mark, fail the same way.
    for command in ["atlas-test-no-such-signer {file}", "signtool sign", "  "] {
        let engine = Engine {
            sign_command: Some(command.to_owned()),
            ..rig.engine()
        };
        let error =
            export_project_with(&rig.project(), &signed_preset(&rig, "dist"), &engine).unwrap_err();
        assert_eq!(
            error.code().to_string(),
            "ATL-EXPORT-0016",
            "{command}: {error}"
        );
        assert!(!rig.out("dist").exists(), "nothing is written");
    }
}

#[test]
fn sign_without_a_command_is_a_coded_error() {
    let rig = Rig::new();
    let error = export_project_with(&rig.project(), &signed_preset(&rig, "dist"), &rig.engine())
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0015", "{error}");
    let text = error.to_string();
    assert!(text.contains(super::SIGN_VARIABLE), "{text}");
    assert!(!rig.out("dist").exists(), "nothing is written");
    assert!(
        !rig.scratch.path().join("cache").exists(),
        "refused before the build"
    );
}

#[test]
fn two_zips_are_equal() {
    let rig = Rig::new();
    let zipped = |out: &str| Preset {
        package: Package::Zip,
        ..rig.preset(out)
    };
    let first = export_project_with(&rig.project(), &zipped("a"), &rig.engine()).unwrap();
    export_project_with(&rig.project(), &zipped("b"), &rig.engine()).unwrap();
    let name = "fall-0.1.0-windows-x64.zip";
    assert_eq!(
        files_under(&rig.out("a")),
        [name, "fall.atlaspack", "fall.exe"]
    );
    let a = std::fs::read(rig.out("a").join(name)).unwrap();
    let b = std::fs::read(rig.out("b").join(name)).unwrap();
    assert!(a == b, "the same files give the same zip");
    let reader = ZipReader::open("zip", std::io::Cursor::new(&a), ZipLimits::default()).unwrap();
    let names: Vec<&str> = reader.entries().iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["fall.atlaspack", "fall.exe"]);
    assert!(
        first
            .files
            .iter()
            .any(|(f, size)| f == name && *size == a.len() as u64),
        "{:?}",
        first.files
    );
    // A second export into the same folder replaces the zip.
    export_project_with(&rig.project(), &zipped("a"), &rig.engine()).unwrap();
    assert_eq!(std::fs::read(rig.out("a").join(name)).unwrap(), a);
    // Without the field, no zip.
    export_project_with(&rig.project(), &rig.preset("c"), &rig.engine()).unwrap();
    assert_eq!(files_under(&rig.out("c")), ["fall.atlaspack", "fall.exe"]);
}

#[test]
fn the_zip_is_compressed_and_the_same_with_any_threads() {
    let rig = Rig::new();
    let zip = |out: &str, threads: usize| {
        let preset = Preset {
            package: Package::Zip,
            ..rig.preset(out)
        };
        let engine = Engine {
            threads,
            ..rig.engine()
        };
        export_project_with(&rig.project(), &preset, &engine).unwrap();
        std::fs::read(rig.out(out).join("fall-0.1.0-windows-x64.zip")).unwrap()
    };
    let one = zip("one", 1);
    assert!(one == zip("four", 4));
    let size = |name: &str| {
        let file = rig.out("one").join(name);
        std::fs::metadata(file).unwrap().len()
    };
    let plain = size("fall.exe") + size("fall.atlaspack");
    assert!((one.len() as u64) < plain, "{} against {plain}", one.len());
    let mut reader =
        ZipReader::open("zip", std::io::Cursor::new(&one), ZipLimits::default()).unwrap();
    for (index, name) in ["fall.atlaspack", "fall.exe"].into_iter().enumerate() {
        let mut read = Vec::new();
        reader.extract(index, &mut read).unwrap();
        assert!(
            read == std::fs::read(rig.out("one").join(name)).unwrap(),
            "{name}"
        );
    }
}

#[test]
fn a_zip_that_fails_leaves_the_folder_as_it_was() {
    let rig = Rig::new();
    let out = rig.out("broken");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("a.txt"), "a").unwrap();
    std::fs::write(out.join("game.zip"), "the last whole one").unwrap();
    let names = ["a.txt".to_owned(), "gone.txt".to_owned()];
    let error = write_zip(&out, "game.zip", &names, &JobSystem::new(1).unwrap()).unwrap_err();
    assert!(error.to_string().contains("gone.txt"), "{error}");
    assert_eq!(files_under(&out), ["a.txt", "game.zip"]);
    assert_eq!(
        std::fs::read(out.join("game.zip")).unwrap(),
        b"the last whole one"
    );
}

#[test]
fn what_a_killed_export_left_of_its_zip_is_replaced() {
    let rig = Rig::new();
    let preset = Preset {
        package: Package::Zip,
        ..rig.preset("killed")
    };
    let out = rig.out("killed");
    let name = "fall-0.1.0-windows-x64.zip";
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join(partial_name(name)), "half").unwrap();
    export_project_with(&rig.project(), &preset, &rig.engine()).unwrap();
    assert_eq!(files_under(&out), [name, "fall.atlaspack", "fall.exe"]);
}

#[test]
fn the_sign_command_is_split_into_words() {
    assert_eq!(
        command_words("  \"C:\\Program Files\\kit\\signtool.exe\" sign /fd SHA256 {file} "),
        [
            "C:\\Program Files\\kit\\signtool.exe",
            "sign",
            "/fd",
            "SHA256",
            "{file}"
        ]
    );
    assert_eq!(command_words("a \"\" b"), ["a", "", "b"]);
    assert_eq!(command_words(""), Vec::<String>::new());
    assert_eq!(command_words("x\"y z\"w"), ["xy zw"]);
}
