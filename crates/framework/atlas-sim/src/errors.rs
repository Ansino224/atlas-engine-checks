//! Error registry for the `SIM` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    SYSTEM_FAILED = "SIM", 1, Usage, Error, "System `{system}` failed: {error}", "Fix the cause; the system keeps running according to its failure policy.";
    SYSTEM_PANICKED = "SIM", 2, Bug, Error, "System `{system}` panicked: {message}", "A panic is a bug; check the system and its inputs.";
    SYSTEM_QUARANTINED = "SIM", 3, Usage, Warning, "System `{system}` was suspended after {failures} failures within {window} ticks", "Fix the cause, then reset the system or reload the module.";
    SYSTEM_DEGRADED = "SIM", 4, Usage, Warning, "System `{system}` switched to its fallback", "The fallback runs instead until the system is reset.";
    INVALID_FIDELITY_POLICY = "SIM", 6, Usage, Error, "Invalid fidelity policy: {reason}", "Band limits must be positive, finite and increasing.";
    UNKNOWN_SYSTEM = "SIM", 7, Usage, Error, "System `{system}` is ordered relative to `{other}`, which is not registered", "Check the name (it must equal the name another system was created with) or register that system.";
    SCHEDULE_CYCLE = "SIM", 8, Usage, Error, "The ordering constraints form a cycle among: {systems}", "Remove one `before` or `after` so the order can be resolved.";
    SCHEDULE_AMBIGUOUS = "SIM", 9, Usage, Warning, "Systems `{first}` and `{second}` both access `{data}` (at least one writes it) and nothing orders them", "Add `before` or `after` so their order is part of the schedule and not an accident of registration and priority.";
    SCHEDULE_AMBIGUOUS_STRICT = "SIM", 10, Usage, Error, "Systems `{first}` and `{second}` both access `{data}` (at least one writes it) and nothing orders them", "Strict schedule mode rejects unordered conflicts; add `before` or `after`, or turn strict mode off.";
    SYSTEM_RETRIED = "SIM", 5, Environment, Warning, "System `{system}` succeeded after {attempts} attempts", "A flaky system hides problems; find out why the first attempts failed.";
    UNKNOWN_GROUP = "SIM", 11, Usage, Error, "`{from}` refers to group `{group}`, which is not registered", "Register the group with `Simulation::add_group`, or check the name.";
    DUPLICATE_GROUP = "SIM", 12, Usage, Error, "A group named `{group}` is already registered", "Group names are unique; rename one of the two groups.";
    GROUP_CYCLE = "SIM", 13, Usage, Error, "The ordering constraints between groups form a cycle among: {groups}", "Remove one `before` or `after` between the groups so their order can be resolved.";
    EVENT_IN_THE_PAST = "SIM", 14, Usage, Error, "An event was scheduled for tick {at}, before the current tick {tick}", "Schedule at the current tick or later; a system schedules with `ctx.schedule_in`, which is always in the future.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
