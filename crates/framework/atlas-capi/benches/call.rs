//! What the border of the C interface costs: a call and back (target T-53), and a script that
//! reads two numbers of its entity and writes one (target T-246), whole and in its parts. The
//! module is made of `extern "C"` functions of this file, so a compiled script does no better
//! only where its compiler sees both sides, which neither does here.
//! Run with `cargo bench -p atlas-capi --bench call`.
#![expect(clippy::unwrap_used, reason = "a benchmark may unwrap its own setup")]

use std::sync::{Arc, OnceLock};

use atlas_capi::{
    AtlasBatch, AtlasComponent, AtlasFailure, AtlasHostApi, AtlasLeaf, AtlasNativeModuleInfo,
    AtlasScript, AtlasStr, AtlasTick, AtlasValue, NativeModule, TABLE, TAG_NONE, TAG_NUMBER,
};
use atlas_ecs::{JobSystem, World};
use atlas_reflect::{reflect, TypeRegistry};
use atlas_script::{
    load_as, ActionState, Bindings, Budgets, EntitySinks, Frame, Language, ScriptHost,
};
use atlas_script_native::{Module, NativeLanguage, NativeSystem, Sheet, ABI_MAJOR};
use divan::counter::ItemsCount;
use divan::{black_box, Bencher};

/// Entities of a run.
const ENTITIES: usize = 1_000; // fixed: those of the other script benches

/// Calls of a run of [`a_call_and_back`].
const CALLS: usize = 10_000; // fixed: enough to hide what is around them

fn main() {
    divan::main();
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Mover {
    speed: f64,
    distance: f64,
}
reflect!(Mover {
    speed: f64,
    distance: f64
});

/// `distance += speed * dt`.
#[expect(unsafe_code, reason = "a function of a module is given pointers")]
unsafe extern "C-unwind" fn moves(batch: *mut AtlasBatch, _: *mut AtlasFailure) -> i32 {
    // SAFETY: the batch of the engine, with the columns of the description below.
    unsafe {
        let speed = (*(*batch).columns).cast::<f64>();
        let distance = (*(*batch).columns.add(1)).cast::<f64>();
        let mut at = (*batch).first;
        while at < (*batch).count {
            (*batch).row = at;
            *distance.add(at as usize) += *speed.add(at as usize) * (*batch).dt;
            at += 1;
        }
    }
    0
}

/// Nothing: what is left is the engine's.
#[expect(unsafe_code, reason = "a function of a module is given pointers")]
unsafe extern "C-unwind" fn idles(_: *mut AtlasBatch, _: *mut AtlasFailure) -> i32 {
    0
}

/// The sine of a number, over and over.
#[expect(unsafe_code, reason = "a function of a module is given pointers")]
unsafe extern "C-unwind" fn asks(batch: *mut AtlasBatch, _: *mut AtlasFailure) -> i32 {
    static ID: OnceLock<u32> = OnceLock::new();
    let id = *ID.get_or_init(|| {
        // SAFETY: two texts that live through the call.
        unsafe { (TABLE.find_call)(str_of("math.abs"), str_of("f64>f64")) }
    });
    let given = AtlasValue {
        tag: TAG_NUMBER,
        length: 0,
        bits: 1.5_f64.to_bits(),
    };
    let mut answer = AtlasValue {
        tag: TAG_NONE,
        ..given
    };
    for _ in 0..CALLS {
        // SAFETY: the frame of the batch, an argument and room for the answer.
        let status = unsafe {
            let frame = (*batch).frame;
            (TABLE.call)(
                frame,
                0,
                id,
                black_box(&raw const given),
                1,
                &raw mut answer,
                1,
            )
        };
        assert_eq!(status, 0);
    }
    0
}

fn str_of(text: &'static str) -> AtlasStr {
    AtlasStr {
        text: text.as_ptr(),
        length: text.len() as u64,
    }
}

fn script(
    file: &'static str,
    tick: AtlasTick,
    components: Vec<AtlasComponent>,
) -> &'static AtlasScript {
    let components: &'static [AtlasComponent] = Box::leak(components.into_boxed_slice());
    Box::leak(Box::new(AtlasScript {
        size: size_of::<AtlasScript>() as u32,
        flags: 0,
        file: str_of(file),
        components: components.as_ptr(),
        components_len: components.len() as u32,
        reserved: 0,
        tick: Some(tick),
        tick_paused: None,
    }))
}

#[expect(unsafe_code, reason = "a module is given pointers")]
unsafe extern "C-unwind" fn entry(_: *const AtlasHostApi, out: *mut AtlasNativeModuleInfo) -> i32 {
    let leaf = |path, write| AtlasLeaf {
        path: str_of(path),
        of: 1,
        write,
    };
    let leaves: &'static [AtlasLeaf] = Box::leak(Box::new([leaf("speed", 0), leaf("distance", 1)]));
    let mover = || {
        vec![AtlasComponent {
            name: str_of("Mover"),
            leaves: leaves.as_ptr(),
            leaves_len: 2,
            write: 1,
        }]
    };
    let scripts = [
        script("moves", moves, mover()),
        script("idles", idles, mover()),
        script("asks", asks, Vec::new()),
    ];
    let scripts: &'static [*const AtlasScript] =
        Box::leak(Box::new(scripts.map(std::ptr::from_ref)));
    // SAFETY: room for a description.
    unsafe {
        out.write(AtlasNativeModuleInfo {
            size: size_of::<AtlasNativeModuleInfo>() as u32,
            abi_major: ABI_MAJOR,
            api_level: 1,
            scripts_len: scripts.len() as u32,
            scripts: scripts.as_ptr(),
        });
    }
    0
}

static MODULE: OnceLock<Arc<NativeModule>> = OnceLock::new();

fn module() -> Arc<NativeModule> {
    let load = || {
        #[expect(unsafe_code, reason = "the entry of a module is unsafe to call")]
        // SAFETY: what it describes is never freed.
        let module = unsafe { NativeModule::from_entry("bench", entry) };
        Arc::new(module.unwrap())
    };
    Arc::clone(MODULE.get_or_init(load))
}

#[derive(Debug)]
struct Here;

static HERE: Language = Language {
    name: "native",
    extension: "native",
    version: "1",
    sandboxed: false,
    deterministic: false,
    load: load_as::<NativeSystem<Here>>,
};

impl NativeLanguage for Here {
    fn language() -> &'static Language {
        &HERE
    }

    fn open(_: &str) -> atlas_core::Result<Arc<dyn Module>> {
        Ok(module())
    }
}

fn at_rest(_: &str) -> ActionState {
    ActionState::default()
}

fn run(bencher: Bencher<'_, '_>, file: &str, items: usize) {
    let mut types = TypeRegistry::new();
    types.register_component::<Mover>().unwrap();
    let sheet = Sheet {
        library: "bench".to_owned(),
        abi: ABI_MAJOR,
        scripts: module().scripts().to_vec(),
    };
    let (text, bindings) = (sheet.to_text().unwrap(), Bindings::from_registry(&types));
    let mut script =
        NativeSystem::<Here>::load(file, &text, &bindings, &Budgets::default()).unwrap();
    let mut world = World::new();
    let row = |i: usize| {
        (Mover {
            speed: i as f64,
            distance: 0.0,
        },)
    };
    world.spawn_batch((0..ENTITIES).map(row)).unwrap();
    let jobs = JobSystem::new(1).unwrap();
    let frame = Frame {
        dt: 0.1,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: None,
    };
    bencher.counter(ItemsCount::new(items)).bench_local(|| {
        let failures = script.run_tick(&jobs, &mut world, &types, &frame, EntitySinks::default());
        assert!(failures.is_empty(), "{failures:?}");
    });
}

/// T-246: a thousand entities, two numbers read and one written.
#[divan::bench]
fn tick_1000(bencher: Bencher<'_, '_>) {
    run(bencher, "moves", ENTITIES);
}

/// The same columns filled and compared, with nothing in the module.
#[divan::bench]
fn tick_1000_with_an_idle_module(bencher: Bencher<'_, '_>) {
    run(bencher, "idles", ENTITIES);
}

/// T-53: one call and back.
#[divan::bench]
fn a_call_and_back(bencher: Bencher<'_, '_>) {
    run(bencher, "asks", CALLS);
}
