//! The floating-point state of a thread: how it rounds and whether it makes small numbers 0.
//!
//! A library may change it (a module built for speed often does at its start) and never put it
//! back. The numbers of the engine would then depend on which script ran before, and Rust itself
//! counts on the state a thread begins with. So the engine runs with that state, and a module
//! with the one it left.

/// The state every thread begins with, without the marks of what happened.
#[cfg(target_arch = "x86_64")]
const AT_START: u64 = 0x1f80; // fixed: round to nearest, keep small numbers, no traps
#[cfg(target_arch = "aarch64")]
const AT_START: u64 = 0; // fixed: round to nearest, keep small numbers, no traps

/// The state of this thread.
#[cfg(target_arch = "x86_64")]
#[expect(unsafe_code, reason = "the state is a register (ADR 0040)")]
#[inline]
fn state() -> u64 {
    let mut state = 0_u32;
    // SAFETY: writes the four bytes of a local. Test
    // `a_module_that_flushes_small_numbers_changes_no_number_of_the_engine`.
    unsafe {
        std::arch::asm!(
            "stmxcsr [{}]",
            in(reg) &raw mut state,
            options(nostack, preserves_flags)
        );
    };
    // The low six bits are marks that any sum leaves.
    u64::from(state & !0x3f)
}

/// Gives this thread the state `to`.
#[cfg(target_arch = "x86_64")]
#[expect(unsafe_code, reason = "the state is a register (ADR 0040)")]
#[cold]
fn set(to: u64) {
    let to = to as u32;
    // SAFETY: reads the four bytes of a local. The state is the one a thread begins with or one
    // this thread had, so it has no reserved bit, and the second only returns to the module that
    // chose it. Test `a_module_that_flushes_small_numbers_changes_no_number_of_the_engine`.
    unsafe {
        std::arch::asm!(
            "ldmxcsr [{}]",
            in(reg) &raw const to,
            options(nostack, preserves_flags)
        );
    };
}

/// The state of this thread.
#[cfg(target_arch = "aarch64")]
#[expect(unsafe_code, reason = "the state is a register (ADR 0040)")]
#[inline]
fn state() -> u64 {
    let state: u64;
    // SAFETY: reads a register. Test
    // `a_module_that_flushes_small_numbers_changes_no_number_of_the_engine`.
    unsafe {
        std::arch::asm!("mrs {}, fpcr", out(reg) state, options(nomem, nostack, preserves_flags));
    };
    state
}

/// Gives this thread the state `to`.
#[cfg(target_arch = "aarch64")]
#[expect(unsafe_code, reason = "the state is a register (ADR 0040)")]
#[cold]
fn set(to: u64) {
    // SAFETY: the state is the one a thread begins with or one this thread had, and the second
    // only returns to the module that chose it. Test
    // `a_module_that_flushes_small_numbers_changes_no_number_of_the_engine`.
    unsafe {
        std::arch::asm!("msr fpcr, {}", in(reg) to, options(nomem, nostack, preserves_flags));
    };
}

/// Runs a function of a module; the thread has its first state again after it.
pub(crate) fn module_runs<R>(body: impl FnOnce() -> R) -> R {
    let result = body();
    if state() != AT_START {
        set(AT_START);
    }
    result
}

/// Runs a call of a module back into the engine with the first state of the thread, and gives
/// the module its own again.
pub(crate) fn engine_runs<R>(body: impl FnOnce() -> R) -> R {
    let of_module = state();
    if of_module == AT_START {
        return body();
    }
    set(AT_START);
    let result = body();
    set(of_module);
    result
}
