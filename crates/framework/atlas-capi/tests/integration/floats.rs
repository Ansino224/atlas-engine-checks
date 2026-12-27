//! The floating-point state of a thread: what a module does to it never reaches the engine, whose
//! numbers have to be the same on every machine.

use std::cell::Cell;

use atlas_capi::{AtlasHostApi, AtlasNativeModuleInfo, NativeModule};
use atlas_ecs::World;
use atlas_script::EntitySinks;

use crate::support::{codes, real, script, system, tick};

/// The control bits of this thread.
#[expect(unsafe_code, reason = "the state is a register")]
fn control() -> u64 {
    #[cfg(target_arch = "x86_64")]
    {
        let mut state = 0_u32;
        // SAFETY: writes four bytes to a local.
        unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut state, options(nostack)) };
        u64::from(state & !0x3f)
    }
    #[cfg(target_arch = "aarch64")]
    {
        let state: u64;
        // SAFETY: reads a register.
        unsafe { std::arch::asm!("mrs {}, fpcr", out(reg) state, options(nomem, nostack)) };
        state
    }
}

/// Small numbers become 0, as a module built for speed has it.
#[expect(unsafe_code, reason = "the state is a register")]
fn flush_to_zero() {
    #[cfg(target_arch = "x86_64")]
    {
        let state = 0x9fc0_u32;
        // SAFETY: a state without a trap; what runs with it is a test that looks for it.
        unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &raw const state, options(nostack)) };
    }
    #[cfg(target_arch = "aarch64")]
    // SAFETY: as above.
    unsafe {
        std::arch::asm!("msr fpcr, {}", in(reg) 1_u64 << 24, options(nomem, nostack));
    }
}

/// The smallest number above 0.
const SMALLEST: f64 = f64::from_bits(1);

thread_local! {
    /// How the script ends: well, with a failure or with a panic.
    static ENDS: Cell<u32> = const { Cell::new(0) };
    /// The root the engine gave, and whether the state of the module was as it left it after.
    static SEEN: Cell<(f64, bool)> = const { Cell::new((0.0, false)) };
}

script!(flushes, |row| {
    flush_to_zero();
    let mine = control();
    let root = row
        .call("math.sqrt", "f64>f64", &[real(SMALLEST)])
        .map_err(|_| (String::new(), 0))?;
    SEEN.set((f64::from_bits(root.bits), control() == mine));
    match ENDS.get() {
        0 => Ok(()),
        1 => Err(("it ends so".to_owned(), 0)),
        _ => panic!("it ends so"),
    }
});

#[test]
fn a_module_that_flushes_small_numbers_changes_no_number_of_the_engine() {
    let before = control();
    let mut system = system(vec![script("flushes.native", Vec::new(), flushes)]);
    for ends in 0..3 {
        ENDS.set(ends);
        let failures = tick(&mut system, 1, &mut World::new(), EntitySinks::default());
        assert_eq!(control(), before, "{ends}: the state is back");
        assert_eq!(codes(&failures).len(), usize::from(ends > 0), "{ends}");
        let (root, kept) = SEEN.get();
        assert_eq!(root.to_bits(), SMALLEST.sqrt().to_bits(), "{ends}");
        assert!(kept, "{ends}: the module goes on with its own");
    }
}

#[expect(unsafe_code, reason = "the entry of a module is given pointers")]
unsafe extern "C-unwind" fn flushing(_: *const AtlasHostApi, _: *mut AtlasNativeModuleInfo) -> i32 {
    flush_to_zero();
    -3
}

#[test]
fn an_entry_leaves_the_state_as_it_was() {
    let before = control();
    #[expect(unsafe_code, reason = "the entry of a module is unsafe to call")]
    // SAFETY: it reads nothing and describes nothing.
    let refused = unsafe { NativeModule::from_entry("flushing", flushing) };
    assert!(refused.is_err());
    assert_eq!(control(), before);
}
