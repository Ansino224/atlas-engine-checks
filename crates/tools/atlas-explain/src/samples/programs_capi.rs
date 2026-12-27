//! Sample programs, group capi: domain CAPI (the scripts of native modules, `atlas-capi` and
//! `atlas-script-native`). The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use std::sync::Arc;

use atlas_ecs::JobSystem;
use atlas_script::{
    load_as, ActionState, Bindings, Budgets, EntitySinks, Frame, Language, ScriptHost,
};
use atlas_script_native::{
    find_call, Batch, Columns, ComponentSheet, Ended, Entry, Failure, Given, Host, LeafSheet,
    Module, NativeLanguage, NativeSystem, ScriptSheet, Sheet, ABI_MAJOR,
};

/// A component the samples bind: one number.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Wheel {
    turn: f64,
}
reflect!(Wheel { turn: f64 });

/// The script of the samples, as its module describes it.
fn wheel(write: bool, parallel: bool) -> ScriptSheet {
    ScriptSheet {
        file: "scripts/wheel.cpp".to_owned(),
        parallel,
        tick: true,
        tick_paused: false,
        components: vec![ComponentSheet {
            name: "Wheel".to_owned(),
            write,
            leaves: vec![LeafSheet {
                path: "turn".to_owned(),
                of: "f64".to_owned(),
                write: true,
            }],
        }],
    }
}

/// What the script holds when it calls: nothing the samples look at.
struct NoColumns;

impl Columns for NoColumns {
    fn column(&self, _: usize) -> Option<atlas_reflect::ColumnRef<'_>> {
        None
    }
}

/// A module made in safe Rust: what a library does behind the C interface.
#[derive(Debug)]
struct Wheels {
    scripts: Vec<ScriptSheet>,
    run: fn(&mut dyn Host) -> Ended,
}

impl Module for Wheels {
    fn scripts(&self) -> &[ScriptSheet] {
        &self.scripts
    }

    fn run(&self, _: usize, _: Entry, _: &mut Batch<'_>, host: &mut dyn Host) -> Ended {
        (self.run)(host)
    }
}

/// The language of the samples; the name of the library says what its script does.
#[derive(Debug)]
struct Native;

static NATIVE: Language = Language {
    name: "C++",
    extension: "cpp",
    version: "17",
    sandboxed: false,
    deterministic: false,
    load: load_as::<NativeSystem<Native>>,
}; // fixed: the language of the samples

impl NativeLanguage for Native {
    fn language() -> &'static Language {
        &NATIVE
    }

    fn open(library: &str) -> Result<Arc<dyn Module>> {
        let run = |_: &mut dyn Host| Ended::Well;
        let (scripts, run): (_, fn(&mut dyn Host) -> Ended) = match library {
            "sets" => (vec![wheel(true, true)], |host| {
                let call = find_call("values.set_number", "name,f64>bool");
                let given = [Given::Text("turns"), Given::Number(1.0)];
                let _ = host.call(0, call, &given, &NoColumns);
                Ended::Failed(0, Failure::default())
            }),
            "asks" => (vec![wheel(true, false)], |host| {
                // What `find_call` gives for a name the engine does not have.
                let _ = host.call(0, find_call("wheel.stop", ">"), &[], &NoColumns);
                Ended::Failed(0, Failure::default())
            }),
            "fails" => (vec![wheel(true, false)], |_| {
                let message = "the wheel has no axle".to_owned();
                let file = String::new();
                let line = 14;
                Ended::Failed(
                    0,
                    Failure {
                        message,
                        file,
                        line,
                    },
                )
            }),
            "lies" => (vec![wheel(true, false)], |_| {
                Ended::Failed(9, Failure::default())
            }),
            _ => (Vec::new(), run),
        };
        Ok(Arc::new(Wheels { scripts, run }))
    }
}

/// The script of the module `library`, loaded from its description.
fn load(library: &str, script: ScriptSheet) -> Result<Box<dyn ScriptHost>> {
    let mut types = TypeRegistry::new();
    types.register_component::<Wheel>()?;
    let sheet = Sheet {
        library: library.to_owned(),
        abi: ABI_MAJOR,
        scripts: vec![script],
    };
    let bindings = Bindings::from_registry(&types);
    let file = "scripts/wheel.cpp";
    (NATIVE.load)(file, &sheet.to_text()?, &bindings, &Budgets::default())
}

/// The refusal of one tick of it over an entity.
fn ticked(library: &str, script: ScriptSheet) -> AtlasError {
    let run = || -> Result<Option<AtlasError>> {
        let mut script = load(library, script)?;
        let mut types = TypeRegistry::new();
        types.register_component::<Wheel>()?;
        let mut world = World::new();
        world.spawn((Wheel::default(),))?;
        let at_rest = |_: &str| ActionState::default();
        let frame = Frame {
            dt: 1.0 / 60.0,
            actions: &at_rest,
            screens: None,
            sounds: None,
            saves: None,
        };
        let jobs = JobSystem::new(1)?;
        let sinks = EntitySinks::default();
        let failures = script.run_tick(&jobs, &mut world, &types, &frame, sinks);
        Ok(failures.into_iter().next().map(|f| f.error))
    };
    match run() {
        Ok(Some(error)) | Err(error) => error,
        Ok(None) => unexpected(),
    }
}

pub(super) fn capi_0001() -> AtlasError {
    let text =
        "//! atlas module_sheet 1\n{ library: \"build/scripts.dll\", abi: 9, scripts: [] }\n";
    Sheet::read("scripts/wheel.cpp", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn capi_0002() -> AtlasError {
    let text = "//! atlas scene 1\n{ entities: [] }\n";
    Sheet::read("scripts/wheel.cpp", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn capi_0003() -> AtlasError {
    load("empty", wheel(true, false))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn capi_0004() -> AtlasError {
    let mut script = wheel(true, false);
    "angle".clone_into(&mut script.components[0].leaves[0].path);
    load("empty", script).err().unwrap_or_else(unexpected)
}

pub(super) fn capi_0005() -> AtlasError {
    load("empty", wheel(false, false))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn capi_0006() -> AtlasError {
    let call = atlas_script_native::call_at(find_call("math.sin", "f64>f64"));
    let given = [Given::Whole(1)];
    let (mut names, mut values) = (Vec::new(), Vec::new());
    call.and_then(|call| {
        atlas_script_native::arguments(call, &given, &mut names, &mut values).err()
    })
    .unwrap_or_else(unexpected)
}

pub(super) fn capi_0009() -> AtlasError {
    ticked("sets", wheel(true, true))
}

pub(super) fn capi_0010() -> AtlasError {
    ticked("fails", wheel(true, false))
}

pub(super) fn capi_0011() -> AtlasError {
    ticked("lies", wheel(true, false))
}

pub(super) fn capi_0014() -> AtlasError {
    ticked("asks", wheel(true, false))
}

pub(super) fn capi_0015() -> AtlasError {
    let mut script = wheel(true, false);
    script.components.extend(wheel(true, false).components);
    load("empty", script).err().unwrap_or_else(unexpected)
}
