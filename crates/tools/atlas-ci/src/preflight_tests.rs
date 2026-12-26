use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::plan::{Action, Rule};
use crate::preflight::{
    check, check_for, parse_df_free, parse_dir_free, sdk_lib_dir, Probe, MIN_FREE_BYTES,
};
use crate::steps::STEPS;
use crate::tier::Tier;

const PF: &str = "C:\\Program Files (x86)";

/// A machine described by data: the paths that exist, the variables and the free space.
struct Fake {
    msvc: bool,
    env: HashMap<String, String>,
    files: HashSet<PathBuf>,
    dirs: HashMap<PathBuf, Vec<String>>,
    free: Option<u64>,
}

impl Probe for Fake {
    fn windows_msvc(&self) -> bool {
        self.msvc
    }
    fn env(&self, key: &str) -> Option<String> {
        self.env.get(key).cloned()
    }
    fn exists(&self, path: &Path) -> bool {
        self.files.contains(path)
    }
    fn list_dir(&self, path: &Path) -> Vec<String> {
        self.dirs.get(path).cloned().unwrap_or_default()
    }
    fn free_bytes(&self) -> Option<u64> {
        self.free
    }
}

fn sdk_root() -> PathBuf {
    Path::new(PF).join("Windows Kits").join("10").join("Lib")
}

/// A Windows MSVC host with everything present: tools on `PATH`, one SDK version, plenty of space.
fn healthy() -> Fake {
    let mut fake = Fake {
        msvc: true,
        env: HashMap::new(),
        files: HashSet::new(),
        dirs: HashMap::new(),
        free: Some(MIN_FREE_BYTES * 2),
    };
    let bin = if cfg!(windows) { "C:\\bin" } else { "/bin" };
    fake.env.insert("PATH".into(), bin.into());
    fake.env.insert("ProgramFiles(x86)".into(), PF.into());
    fake.files.insert(Path::new(bin).join("rustc.exe"));
    fake.files.insert(Path::new(bin).join("cargo"));
    with_sdk(&mut fake, &["10.0.26100.0"], &["10.0.26100.0"]);
    fake
}

/// Installs SDK version folders; `with_lib` of them hold `kernel32.lib`.
fn with_sdk(fake: &mut Fake, versions: &[&str], with_lib: &[&str]) {
    fake.dirs.insert(
        sdk_root(),
        versions.iter().map(|v| (*v).to_string()).collect(),
    );
    for version in with_lib {
        fake.files
            .insert(sdk_lib_dir(PF, version).join("kernel32.lib"));
    }
}

#[test]
fn everything_present_passes() {
    assert_eq!(check(&healthy()), Ok(()));
}

#[test]
fn a_missing_rustc_is_named() {
    let mut fake = healthy();
    fake.files.retain(|p| !p.ends_with("rustc.exe"));
    let message = check(&fake).unwrap_err();
    assert!(message.starts_with("rustc not found on PATH"), "{message}");
}

#[test]
fn a_missing_cargo_is_named() {
    let mut fake = healthy();
    fake.files.retain(|p| !p.ends_with("cargo"));
    let message = check(&fake).unwrap_err();
    assert!(message.starts_with("cargo not found on PATH"), "{message}");
}

#[test]
fn no_path_variable_means_no_tools() {
    let mut fake = healthy();
    fake.env.remove("PATH");
    assert!(check(&fake).unwrap_err().contains("rustc not found"));
}

#[test]
fn the_tool_may_be_in_any_path_entry_with_or_without_exe() {
    let mut fake = healthy();
    let (a, b) = if cfg!(windows) {
        ("C:\\a", "C:\\b")
    } else {
        ("/a", "/b")
    };
    let joined = std::env::join_paths([a, b]).unwrap();
    fake.env
        .insert("PATH".into(), joined.into_string().unwrap());
    fake.files.clear();
    with_sdk(&mut fake, &["10.0.26100.0"], &["10.0.26100.0"]);
    fake.files.insert(Path::new(a).join("rustc"));
    fake.files.insert(Path::new(b).join("cargo.exe"));
    assert_eq!(check(&fake), Ok(()));
}

#[test]
fn a_missing_sdk_names_the_component() {
    let mut fake = healthy();
    fake.dirs.clear();
    fake.files.retain(|p| !p.ends_with("kernel32.lib"));
    let message = check(&fake).unwrap_err();
    assert!(
        message.contains("no Windows SDK libraries found"),
        "{message}"
    );
    assert!(
        message.contains("Microsoft.VisualStudio.Component.Windows11SDK.26100"),
        "{message}"
    );
    assert!(message.contains("Windows 11 SDK"), "{message}");
}

#[test]
fn an_sdk_folder_without_kernel32_is_named() {
    let mut fake = healthy();
    fake.files.retain(|p| !p.ends_with("kernel32.lib"));
    let message = check(&fake).unwrap_err();
    assert!(
        message.starts_with("kernel32.lib missing in Windows SDK 10.0.26100.0"),
        "{message}"
    );
    assert!(message.contains("Windows11SDK.26100"), "{message}");
}

#[test]
fn the_newest_sdk_version_is_the_one_that_counts() {
    let mut fake = healthy();
    let versions = ["10.0.19041.0", "10.0.26100.0", "10.0.22621.0", "10.0.9.0"];
    with_sdk(&mut fake, &versions, &["10.0.26100.0"]);
    assert_eq!(check(&fake), Ok(()));
    // only an older version has the library: rustc would pick the newest, so this fails
    fake.files.clear();
    fake.files.insert(Path::new("C:\\bin").join("rustc.exe"));
    fake.files.insert(Path::new("C:\\bin").join("cargo"));
    fake.env.insert("PATH".into(), "C:\\bin".into());
    with_sdk(&mut fake, &versions, &["10.0.22621.0"]);
    if cfg!(windows) {
        let message = check(&fake).unwrap_err();
        assert!(message.contains("SDK 10.0.26100.0"), "{message}");
    }
}

#[test]
fn versions_compare_as_numbers_not_as_text() {
    let mut fake = healthy();
    // as text "10.0.9.0" is larger than "10.0.26100.0"; as numbers it is smaller
    with_sdk(&mut fake, &["10.0.9.0", "10.0.26100.0"], &["10.0.26100.0"]);
    assert_eq!(check(&fake), Ok(()));
}

#[test]
fn folders_that_are_not_versions_are_ignored() {
    let mut fake = healthy();
    with_sdk(
        &mut fake,
        &["10.0.26100.0", "readme", "x.y"],
        &["10.0.26100.0"],
    );
    assert_eq!(check(&fake), Ok(()));
    with_sdk(&mut fake, &["readme"], &[]);
    assert!(check(&fake).unwrap_err().contains("no Windows SDK"));
}

#[test]
fn a_lib_entry_with_kernel32_makes_the_sdk_folder_unnecessary() {
    let mut fake = healthy();
    fake.dirs.clear();
    fake.files.retain(|p| !p.ends_with("kernel32.lib"));
    fake.env
        .insert("LIB".into(), "C:\\x;C:\\sdk\\um\\x64;".into());
    fake.files
        .insert(Path::new("C:\\sdk\\um\\x64").join("kernel32.lib"));
    assert_eq!(check(&fake), Ok(()));
}

#[test]
fn lib_set_without_kernel32_in_it_falls_back_to_the_sdk_folder_and_can_still_fail() {
    let mut fake = healthy();
    fake.env.insert("LIB".into(), "C:\\x;C:\\y".into());
    assert_eq!(check(&fake), Ok(()), "the SDK folder still holds it");
    fake.files.retain(|p| !p.ends_with("kernel32.lib"));
    assert!(check(&fake).unwrap_err().contains("kernel32.lib missing"));
}

#[test]
fn the_default_sdk_location_is_used_without_program_files_x86() {
    let mut fake = healthy();
    fake.env.remove("ProgramFiles(x86)");
    assert_eq!(
        check(&fake),
        Ok(()),
        "the fake uses the default location too"
    );
    fake.env
        .insert("ProgramFiles(x86)".into(), "D:\\Other".into());
    assert!(check(&fake).is_err(), "another root has no SDK in the fake");
}

#[test]
fn a_host_that_is_not_windows_msvc_skips_the_sdk_check() {
    let mut fake = healthy();
    fake.msvc = false;
    fake.dirs.clear();
    fake.files.retain(|p| !p.ends_with("kernel32.lib"));
    assert_eq!(check(&fake), Ok(()));
}

#[test]
fn free_space_exactly_at_the_minimum_passes_and_one_byte_below_fails() {
    let mut fake = healthy();
    fake.free = Some(MIN_FREE_BYTES);
    assert_eq!(check(&fake), Ok(()));
    fake.free = Some(MIN_FREE_BYTES - 1);
    let message = check(&fake).unwrap_err();
    assert!(message.contains("only 4 GiB free"), "{message}");
    assert!(message.contains("at least 5 GiB"), "{message}");
}

#[test]
fn unknown_free_space_does_not_fail_the_step() {
    let mut fake = healthy();
    fake.free = None;
    assert_eq!(check(&fake), Ok(()));
}

#[test]
fn the_minimum_is_five_gibibytes() {
    assert_eq!(MIN_FREE_BYTES, 5 * 1024 * 1024 * 1024);
}

#[test]
fn the_first_problem_is_the_one_reported_and_it_is_one_line() {
    let mut fake = healthy();
    fake.files.clear();
    fake.free = Some(0);
    let message = check(&fake).unwrap_err();
    assert!(message.starts_with("rustc not found"), "{message}");
    assert!(!message.contains('\n'));
}

#[test]
fn dir_output_gives_the_free_bytes_in_any_language() {
    let english = "               5 File(s)        1234 bytes\n               3 Dir(s)  123456789012 bytes free\n";
    assert_eq!(parse_dir_free(english), Some(123_456_789_012));
    let other = "  3 Verzeichnis(se), 98765 Bytes frei\n\n";
    assert_eq!(parse_dir_free(other), Some(98765));
    assert_eq!(parse_dir_free(""), None);
    assert_eq!(parse_dir_free("no numbers here\n"), None);
}

#[test]
fn df_output_gives_the_available_kibibytes_as_bytes() {
    let text =
        "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/sda1 1000 400 600 40% /\n";
    assert_eq!(parse_df_free(text), Some(600 * 1024));
    assert_eq!(parse_df_free("header only\n"), None);
    assert_eq!(parse_df_free("h\n/dev/x 1 2 abc 4 /\n"), None);
}

#[test]
fn the_step_is_registered_first_at_t0_for_every_run() {
    let first = &STEPS[0];
    assert_eq!(first.name, "environment");
    assert_eq!(first.tier, Tier::T0);
    assert_eq!(first.rule, Rule::Always);
    assert!(matches!(first.action, Action::Custom(_)));
    assert!(!first.needs_lock());
    assert_eq!(STEPS.iter().filter(|s| s.name == "environment").count(), 1);
}

fn real() -> crate::preflight::SystemProbe {
    crate::preflight::SystemProbe {
        root: std::env::current_dir().unwrap(),
    }
}

#[test]
fn the_real_probe_knows_the_host_kind() {
    assert_eq!(
        real().windows_msvc(),
        cfg!(all(windows, target_env = "msvc"))
    );
}

#[test]
fn the_real_probe_reads_the_environment() {
    let probe = real();
    assert_eq!(probe.env("PATH"), std::env::var("PATH").ok());
    assert!(probe.env("PATH").is_some_and(|path| !path.is_empty()));
    assert_eq!(probe.env("ATLAS_CI_SURELY_UNSET_VARIABLE"), None);
}

#[test]
fn the_real_probe_tells_existing_from_missing_paths() {
    let probe = real();
    assert!(probe.exists(Path::new(".")));
    assert!(!probe.exists(Path::new("surely/not/a/real/path.lib")));
}

#[test]
fn the_real_probe_lists_a_folder_and_a_missing_folder_as_empty() {
    let probe = real();
    let dir = std::env::temp_dir().join(format!("atlas-ci-preflight-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("10.0.1.0"), b"x").unwrap();
    assert_eq!(probe.list_dir(&dir), vec!["10.0.1.0".to_string()]);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(probe.list_dir(&dir).is_empty());
}

#[test]
fn the_real_probe_finds_free_space_of_a_plausible_size() {
    let free = real().free_bytes();
    if cfg!(windows) {
        assert!(free.is_some(), "cmd /c dir must answer on Windows");
    }
    if let Some(bytes) = free {
        assert!(bytes > 1 << 20, "{bytes}");
        assert!(bytes < 1 << 60, "{bytes}");
    }
}

/// Installs the ARM64 libraries of the MSVC tools of a Build Tools install under `root`.
fn with_arm64(fake: &mut Fake, root: &str) {
    let vs = Path::new(root).join("Microsoft Visual Studio");
    let msvc = vs
        .join("18")
        .join("BuildTools")
        .join("VC")
        .join("Tools")
        .join("MSVC");
    fake.dirs
        .insert(vs.clone(), vec!["18".into(), "Installer".into()]);
    fake.dirs.insert(vs.join("18"), vec!["BuildTools".into()]);
    fake.dirs.insert(msvc.clone(), vec!["14.51.36231".into()]);
    fake.files.insert(
        msvc.join("14.51.36231")
            .join("lib")
            .join("arm64")
            .join("msvcrt.lib"),
    );
}

#[test]
fn a_t2_needs_the_arm64_build_tools_and_names_the_component() {
    // Audit F-007: CLAUDE.md said the environment step checks them; it did not, and a machine
    // without them failed at the second-to-last T2 step.
    let fake = healthy();
    let message = check_for(&fake, Tier::T2).unwrap_err();
    assert!(
        message.contains("Microsoft.VisualStudio.Component.VC.Tools.ARM64"),
        "{message}"
    );
    assert!(check_for(&fake, Tier::T3).is_err());
    assert_eq!(check_for(&fake, Tier::T1), Ok(()), "T1 builds no aarch64");
    assert_eq!(check_for(&fake, Tier::T0), Ok(()));
    let mut ready = healthy();
    with_arm64(&mut ready, PF);
    assert_eq!(check_for(&ready, Tier::T2), Ok(()));
    let mut other_root = healthy();
    other_root
        .env
        .insert("ProgramFiles".into(), r"C:\Program Files".into());
    with_arm64(&mut other_root, r"C:\Program Files");
    assert_eq!(check_for(&other_root, Tier::T2), Ok(()));
    // a developer prompt names the tools folder itself
    let mut prompt = healthy();
    prompt
        .env
        .insert("VCToolsInstallDir".into(), r"D:\VC\14.51\".into());
    prompt.files.insert(
        Path::new(r"D:\VC\14.51\")
            .join("lib")
            .join("arm64")
            .join("msvcrt.lib"),
    );
    assert_eq!(check_for(&prompt, Tier::T2), Ok(()));
    // a host without MSVC cross-compiles nothing for Windows on ARM
    let mut linux = healthy();
    linux.msvc = false;
    assert_eq!(check_for(&linux, Tier::T2), Ok(()));
}

/// Our writing of the program of rust-lang/rust#159035: the absent value of an `Option` around an
/// enum that holds another enum goes through `map` and `match`. A compiler with the fault makes it
/// read an address that is not there, and the test program ends at once: 1.97.0 does at level 3 (a
/// release build; seen on Windows, 2026-12-22) and not at level 1, 1.97.1 at neither.
#[expect(
    dead_code,
    clippy::redundant_closure_for_method_calls,
    reason = "the fault needs the unread fields and the closure as they are"
)]
mod nested_option {
    pub enum Low {
        First(u32),
        Second(u32),
    }
    pub struct Wide {
        pub room: u64,
        pub low: Low,
    }
    pub struct Narrow {
        pub low: u16,
        pub high: u16,
        pub check: fn(),
    }
    pub enum Sum {
        Wide(Wide),
        Narrow(Narrow),
    }

    impl Sum {
        fn value(self) -> u32 {
            match self {
                Self::Wide(w) => match w.low {
                    Low::First(v) | Low::Second(v) => v,
                },
                Self::Narrow(n) => (u32::from(n.high) << 16) | u32::from(n.low),
            }
        }
    }

    #[inline(never)]
    pub fn read(sum: Option<Sum>) -> Option<u32> {
        sum.map(|s| s.value())
    }
}

#[test]
fn the_nested_option_case_returns_its_value() {
    use nested_option::{read, Low, Narrow, Sum, Wide};
    use std::hint::black_box;
    assert_eq!(read(black_box(None)), None);
    let wide = |low| Some(Sum::Wide(Wide { room: 1, low }));
    assert_eq!(read(black_box(wide(Low::First(7)))), Some(7));
    assert_eq!(read(black_box(wide(Low::Second(8)))), Some(8));
    let narrow = Narrow {
        low: 2,
        high: 1,
        check: || {},
    };
    assert_eq!(read(black_box(Some(Sum::Narrow(narrow)))), Some(65_538));
}

/// The first release of a compiler version is where its faults are found: the pin is a later one.
#[test]
fn the_pin_is_not_a_first_release() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let text = std::fs::read_to_string(root.join("rust-toolchain.toml")).unwrap();
    let pin = text
        .lines()
        .find_map(|l| l.strip_prefix("channel = "))
        .unwrap()
        .trim_matches('"');
    let numbers: Vec<u32> = pin.split('.').map(|n| n.parse().unwrap()).collect();
    let [_, _, patch] = numbers[..] else {
        panic!("not a full version: {pin}");
    };
    assert!(patch > 0, "pinned to {pin}");
}
