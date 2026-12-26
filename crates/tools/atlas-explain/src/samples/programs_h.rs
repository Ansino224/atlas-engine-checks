//! Sample programs, group h: domain SCR (the script VM and its bytecode verifier). The table is in
//! `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_lang::ir::{
    Block, BlockId, FuncId, Function, Inst, Local, LocalInfo, Module as IrModule, Terminator,
};
use atlas_lang::{BinOp, Type, Value as ScriptValue};
use atlas_script::{register_math, Bindings, Permission, Permissions};
use atlas_script_as::ScriptSystem;
use atlas_vm::{Limits, Machine, Outcome, Program};

/// Loads `text` as the script `file`, bound to `LocalTransform`.
fn load_script(file: &str, text: &str) -> Result<ScriptSystem> {
    let mut types = TypeRegistry::new();
    register_math(&mut types)?;
    types.register_component::<atlas_scene::LocalTransform>()?;
    ScriptSystem::load(file, text, &Bindings::from_registry(&types))
}

pub(super) fn scr_0011() -> AtlasError {
    // The tick declares the transform read-only (`const`), then writes it.
    let text = "void tick(const LocalTransform& t) {\n    t.translation.y = 1.0;\n}\n";
    load_script("scripts/lift.as", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scr_0012() -> AtlasError {
    // The tick declares no component, then writes the transform by its type name.
    let text = "void tick() {\n    LocalTransform.translation.y = 1.0;\n}\n";
    load_script("scripts/lift.as", text)
        .err()
        .unwrap_or_else(unexpected)
}

/// The failure of one tick of the script `text` in a run without a world of bodies.
fn tick_failure(text: &str) -> AtlasError {
    tick_failure_of(&atlas_script_as::LANGUAGE, text)
}

/// The same for a script of `language`.
fn tick_failure_of(language: &atlas_script::Language, text: &str) -> AtlasError {
    let run = || -> Result<Option<AtlasError>> {
        let at_rest = |_: &str| atlas_script::ActionState::default();
        let frame = atlas_script::Frame {
            dt: 1.0 / 60.0,
            actions: &at_rest,
            screens: None,
            sounds: None,
            saves: None,
        };
        let mut world = atlas_ecs::World::new();
        world.spawn((atlas_scene::LocalTransform::default(),))?;
        let mut types = TypeRegistry::new();
        register_math(&mut types)?;
        types.register_component::<atlas_scene::LocalTransform>()?;
        let bindings = Bindings::from_registry(&types);
        let file = format!("scripts/impact.{}", language.extension);
        let mut script =
            (language.load)(&file, text, &bindings, &atlas_script::Budgets::default())?;
        let (jobs, sinks) = (
            atlas_ecs::JobSystem::new(1)?,
            atlas_script::EntitySinks::default(),
        );
        let failures = script.run_tick(&jobs, &mut world, &types, &frame, sinks);
        Ok(failures.into_iter().next().map(|f| f.error))
    };
    match run() {
        Ok(failure) => failure.unwrap_or_else(unexpected),
        Err(error) => error,
    }
}

pub(super) fn scr_0014() -> AtlasError {
    // The tick reads the impulse of a first contact; the entity touches nothing this step.
    tick_failure("void tick() {\n    double hit = contact_impulse(0);\n}\n")
}

pub(super) fn scr_0015() -> AtlasError {
    // The entity has a transform and no RigidBody.
    tick_failure("void tick(const LocalTransform& t) {\n    add_impulse(0, 5, 0);\n}\n")
}

pub(super) fn scr_0016() -> AtlasError {
    tick_failure("void tick() {\n    double far = hit_distance();\n}\n")
}

/// A log that keeps every line, capped as a run caps a script's lines.
#[derive(Default)]
struct CappedLog(std::cell::Cell<atlas_script::LogCap>);

impl atlas_script::ScriptLog for CappedLog {
    fn enabled(&self, _: atlas_core::Severity, _: &str) -> bool {
        !self.0.get().full()
    }

    fn write(&self, _: atlas_core::Severity, _: &str, _: Option<atlas_ecs::Entity>, _: &str) {
        let mut cap = self.0.get();
        cap.take();
        self.0.set(cap);
    }
}

pub(super) fn scr_0017() -> AtlasError {
    // One tick writes 300 lines; a script keeps 256 of them.
    let text = "void tick() {\n    for (int i = 0; i < 300; i++) {\n        log_info(\"again\");\n    }\n}\n";
    let run = || -> Result<Option<AtlasError>> {
        let mut script = load_script("scripts/chatty.as", text)?;
        let at_rest = |_: &str| atlas_script::ActionState::default();
        let frame = atlas_script::Frame {
            dt: 1.0 / 60.0,
            actions: &at_rest,
            screens: None,
            sounds: None,
            saves: None,
        };
        let log = CappedLog::default();
        let sinks = atlas_script::EntitySinks {
            log: Some(&log),
            ..atlas_script::EntitySinks::default()
        };
        let mut world = atlas_ecs::World::new();
        let types = TypeRegistry::new();
        let failures = script.run_with_sinks(&mut world, &types, &frame, sinks);
        if let Some(failure) = failures.into_iter().next() {
            return Err(failure.error);
        }
        Ok(log
            .0
            .get()
            .warning("scripts/chatty.as")
            .map(AtlasError::coded))
    };
    match run() {
        Ok(warning) => warning.unwrap_or_else(unexpected),
        Err(error) => error,
    }
}

pub(super) fn scr_0077() -> AtlasError {
    // A program that reads the tick length, called with no host behind it.
    let run = || -> Result<Outcome> {
        let text = "double step() {\n    return dt();\n}\n";
        let compiled = atlas_script_as::compile_with("main.as", text, &Bindings::default());
        let program = compiled.into_program()?;
        Machine::new(&program, Limits::default())?.call("step", &[], Limits::default())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn scr_0001() -> AtlasError {
    let run = || -> Result<Outcome> {
        let text = "void spin() {\n    while (true) {\n    }\n}\n";
        let program = atlas_script_as::compile("main.as", text).into_program()?;
        let limits = Limits {
            steps: 1000,
            ..Limits::default()
        };
        Machine::new(&program, limits)?.call("spin", &[], limits)
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn scr_0002() -> AtlasError {
    let run = || -> Result<Outcome> {
        let text = "int divide(int a, int b) {\n    return a / b;\n}\n";
        let program = atlas_script_as::compile("main.as", text).into_program()?;
        let args = [ScriptValue::I32(1), ScriptValue::I32(0)];
        Machine::new(&program, Limits::default())?.call("divide", &args, Limits::default())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn scr_0003() -> AtlasError {
    let run = || -> Result<Outcome> {
        let text = "int down(int n) {\n    if (n == 0) return 0;\n    return down(n - 1) + 1;\n}\n";
        let program = atlas_script_as::compile("main.as", text).into_program()?;
        let limits = Limits {
            depth: 10,
            ..Limits::default()
        };
        Machine::new(&program, limits)?.call("down", &[ScriptValue::I32(100)], limits)
    };
    run().err().unwrap_or_else(unexpected)
}

/// The refusal of the function `run` of the script `text`.
fn call_failure(text: &str, limits: Limits) -> AtlasError {
    let run = || -> Result<Outcome> {
        let program = atlas_script_as::compile("main.as", text).into_program()?;
        Machine::new(&program, limits)?.call("run", &[], limits)
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn scr_0007() -> AtlasError {
    // Each join makes a new text, and a call may hold 1 KiB of them here.
    let limits = Limits {
        heap: 1024,
        ..Limits::default()
    };
    let text = "void run() {\n    string s;\n    while (true) s += \"ab\";\n}\n";
    call_failure(text, limits)
}

pub(super) fn scr_0008() -> AtlasError {
    let text = "void run() {\n    string s = \"ab\";\n    while (true) s += s;\n}\n";
    call_failure(text, Limits::default())
}

pub(super) fn scr_0013() -> AtlasError {
    // The first letter takes the bytes 0 and 1.
    let text = "string run() {\n    return \"\u{e9}t\u{e9}\".substr(1);\n}\n";
    call_failure(text, Limits::default())
}

pub(super) fn scr_0021() -> AtlasError {
    let run = || -> Result<Outcome> {
        let program = atlas_script_as::compile("main.as", "void main() {}").into_program()?;
        Machine::new(&program, Limits::default())?.call("start", &[], Limits::default())
    };
    run().err().unwrap_or_else(unexpected)
}

/// A module with one function `f` of the given locals and one block.
fn one_block(locals: &[Type], insts: Vec<Inst>, term: Terminator) -> IrModule {
    let function = Function {
        name: "f".to_owned(),
        params: 0,
        ret: None,
        locals: locals.iter().map(|&ty| LocalInfo::temp(ty)).collect(),
        blocks: vec![Block {
            insts,
            marks: vec![],
            term,
        }],
    };
    IrModule {
        globals: vec![],
        imports: vec![],
        functions: vec![function],
        init: None,
    }
}

pub(super) fn scr_0031() -> AtlasError {
    // What a person set on this machine would reach the simulation.
    let strict = Permissions::PROJECT.deterministic();
    let bindings = Bindings::default().with_permissions(strict);
    let text = "void tick() {\n    double volume = setting_number(\"audio.volume.music\");\n}\n";
    ScriptSystem::load("scripts/waves.as", text, &bindings)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scr_0070() -> AtlasError {
    // `f` copies into local 5, but it has one local.
    let copy = Inst::Copy {
        dst: Local(5),
        src: Local(0),
    };
    let module = one_block(&[Type::I32], vec![copy], Terminator::Return(None));
    Program::from_module(&module)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scr_0071() -> AtlasError {
    // An `i32` addition whose operands are `f64` locals.
    let add = Inst::Binary {
        op: BinOp::Add,
        ty: Type::I32,
        dst: Local(0),
        a: Local(0),
        b: Local(0),
    };
    let module = one_block(&[Type::F64], vec![add], Terminator::Return(None));
    Program::from_module(&module)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scr_0072() -> AtlasError {
    // A jump to block 3 of a function with one block.
    let module = one_block(&[], vec![], Terminator::Jump(BlockId(3)));
    Program::from_module(&module)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scr_0075() -> AtlasError {
    let mut bytes = b"ATVM".to_vec();
    bytes.extend_from_slice(&2_u16.to_le_bytes()); // format version
    bytes.extend_from_slice(&0_u32.to_le_bytes()); // no globals
    bytes.extend_from_slice(&0_u32.to_le_bytes()); // no imports
    bytes.extend_from_slice(&u32::MAX.to_le_bytes()); // no initialiser
    bytes.extend_from_slice(&1_u32.to_le_bytes()); // one function
    bytes.extend_from_slice(&[1, 0, b'f', 0, 0, 0xFF]); // "f", no parameters, void
    bytes.extend_from_slice(&[1, 0, 0]); // one register, of type bool
    bytes.extend_from_slice(&2_u32.to_le_bytes()); // two instructions
    bytes.extend_from_slice(&[0, 0, 0]); // const into register 0 ...
    bytes.extend_from_slice(&2_u64.to_le_bytes()); // ... of 2, which no bool is
    bytes.extend_from_slice(&[11, 0xFF, 0xFF]); // return
    Program::from_bytes(&bytes).err().unwrap_or_else(unexpected)
}

pub(super) fn scr_0076() -> AtlasError {
    // `f` calls itself with one argument; it takes none.
    let call = Inst::Call {
        func: FuncId(0),
        args: vec![Local(0)],
        dst: None,
    };
    let module = one_block(&[Type::I32], vec![call], Terminator::Return(None));
    Program::from_module(&module)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scr_0078() -> AtlasError {
    // The script saves; it was loaded without the permission of the save slots.
    let bindings =
        Bindings::default().with_permissions(Permissions::PROJECT.without(Permission::Saves));
    let text = "void tick() {\n    save_slot(\"slot1\");\n}\n";
    ScriptSystem::load("scripts/menu.as", text, &bindings)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scr_0079() -> AtlasError {
    Program::from_bytes(b"not a program")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scr_0080() -> AtlasError {
    // The tick names no component, so there is no entity to play a clip.
    tick_failure("void tick() {\n    entity_play(\"open\");\n}\n")
}

pub(super) fn scr_0081() -> AtlasError {
    tick_failure("void tick() {\n    double wide = float_of_text(\"12 px\");\n}\n")
}

pub(super) fn scr_0082() -> AtlasError {
    let text = "#! atlas script 1\nsystem lift(var place: LocalTransform):\n    place.translation.y = sqrt(-1.0)\n";
    tick_failure_of(&atlas_script_ats::LANGUAGE, text)
}

pub(super) fn scr_0083() -> AtlasError {
    let text = "#! atlas script 1\nshared var steps = 0\nsystem lift(place: LocalTransform):\n    steps = round(1e30)\n";
    tick_failure_of(&atlas_script_ats::LANGUAGE, text)
}
