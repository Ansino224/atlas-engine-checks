//! The build settings of a shipped executable and the search for what must not be in one.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use atlas_project::ExportTarget;

use super::{
    cargo_args, check_files, faults, flags, host, machine_folders, path_sources, release_folder,
    release_programs, release_runner, runner_place, target, target_named, Places, RELEASE_VARIABLE,
    TARGETS,
};
use crate::pe;
use crate::testutil::Scratch;

fn places() -> Places {
    Places {
        home: Some("C:\\Users\\ana".into()),
        cargo: Some("C:\\Users\\ana\\.cargo".into()),
        rustup: Some("D:\\rustup".into()),
    }
}

#[test]
fn the_flags_link_the_runtime_remap_every_place_and_drop_the_time() {
    let sources = [PathBuf::from("C:\\Users\\ana\\engine")];
    assert_eq!(
        flags(
            &places(),
            &sources,
            Path::new("C:\\Users\\ana\\engine\\target")
        ),
        [
            "-Ctarget-feature=+crt-static",
            "-Clink-arg=/Brepro",
            "-Clink-arg=/DEBUG:NONE",
            "--remap-path-prefix=C:\\Users\\ana=home",
            "--remap-path-prefix=D:\\rustup=rustup",
            "--remap-path-prefix=C:\\Users\\ana\\.cargo=cargo",
            "--remap-path-prefix=C:\\Users\\ana\\engine=source",
            "--remap-path-prefix=C:\\Users\\ana\\engine\\target=target",
        ],
        "the last that matches wins, so a folder inside another comes later"
    );
}

#[test]
fn the_places_follow_the_environment() {
    let var = |pairs: &'static [(&'static str, &'static str)]| {
        move |key: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| OsString::from(v))
        }
    };
    let found = Places::from_vars(var(&[
        ("USERPROFILE", "C:\\Users\\ana"),
        ("CARGO_HOME", "D:\\cargo"),
    ]));
    assert_eq!(found.home, Some("C:\\Users\\ana".into()));
    assert_eq!(found.cargo, Some("D:\\cargo".into()));
    assert_eq!(
        found.rustup,
        Some(Path::new("C:\\Users\\ana").join(".rustup"))
    );
    let found = Places::from_vars(var(&[("USERPROFILE", ""), ("HOME", "/home/ana")]));
    assert_eq!(found.home, Some("/home/ana".into()));
    assert_eq!(found.cargo, Some(Path::new("/home/ana").join(".cargo")));
    assert_eq!(Places::from_vars(var(&[])), Places::default());
}

#[test]
fn the_flags_reach_cargo_for_the_target_only() {
    let args = cargo_args(host(), &["-Ca=\"b\"".to_owned(), "--x=C:\\y".to_owned()]);
    assert_eq!(
        args,
        [
            "--target",
            "x86_64-pc-windows-msvc",
            "--config",
            "target.x86_64-pc-windows-msvc.rustflags=[\"-Ca=\\\"b\\\"\", \"--x=C:\\\\y\"]",
        ]
    );
}

#[test]
fn the_runner_build_is_the_shipped_profile_and_takes_no_flags_of_the_machine() {
    let command = release_runner(Path::new("engine"), Path::new("t"), &places(), host());
    let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
    assert_eq!(
        args[..5],
        ["build", "--locked", "--release", "-p", "atlas-runner"]
    );
    assert!(args.iter().any(|a| a.contains("crt-static")), "{args:?}");
    assert_eq!(command.get_current_dir(), Some(Path::new("engine")));
    assert!(command.get_envs().any(|(key, value)| {
        key == "CFLAGS_x86_64_pc_windows_msvc" && value.is_some_and(|v| v == "-d2SSAOptimizer-")
    }));
    for name in ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"] {
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == name && value.is_none()),
            "{name} of the machine does not reach the build"
        );
    }
}

#[test]
fn the_engines_own_programs_take_the_build_of_the_runner() {
    let runner = release_runner(Path::new("engine"), Path::new("t"), &places(), host());
    let programs = release_programs(Path::new("engine"), Path::new("t"), &places(), "beta");
    let args = |command: &std::process::Command| -> Vec<String> {
        let args = command.get_args().map(|a| a.to_string_lossy().into_owned());
        args.collect()
    };
    let (runner_args, args) = (args(&runner), args(&programs));
    assert_eq!(
        args[..8],
        [
            "build",
            "--locked",
            "--release",
            "-p",
            "atlas-studio",
            "-p",
            "atlas-cli",
            "--bins"
        ]
    );
    assert_eq!(
        args[8..],
        runner_args[5..],
        "the same flags, target and folder"
    );
    let channel = programs
        .get_envs()
        .find(|(key, _)| *key == RELEASE_VARIABLE)
        .and_then(|(_, value)| value);
    assert_eq!(
        channel,
        Some("beta".as_ref()),
        "the programs know they are a release"
    );
    let rest: Vec<_> = programs
        .get_envs()
        .filter(|(key, _)| *key != RELEASE_VARIABLE)
        .collect();
    assert_eq!(rest, runner.get_envs().collect::<Vec<_>>());
}

#[test]
fn the_sources_outside_the_project_are_found_with_their_workspace() {
    let scratch = Scratch::new();
    scratch.write("engine/Cargo.toml", "[workspace]\nmembers = []\n");
    scratch.write("engine/crates/a/Cargo.toml", "[package]\n");
    scratch.write("lone/Cargo.toml", "[package]\n");
    scratch.write("game/Cargo.toml", "[package]\n[workspace]\n[dependencies]\na = { path = \"../engine/crates/a\" }\nlone = { path = '../lone', features = [] }\nin = { path = \"inside\" }\nweb = \"1\" # path = \"../comment\"\n");
    scratch.write("game/inside/Cargo.toml", "[package]\n");
    let game = scratch.path().join("game");
    let root = scratch.path();
    let found = path_sources(&game);
    assert_eq!(
        found,
        [root.join("engine"), root.join("lone")],
        "the workspace of a crate, a lone crate, and nothing of the project itself"
    );
    assert_eq!(
        path_sources(&scratch.path().join("none")),
        Vec::<PathBuf>::new()
    );
}

#[test]
fn an_executable_with_the_runtime_or_a_path_is_not_fit_to_ship() {
    let clean = pe::tests::image("dxgi.dll");
    let home = Path::new("C:\\Users\\ana");
    assert_eq!(faults(&clean, &[home]), Vec::<String>::new());
    for library in [
        "VCRUNTIME140.dll",
        "vcruntime140_1.dll",
        "MSVCP140.dll",
        "api-ms-win-crt-heap-l1-1-0.dll",
        "ucrtbase.dll",
    ] {
        let found = faults(&pe::tests::image(library), &[home]);
        assert_eq!(found, [format!("it needs {library}")]);
    }
    for text in ["C:\\Users\\ana\\x.rs", "c:/users/ANA/x.rs"] {
        let mut bytes = clean.clone();
        bytes.extend(text.as_bytes());
        assert_eq!(
            faults(&bytes, &[Path::new("D:\\no"), home]),
            ["it names the folder C:\\Users\\ana"],
            "{text}"
        );
        bytes.truncate(bytes.len() - text.len() + home.as_os_str().len() - 1);
        assert_eq!(faults(&bytes, &[home]), Vec::<String>::new());
    }
    // An empty path is in every file and says nothing.
    assert_eq!(faults(&clean, &[Path::new("")]), Vec::<String>::new());
    assert_eq!(faults(b"MZ stand-in", &[home]), Vec::<String>::new());
}

#[test]
fn a_folder_is_found_however_it_is_written() {
    let home = Path::new("C:\\Users\\ana");
    let wide = |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    for bytes in [
        b"x C:\\\\Users\\\\ana\\\\x.rs".to_vec(),
        b"x c://users//ana".to_vec(),
        wide("C:\\Users\\ana\\x.rs"),
        [b"odd".to_vec(), wide("c:/users/ana")].concat(),
    ] {
        assert_eq!(
            faults(&bytes, &[home]),
            ["it names the folder C:\\Users\\ana"],
            "{bytes:?}"
        );
    }
    for bytes in [b"C:\\Users\\an".to_vec(), wide("C:\\Users\\bea")] {
        assert_eq!(faults(&bytes, &[home]), Vec::<String>::new(), "{bytes:?}");
    }
}

#[test]
fn the_folders_of_the_machine_are_the_outermost_ones() {
    let engine = Path::new("C:\\Users\\ana\\engine");
    assert_eq!(
        machine_folders(&places(), engine),
        Some(vec!["C:\\Users\\ana".into(), "D:\\rustup".into()])
    );
    let elsewhere = Path::new("E:\\engine");
    assert_eq!(
        machine_folders(&places(), elsewhere),
        Some(vec![
            "C:\\Users\\ana".into(),
            "D:\\rustup".into(),
            "E:\\engine".into()
        ])
    );
    assert_eq!(
        machine_folders(&Places::default(), engine),
        None,
        "with no home there is nothing to look for, so nothing is called clean"
    );
}

#[test]
fn every_file_handed_out_is_read_and_a_fault_names_it() {
    let scratch = Scratch::new();
    let write = |name: &str, bytes: &[u8]| {
        let path = scratch.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    };
    let home = PathBuf::from("C:\\Users\\ana");
    let folders = [home.clone()];
    let release = scratch.path().join("release");
    write("release/atlas.exe", &pe::tests::image("KERNEL32.dll"));
    write("release/samples/demo/project.atl", b"{}\n");
    write("setup.exe", &pe::tests::image("KERNEL32.dll"));
    let all = [release.clone(), scratch.path().join("setup.exe")];
    assert_eq!(check_files(&all, &folders).unwrap(), Vec::<String>::new());

    write("release/hub/hub.EXE", &pe::tests::image("VCRUNTIME140.dll"));
    write("release/broken.exe", b"MZ cut short");
    write(
        "release/samples/demo/project.atl",
        b"{ engine: \"c:/users/ana/engine\" }\n",
    );
    write("setup.exe", b"MZ C:\\Users\\ana\\.cargo\\x.rs");
    let found = check_files(&all, &folders).unwrap();
    let name = |path: &str| scratch.path().join(path).display().to_string();
    let sample = Path::new("release").join("samples").join("demo");
    assert_eq!(
        found,
        [
            format!(
                "{}: it is no Windows executable",
                name(&Path::new("release").join("broken.exe").to_string_lossy())
            ),
            format!(
                "{}: it needs VCRUNTIME140.dll",
                name(
                    &Path::new("release")
                        .join("hub")
                        .join("hub.EXE")
                        .to_string_lossy()
                )
            ),
            format!(
                "{}: it names the folder C:\\Users\\ana",
                name(&sample.join("project.atl").to_string_lossy())
            ),
            format!("{}: it is no Windows executable", name("setup.exe")),
            format!("{}: it names the folder C:\\Users\\ana", name("setup.exe")),
        ]
    );
    let missing = scratch.path().join("none");
    let error = check_files(&[missing], &folders).unwrap_err();
    assert!(
        error.to_string().contains("none"),
        "names the path: {error}"
    );
}

/// Each target the engine builds has one row: its name, its Rust triple, its machine number and
/// the C compiler's flags, and every build of it takes them from there.
#[test]
fn every_target_has_its_row() {
    let rows: Vec<_> = TARGETS
        .iter()
        .map(|t| (t.export, t.triple, t.machine))
        .collect();
    assert_eq!(
        rows,
        [
            (ExportTarget::WindowsX64, "x86_64-pc-windows-msvc", 0x8664),
            (ExportTarget::WindowsX86, "i686-pc-windows-msvc", 0x14c),
            (
                ExportTarget::WindowsArm64,
                "aarch64-pc-windows-msvc",
                0xaa64
            ),
        ]
    );
    assert_eq!(host().export, ExportTarget::WindowsX64);
    for row in &TARGETS {
        assert_eq!(target(row.export).unwrap(), row);
        assert_eq!(target_named(row.export.key()).unwrap(), row);
        let args = cargo_args(row, &[]);
        assert_eq!(args[..2], ["--target", row.triple]);
        assert_eq!(args[3], format!("target.{}.rustflags=[]", row.triple));
        let runner = release_runner(Path::new("engine"), Path::new("t"), &places(), row);
        let args: Vec<_> = runner.get_args().map(|a| a.to_string_lossy()).collect();
        assert!(args.iter().any(|a| a == row.triple), "{args:?}");
        let variable = format!("CFLAGS_{}", row.triple.replace('-', "_"));
        assert!(
            runner
                .get_envs()
                .any(|(key, value)| key == variable.as_str()
                    && value.is_some_and(|v| v.to_string_lossy().starts_with("-d2SSAOptimizer-"))),
            "{variable}"
        );
        assert_eq!(
            release_folder(Path::new("t"), row),
            Path::new("t").join(row.triple).join("release")
        );
    }
    assert_eq!(runner_place(host()), Path::new("atlas-runner.exe"));
    let x86 = target(ExportTarget::WindowsX86).unwrap();
    assert_eq!(
        runner_place(x86),
        Path::new("runners")
            .join("windows-x86")
            .join("atlas-runner.exe")
    );
    // The engine's own programs are built for the host alone.
    let programs = release_programs(Path::new("engine"), Path::new("t"), &places(), "beta");
    let args: Vec<_> = programs.get_args().map(|a| a.to_string_lossy()).collect();
    assert!(args.iter().any(|a| a == host().triple), "{args:?}");
    // An x86 executable is handed out as an x64 one is.
    let scratch = Scratch::new();
    let file = scratch.path().join("x86.exe");
    std::fs::write(&file, pe::tests::image32("KERNEL32.dll")).unwrap();
    assert_eq!(
        check_files(&[file], &[PathBuf::from("C:\\Users\\ana")]).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn an_unknown_target_is_a_coded_error_listing_the_known_ones() {
    for error in [
        target_named("linux-x64").unwrap_err(),
        target_named("").unwrap_err(),
        target(ExportTarget::Web).unwrap_err(),
    ] {
        assert_eq!(error.code().to_string(), "ATL-EXPORT-0001", "{error}");
        let text = error.to_string();
        assert!(
            text.contains("windows-x64, windows-x86, windows-arm64"),
            "{text}"
        );
    }
    let text = target_named("linux-x64").unwrap_err().to_string();
    assert!(text.contains("`linux-x64`"), "{text}");
}

/// No source of the crate but the table names a target: a triple, a variable of the C compiler
/// made of one, or a variant of `ExportTarget` for Windows.
#[test]
fn the_table_of_targets_is_the_only_place_a_target_is_named() {
    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    sources(&crate_dir.join("src"), &mut files);
    sources(&crate_dir.join("examples"), &mut files);
    let mut names: Vec<String> = TARGETS
        .iter()
        .flat_map(|t| [t.triple.to_owned(), t.triple.replace('-', "_")])
        .collect();
    names.push("ExportTarget::Windows".to_owned());
    let mut found = Vec::new();
    for file in &files {
        let name = file.file_name().unwrap().to_string_lossy();
        if name == "shipped.rs" || name.ends_with("_tests.rs") {
            continue;
        }
        let text = std::fs::read_to_string(file).unwrap();
        for target in names.iter().filter(|n| text.contains(n.as_str())) {
            found.push(format!("{name}: {target}"));
        }
    }
    assert!(files.len() > 20, "the sources were found");
    assert_eq!(found, Vec::<String>::new());
}

/// A C compiler may join a multiplication and an addition into one rounding on arm64, which would
/// change a result of Lua: the arm64 runner's C code is compiled with strict floating point, and
/// keeps the one-code flag of the other targets.
#[test]
fn lua_is_compiled_with_strict_floats_on_arm64() {
    let arm64 = target(ExportTarget::WindowsArm64).unwrap();
    assert_eq!(arm64.c_flags.0, "CFLAGS_aarch64_pc_windows_msvc");
    let words: Vec<&str> = arm64.c_flags.1.split_whitespace().collect();
    assert_eq!(words, ["-d2SSAOptimizer-", "-fp:strict"]);
    let runner = release_runner(Path::new("engine"), Path::new("t"), &places(), arm64);
    assert!(runner
        .get_envs()
        .any(|(key, value)| key == arm64.c_flags.0 && value.is_some_and(|v| v == arm64.c_flags.1)));
    // Only arm64 needs it: x64 and x86 have no fused multiply-add at their default instruction set.
    for row in TARGETS
        .iter()
        .filter(|t| t.export != ExportTarget::WindowsArm64)
    {
        assert!(!row.c_flags.1.contains("-fp:"), "{}", row.triple);
    }
}
