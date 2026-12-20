//! One record of the edit journal: the commands of one top-level change of a scene (with their
//! actors) and the text splice that turns the scene before it into the scene after it, with the
//! hash of the result. A record is replayed only on the exact text it was made from.

use std::fmt::Write as _;

use atlas_core::{err, Result};
use atlas_history::Hash;

use crate::errors::RECOVERY_DAMAGED;

/// The first line of a record.
const TAG: &str = "atlas-edit 1"; // fixed: the version of the record format

/// A command of the change stream that the record covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The actor (`person:studio`, `agent:helper`).
    pub actor: String,
    /// The command id.
    pub command: String,
}

/// One journal record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditRecord {
    /// The scene path.
    pub scene: String,
    /// The scene revision after the change.
    pub revision: u64,
    /// Who did what, in order.
    pub entries: Vec<Entry>,
    /// Byte offset of the splice.
    pub at: usize,
    /// Bytes removed at `at`.
    pub removed: usize,
    /// Text inserted at `at`.
    pub inserted: String,
    /// SHA-256 of the whole text after the splice.
    pub hash: Hash,
}

fn damaged(reason: impl Into<String>) -> atlas_core::AtlasError {
    err!(RECOVERY_DAMAGED, reason = reason.into())
}

/// The shortest splice from `old` to `new`: the common prefix and suffix are kept (on character
/// boundaries).
#[must_use]
pub fn splice(old: &str, new: &str) -> (usize, usize, String) {
    let prefix = old
        .char_indices()
        .zip(new.chars())
        .find(|((_, a), b)| a != b)
        .map_or(old.len().min(new.len()), |((i, _), _)| i);
    let prefix = floor_boundary(new, prefix);
    let (old_rest, new_rest) = (&old[prefix..], &new[prefix..]);
    let suffix = old_rest
        .chars()
        .rev()
        .zip(new_rest.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    let removed = old_rest.len() - suffix;
    let inserted = new_rest[..new_rest.len() - suffix].to_owned();
    (prefix, removed, inserted)
}

fn floor_boundary(text: &str, mut at: usize) -> usize {
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

impl EditRecord {
    /// The record of the change from `old` to `new`.
    #[must_use]
    pub fn between(scene: &str, revision: u64, entries: Vec<Entry>, old: &str, new: &str) -> Self {
        let (at, removed, inserted) = splice(old, new);
        Self {
            scene: scene.to_owned(),
            revision,
            entries,
            at,
            removed,
            inserted,
            hash: Hash::of(new.as_bytes()),
        }
    }

    /// The bytes of the record.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = format!("{TAG}\nscene {}\nrevision {}\n", self.scene, self.revision);
        for e in &self.entries {
            out.push_str("change ");
            out.push_str(&e.actor);
            out.push(' ');
            out.push_str(&e.command);
            out.push('\n');
        }
        let _ = write!(
            out,
            "at {} {}\nhash {}\n\n{}",
            self.at, self.removed, self.hash, self.inserted
        );
        out.into_bytes()
    }

    /// Reads a record.
    ///
    /// # Errors
    /// `ATL-STUDIO-0002` naming what is wrong.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let text = std::str::from_utf8(bytes).map_err(|_| damaged("a record is not UTF-8"))?;
        let (head, inserted) = text
            .split_once("\n\n")
            .ok_or_else(|| damaged("a record has no body"))?;
        let mut lines = head.lines();
        if lines.next() != Some(TAG) {
            return Err(damaged("a record does not start with its tag"));
        }
        let mut field = |name: &str| -> Result<String> {
            lines
                .next()
                .and_then(|l| l.strip_prefix(name))
                .and_then(|l| l.strip_prefix(' '))
                .map(str::to_owned)
                .ok_or_else(|| damaged(format!("a record has no `{name}` line")))
        };
        let scene = field("scene")?;
        let revision = field("revision")?
            .parse()
            .map_err(|_| damaged("a record revision is not a number"))?;
        let mut entries = Vec::new();
        let mut at = None;
        let mut hash = None;
        for line in lines {
            if let Some(rest) = line.strip_prefix("change ") {
                let (actor, command) = rest
                    .split_once(' ')
                    .ok_or_else(|| damaged("a change line has no command"))?;
                entries.push(Entry {
                    actor: actor.to_owned(),
                    command: command.to_owned(),
                });
            } else if let Some(rest) = line.strip_prefix("at ") {
                let (a, r) = rest
                    .split_once(' ')
                    .ok_or_else(|| damaged("an `at` line has one number"))?;
                at = Some((
                    a.parse::<usize>().map_err(|_| damaged("bad offset"))?,
                    r.parse::<usize>().map_err(|_| damaged("bad length"))?,
                ));
            } else if let Some(rest) = line.strip_prefix("hash ") {
                hash = Some(Hash::from_hex(rest).ok_or_else(|| damaged("bad hash"))?);
            } else {
                return Err(damaged("a record has an unknown line"));
            }
        }
        let (at, removed) = at.ok_or_else(|| damaged("a record has no `at` line"))?;
        Ok(Self {
            scene,
            revision,
            entries,
            at,
            removed,
            inserted: inserted.to_owned(),
            hash: hash.ok_or_else(|| damaged("a record has no hash"))?,
        })
    }

    /// The text after this record, from the text it was made on.
    ///
    /// # Errors
    /// `ATL-STUDIO-0002` when the splice does not fit `text` or the result has another hash
    /// (the record was made on another text).
    pub fn apply(&self, text: &str) -> Result<String> {
        let end = self
            .at
            .checked_add(self.removed)
            .filter(|end| *end <= text.len())
            .ok_or_else(|| damaged("a record reaches past the end of its scene"))?;
        if !text.is_char_boundary(self.at) || !text.is_char_boundary(end) {
            return Err(damaged("a record splits a character"));
        }
        let mut out = String::with_capacity(text.len() - self.removed + self.inserted.len());
        out.push_str(&text[..self.at]);
        out.push_str(&self.inserted);
        out.push_str(&text[end..]);
        if Hash::of(out.as_bytes()) != self.hash {
            return Err(damaged(format!(
                "the change to revision {} of {} does not give the recorded text",
                self.revision, self.scene
            )));
        }
        Ok(out)
    }
}
