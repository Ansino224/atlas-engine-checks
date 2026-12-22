//! Entities in the messages of a run: by scene id, never by ECS slot (audit 2026-11-16 AS-13,
//! AS-30). The load warnings of orphaned entities, the slot and `Debug` spellings found in a
//! message, and the diagnostic lines.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use atlas_core::{Diagnostic, Result, Severity};
use atlas_ecs::{Entity, World};
use atlas_scene::{LocalTransform, Parent};

use super::SceneId;

/// The slot spelling of an entity in engine messages (`index` `v` `generation`).
pub(super) fn slot(entity: Entity) -> String {
    format!("{}v{}", entity.index(), entity.generation())
}

/// A warning line per entity whose parent cannot place it (gone, or without a transform): it is
/// placed as a root.
pub(super) fn orphan_lines(world: &mut World) -> Result<Vec<String>> {
    let mut links: Vec<(String, Entity)> = Vec::new();
    world.for_each::<(&SceneId, &LocalTransform, &Parent)>(|_, (id, _, parent)| {
        links.push((id.0.clone(), parent.0));
    })?;
    links.sort();
    Ok(links
        .into_iter()
        .filter(|(_, parent)| {
            !world.is_alive(*parent) || !world.contains::<LocalTransform>(*parent)
        })
        .map(|(id, parent)| {
            let parent = world
                .get::<SceneId>(parent)
                .map_or_else(|| slot(parent), |p| p.0.clone());
            format!(
                "atlas run: warning: entity {id} has the parent {parent}, which has no transform: \
                 it is placed as a root"
            )
        })
        .collect())
}

/// Whether `c` can be part of a word (so a match next to it is not a whole word).
fn wordy(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The slot `IvG` at the start of `text` as a whole word: its length and its spelling.
fn slot_at(text: &str) -> Option<usize> {
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let index = digits(text);
    let rest = text.get(index..)?;
    if index == 0 || !rest.starts_with('v') {
        return None;
    }
    let generation = digits(&rest[1..]);
    let len = index + 1 + generation;
    let ends = text[len..].chars().next().is_none_or(|c| !wordy(c));
    (generation > 0 && ends).then_some(len)
}

/// The `Debug` spelling of an entity at the start of `text`: its length and slot.
fn debug_at(text: &str) -> Option<(usize, String)> {
    let rest = text.strip_prefix("Entity { index: ")?;
    let index_len = rest.bytes().take_while(u8::is_ascii_digit).count();
    let after = rest[index_len..].strip_prefix(", generation: ")?;
    let generation_len = after.bytes().take_while(u8::is_ascii_digit).count();
    let tail = after[generation_len..].strip_prefix(" }")?;
    if index_len == 0 || generation_len == 0 {
        return None;
    }
    let key = format!("{}v{}", &rest[..index_len], &after[..generation_len]);
    Some((text.len() - tail.len(), key))
}

/// `text` with every entity it names by slot (`3v1`, or the `Debug` form) and that `names`
/// knows replaced by its scene id, and the scene ids found, in order, once each.
#[must_use]
pub fn entity_names(text: &str, names: &BTreeMap<String, String>) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut found: Vec<String> = Vec::new();
    let mut at = 0;
    let mut previous: Option<char> = None;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let whole = previous.is_none_or(|p| !wordy(p));
        let hit = debug_at(rest)
            .or_else(|| {
                whole
                    .then(|| slot_at(rest).map(|len| (len, rest[..len].to_owned())))
                    .flatten()
            })
            .and_then(|(len, key)| names.get(&key).map(|id| (len, id)));
        if let Some((len, id)) = hit {
            out.push_str(id);
            if !found.contains(id) {
                found.push(id.clone());
            }
            at += len;
            previous = id.chars().last();
        } else {
            out.push(c);
            at += c.len_utf8();
            previous = Some(c);
        }
    }
    (out, found)
}

/// One diagnostic as a line: its level (`error:` or `warning:`; information has no word), the
/// tick, the code, the system and the scene entities it names, then the message with entities by
/// scene id.
pub(super) fn diagnostic_line(
    tick: u64,
    diagnostic: &Diagnostic,
    names: &BTreeMap<String, String>,
) -> String {
    let (message, mut entities) = entity_names(&diagnostic.message, names);
    let context = |key: &str| diagnostic.context.iter().find(|(k, _)| k == key);
    if let Some((_, id)) = context("entity").filter(|(_, id)| !entities.contains(id)) {
        entities.insert(0, id.clone());
    }
    let tick = diagnostic
        .context
        .iter()
        .find(|(k, _)| k == "tick")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(tick);
    let level = match diagnostic.severity {
        Severity::Error | Severity::Fatal => "error: ",
        Severity::Warning => "warning: ",
        Severity::Info | Severity::Debug | Severity::Trace => "",
    };
    let mut line = format!("atlas run: {level}tick {tick} {}", diagnostic.code);
    let system = diagnostic.args.iter().find(|(k, _)| k == "system");
    if let Some((_, system)) = system.or_else(|| context("system")) {
        let _ = write!(line, " system {system}");
    }
    if !entities.is_empty() {
        let _ = write!(line, " entity {}", entities.join(", "));
    }
    line.push_str(": ");
    line.push_str(&message);
    line
}
