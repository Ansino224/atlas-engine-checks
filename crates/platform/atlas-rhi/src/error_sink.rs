//! The errors the graphics library reports, each kept once with its count (GI-15): a list bounded
//! however many come and from however many threads. A host asks for what is worth saying now with
//! [`GpuErrors::due`] every frame (one atomic read while nothing is) and for the rest when it
//! ends ([`GpuErrors::unsaid`]); a test or the end of a run takes them all ([`GpuErrors::take`],
//! [`GpuErrors::check`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use atlas_core::{err, AtlasError, Result};

use crate::errors::VALIDATION;

/// The most different GPU errors kept one by one; the ones past them are counted together.
pub const GPU_ERRORS_KEPT: usize = 256; // fixed: gpu-interface-v1 GI-15, far above what a person reads
/// The most bytes of an error's text that are read and kept.
const TEXT_KEPT: usize = 2048; // fixed: a validation error names its call and resources well within it
/// The most errors the message of [`GpuErrors::check`] names.
const NAMED: usize = 8; // fixed: one line a person can still read
/// What the errors past [`GPU_ERRORS_KEPT`] are called.
const OTHERS: &str = "errors of other kinds, not kept one by one"; // fixed: the text of the last entry

/// One GPU error and how many times it came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuError {
    /// Its text, on one line.
    pub message: String,
    /// How many times it came.
    pub count: u64,
    /// How many of them came since it was last given by [`GpuErrors::due`].
    pub added: u64,
    /// It stands for every error past the [`GPU_ERRORS_KEPT`] different ones.
    pub others: bool,
}

impl GpuError {
    /// The text, with the count when it came more than once: `<message> (10 times)`.
    #[must_use]
    pub fn text(&self) -> String {
        match self.count {
            0 | 1 => self.message.clone(),
            n => format!("{} ({n} times)", self.message),
        }
    }

    /// The coded error of [`GpuError::text`] (`ATL-RHI-0005`).
    #[must_use]
    pub fn error(&self) -> AtlasError {
        err!(VALIDATION, message = self.text())
    }
}

/// An error as it is kept.
#[derive(Debug, Default)]
struct Entry {
    /// What two errors that are the same share ([`fold`]).
    key: String,
    message: String,
    count: u64,
    /// The count last given by [`GpuErrors::due`].
    said: u64,
}

impl Entry {
    /// Whether the count passed the next step worth saying: the first error, then each power of
    /// ten.
    fn due(&self) -> bool {
        match self.said.checked_ilog10() {
            None => self.count > 0,
            Some(power) => self.count >= 10_u64.saturating_pow(power + 1),
        }
    }

    /// What is said of it; from now on only later ones are.
    fn say(&mut self, others: bool) -> GpuError {
        let added = self.count - self.said;
        self.said = self.count;
        GpuError {
            message: self.message.clone(),
            count: self.count,
            added,
            others,
        }
    }
}

#[derive(Debug, Default)]
struct Kept {
    /// In the order they first came, at most [`GPU_ERRORS_KEPT`].
    entries: Vec<Entry>,
    /// The errors past them, all together.
    others: Entry,
}

impl Kept {
    /// Counts `n` errors called `key`; `message` makes the text of a new one.
    fn add(&mut self, key: String, n: u64, message: impl FnOnce() -> String) -> &Entry {
        let at = self.entries.iter().position(|e| e.key == key);
        let room = self.entries.len() < GPU_ERRORS_KEPT;
        let index = at.or_else(|| {
            room.then(|| {
                self.entries.push(Entry {
                    key,
                    message: message(),
                    ..Entry::default()
                });
                self.entries.len() - 1
            })
        });
        let entry = match index.and_then(|i| self.entries.get_mut(i)) {
            Some(entry) => entry,
            None => {
                if self.others.message.is_empty() {
                    OTHERS.clone_into(&mut self.others.message);
                }
                &mut self.others
            }
        };
        entry.count = entry.count.saturating_add(n);
        entry
    }

    /// What is said of each entry `which` chooses.
    fn say(&mut self, which: impl Fn(&Entry) -> bool) -> Vec<GpuError> {
        let mut said: Vec<GpuError> = Vec::new();
        for entry in self.entries.iter_mut().filter(|e| which(e)) {
            said.push(entry.say(false));
        }
        if which(&self.others) {
            said.push(self.others.say(true));
        }
        said
    }
}

#[derive(Debug, Default)]
pub(crate) struct Sink {
    /// An entry is due: what a frame reads.
    due: AtomicBool,
    kept: Mutex<Kept>,
}

impl Sink {
    fn lock(&self) -> MutexGuard<'_, Kept> {
        // Whole entries only: a panic elsewhere cannot leave one half-written.
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The list locked, for the test that asks without a lock.
    #[cfg(test)]
    pub(crate) fn hold(&self) -> impl Sized + '_ {
        self.lock()
    }

    /// Counts the error `text`.
    pub(crate) fn add(&self, text: &str) {
        let text = start_of(text);
        let mut kept = self.lock();
        if kept.add(fold(text), 1, || one_line(text)).due() {
            self.due.store(true, Ordering::Release);
        }
    }
}

/// The errors of one or more devices, kept once each with their counts. A clone is the same
/// list, so it outlives the device it came from; [`Gpu::send_errors_to`](crate::Gpu) makes a
/// device made again go on with it.
#[derive(Clone, Debug, Default)]
pub struct GpuErrors(pub(crate) Arc<Sink>);

impl GpuErrors {
    /// The errors worth saying now: each one the first time it came and when its count passes 10,
    /// 100, 1000 and so on. One atomic read while there is none, so a frame may always ask.
    #[must_use]
    pub fn due(&self) -> Vec<GpuError> {
        if !self.0.due.load(Ordering::Acquire) {
            return Vec::new();
        }
        let mut kept = self.0.lock();
        self.0.due.store(false, Ordering::Release);
        kept.say(Entry::due)
    }

    /// The errors whose count moved since it was last said, for the end of a run.
    #[must_use]
    pub fn unsaid(&self) -> Vec<GpuError> {
        let mut kept = self.0.lock();
        self.0.due.store(false, Ordering::Release);
        kept.say(|e| e.count > e.said)
    }

    /// Takes every error, in the order they first came, and starts again from none.
    #[must_use]
    pub fn take(&self) -> Vec<GpuError> {
        let mut kept = self.0.lock();
        self.0.due.store(false, Ordering::Release);
        std::mem::take(&mut *kept).say(|e| e.count > 0)
    }

    /// Takes every error and fails when there was one.
    ///
    /// # Errors
    /// `ATL-RHI-0005` naming the errors and their counts.
    pub fn check(&self) -> Result<()> {
        let texts: Vec<String> = self.take().iter().map(GpuError::text).collect();
        as_error(&texts).map_or(Ok(()), Err)
    }

    /// Takes what `from` kept into this list.
    pub(crate) fn absorb(&self, from: &Self) {
        if Arc::ptr_eq(&self.0, &from.0) {
            return;
        }
        let taken = std::mem::take(&mut *from.0.lock());
        let mut kept = self.0.lock();
        let mut due = false;
        for e in taken.entries {
            due |= kept.add(e.key, e.count, || e.message).due();
        }
        if taken.others.count > 0 {
            kept.others.message = taken.others.message;
            kept.others.count = kept.others.count.saturating_add(taken.others.count);
            due |= kept.others.due();
        }
        if due {
            self.0.due.store(true, Ordering::Release);
        }
    }
}

/// The messages a graphics layer collected as one coded error (`ATL-RHI-0005`), the first few by
/// name; `None` without any.
#[must_use]
pub fn as_error(messages: &[String]) -> Option<AtlasError> {
    if messages.is_empty() {
        return None;
    }
    let (named, more) = messages.split_at(messages.len().min(NAMED));
    let mut text = named.join("; ");
    if !more.is_empty() {
        text = format!("{text}; and {} more", more.len());
    }
    Some(err!(VALIDATION, message = text))
}

/// The start of `text`, at most [`TEXT_KEPT`] bytes of whole characters.
fn start_of(text: &str) -> &str {
    &text[..text.floor_char_boundary(TEXT_KEPT)]
}

/// `text` on one line (the library breaks its causes into indented lines).
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What two errors that are the same share: the text with each address (`0x7ff0`) and each
/// number after the word `id` as `#`. Other numbers stay: they name a binding or a size.
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let word = out.ends_with(|p: char| p.is_ascii_alphanumeric());
        if word || !c.is_ascii_digit() {
            out.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        let hex = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X"));
        let after = match hex {
            Some(digits) => digits.trim_start_matches(|d: char| d.is_ascii_hexdigit()),
            None => rest.trim_start_matches(|d: char| d.is_ascii_digit()),
        };
        if hex.is_some() || after_id(&out) {
            out.push('#');
        } else {
            out.push_str(&rest[..rest.len() - after.len()]);
        }
        rest = after;
    }
    out
}

/// Whether what comes after `before` is an id: `id 7`, `id: 7`, `BufferId(7, 2)`.
fn after_id(before: &str) -> bool {
    let word = before.trim_end_matches([' ', '(', ':', '=', ',', '#']);
    let own = |rest: &str| !rest.ends_with(|c: char| c.is_ascii_alphanumeric());
    word.ends_with("Id")
        || word
            .strip_suffix("id")
            .or_else(|| word.strip_suffix("ID"))
            .is_some_and(own)
}
