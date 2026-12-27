//! Error registry of `atlas-net` (domain `NET`). The numbers 2 to 4 are the ones section 9 of
//! `docs/design/network/multiplayer.md` gives to versions that differ; the package that builds
//! those adds them. No text here holds an address, a key or a number of a datagram.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    DATAGRAM_DAMAGED = "NET", 1, External, Warning, "The datagram is not valid: {reason}", "Drop it. When many come inside a good session, the other program is broken or hostile: end the session.";
    OTHER_KEY = "NET", 5, External, Error, "The server has another key than the address says", "Ask whoever runs the server for its address again. If the address is right, somebody may be pretending to be that server: do not join.";
    MESSAGE_TOO_LONG = "NET", 6, Usage, Error, "The {what} has {bytes} bytes and at most {limit} fit", "Send less at once: a reliable message has at most 16 384 bytes, a loose one 1 000, the input of a tick 32, and the state what `Connection::room` answers.";
    WRONG_MESSAGES = "NET", 7, External, Error, "The session ended: the other side sent {count} messages that make no sense in {seconds} seconds", "The other program is broken, hostile or of another version. Compare the versions, then join again.";
    WINDOW_FULL = "NET", 8, External, Error, "The connection ended: the other side did not acknowledge {limit} bytes or {pieces} pieces of reliable messages", "The other side is gone or too slow. Join again; ask `Connection::fits_reliable` before a long run of messages, and send less of them.";
    INPUT_ORDER = "NET", 9, Usage, Error, "The input of tick {tick} was given after the one of tick {last}", "Give the input of each tick once, in the order of the ticks.";
    SYSTEM_REFUSED = "NET", 10, External, Error, "The operating system refused {what}: {error}", "For a socket: another program may use the port, or the address may not be of this machine. Close the other program or choose another port.";
    SESSION_ENDED = "NET", 11, External, Error, "The session ended: {reason}", "Look at whether the server runs and its port is open, then join again.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        assert_eq!(atlas_core::validate_registry(super::REGISTRY), Ok(()));
    }
}
