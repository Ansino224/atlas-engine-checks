//! Error registry of `atlas-net` (domain `NET`). The numbers 2 to 5 and 7 are the ones section 9
//! and 10 of `docs/design/network/multiplayer.md` give to versions, the key and the end of a
//! session; the packages that build those add them.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    DATAGRAM_DAMAGED = "NET", 1, External, Warning, "The datagram is not valid: {reason}", "Drop it. When many come inside a good session, the other program is broken or hostile: end the session.";
    MESSAGE_TOO_LONG = "NET", 6, Usage, Error, "The {what} has {bytes} bytes and at most {limit} fit", "Send less at once: a reliable message has at most 16 384 bytes, a loose one 1 000, the input of a tick 32, and the state what `Connection::room` answers.";
    WINDOW_FULL = "NET", 8, External, Error, "The connection ended: the other side did not acknowledge {limit} bytes or {pieces} pieces of reliable messages", "The other side is gone or too slow. Join again; ask `Connection::fits_reliable` before a long run of messages, and send less of them.";
    INPUT_ORDER = "NET", 9, Usage, Error, "The input of tick {tick} was given after the one of tick {last}", "Give the input of each tick once, in the order of the ticks.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        assert_eq!(atlas_core::validate_registry(super::REGISTRY), Ok(()));
    }
}
