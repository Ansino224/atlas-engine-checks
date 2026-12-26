//! The text-level inverse of an edit: what to put back, found again by the text around it, so one
//! actor's undo does not touch what another actor edited elsewhere in the same document.

/// Bytes of context kept on each side of the changed part.
const CONTEXT: usize = 64; // fixed: long enough to be unique in a scene, short enough to survive neighbours
/// The shortest context that may locate a restored deletion by itself.
const MIN_CONTEXT: usize = 24; // fixed: below this a context could match somewhere unrelated

/// The change from one text to the next, kept to turn the next back into the first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Splice {
    before: String,
    changed: String,
    original: String,
    after: String,
}

fn floor(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn ceil(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

/// The only place `needle` occurs in `hay`.
fn unique(hay: &str, needle: &str) -> Option<usize> {
    let mut found = hay.match_indices(needle).map(|(at, _)| at);
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

impl Splice {
    /// A splice that changes nothing (a placeholder before the real one is known).
    pub(crate) fn empty() -> Self {
        Self::between("", "")
    }

    /// The splice that turns `new` back into `old`.
    pub(crate) fn between(old: &str, new: &str) -> Self {
        let mut prefix = old
            .bytes()
            .zip(new.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        while !old.is_char_boundary(prefix) || !new.is_char_boundary(prefix) {
            prefix -= 1;
        }
        let room = old.len().min(new.len()) - prefix;
        let mut suffix = old
            .bytes()
            .rev()
            .zip(new.bytes().rev())
            .take(room)
            .take_while(|(a, b)| a == b)
            .count();
        while !old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix)
        {
            suffix -= 1;
        }
        let head = ceil(old, prefix.saturating_sub(CONTEXT));
        let tail = floor(old, (old.len() - suffix + CONTEXT).min(old.len()));
        Self {
            before: old[head..prefix].to_owned(),
            changed: new[prefix..new.len() - suffix].to_owned(),
            original: old[prefix..old.len() - suffix].to_owned(),
            after: old[old.len() - suffix..tail].to_owned(),
        }
    }

    /// `current` with the change taken back, or `None` when the place it changed cannot be found
    /// again (something else was edited there since).
    pub(crate) fn undo(&self, current: &str) -> Option<String> {
        let place = |at: usize, len: usize| {
            let mut out = String::with_capacity(current.len() + self.original.len());
            out.push_str(&current[..at]);
            out.push_str(&self.original);
            out.push_str(&current[at + len..]);
            out
        };
        if self.changed == self.original {
            return Some(current.to_owned());
        }
        let (before, changed, after) = (&self.before, &self.changed, &self.after);
        let whole = format!("{before}{changed}{after}");
        if let Some(at) = unique(current, &whole) {
            return Some(place(at + before.len(), changed.len()));
        }
        if changed.is_empty() {
            if before.len() >= MIN_CONTEXT {
                if let Some(at) = unique(current, before) {
                    return Some(place(at + before.len(), 0));
                }
            }
            if after.len() >= MIN_CONTEXT {
                return unique(current, after).map(|at| place(at, 0));
            }
            return None;
        }
        if let Some(at) = unique(current, &format!("{before}{changed}")) {
            return Some(place(at + before.len(), changed.len()));
        }
        unique(current, &format!("{changed}{after}")).map(|at| place(at, changed.len()))
    }
}
