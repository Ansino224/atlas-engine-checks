//! `atlas.h` and a module in C: the header is the one made from the table, a C compiler takes it
//! without a warning, and the example of the reference page runs from its library.
//!
//! The compiler is that of the machine: on Windows the MSVC of the Visual Studio Build Tools,
//! which linking Rust needs anyway, elsewhere `cc`. Without it these tests fail and say so: a
//! test that did not run is not one that passed.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use atlas_capi::open;
use atlas_core::Result;
use atlas_ecs::World;
use atlas_math::{Real, Vec3};
use atlas_reflect::{reflect, TypeRegistry};
use atlas_script::{load_as, ActionState, Bindings, Budgets, EntitySinks, Language};
use atlas_script_native::{
    c_header, Module, NativeLanguage, NativeSystem, Sheet, ABI_MAJOR, C_EXAMPLE,
};

use crate::support::layouts;

const HEADER: &str = include_str!("../../include/atlas.h");

fn lf(text: &str) -> String {
    text.replace("\r\n", "\n")
}

#[test]
fn the_header_is_the_one_made_from_the_table() {
    assert!(
        lf(HEADER) == c_header(),
        "atlas.h is not the one of the table: run `atlas-ci regen`"
    );
}

/// A folder of this test alone.
fn folder(name: &str) -> PathBuf {
    let folder =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("atlas.h"), c_header()).unwrap();
    folder
}

/// The environment of the MSVC tools, asked for once: their script takes seconds.
#[cfg(windows)]
fn tools() -> &'static [(String, String)] {
    static TOOLS: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    TOOLS.get_or_init(|| {
        let script = std::env::temp_dir().join(format!("atlas-capi-{}.bat", std::process::id()));
        let text = format!(
            "@call \"{}\" >nul 2>&1\r\n@set\r\n",
            tools_script().display()
        );
        std::fs::write(&script, text).unwrap();
        let output = Command::new("cmd").args(["/d", "/c"]).arg(&script).output();
        std::fs::remove_file(&script).unwrap();
        let output = String::from_utf8_lossy(&output.unwrap().stdout).into_owned();
        let pair = |line: &str| {
            line.split_once('=')
                .map(|(n, v)| (n.to_owned(), v.to_owned()))
        };
        output.lines().filter_map(pair).collect()
    })
}

/// The script of the MSVC tools that gives a console their environment.
#[cfg(windows)]
fn tools_script() -> PathBuf {
    let programs = std::env::var("ProgramFiles(x86)").unwrap();
    let finder = Path::new(&programs).join("Microsoft Visual Studio/Installer/vswhere.exe");
    let found = Command::new(&finder)
        .args([
            "-latest",
            "-products",
            "*",
            "-property",
            "installationPath",
            "-requires",
        ])
        .arg("Microsoft.VisualStudio.Component.VC.Tools.x86.x64")
        .output();
    let missing = "this test needs a C compiler: the C++ tools of Visual Studio";
    let found = String::from_utf8(found.expect(missing).stdout).unwrap();
    let tools = Path::new(found.trim()).join("VC/Auxiliary/Build/vcvars64.bat");
    assert!(tools.is_file(), "{missing}");
    tools
}

/// Compiles `source` in `folder`, to a library of this machine when `library`.
fn compile(folder: &Path, source: &str, cpp: bool, library: bool) -> PathBuf {
    let stem = Path::new(source).file_stem().unwrap().to_str().unwrap();
    #[cfg(windows)]
    let (out, output) = {
        let out = folder.join(format!("{stem}.dll"));
        let language = if cpp {
            "/std:c++17 /TP"
        } else {
            "/std:c11 /TC"
        };
        let what = if library { "/LD" } else { "/c" };
        let mut command = Command::new("cmd");
        let cl = format!("cl /nologo /W4 /WX /O2 {language} {what} {source}");
        command
            .args(["/d", "/c", &cl])
            .envs(tools().iter().cloned());
        (out, command.current_dir(folder).output())
    };
    #[cfg(not(windows))]
    let (out, output) = {
        let out = folder.join(format!("lib{stem}.so"));
        let mut command = Command::new("cc");
        let language = if cpp {
            ["-xc++", "-std=c++17"]
        } else {
            ["-xc", "-std=c11"]
        };
        command
            .args(language)
            .args(["-Wall", "-Wextra", "-Werror", "-O2", "-fPIC"]);
        command.arg(if library { "-shared" } else { "-c" });
        command.arg(source).arg("-o").arg(&out);
        (out, command.current_dir(folder).output())
    };
    let output = output.expect("this test needs a C compiler");
    let words = String::from_utf8_lossy(&output.stdout).into_owned();
    let errors = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{source}: {words}{errors}");
    out
}

/// A text in C that compiles only when every structure is laid out as in Rust.
fn layout_in_c() -> String {
    let mut c = "#include <stddef.h>\n#include \"atlas.h\"\n\
                 #define HOLDS(name, what) typedef char name[(what) ? 1 : -1]\n"
        .to_owned();
    for (name, size, fields) in layouts() {
        writeln!(c, "HOLDS(size_{name}, sizeof({name}) == {size});").unwrap();
        for (field, place) in fields {
            let holds = format!("offsetof({name}, {field}) == {place}");
            writeln!(c, "HOLDS(at_{name}_{field}, {holds});").unwrap();
        }
    }
    c + "int nothing(void);\nint nothing(void) { return 0; }\n"
}

#[test]
fn a_compiler_of_c_and_of_cpp_takes_the_header() {
    let folder = folder("layout");
    std::fs::write(folder.join("layout.c"), layout_in_c()).unwrap();
    compile(&folder, "layout.c", false, false);
    compile(&folder, "layout.c", true, false);
}

/// The library that a test opens in a process of its own.
const APART: &str = "ATLAS_CAPI_LIBRARY";

/// Runs `test` again in a process of its own, where it opens `library` ([`opened_apart`]).
fn apart(test: &str, library: &Path) -> Output {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", test, "--nocapture"]);
    command.env(APART, library).output().unwrap()
}

/// In the process of [`apart`]: opens the library and says how that went.
fn opened_apart() -> bool {
    let Some(library) = std::env::var_os(APART) else {
        return false;
    };
    match open(Path::new(&library)) {
        Ok(_) => println!("it opened"),
        Err(error) => println!("it is refused: {error}"),
    }
    true
}

/// A library in Rust, with a standard library of its own, whose entry has this body.
fn rust_library(folder: &Path, name: &str, body: &str) -> PathBuf {
    let source = folder.join(format!("{name}.rs"));
    let text = format!(
        "#[no_mangle]\npub unsafe extern \"C-unwind\" fn atlas_native_module_entry(\n    \
         _: *const u8,\n    out: *mut u32,\n) -> i32 {{\n    *out.add(1) = 1;\n    {body}\n}}\n"
    );
    std::fs::write(&source, text).unwrap();
    let library = folder.join(format!("{name}.dll"));
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let mut command = Command::new(rustc);
    command.args(["--edition", "2021", "--crate-type", "cdylib", "-o"]);
    let output = command.arg(&library).arg(&source).output().unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    library
}

#[test]
fn a_panic_that_leaves_a_library_ends_the_program_and_one_it_catches_does_not() {
    if opened_apart() {
        return;
    }
    let folder = folder("panics");
    let catches = "std::panic::catch_unwind(|| -> i32 { panic!(\"no axle\") }).unwrap_or(-7)";
    let said = open(&rust_library(&folder, "catches", catches)).unwrap_err();
    let said = said.to_string();
    assert!(said.contains("its entry answers -7"), "{said}");

    let lets = rust_library(&folder, "lets", "panic!(\"no axle\")");
    let test =
        "library::a_panic_that_leaves_a_library_ends_the_program_and_one_it_catches_does_not";
    let ended = apart(test, &lets);
    let (out, err) = (
        String::from_utf8_lossy(&ended.stdout),
        String::from_utf8_lossy(&ended.stderr),
    );
    assert!(err.contains("no axle"), "{out}{err}");
    assert!(!ended.status.success(), "{out}{err}");
    assert!(!out.contains("it is refused"), "{out}");
}

/// The example built with a header newer than the engine, whose description has less room; and an
/// entry that counts its calls.
const NEWER: &str = "#define atlas_native_module_entry the_example
#include \"mover.c\"
#undef atlas_native_module_entry
ATLAS_EXPORT int32_t atlas_native_module_entry(const AtlasHostApi *api, AtlasNativeModuleInfo *out)
{
    static int32_t calls = 0;
    AtlasNativeModuleInfo small;
    int32_t said;
    small.size = 16;
    small.abi_major = 0;
    small.scripts_len = 7;
    small.scripts = 0;
    said = the_example(api, &small);
    out->abi_major = ATLAS_ABI_MAJOR;
    out->api_level = ATLAS_API_LEVEL;
    calls++;
    if (said != ATLAS_ERR_VERSION || small.abi_major != ATLAS_ABI_MAJOR) return 81;
    if (small.size != 16 || small.scripts_len != 7 || small.scripts != 0) return 82;
    return 70 + calls;
}
";

#[test]
fn the_example_writes_no_more_than_there_is_room_for_and_a_refused_library_is_entered_once() {
    let folder = folder("newer");
    std::fs::write(folder.join("mover.c"), C_EXAMPLE).unwrap();
    std::fs::write(folder.join("newer.c"), NEWER).unwrap();
    let library = compile(&folder, "newer.c", false, true);
    let first = open(&library).unwrap_err().to_string();
    assert!(first.contains("its entry answers 71"), "{first}");
    // Its functions may be in use already: the entry is not called again.
    assert_eq!(open(&library).unwrap_err().to_string(), first);
}

#[test]
fn a_library_opens_from_a_long_path_and_from_a_name_that_is_no_text() {
    if opened_apart() {
        return;
    }
    let folder = folder("paths");
    std::fs::write(folder.join("mover.c"), C_EXAMPLE).unwrap();
    let library = compile(&folder, "mover.c", false, true);
    let part = |letter: &str| letter.repeat(90);
    let long = folder.join(part("a")).join(part("b")).join(part("c"));
    #[cfg(windows)]
    let odd: std::ffi::OsString =
        std::os::windows::ffi::OsStringExt::from_wide(&[0x61, 0xd800, 0x62]);
    #[cfg(target_os = "linux")]
    let odd: std::ffi::OsString = std::os::unix::ffi::OsStringExt::from_vec(vec![b'a', 0xff]);
    #[cfg(not(any(windows, target_os = "linux")))]
    let odd = std::ffi::OsString::from("a");
    let test = "library::a_library_opens_from_a_long_path_and_from_a_name_that_is_no_text";
    for place in [long, folder.join(odd)] {
        std::fs::create_dir_all(&place).unwrap();
        let copy = place.join("mover.dll");
        std::fs::copy(&library, &copy).unwrap();
        let ended = apart(test, &copy);
        let out = String::from_utf8_lossy(&ended.stdout);
        assert!(out.contains("it opened"), "{}: {out}", place.display());
    }
    // Paths this long are a trouble to whoever cleans the build folder.
    std::fs::remove_dir_all(folder.join(part("a"))).unwrap();
}

/// The transform of an entity, as far as the example goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct LocalTransform {
    translation: Vec3,
}
reflect!(LocalTransform { translation: Vec3 });

/// The component of the example's project.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Mover {
    speed: f64,
}
reflect!(Mover { speed: f64 });

#[derive(Debug)]
struct FromLibrary;

static LIBRARY: Language = Language {
    name: "C",
    extension: "c",
    version: "11",
    sandboxed: false,
    deterministic: false,
    load: load_as::<NativeSystem<FromLibrary>>,
};

impl NativeLanguage for FromLibrary {
    fn language() -> &'static Language {
        &LIBRARY
    }

    fn open(library: &str) -> Result<Arc<dyn Module>> {
        Ok(open(Path::new(library))?)
    }
}

#[test]
fn a_library_is_opened_once_and_runs() {
    let folder = folder("mover");
    std::fs::write(folder.join("mover.c"), C_EXAMPLE).unwrap();
    let library = compile(&folder, "mover.c", false, true);
    let module = open(&library).unwrap();
    // By another way to the same file.
    let again = library
        .parent()
        .unwrap()
        .join(".")
        .join(library.file_name().unwrap());
    assert!(Arc::ptr_eq(&module, &open(&again).unwrap()));

    let mut types = TypeRegistry::new();
    atlas_script::register_math(&mut types).unwrap();
    types.register_component::<LocalTransform>().unwrap();
    types.register_component::<Mover>().unwrap();
    let bindings = Bindings::from_registry(&types);
    let sheet = Sheet {
        library: library.display().to_string(),
        abi: ABI_MAJOR,
        scripts: module.scripts().to_vec(),
    };
    let (file, text) = (&sheet.scripts[0].file, sheet.to_text().unwrap());
    let mut mover = (LIBRARY.load)(file, &text, &bindings, &Budgets::default()).unwrap();
    assert_eq!(mover.file(), "scripts/mover.c");
    assert_eq!(
        (mover.reads(), mover.writes()),
        (vec!["Mover"], vec!["LocalTransform"])
    );

    let mut world = World::new();
    let mut at = |speed| {
        let entity = world.spawn((LocalTransform::default(), Mover { speed }));
        entity.unwrap()
    };
    let (slow, wrong, fast) = (at(1.0), at(-1.0), at(4.0));
    let held = |name: &str| ActionState {
        down: name == "run",
        ..ActionState::default()
    };
    let frame = crate::support::frame(&held);
    let jobs = atlas_ecs::JobSystem::new(1).unwrap();
    let sinks = EntitySinks::default();
    let failures = mover.run_tick(&jobs, &mut world, &types, &frame, sinks);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].entity, Some(wrong));
    let said = failures[0].error.to_string();
    assert!(
        said.starts_with("ATL-CAPI-0010: scripts/mover.c:"),
        "{said}"
    );
    assert!(said.contains("a speed is not below 0"), "{said}");
    let x = |entity| world.get::<LocalTransform>(entity).unwrap().translation.x;
    // Twice as fast while `run` is held.
    let near = |a: Real, b: f64| (a - b as Real).abs() < 1.0e-6;
    assert!(
        near(x(slow), 0.2) && near(x(fast), 0.8),
        "{} {}",
        x(slow),
        x(fast)
    );
    assert!(near(x(wrong), 0.0));
}

#[test]
fn a_file_that_is_no_library_is_refused() {
    let folder = folder("none");
    let file = folder.join("words.dll");
    std::fs::write(&file, "not a library").unwrap();
    for path in [file, folder.join("missing.dll"), folder.clone()] {
        let said = open(&path).unwrap_err().to_string();
        assert!(said.starts_with("ATL-CAPI-0012"), "{said}");
    }
}

#[test]
fn a_library_without_the_entry_is_refused() {
    let folder = folder("entry");
    let source = "#include \"atlas.h\"\nATLAS_EXPORT int other(void);\n\
                  ATLAS_EXPORT int other(void) { return 1; }\n";
    std::fs::write(folder.join("other.c"), source).unwrap();
    let library = compile(&folder, "other.c", false, true);
    let said = open(&library).unwrap_err().to_string();
    assert!(said.starts_with("ATL-CAPI-0013"), "{said}");
    assert!(said.contains("atlas_native_module_entry"), "{said}");
}
