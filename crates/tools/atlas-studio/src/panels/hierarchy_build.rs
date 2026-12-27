//! How the tree index is filled (HO-9, hierarchy-organisation 8): one text holds every id, name
//! and lowercase name, a node keeps ranges of it, and every buffer is taken from the build before,
//! so an edit asks the system for no memory and frees none.
//!
//! Most of the time of a build is the wait for the memory of the entities, whose texts and fields
//! lie apart. So the entities are read in pieces, by several threads when there are several, and
//! each piece writes what the index needs of them side by side; then the tree order is worked out
//! on numbers, and each node is written once, in its final place. The index is the same whatever
//! the pieces and the threads.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use atlas_core::Severity;
use atlas_project::EntityRow;
use atlas_scene::{Kind, Kinds};
use atlas_ui_style::{Rgba, StudioIcon};

use super::super::row_list::{kind_and_icon, tint_of};
use super::sets::Sets;
use super::{key_of, small, Node, Span, TreeIndex, NONE};

/// Entities in one piece. A scene of one piece is read with no thread.
const PIECE: usize = 8192; // fixed: about a millisecond of reading, many times a thread's start
/// Threads that read, the caller's included.
const THREADS: usize = 6; // fixed: enough for T-166; half of a common processor stays free

/// What a place of the index holds until its node is written.
const BLANK: Node = Node {
    parent: NONE,
    depth: 0,
    descendants: 0,
    entity: NONE,
    set: 0,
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

/// Runs `work` on every piece, on several threads when there are several. A thread the system
/// refuses leaves its pieces to the others.
fn share<T>(pieces: impl ExactSizeIterator<Item = T> + Send, work: impl Fn(T) + Sync) {
    let threads = match pieces.len() {
        0 | 1 => 1,
        many => std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(THREADS)
            .min(many),
    };
    let left = Mutex::new(pieces);
    let next = || left.lock().unwrap_or_else(PoisonError::into_inner).next();
    let run = || {
        while let Some(piece) = next() {
            work(piece);
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..threads {
            let thread = std::thread::Builder::new().spawn_scoped(scope, run);
            if thread.is_err() {
                break;
            }
        }
        run();
    });
}

/// What the index needs of an entity, as its piece read it: the ranges are of the text of the
/// piece and the set is a number of the piece.
#[derive(Clone, Copy, Debug)]
struct Read {
    id: Span,
    name: Span,
    lower_id: Span,
    lower_name: Span,
    set: u32,
    /// As if it had no children.
    kind: Kind,
    icon: StudioIcon,
    tint: Option<Rgba>,
    own: Option<Severity>,
}

const UNREAD: Read = Read {
    id: BLANK.id,
    name: BLANK.name,
    lower_id: BLANK.lower_id,
    lower_name: BLANK.lower_name,
    set: 0,
    kind: BLANK.kind,
    icon: BLANK.icon,
    tint: None,
    own: None,
}; // fixed: every entity writes its own over it

/// The texts and the component sets of a piece of the scene.
#[derive(Debug, Default)]
struct Piece {
    text: String,
    sets: Sets,
}

/// How much text an entity needs at most: every letter and its lowercase.
fn letters(entities: &[EntityRow]) -> usize {
    let name = |e: &EntityRow| e.name.as_ref().map_or(0, String::len);
    2 * entities.iter().map(|e| e.id.len() + name(e)).sum::<usize>()
}

impl Piece {
    /// Reads `entities` into `reads` and the keys of their ids into `keys`.
    fn read(
        &mut self,
        entities: &[EntityRow],
        problems: &BTreeMap<&str, Severity>,
        reads: &mut [Read],
        keys: &mut [u64],
    ) {
        let Self { text, sets } = self;
        text.reserve(letters(entities));
        let kinds = Kinds::new();
        for ((e, out), key) in entities.iter().zip(reads).zip(keys) {
            *key = key_of(&e.id);
            let id = put(text, &e.id);
            let name = e.name.as_deref().map(|name| (name, put(text, name)));
            let lower_id = put_lower(text, &e.id, id);
            let lower_name = name.map_or(lower_id, |(name, at)| put_lower(text, name, at));
            let set = sets.add(e, &kinds);
            let (kind, icon) = sets.list[set].look(e, &kinds);
            *out = Read {
                id,
                name: name.map_or(id, |(_, at)| at),
                lower_id,
                lower_name,
                set: small(set),
                kind,
                icon,
                tint: tint_of(e, icon),
                own: problems.get(e.id.as_str()).copied(),
            };
        }
    }
}

/// The working numbers of a build, kept for the next one. Each list but the first two has a place
/// for every entity, in file order.
#[derive(Debug)]
pub(super) struct Build {
    /// Entities in one piece ([`PIECE`]; tests make them small).
    pub(super) piece: usize,
    pieces: Vec<Piece>,
    /// The entity of each id, at the place its key asks for or the next free one.
    slots: Vec<u32>,
    /// What its piece read of it.
    reads: Vec<Read>,
    /// The key of its id.
    keys: Vec<u64>,
    /// The entity it is under.
    parent: Vec<u32>,
    /// Its first child; one more place holds the first root.
    child: Vec<u32>,
    /// Its next sibling.
    next: Vec<u32>,
    /// Its node and its depth.
    place: Vec<(u32, u32)>,
}

impl Default for Build {
    fn default() -> Self {
        Self {
            piece: PIECE,
            pieces: Vec::new(),
            slots: Vec::new(),
            reads: Vec::new(),
            keys: Vec::new(),
            parent: Vec::new(),
            child: Vec::new(),
            next: Vec::new(),
            place: Vec::new(),
        }
    }
}

impl Build {
    /// The slot of the entity `id`, whose key is `key`: one that holds it, or the free one it
    /// would take. Half of the slots at least are free, so there is one.
    fn slot(slots: &[u32], keys: &[u64], entities: &[EntityRow], id: &str, key: u64) -> usize {
        let mask = slots.len() - 1;
        let mut at = key as usize & mask;
        loop {
            let held = slots[at] as usize;
            if entities
                .get(held)
                .is_none_or(|e| keys[held] == key && e.id == id)
            {
                return at;
            }
            at = (at + 1) & mask;
        }
    }

    /// Works out the place and the depth of every entity a root holds, and gives their number.
    fn order(&mut self, entities: &[EntityRow]) -> usize {
        let n = entities.len();
        self.slots.clear();
        self.slots.resize((2 * n).next_power_of_two(), NONE);
        for (i, e) in entities.iter().enumerate() {
            let at = Self::slot(&self.slots, &self.keys, entities, &e.id, self.keys[i]);
            // Of two entities with one id the first keeps it.
            if self.slots[at] == NONE {
                self.slots[at] = small(i);
            }
        }
        self.parent.resize(n, NONE);
        let (slots, keys) = (&self.slots, &self.keys);
        let above = entities.chunks(self.piece);
        share(
            above.zip(self.parent.chunks_mut(self.piece)),
            |(entities_here, parents)| {
                for (e, parent) in entities_here.iter().zip(parents) {
                    let above = e.parent.as_deref();
                    let held =
                        above.map(|p| slots[Self::slot(slots, keys, entities, p, key_of(p))]);
                    *parent = held.unwrap_or(NONE);
                }
            },
        );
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

    /// Reads the entities, piece by piece, the first one's text at the start of `text`.
    fn read(
        &mut self,
        text: &mut String,
        entities: &[EntityRow],
        problems: &BTreeMap<&str, Severity>,
    ) {
        let pieces = entities.len().div_ceil(self.piece).max(1);
        self.pieces.resize_with(pieces, Piece::default);
        for piece in &mut self.pieces {
            piece.text.clear();
            piece.sets.clear();
        }
        // Room for the text of all, so the others are written after the first.
        text.clear();
        text.reserve(letters(entities));
        self.pieces[0].text = std::mem::take(text);
        self.reads.resize(entities.len(), UNREAD);
        self.keys.resize(entities.len(), 0);
        let out = (self.reads.chunks_mut(self.piece)).zip(self.keys.chunks_mut(self.piece));
        let work = entities.chunks(self.piece).zip(self.pieces.iter_mut());
        share(work.zip(out), |((entities, piece), (reads, keys))| {
            piece.read(entities, problems, reads, keys);
        });
        *text = std::mem::take(&mut self.pieces[0].text);
    }

    /// Makes `index` that of `entities`, in the buffers it has ([`TreeIndex::build`]).
    pub(super) fn fill(
        &mut self,
        index: &mut TreeIndex,
        entities: &[EntityRow],
        problems: &BTreeMap<&str, Severity>,
    ) {
        self.read(&mut index.text, entities, problems);
        let count = self.order(entities);
        let TreeIndex {
            nodes,
            steps,
            text,
            sets,
        } = index;
        nodes.resize(count, BLANK);
        steps.resize(count, (0, 0));
        let kinds = Kinds::new();
        let mut all = Sets::default();
        for (piece, reads) in self.reads.chunks(self.piece).enumerate() {
            let from = &mut self.pieces[piece];
            let start = if piece == 0 { 0 } else { small(text.len()) };
            text.push_str(&from.text);
            let numbers = all.join(&mut from.sets);
            let moved = |at: Span| Span {
                start: at.start.saturating_add(start),
                end: at.end.saturating_add(start),
            };
            for (i, read) in (piece * self.piece..).zip(reads) {
                let (at, depth) = self.place[i];
                if at == NONE {
                    continue;
                }
                let set = numbers[read.set as usize];
                let (mut kind, mut icon) = (read.kind, read.icon);
                if self.child[i] != NONE && all.list[set as usize].is_empty() {
                    (kind, icon) = kind_and_icon(&entities[i], true, &kinds);
                }
                steps[at as usize].0 = self.keys[i];
                nodes[at as usize] = Node {
                    parent: (self.place.get(self.parent[i] as usize)).map_or(NONE, |(at, _)| *at),
                    depth,
                    descendants: 0,
                    entity: small(i),
                    set,
                    id: moved(read.id),
                    name: moved(read.name),
                    lower_id: moved(read.lower_id),
                    lower_name: moved(read.lower_name),
                    kind,
                    icon,
                    tint: read.tint,
                    own: read.own,
                    problem: read.own,
                };
            }
        }
        std::mem::swap(sets, &mut all.list);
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
            of(&self.reads),
            of(&self.keys),
            of(&self.parent),
            of(&self.child),
            of(&self.next),
            of(&self.place),
        ]
    }
}
