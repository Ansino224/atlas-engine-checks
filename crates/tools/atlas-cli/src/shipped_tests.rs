//! The build settings of a shipped executable and the search for what must not be in one.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::{cargo_args, faults, flags, path_sources, release_runner, Places, TRIPLE};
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
    let args = cargo_args(&["-Ca=\"b\"".to_owned(), "--x=C:\\y".to_owned()]);
    assert_eq!(
        args,
        [
            "--target",
            TRIPLE,
            "--config",
            "target.x86_64-pc-windows-msvc.rustflags=[\"-Ca=\\\"b\\\"\", \"--x=C:\\\\y\"]",
        ]
    );
}

#[test]
fn the_runner_build_is_the_shipped_profile_and_takes_no_flags_of_the_machine() {
    let command = release_runner(Path::new("engine"), Path::new("t"), &places());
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
