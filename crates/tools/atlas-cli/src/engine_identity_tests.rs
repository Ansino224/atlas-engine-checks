//! The engine's own executables stamped from one table (WID-2): the names and ids of the table,
//! the four numbers of a release version, the refusals that write nothing, and the same bytes for
//! the same input. Windows' own reader and a run of a stamped binary are in `tests/stamp.rs`.

use super::{stamp, EngineVersion, Role, COMPANY, TABLE};
use crate::identity::{version_texts, MANIFEST_TEXT};
use crate::pe;
use crate::pe::tests::image;
use crate::pe_edit::checksum;
use crate::pe_resources::{read, Id, Resource, GROUP_ICON, ICON, MANIFEST, VERSION};
use crate::testutil::Scratch;
use crate::{execute, parse_args, Command};

fn of_kind(bytes: &[u8], kind: u16) -> Vec<Resource> {
    read(bytes)
        .unwrap()
        .into_iter()
        .filter(|r| r.kind == Id::Number(kind))
        .collect()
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

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn version(text: &str) -> EngineVersion {
    EngineVersion::parse(text).unwrap()
}

/// The file and product numbers of the fixed part of the version information: the four words
/// after its signature `0xfeef04bd` and its own version.
fn fixed_numbers(info: &[u8]) -> [u32; 4] {
    let at = info
        .windows(4)
        .position(|w| w == 0xfeef_04bd_u32.to_le_bytes())
        .unwrap();
    let word = |i: usize| u32::from_le_bytes(info[at + i * 4..at + i * 4 + 4].try_into().unwrap());
    [word(2), word(3), word(4), word(5)]
}

#[test]
fn hub_stamp_reads_back_atlas_hub() {
    let exe = stamp(&image("a.dll"), Role::Hub, &version("0.1.0-beta.3")).unwrap();
    assert_eq!(
        texts(&exe),
        pairs(&[
            ("CompanyName", "Atlas Engine"),
            ("FileDescription", "Atlas Hub"),
            ("FileVersion", "0.1.0.3"),
            ("InternalName", "atlas-hub"),
            ("OriginalFilename", "atlas-hub.exe"),
            ("ProductName", "Atlas Hub"),
            ("ProductVersion", "0.1.0-beta.3"),
        ])
    );
    let info = &of_kind(&exe, VERSION)[0].bytes;
    // 0.1 and 0.3, for the file and for the product.
    assert_eq!(fixed_numbers(info), [1, 3, 1, 3]);
    // The app icon, then the icon of the `.atl` files: icon indexes 0 and 1.
    assert_eq!(of_kind(&exe, ICON).len(), 12);
    let groups = of_kind(&exe, GROUP_ICON);
    let names: Vec<Id> = groups.iter().map(|g| g.name.clone()).collect();
    assert_eq!(names, [Id::Number(1), Id::Number(2)]);
    let studio = stamp(&image("a.dll"), Role::Studio, &version("0.1.0-beta.3")).unwrap();
    assert_eq!(of_kind(&studio, GROUP_ICON).len(), 1, "the Hub's only");
    assert_eq!(of_kind(&exe, MANIFEST)[0].bytes, MANIFEST_TEXT.as_bytes());
    let header = pe::read(&exe).unwrap();
    assert_eq!(header.subsystem, 2, "a program with windows");
    assert_eq!(checksum(&exe), Some(header.checksum));
}

#[test]
fn the_table_holds_the_names_and_ids_of_the_design() {
    assert_eq!(COMPANY, "Atlas Engine");
    let rows: Vec<_> = TABLE
        .iter()
        .map(|e| (e.role, e.word, e.description, e.app_id, e.window_title))
        .collect();
    assert_eq!(
        rows,
        [
            (
                Role::Hub,
                "hub",
                "Atlas Hub",
                Some("AtlasEngine.Hub"),
                Some("Atlas Hub")
            ),
            (
                Role::Studio,
                "studio",
                "Atlas Studio",
                Some("AtlasEngine.Studio"),
                Some("Atlas Studio")
            ),
            (Role::Cli, "cli", "Atlas command line", None, None),
            (
                Role::Setup,
                "setup",
                "Atlas Setup",
                Some("AtlasEngine.Setup"),
                Some("Atlas Setup")
            ),
        ]
    );
    let v = version("0.1.0-beta.3");
    let files: Vec<String> = TABLE.iter().map(|e| e.role.file_name(&v)).collect();
    assert_eq!(
        files,
        [
            "atlas-hub.exe",
            "atlas-studio.exe",
            "atlas.exe",
            "AtlasSetup-0.1.0-beta.3.exe"
        ]
    );
    for entry in &TABLE {
        assert_eq!(entry.role.entry(), entry, "each role finds its own row");
    }
}

#[test]
fn the_command_line_stays_a_console_program() {
    let v = version("1.0.0");
    let subsystem = |role| {
        pe::read(&stamp(&image("a.dll"), role, &v).unwrap())
            .unwrap()
            .subsystem
    };
    assert_eq!(subsystem(Role::Cli), 3);
    for role in [Role::Hub, Role::Studio, Role::Setup] {
        assert_eq!(subsystem(role), 2, "{role:?}");
    }
    let studio = stamp(&image("a.dll"), Role::Studio, &v).unwrap();
    assert_eq!(
        texts(&studio)[1],
        ("FileDescription".into(), "Atlas Studio".into())
    );
    assert_eq!(texts(&studio)[2], ("FileVersion".into(), "1.0.0.0".into()));
}

#[test]
fn prerelease_maps_to_four_numbers() {
    for (text, parts) in [
        ("0.1.0-beta.3", [0, 1, 0, 3]),
        ("0.1.0", [0, 1, 0, 0]),
        ("1.2.3-rc.12", [1, 2, 3, 12]),
        ("65535.65535.65535-beta.65535", [65535; 4]),
        ("0.0.0-alpha.0", [0; 4]),
    ] {
        let v = version(text);
        assert_eq!(v.parts(), parts, "{text}");
        assert_eq!(v.to_string(), text, "the full text is kept");
    }
    assert_eq!(version("0.1.0-beta.3").file_version(), "0.1.0.3");
    for bad in [
        "",
        "0.1",
        "1.2.3.4",
        "0.1.0-beta",
        "0.1.0-beta.",
        "0.1.0-beta.x",
        "0.1.0-.3",
        "0.1.0-be ta.3",
        "0.1.0-beta.3.1",
        "65536.0.0",
        "0.1.0-beta.65536",
        "+1.0.0",
        "1.-0.0",
        "v0.1.0",
        "0.1.0-",
    ] {
        let error = EngineVersion::parse(bad).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-CLI-0001", "{bad}: {error}");
    }
}

#[test]
fn unknown_role_is_a_coded_error() {
    let error = Role::parse("editor").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-CLI-0001", "{error}");
    assert!(
        error.to_string().contains("hub, studio, cli, setup"),
        "the roles are listed: {error}"
    );
    for (word, role) in [
        ("hub", Role::Hub),
        ("studio", Role::Studio),
        ("cli", Role::Cli),
        ("setup", Role::Setup),
    ] {
        assert_eq!(Role::parse(word).unwrap(), role);
    }
    // From the command line the file is left as it was.
    let scratch = Scratch::new();
    let exe = scratch.path().join("tool.exe");
    std::fs::write(&exe, image("a.dll")).unwrap();
    let outcome = execute(
        &args(&["stamp", "tool.exe", "--as", "Hub", "--version", "0.1.0"]),
        scratch.path(),
    );
    assert_eq!(outcome.code, 2, "{outcome:?}");
    assert!(outcome.stderr[0].contains("ATL-CLI-0001"), "{outcome:?}");
    assert_eq!(std::fs::read(&exe).unwrap(), image("a.dll"));
}

#[test]
fn stamp_twice_gives_the_same_bytes() {
    let whole = image("a.dll");
    let v = version("0.1.0-beta.3");
    let first = stamp(&whole, Role::Studio, &v).unwrap();
    assert_eq!(first, stamp(&whole, Role::Studio, &v).unwrap());
    assert_ne!(first, stamp(&whole, Role::Hub, &v).unwrap());
    // A stamped file stamped again says the same: each kind is replaced, not added.
    let again = stamp(&first, Role::Studio, &v).unwrap();
    for kind in [VERSION, MANIFEST, ICON, GROUP_ICON] {
        assert_eq!(of_kind(&again, kind), of_kind(&first, kind), "kind {kind}");
    }
    // And a stamp as the Hub of a Studio copy says Hub only.
    let hub = stamp(&first, Role::Hub, &v).unwrap();
    assert_eq!(
        texts(&hub)[1],
        ("FileDescription".into(), "Atlas Hub".into())
    );
    assert_eq!(of_kind(&hub, VERSION).len(), 1);
}

#[test]
fn stamp_command_writes_the_file_in_place() {
    let scratch = Scratch::new();
    let exe = scratch.path().join("atlas-hub.exe");
    std::fs::write(&exe, image("a.dll")).unwrap();
    let line = args(&[
        "stamp",
        "atlas-hub.exe",
        "--as",
        "hub",
        "--version",
        "0.1.0-beta.3",
    ]);
    assert_eq!(
        parse_args(&line).unwrap(),
        Command::Stamp {
            exe: "atlas-hub.exe".into(),
            role: Role::Hub,
            version: version("0.1.0-beta.3"),
        }
    );
    let outcome = execute(&line, scratch.path());
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert_eq!(
        outcome.stdout,
        ["atlas stamp: atlas-hub.exe is Atlas Hub 0.1.0-beta.3"]
    );
    let expected = stamp(&image("a.dll"), Role::Hub, &version("0.1.0-beta.3")).unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), expected);
    // Only the file itself is left in the folder.
    let names: Vec<_> = std::fs::read_dir(scratch.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["atlas-hub.exe"]);
}

#[test]
fn stamp_command_refusals_are_coded() {
    let scratch = Scratch::new();
    for (line, code) in [
        (&["stamp"][..], "ATL-CLI-0001"),
        (&["stamp", "a.exe", "--as", "hub"], "ATL-CLI-0001"),
        (&["stamp", "a.exe", "--version", "0.1.0"], "ATL-CLI-0001"),
        (
            &["stamp", "a.exe", "--as", "hub", "--version", "0.1"],
            "ATL-CLI-0001",
        ),
        (
            &[
                "stamp",
                "a.exe",
                "b.exe",
                "--as",
                "hub",
                "--version",
                "0.1.0",
            ],
            "ATL-CLI-0001",
        ),
        (
            &["stamp", "a.exe", "--as", "hub", "--version", "0.1.0", "--x"],
            "ATL-CLI-0001",
        ),
        (
            &["stamp", "gone.exe", "--as", "hub", "--version", "0.1.0"],
            "ATL-CLI-0008",
        ),
    ] {
        let outcome = execute(&args(line), scratch.path());
        assert_eq!(outcome.code, 2, "{line:?}: {outcome:?}");
        assert!(outcome.stderr[0].contains(code), "{line:?}: {outcome:?}");
    }
    // A file that is no executable is refused and kept as it was.
    let text = scratch.path().join("a.exe");
    std::fs::write(&text, b"MZ not an image").unwrap();
    let outcome = execute(
        &args(&["stamp", "a.exe", "--as", "hub", "--version", "0.1.0"]),
        scratch.path(),
    );
    assert_eq!(outcome.code, 2, "{outcome:?}");
    assert!(outcome.stderr[0].contains("ATL-CLI-0008"), "{outcome:?}");
    assert!(
        outcome.stderr[0].contains("PE32+"),
        "the editor's reason: {outcome:?}"
    );
    assert_eq!(std::fs::read(&text).unwrap(), b"MZ not an image");
}
