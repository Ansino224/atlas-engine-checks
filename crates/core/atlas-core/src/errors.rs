//! Error registry for the `CORE` domain.

use crate::define_errors;

define_errors! {
    REGISTRY;
    INVALID_ARGUMENT = "CORE", 1, Usage, Error, "Invalid argument: {detail}", "Check the value passed to the call.";
    NOT_FOUND = "CORE", 2, Usage, Error, "Not found: {detail}", "Check the name or path, and that the item was created before it is used.";
    DUPLICATE_MODULE = "CORE", 3, Usage, Error, "Duplicate module `{module}`", "Module names must be unique.";
    MISSING_DEPENDENCY = "CORE", 4, Usage, Error, "Module `{module}` depends on `{missing}`, which is not registered", "Register the missing module before building the app.";
    DEPENDENCY_CYCLE = "CORE", 5, Usage, Error, "Dependency cycle involving module `{module}`", "Remove one of the dependencies in the cycle.";
    IO = "CORE", 6, Environment, Error, "I/O error: {detail}", "Check that the path exists, that the process may use it, and that the disk is not full.";
    INTERNAL = "CORE", 7, Bug, Error, "Internal error: {detail}", "This is a bug in Atlas; please report it.";
    INVALID_BOOT_OPTION = "CORE", 10, Usage, Error, "Invalid value `{value}` for `{option}`: {reason}", "Run with the documented options; see the boot documentation.";
    REAL_CLOCK_REQUIRED = "CORE", 11, Usage, Error, "`{operation}` needs a real clock, but this app uses a simulated one", "Use `run_ticks` or `run_headless`, or start with `--clock=real`.";
    MODULE_SKIPPED = "CORE", 12, Usage, Info, "Module `{module}` was skipped in the `{profile}` profile: {reason}", "";
    SPAN_OUT_OF_RANGE = "CORE", 14, Usage, Error, "The span {start}..{end} of `{file}` is outside the text ({length} bytes) or inside a character", "Spans are byte ranges on character boundaries of the text they refer to.";
    EDIT_OVERLAP = "CORE", 15, Usage, Error, "Two edits of `{file}` overlap at byte {at}", "Apply one fix at a time, or merge the edits so that no two touch the same bytes.";
    MISSING_SERVICE = "CORE", 16, Usage, Error, "Module `{module}` requires the service `{service}`, which no registered module provides", "Register a module that provides the service, or remove the requirement.";
    INCOMPATIBLE_MODULES = "CORE", 17, Usage, Error, "Module `{module}` cannot run together with `{other}`: it excludes the service `{service}` that `{other}` provides", "Remove one of the two modules, or use a profile in which one of them is skipped.";
    MODULE_NOT_READY = "CORE", 18, Environment, Error, "Not ready after {millis} ms: {modules}", "Check what the module waits for (a device, a remote service); raise the wait with `AppBuilder::ready_timeout` if it is slow but healthy.";
    UNBOUNDED_RUN = "CORE", 13, Usage, Error, "A headless run needs a tick limit, otherwise it could never end", "Pass `--ticks=N`.";
}
