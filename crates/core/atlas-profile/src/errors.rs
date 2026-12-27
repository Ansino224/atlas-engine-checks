//! Error registry for the `PROFILE` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    DISABLED = "PROFILE", 1, Usage, Error, "Profiling is not compiled in", "Build with the `enabled` feature of `atlas-profile` to record zones.";
    ALREADY_RUNNING = "PROFILE", 2, Usage, Error, "A capture is already running", "Finish the running capture before starting another; only one can run at a time.";
}
