//! How the tree index is filled (HO-9, hierarchy-organisation 8): one text holds every id, name
//! and lowercase name, a node keeps ranges of it, and every buffer is taken from the build before,
//! so an edit asks the system for no memory and frees none.
//!
//! The tree order is worked out on numbers first; then the entities are read once, in the order
//! they lie in memory, and each node is written once, in its final place.

use std::collections::BTreeMap;

use atlas_core::Severity;
use atlas_project::EntityRow;
use atlas_scene::{Kind, Kinds};
use atlas_ui_style::StudioIcon;

use super::super::row_list::{kind_and_icon, tint_of};
use super::{key_of, Node, Span, TreeIndex, NONE};

/// A place in the index as a node keeps it. A number past the 32 bits reads as no text and no
/// node: the limits of a project refuse such a scene long before.
fn small(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(NONE)
}

/// What a place of the index holds until its node is written.
const BLANK: Node = Node {
    parent: NONE,
    depth: 0,
    descendants: 0,
    entity: NONE,
    id: Span { start: 0, end: 0 },
    name: Span { start: 0, end: 0 },
    lower_id: Span { start: 0, end: 0 },
    lower_name: Span { start: 0, end: 0 },
    kind: Kind::Empty,
    icon: StudioIcon::Entity,
    tint: None,
    own: None,
    problem: None,
}; // fixed: every reached entity writes its own over it

/// Writes `words` at the end of `text`.
fn put(text: &mut String, words: &str) -> Span {
    let start = small(text.len());
    text.push_str(words);
    Span {
        start,
        end: small(text.len()),
    }
}

/// Writes the lowercase of `words`, which lie at `same`: the same place when they have no capital.
fn put_lower(text: &mut String, words: &str, same: Span) -> Span {
    let plain = |b: u8| b.is_ascii() && !b.is_ascii_uppercase();
    if words.bytes().all(plain) {
        return same;
    }
    let start = text.len();
    if words.is_ascii() {
        text.push_str(words);
        text[start..].make_ascii_lowercase();
    } else if words.contains('\u{3a3}') {
        // The one capital whose lowercase depends on the letters beside it.
        text.push_str(&words.to_lowercase());
    } else {
        text.extend(words.chars().flat_map(char::to_lowercase));
    }
    if text[start..] == *words {
        text.truncate(start);
        return same;
    }
    Span {
        start: small(start),
        end: small(text.len()),
    }
}

/// The working numbers of a build, kept for the next one. Each list but the first has a place for
/// every entity, in file order.
#[derive(Debug, Default)]
pub(super) struct Build {
    /// The entity of each id, at the place its key asks for or the next free one.
    slots: Vec<u32>,
    /// The key of its id.
    keys: Vec<u64>,
    /// Its id in the text of the index: a parent is told by it in one block of memory, not where
    /// each entity lies.
    ids: Vec<Span>,
    /// The entity it is under.
    parent: Vec<u32>,
    /// Its first child; one more place holds the first root.
    child: Vec<u32>,
    /// Its next sibling.
    next: Vec<u32>,
    /// Its node and its depth.
    place: Vec<(u32, u32)>,
}

impl Build {
    /// The slot of the entity `id`, whose key is `key`: one that holds it, or the free one it
    /// would take. Half of the slots at least are free, so there is one.
    fn slot(&self, text: &str, id: &str, key: u64) -> usize {
        let mask = self.slots.len() - 1;
        let mut at = key as usize & mask;
        loop {
            let held = self.slots[at] as usize;
            let same = |s: &Span| {
                let held_id = text.get(s.start as usize..s.end as usize);
                self.keys[held] == key && held_id == Some(id)
            };
            if self.ids.get(held).is_none_or(same) {
                return at;
            }
            at = (at + 1) & mask;
        }
    }

    /// Writes the ids to `text`, works out the place and the depth of every entity a root holds,
    /// and gives their number.
    fn order(&mut self, text: &mut String, entities: &[EntityRow]) -> usize {
        let n = entities.len();
        self.keys.clear();
        self.keys.extend(entities.iter().map(|e| key_of(&e.id)));
        self.ids.clear();
        self.ids.extend(entities.iter().map(|e| put(text, &e.id)));
        self.slots.clear();
        self.slots.resize((2 * n).next_power_of_two(), NONE);
        for (i, e) in entities.iter().enumerate() {
            let at = self.slot(text, &e.id, self.keys[i]);
            // Of two entities with one id the first keeps it.
            if self.slots[at] == NONE {
                self.slots[at] = small(i);
            }
        }
        self.parent.clear();
        for e in entities {
            let above = e.parent.as_deref();
            let held = above.map(|p| self.slots[self.slot(text, p, key_of(p))]);
            self.parent.push(held.unwrap_or(NONE));
        }
        // Read from the last, so each entity goes before the siblings after it.
        self.child.clear();
        self.child.resize(n + 1, NONE);
        self.next.clear();
        self.next.resize(n, NONE);
        for i in (0..n).rev() {
            let first = &mut self.child[(self.parent[i] as usize).min(n)];
            self.next[i] = std::mem::replace(first, small(i));
        }
        // The walk: down to the first child, else along or up to the next sibling.
        self.place.clear();
        self.place.resize(n, (NONE, 0));
        let (mut at, mut depth, mut count) = (self.child[n], 0, 0);
        while at != NONE {
            self.place[at as usize] = (small(count), depth);
            count += 1;
            let first = self.child[at as usize];
            if first != NONE {
                (at, depth) = (first, depth + 1);
                continue;
            }
            while at != NONE && self.next[at as usize] == NONE {
                (at, depth) = (self.parent[at as usize], depth.saturating_sub(1));
            }
            if at != NONE {
                at = self.next[at as usize];
            }
        }
        count
    }

    /// Makes `index` that of `entities`, in the buffers it has ([`TreeIndex::build`]).
    pub(super) fn fill(
        &mut self,
        index: &mut TreeIndex,
        entities: &[EntityRow],
        problems: &BTreeMap<&str, Severity>,
    ) {
        let TreeIndex { nodes, steps, text } = index;
        // Room for every letter and its lowercase.
        let name = |e: &EntityRow| e.name.as_ref().map_or(0, String::len);
        text.clear();
        text.reserve(2 * entities.iter().map(|e| e.id.len() + name(e)).sum::<usize>());
        let count = self.order(text, entities);
        nodes.resize(count, BLANK);
        steps.resize(count, (0, 0));
        let kinds = Kinds::new();
        for (i, e) in entities.iter().enumerate() {
            let (at, depth) = self.place[i];
            if at == NONE {
                continue;
            }
            let (kind, icon) = kind_and_icon(e, self.child[i] != NONE, &kinds);
            let id = self.ids[i];
            let name = e.name.as_deref().map(|name| (name, put(text, name)));
            let lower_id = put_lower(text, &e.id, id);
            let lower_name = name.map_or(lower_id, |(name, at)| put_lower(text, name, at));
            let own = problems.get(e.id.as_str()).copied();
            steps[at as usize].0 = self.keys[i];
            nodes[at as usize] = Node {
                parent: (self.place.get(self.parent[i] as usize)).map_or(NONE, |(at, _)| *at),
                depth,
                descendants: 0,
                entity: small(i),
                id,
                name: name.map_or(id, |(_, at)| at),
                lower_id,
                lower_name,
                kind,
                icon,
                tint: tint_of(e, icon),
                own,
                problem: own,
            };
        }
        // One pass back: counts and the worst problem roll up to every parent.
        for at in (0..count).rev() {
            let node = &nodes[at];
            let (below, problem, parent) = (node.descendants, node.problem, node.parent);
            steps[at].1 = below as usize;
            if let Some(above) = nodes.get_mut(parent as usize) {
                above.descendants += below + 1;
                above.problem = above.problem.max(problem);
            }
        }
    }

    /// Where each buffer lies and how much it holds.
    #[cfg(test)]
    pub(super) fn buffers(&self) -> [(usize, usize); 7] {
        fn of<T>(v: &Vec<T>) -> (usize, usize) {
            (v.as_ptr() as usize, v.capacity())
        }
        [
            of(&self.slots),
            of(&self.keys),
            of(&self.ids),
            of(&self.parent),
            of(&self.child),
            of(&self.next),
            of(&self.place),
        ]
    }
}
