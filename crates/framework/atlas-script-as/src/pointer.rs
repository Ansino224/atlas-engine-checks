//! The pointer calls of a script, the same for the `.as` and Lua scripts: `pointer_hold(hold)`
//! asks the run to hide the mouse pointer and hold it in place (its motion still turns what the
//! input map binds to `motion:`), or to let it go, and returns whether the pointer is held from
//! now on as far as the run can tell (`false` for a release, and in a run with no window or
//! with one that cannot hold it now: no focus, paused, let go with Escape); `pointer_held()`
//! returns whether it is held. The wish of a call that ends well reaches [`Pointer::send`] (the
//! last wish of the call), and the run keeps it: a run that cannot hold the pointer now holds
//! it when it can again, until the script lets it go.
//!
//! The answers come from the window, not from the simulation: a script that must replay the
//! same keeps its own state and gives them no say over the world.

/// The host calls of the pointer (`pointer_hold` takes a bool, `pointer_held` nothing).
pub const POINTER_CALLS: [&str; 2] = ["pointer_hold", "pointer_held"]; // fixed: the pointer calls of both script languages

/// The mouse pointer of a run, as scripts hold it.
pub trait Pointer {
    /// Whether a hold asked now would be given (a window or view with the focus, not paused).
    fn grants(&self) -> bool;
    /// Whether the pointer is held (`pointer_held`).
    fn held(&self) -> bool;
    /// The last wish of a call that ended well: hold (`true`) or let go.
    fn send(&self, hold: bool);
}
