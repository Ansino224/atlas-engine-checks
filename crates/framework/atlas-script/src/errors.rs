//! Error registry of the script contract: what a script asks for and may not have, whatever its
//! language. The other codes of the domain `SCR` are in `atlas_vm::errors`.

use atlas_core::{define_errors, ErrorInfo};

use crate::calls::{Call, Permissions};

define_errors! {
    REGISTRY;
    NOT_DETERMINISTIC = "SCR", 31, Content, Error, "The script {script} is in deterministic mode and calls {call}, whose answer is not the same on every machine", "Remove the call, or make it in a script that is not in deterministic mode and changes nothing of the simulation.";
    NOT_ALLOWED = "SCR", 78, Content, Error, "The script {script} calls {call}, which needs the permission {permission}, and it does not have it", "Remove the call, or load the script with that permission.";
    ENTITY_REFUSED = "SCR", 80, Content, Error, "The call {call} cannot act on the entity: {reason}", "Call it from `tick` with a component of the entity, for an entity that has what the call works on: an Animator without a graph for entity_play, a LocalTransform for entity_rotate_y and entity_face.";
}

/// A refusal and its arguments, for a language that adds the place in the file.
pub type Refused = (&'static ErrorInfo, Vec<(&'static str, String)>);

/// Why the script `file`, which may make the calls of `allowed`, may not make `call`; `None` when
/// it may.
#[must_use]
pub fn refused(allowed: Permissions, file: &str, call: &Call) -> Option<Refused> {
    if allowed.allow(call) {
        return None;
    }
    let mut args = vec![("script", file.to_owned()), ("call", call.flat.to_owned())];
    if allowed.has(call.permission) {
        return Some((&NOT_DETERMINISTIC, args));
    }
    args.push(("permission", call.permission.name().to_owned()));
    Some((&NOT_ALLOWED, args))
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
