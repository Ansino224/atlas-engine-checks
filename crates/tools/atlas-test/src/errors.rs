//! Error registry for the `TEST` domain: what a game author's tests report.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    SCENARIO_INVALID = "TEST", 1, Content, Error, "The scenario `{file}` is not valid: {reason}", "Fix the scenario as the message says: a scenario is a `//! atlas scenario 1` document with a list of steps, and each step has one kind (input, wait, query, check, log, golden or capture).";
    CHECK_FAILED = "TEST", 2, Content, Error, "Step `{step}` failed at tick {tick}: {what} is {actual}, expected {expected} within {within} ({difference})", "Change the game or the expected value; give a number a tolerance with `within` when the exact value does not matter.";
    QUERY_FAILED = "TEST", 3, Content, Error, "Step `{step}` at tick {tick} cannot read {what}: {reason}", "Name an entity by its scene id and a field it has: `position` (or `position.x`, `.y`, `.z`) or a component the test registers, such as `Walker.speed`.";
    REPLAY_DIVERGED = "TEST", 4, Content, Error, "The golden replay `{file}` diverged at tick {tick}: {field} of `{entity}` is {actual}, the golden has {expected}", "If the change is intended, record the golden again with `atlas test --bless` and review the difference; if not, the tick and the field point at the change. Two runs of the same build that differ are a determinism bug.";
    GOLDEN_MISSING = "TEST", 5, Content, Error, "The golden replay `{file}` has not been recorded yet", "Record it once with `atlas test --bless`, review it and commit it with the scenario.";
    RUN_SETTINGS = "TEST", 6, Usage, Error, "The scenario asks for {what} {asked}, but a project run uses {actual}", "Give `rate_hz` a whole number from 1 to 480, or remove it: the scenario then runs at the rate of the project's settings (`boot.rate_hz`, 60 when it is not set).";
    TEST_IO = "TEST", 7, Environment, Error, "Could not {action} `{path}`: {reason}", "Check that the file exists and that the tests folder can be read and written.";
    GOLDEN_STALE = "TEST", 8, Content, Error, "The golden replay `{file}` was recorded for {recorded}, the step now asks for {asked}", "Record the golden again with `atlas test --bless` after changing the step, and review the difference.";
    PICTURE_DIFFERS = "TEST", 9, Content, Error, "The picture `{name}` at tick {tick} is not like its reference {reference}: the class `{class}` allows {allowed}, measured {measured}. Drawn: {actual}", "Look at the picture drawn and at the difference beside it (`.diff.png`); if the change is intended, record the reference again with `atlas test --bless --reason <why>`.";
    PICTURE_MISSING = "TEST", 10, Content, Warning, "The picture `{name}` at tick {tick} has no reference {reference}, so it was not compared. Drawn: {actual}", "Look at the picture drawn, then record it with `atlas test --bless --reason <why>` and commit it; a reference belongs to one kind of adapter.";
    PICTURE_NO_ADAPTER = "TEST", 11, Environment, Warning, "The picture `{name}` at tick {tick} was not drawn, so it was not compared: {reason}", "Run the test on a machine with a software adapter (Windows has WARP, Linux needs a software Vulkan driver), or on a graphics card with `--adapter card`.";
    BLESS_REASON = "TEST", 12, Usage, Error, "The pictures of `{scenario}` cannot be recorded without a reason", "Say why the pictures change: `atlas test --bless --reason <why>`; the reason is kept in each picture.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        assert_eq!(atlas_core::validate_registry(super::REGISTRY), Ok(()));
    }
}
