//! The tree index of the hierarchy (HO-3, hierarchy-organisation 8): one flat table of the
//! scene's entities in tree order, built once per scene revision in O(n), from which the visible
//! rows and the filter are read.
//!
//! The table is in pre-order (a parent before its children, siblings in file order), so the
//! subtree of a node is the `descendants` nodes right after it: its first child is the next node
//! when it has descendants, its next sibling the node after its subtree. The visible walk skips a
//! folded subtree in one step, so it costs the rows shown, not the scene.

use std::cmp::Ordering;
use std::collections::HashMap; // api-style: allow(hash) id lookups while building, never iterated (a BTreeMap took 23 ms at 100 000 ids)
use std::collections::{BTreeMap, BTreeSet};
use std::hash::BuildHasherDefault;
use std::sync::Arc;

use atlas_core::Severity;
use atlas_history::Hash;
use atlas_project::EntityRow;
use atlas_scene::{Kind, Kinds};

use super::row_list::{kind_and_icon, tint_of, Row};
use super::view::Sort;
use crate::shared::Diagnostic;

#[cfg(test)]
#[path = "hierarchy_index_tests.rs"]
mod tests;

/// One entity of the index.
#[derive(Clone, Debug)]
pub struct Node {
    /// The index of its parent node, `None` for a root.
    pub parent: Option<usize>,
    /// The depth from the root.
    pub depth: usize,
    /// How many nodes its subtree holds below it (children, their children, ...).
    pub descendants: usize,
    /// Its kind.
    pub kind: Kind,
    /// The key of its id ([`key_of`]).
    key: u64,
    /// The worst problem of the entity itself.
    pub own: Option<Severity>,
    /// The worst problem of the entity and every entity below it.
    pub problem: Option<Severity>,
    /// Its place among the scene's entities (file order).
    pub entity: usize,
    /// Its row, unfolded.
    pub row: Row,
    /// Its shown name in lowercase, when that differs from the name.
    name: Option<String>,
    /// Its id in lowercase when it has a name of its own (none: the id is the name).
    id: Option<Lower>,
}

/// A text in lowercase: the text itself when it has no capital letter.
#[derive(Clone, Debug)]
enum Lower {
    Same,
    Other(String),
}

/// The lowercase of `text`, made only when it differs.
fn lower(text: &str) -> Option<String> {
    let same = text.is_ascii() && !text.bytes().any(|b| b.is_ascii_uppercase());
    (!same).then(|| text.to_lowercase())
}

impl Node {
    /// Its shown name in lowercase.
    pub(super) fn name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.row.name)
    }

    /// Whether the filter text `query` (already lowercase) is in its name or id.
    pub(super) fn holds(&self, query: &str) -> bool {
        let id = match &self.id {
            None => None,
            Some(Lower::Same) => Some(self.row.id.as_str()),
            Some(Lower::Other(id)) => Some(id.as_str()),
        };
        self.name().contains(query) || id.is_some_and(|id| id.contains(query))
    }
}

/// The tree index of one scene revision.
#[derive(Clone, Debug, Default)]
pub struct TreeIndex {
    nodes: Vec<Node>,
    /// Per node, the key of its id and its descendant count: what the visible walk reads, kept
    /// apart so the walk reads 16 bytes a node, not the whole node.
    steps: Vec<(u64, usize)>,
}

/// The nodes of an index with their siblings sorted: the pre-order walk of the same tree, so a
/// subtree is still the `descendants` places after its node.
#[derive(Debug)]
struct Order {
    /// The node at each place.
    at: Vec<usize>,
    /// [`TreeIndex::steps`] in this order.
    steps: Vec<(u64, usize)>,
}

/// The Latin letters with an accent, a stroke or a ligature, each group under its plain letter.
const ACCENTED: [(char, &str); 19] = [
    ('a', "àáâãäåāăąæ"), // lang-ignore
    ('c', "çćĉċč"),      // lang-ignore
    ('d', "ďđð"),        // lang-ignore
    ('e', "èéêëēĕėęě"),  // lang-ignore
    ('g', "ĝğġģ"),       // lang-ignore
    ('h', "ĥħ"),         // lang-ignore
    ('i', "ìíîïĩīĭįı"),  // lang-ignore
    ('j', "ĵ"),          // lang-ignore
    ('k', "ķ"),          // lang-ignore
    ('l', "ĺļľŀł"),      // lang-ignore
    ('n', "ńņň"),        // lang-ignore
    ('o', "òóôõöøōŏőœ"), // lang-ignore
    ('r', "ŕŗř"),        // lang-ignore
    ('s', "śŝşšșß"),     // lang-ignore
    ('t', "ţťŧțþ"),      // lang-ignore
    ('u', "ùúûüũūŭůűų"), // lang-ignore
    ('w', "ŵ"),          // lang-ignore
    ('y', "ýÿŷ"),        // lang-ignore
    ('z', "źżž"),        // lang-ignore
]; // fixed: the lowercase letters of Latin-1 and Latin Extended-A, and the Romanian comma letters

/// The marks that join the letter before them (`e` and an acute accent).
const MARKS: std::ops::RangeInclusive<char> = '\u{300}'..='\u{36f}'; // fixed: the Unicode block
/// The tilde that makes an n the Spanish letter after n.
const TILDE: char = '\u{303}'; // fixed: the Unicode combining tilde

/// The first letter of a lowercase `text` for sorting, its plain letter and whether it is the
/// Spanish one that follows n, and what comes after it with its marks.
fn letter(text: &str) -> Option<((char, bool), &str)> {
    let mut rest = text.chars();
    let first = rest.next()?;
    let marks = rest.as_str();
    let after = marks.trim_start_matches(|c| MARKS.contains(&c));
    if first.is_ascii() {
        return Some(((first, first == 'n' && marks.starts_with(TILDE)), after));
    }
    if first == '\u{f1}' {
        return Some((('n', true), after));
    }
    let plain = ACCENTED.iter().find(|(_, all)| all.contains(first));
    Some(((plain.map_or(first, |(p, _)| *p), false), after))
}

/// Compares two lowercase names as a person reads them: a run of digits by its number (`step 2`
/// before `step 10`), the rest by its plain letters; of two names with the same letters, the one
/// with the first accent comes after.
pub(super) fn natural(a: &str, b: &str) -> Ordering {
    let (mut left, mut right, mut accent) = (a, b, Ordering::Equal);
    loop {
        let (Some((x, rest_x)), Some((y, rest_y))) = (letter(left), letter(right)) else {
            let ends = (!left.is_empty()).cmp(&!right.is_empty());
            return ends.then(accent);
        };
        if x.0.is_ascii_digit() && y.0.is_ascii_digit() {
            let ((few, rest_x), (many, rest_y)) = (number(left), number(right));
            let by = (few.len().cmp(&many.len())).then_with(|| few.cmp(many));
            if by.is_ne() {
                return by;
            }
            (left, right) = (rest_x, rest_y);
        } else if x == y {
            let of = |text: &str, rest: &str| text.len() - rest.len();
            let (wide_x, wide_y) = (of(left, rest_x), of(right, rest_y));
            accent = accent.then_with(|| left[..wide_x].cmp(&right[..wide_y]));
            (left, right) = (rest_x, rest_y);
        } else {
            return x.cmp(&y);
        }
    }
}

/// The digits `text` starts with, without the zeros before them, and what follows.
fn number(text: &str) -> (&str, &str) {
    let end = text.find(|c: char| !c.is_ascii_digit());
    let (digits, rest) = text.split_at(end.unwrap_or(text.len()));
    (digits.trim_start_matches('0'), rest)
}

/// The node of one entity, at the root until the walk places it.
fn node(
    (entity, e): (usize, &EntityRow),
    has_children: bool,
    kinds: &Kinds,
    problems: &BTreeMap<&str, Severity>,
) -> Node {
    let (kind, icon) = kind_and_icon(e, has_children, kinds);
    let name = e.name.clone().unwrap_or_else(|| e.id.clone());
    let own = problems.get(e.id.as_str()).copied();
    Node {
        parent: None,
        depth: 0,
        descendants: 0,
        kind,
        key: key_of(&e.id),
        own,
        problem: own,
        entity,
        name: lower(&name),
        id: e
            .name
            .as_ref()
            .map(|_| lower(&e.id).map_or(Lower::Same, Lower::Other)),
        row: Row {
            id: e.id.clone(),
            name,
            depth: 0,
            has_children,
            expanded: true,
            icon,
            tint: tint_of(e, icon),
        },
    }
}

/// The result of a filter: the query and the nodes whose name or id holds it.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    /// The query, trimmed and lowercase.
    query: String,
    /// The matching nodes, in tree order.
    matches: Vec<usize>,
    /// How many nodes were tested to find them.
    pub tested: usize,
}

impl TreeIndex {
    /// The index of `entities` (file order), each entity's own worst problem in `problems` by
    /// id. An entity whose parent is missing is a root; an entity on a parent cycle is not
    /// reached from a root and is left out; of two entities with one id the first is the parent
    /// of that id's children.
    #[must_use]
    pub fn build(entities: &[EntityRow], problems: &BTreeMap<&str, Severity>) -> Self {
        let n = entities.len();
        let mut by_id: HashMap<&str, usize, BuildHasherDefault<Fnv>> =
            HashMap::with_capacity_and_hasher(n, BuildHasherDefault::default());
        for (i, e) in entities.iter().enumerate() {
            by_id.entry(e.id.as_str()).or_insert(i);
        }
        // The children of every entity, in file order, as one flat list with offsets.
        let parent_of: Vec<Option<usize>> = entities
            .iter()
            .map(|e| e.parent.as_deref().and_then(|p| by_id.get(p).copied()))
            .collect();
        let mut start = vec![0usize; n + 1];
        for p in parent_of.iter().flatten() {
            start[p + 1] += 1;
        }
        for i in 0..n {
            start[i + 1] += start[i];
        }
        let mut fill = start.clone();
        let mut kids = vec![0usize; start[n]];
        for (i, p) in parent_of.iter().enumerate() {
            if let Some(p) = p {
                kids[fill[*p]] = i;
                fill[*p] += 1;
            }
        }
        // Every node made in file order (the entities are read in the order they lie in
        // memory), then put in tree order by a walk over numbers only.
        let table = Kinds::new();
        let mut made: Vec<Option<Node>> = entities
            .iter()
            .enumerate()
            .map(|(i, e)| Some(node((i, e), start[i] < start[i + 1], &table, problems)))
            .collect();
        let mut nodes: Vec<Node> = Vec::with_capacity(n);
        let roots = (0..n).rev().filter(|i| parent_of[*i].is_none());
        // (entity, depth, parent node)
        let mut stack: Vec<(usize, usize, Option<usize>)> = roots.map(|i| (i, 0, None)).collect();
        while let Some((i, depth, parent)) = stack.pop() {
            let Some(mut node) = made[i].take() else {
                continue;
            };
            node.parent = parent;
            node.depth = depth;
            node.row.depth = depth;
            let at = nodes.len();
            nodes.push(node);
            let children = &kids[start[i]..start[i + 1]];
            stack.extend(children.iter().rev().map(|k| (*k, depth + 1, Some(at))));
        }
        // One pass back: counts and the worst problem roll up to every parent.
        for i in (0..nodes.len()).rev() {
            if let Some(p) = nodes[i].parent {
                let (count, problem) = (nodes[i].descendants + 1, nodes[i].problem);
                nodes[p].descendants += count;
                nodes[p].problem = nodes[p].problem.max(problem);
            }
        }
        let steps = nodes.iter().map(|n| (n.key, n.descendants)).collect();
        Self { nodes, steps }
    }

    /// The nodes in tree order.
    #[must_use]
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// The node of an entity.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<usize> {
        let key = key_of(id);
        let mut steps = self.steps.iter().enumerate();
        steps
            .find(|(at, (k, _))| *k == key && self.nodes[*at].row.id == id)
            .map(|(at, _)| at)
    }

    /// The node after the subtree of `at`, if it is a sibling of `at`.
    #[must_use]
    pub fn next_sibling(&self, at: usize) -> Option<usize> {
        let node = self.nodes.get(at)?;
        let next = at + 1 + node.descendants;
        (self.nodes.get(next)?.parent == node.parent).then_some(next)
    }

    /// The first child of `at`, if it has one.
    #[must_use]
    pub fn first_child(&self, at: usize) -> Option<usize> {
        let node = self.nodes.get(at)?;
        (node.descendants > 0).then_some(at + 1)
    }

    /// The order of the nodes with siblings sorted by `sort` (those that tie in scene order);
    /// none for the scene's own order, which is the index's.
    fn order(&self, sort: Sort) -> Option<Order> {
        let compare = |a: &usize, b: &usize| {
            let (a, b) = (&self.nodes[*a], &self.nodes[*b]);
            match sort {
                Sort::Scene => Ordering::Equal,
                Sort::Name => natural(a.name(), b.name()),
                Sort::Kind => a.kind.cmp(&b.kind),
            }
        };
        if sort == Sort::Scene {
            return None;
        }
        let mut at = Vec::with_capacity(self.nodes.len());
        let (mut stack, mut siblings) = (Vec::new(), Vec::new());
        let mut first = (!self.nodes.is_empty()).then_some(0);
        loop {
            siblings.extend(std::iter::successors(first, |i| self.next_sibling(*i)));
            siblings.sort_by(compare);
            stack.extend(siblings.drain(..).rev());
            let Some(next) = stack.pop() else { break };
            at.push(next);
            first = self.first_child(next);
        }
        let steps = at.iter().map(|i| self.steps[*i]).collect();
        Some(Order { at, steps })
    }

    /// The visible nodes in tree order, the subtree of an entity in `collapsed` skipped.
    #[must_use]
    pub fn visible(&self, collapsed: &BTreeSet<String>) -> Vec<usize> {
        self.visible_in(None, collapsed)
    }

    /// [`TreeIndex::visible`] in a sorted order.
    fn visible_in(&self, order: Option<&Order>, collapsed: &BTreeSet<String>) -> Vec<usize> {
        let steps = order.map_or(&self.steps, |o| &o.steps);
        let mut out = Vec::with_capacity(self.nodes.len());
        let mask = FoldMask::new(collapsed);
        let mut at = 0;
        while let Some((key, descendants)) = steps.get(at) {
            let node = order.map_or(at, |o| o.at[at]);
            out.push(node);
            // Only a node with children is looked up: a fold hides nothing else.
            let folded = *descendants > 0
                && mask.may_hold(*key)
                && collapsed.contains(&self.nodes[node].row.id);
            at += if folded { 1 + descendants } else { 1 };
        }
        out
    }

    /// The visible rows, as [`rows`](super::rows) gives them.
    #[must_use]
    pub fn rows(&self, collapsed: &BTreeSet<String>) -> Vec<Row> {
        self.visible(collapsed)
            .into_iter()
            .map(|at| self.row(at, !collapsed.contains(&self.nodes[at].row.id)))
            .collect()
    }

    /// The row of node `at`, showing its children or not.
    fn row(&self, at: usize, open: bool) -> Row {
        let mut row = self.nodes[at].row.clone();
        row.expanded = open;
        row
    }

    /// The nodes whose name or id holds `query` (case does not matter). When `previous` was
    /// a filter of this index whose query the new one holds (a letter typed), only its matches
    /// are tested: a node that holds the new query holds the old one.
    #[must_use]
    pub fn filter(&self, query: &str, previous: Option<&Filter>) -> Filter {
        let query = query.trim().to_lowercase();
        let narrowed = previous.filter(|p| !p.query.is_empty() && query.contains(&p.query));
        let (matches, tested) = match narrowed {
            Some(p) => (
                p.matches
                    .iter()
                    .copied()
                    .filter(|at| self.nodes[*at].holds(&query))
                    .collect(),
                p.matches.len(),
            ),
            None => (
                (0..self.nodes.len())
                    .filter(|at| self.nodes[*at].holds(&query))
                    .collect(),
                self.nodes.len(),
            ),
        };
        Filter {
            query,
            matches,
            tested,
        }
    }

    /// The rows a filter keeps, as [`filtered`](super::filtered) gives them: the matches and
    /// every parent above them, unfolded, in tree order. The parents are marked by walking up
    /// from each match, stopping at one already marked.
    #[must_use]
    pub fn filter_rows(&self, filter: &Filter) -> Vec<Row> {
        self.kept(None, filter)
            .into_iter()
            .map(|at| self.row(at, true))
            .collect()
    }

    /// The nodes a filter keeps, in tree order (that of `order` when there is one).
    fn kept(&self, order: Option<&Order>, filter: &Filter) -> Vec<usize> {
        if filter.query.is_empty() {
            return order.map_or_else(|| (0..self.nodes.len()).collect(), |o| o.at.clone());
        }
        let mut keep = vec![false; self.nodes.len()];
        for m in &filter.matches {
            let mut at = Some(*m);
            while let Some(i) = at.filter(|i| !keep[*i]) {
                keep[i] = true;
                at = self.nodes[i].parent;
            }
        }
        if let Some(o) = order {
            return o.at.iter().copied().filter(|i| keep[*i]).collect();
        }
        keep.iter()
            .enumerate()
            .filter_map(|(i, k)| k.then_some(i))
            .collect()
    }
}

/// The rows the panel shows: nodes of one index, each with whether it shows its children. A
/// fold or a keystroke makes a list of node numbers, not of rows; a row is made when it is
/// declared.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    index: Arc<TreeIndex>,
    /// The folded entities when the list was made (none while filtering: every row unfolded).
    collapsed: BTreeSet<String>,
    at: Vec<usize>,
    /// What a filter found, when the rows are a filter's.
    found: Option<Found>,
}

/// What a filter found: the rows shown are the matches and what is above them.
#[derive(Clone, Debug, Default)]
struct Found {
    /// Per node, whether it matches.
    matches: Vec<bool>,
    /// Per node, whether a match is below it.
    above: Vec<bool>,
    /// How many match.
    count: usize,
}

impl Shown {
    /// How many rows are shown.
    #[must_use]
    pub fn len(&self) -> usize {
        self.at.len()
    }

    /// Whether no row is shown.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    /// The row at `i`.
    #[must_use]
    pub fn get(&self, i: usize) -> Option<Row> {
        let (row, open) = self.at.get(i).map(|at| self.entry(*at))?;
        let mut row = row.clone();
        row.expanded = open;
        // While filtering a row opens on the matches below it, not on every child.
        if let (Some(found), Some(at)) = (&self.found, self.at.get(i)) {
            row.has_children = found.above[*at];
        }
        Some(row)
    }

    /// Whether the row at `i` is there only for a match below it.
    #[must_use]
    pub fn only_above(&self, i: usize) -> bool {
        let of = self.found.as_ref().zip(self.at.get(i));
        of.is_some_and(|(found, at)| !found.matches[*at])
    }

    /// How many entities the filter found; none with no filter.
    #[must_use]
    pub fn found(&self) -> Option<usize> {
        self.found.as_ref().map(|f| f.count)
    }

    /// The unfolded row of node `at` and whether it shows its children.
    fn entry(&self, at: usize) -> (&Row, bool) {
        let row = &self.index.nodes[at].row;
        (row, !self.collapsed.contains(&row.id))
    }

    /// The id of the row at `i`.
    #[must_use]
    pub fn id(&self, i: usize) -> Option<&str> {
        let at = self.at.get(i)?;
        Some(self.index.nodes[*at].row.id.as_str())
    }

    /// The place of the row at `i` in its index.
    #[must_use]
    pub fn node(&self, i: usize) -> Option<usize> {
        self.at.get(i).copied()
    }

    /// The index the rows are of.
    #[must_use]
    pub fn index(&self) -> &TreeIndex {
        &self.index
    }

    /// The rows in order, each its unfolded row and whether it shows its children.
    pub fn iter(&self) -> impl Iterator<Item = (&Row, bool)> {
        self.at.iter().map(|at| self.entry(*at))
    }

    /// The ids in order.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.at
            .iter()
            .map(|at| self.index.nodes[*at].row.id.as_str())
    }

    /// Where the row of `id` is.
    #[must_use]
    pub fn position(&self, id: &str) -> Option<usize> {
        self.ids().position(|r| r == id)
    }

    /// Every row, made.
    #[must_use]
    pub fn to_vec(&self) -> Vec<Row> {
        (0..self.len()).filter_map(|i| self.get(i)).collect()
    }
}

/// The index the panel keeps: rebuilt when the scene revision, its text or the problems change,
/// and the last filter, which a longer query narrows.
#[derive(Debug, Default)]
pub struct IndexCache {
    key: Option<(u64, Hash, usize, u64)>,
    index: Arc<TreeIndex>,
    filter: Option<Filter>,
    /// The order of siblings the rows are read in.
    sort: Sort,
    /// The nodes in that order, made once per index; none yet, or for the scene's own order.
    order: Option<Order>,
    /// How many times the index was built (tests read it).
    pub builds: u64,
}

impl IndexCache {
    /// The index of `entities` at `revision` (and `text`, the content hash, so another scene
    /// at the same revision is not taken for it), built again only when they or the problems
    /// changed.
    pub fn index(
        &mut self,
        entities: &[EntityRow],
        revision: u64,
        text: Hash,
        problems: &BTreeMap<&str, Severity>,
    ) -> &TreeIndex {
        let stamp = problems
            .iter()
            .fold(0u64, |h, (id, s)| fold_hash(h, id.as_bytes(), *s as u8));
        let key = (revision, text, problems.len(), stamp);
        if self.key != Some(key) {
            self.index = Arc::new(TreeIndex::build(entities, problems));
            self.key = Some(key);
            self.filter = None;
            self.order = None;
            self.builds += 1;
        }
        &self.index
    }

    /// The index as it was last built.
    #[must_use]
    pub fn current(&self) -> &TreeIndex {
        &self.index
    }

    /// Reads the rows in this order of siblings from now on; the index stays.
    pub fn sort(&mut self, sort: Sort) {
        if self.sort != sort {
            self.sort = sort;
            self.order = None;
        }
    }

    /// The rows shown: the visible rows, or those the filter `query` keeps.
    pub fn rows(&mut self, collapsed: &BTreeSet<String>, query: &str) -> Shown {
        if self.order.is_none() {
            self.order = self.index.order(self.sort);
        }
        let order = self.order.as_ref();
        let (at, collapsed) = if query.trim().is_empty() {
            self.filter = None;
            (self.index.visible_in(order, collapsed), collapsed.clone())
        } else {
            let filter = self.index.filter(query, self.filter.as_ref());
            let kept = self.index.kept(order, &filter);
            self.filter = Some(filter);
            (kept, BTreeSet::new())
        };
        Shown {
            index: Arc::clone(&self.index),
            collapsed,
            at,
            found: None,
        }
    }

    /// The nodes whose name or id holds `word`; a longer word than the last narrows what that
    /// one found.
    pub fn word(&mut self, word: &str) -> Vec<usize> {
        let filter = self.index.filter(word, self.filter.as_ref());
        let matches = filter.matches.clone();
        self.filter = Some(filter);
        matches
    }

    /// The rows of the nodes `matches`: they and every row above them, in order, the rows under
    /// one of `folded` left out.
    pub fn found(&mut self, folded: &BTreeSet<String>, matches: &[usize]) -> Shown {
        if self.order.is_none() {
            self.order = self.index.order(self.sort);
        }
        let nodes = &self.index.nodes;
        let mut found = Found {
            matches: vec![false; nodes.len()],
            above: vec![false; nodes.len()],
            count: matches.len(),
        };
        for m in matches {
            found.matches[*m] = true;
            let mut up = nodes[*m].parent;
            while let Some(at) = up.filter(|at| !found.above[*at]) {
                found.above[at] = true;
                up = nodes[at].parent;
            }
        }
        let mut at = self.index.visible_in(self.order.as_ref(), folded);
        at.retain(|i| found.matches[*i] || found.above[*i]);
        Shown {
            index: Arc::clone(&self.index),
            collapsed: folded.clone(),
            at,
            found: Some(found),
        }
    }

    /// The last filter, if one is kept.
    #[must_use]
    pub fn last_filter(&self) -> Option<&Filter> {
        self.filter.as_ref()
    }
}

/// The worst level of the errors and warnings that name each entity.
#[must_use]
pub fn problems(diagnostics: &[Diagnostic]) -> BTreeMap<&str, Severity> {
    let mut out: BTreeMap<&str, Severity> = BTreeMap::new();
    for d in diagnostics.iter().filter(|d| d.is_issue()) {
        if let Some(id) = d.entity.as_deref() {
            let worst = out.entry(id).or_insert(d.level);
            *worst = (*worst).max(d.level);
        }
    }
    out
}

/// What tells one set of errors and warnings about entities from another: a line that comes or
/// goes changes it.
#[must_use]
pub fn stamp(diagnostics: &[Diagnostic]) -> u64 {
    let named = diagnostics
        .iter()
        .filter(|d| d.is_issue() && d.entity.is_some());
    named.fold(FNV_START, |h, d| fnv(h, &d.id.to_le_bytes()))
}

/// One step of a small FNV-1a hash over an id and a level: tells one set of problems from
/// another.
fn fold_hash(h: u64, bytes: &[u8], level: u8) -> u64 {
    fnv(fnv(h, bytes), &[level])
}

/// The 64-bit FNV-1a offset basis.
const FNV_START: u64 = 0xCBF2_9CE4_8422_2325; // fixed: the 64-bit FNV offset basis
/// The 64-bit FNV prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01B3; // fixed: the 64-bit FNV prime

/// FNV-1a over `bytes`, from `h`.
fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for b in bytes {
        h = (h ^ u64::from(*b)).wrapping_mul(FNV_PRIME);
    }
    h
}

/// The key of an id: its FNV-1a hash.
fn key_of(id: &str) -> u64 {
    fnv(FNV_START, id.as_bytes())
}

/// The hasher of the id map: FNV-1a, a few times faster than the standard one on short ids
/// (scene ids are the project's own text, not input from a network).
#[derive(Default)]
struct Fnv(Option<u64>);

impl std::hash::Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0.unwrap_or(FNV_START)
    }
    fn write(&mut self, bytes: &[u8]) {
        self.0 = Some(fnv(self.finish(), bytes));
    }
}

/// The folded ids as bits of their keys: a node whose bit is clear is not folded, with no text
/// compared.
struct FoldMask([u64; 16]);

impl FoldMask {
    fn new(collapsed: &BTreeSet<String>) -> Self {
        let mut bits = [0u64; 16];
        for id in collapsed {
            let k = key_of(id) as usize & 1023;
            bits[k / 64] |= 1 << (k % 64);
        }
        Self(bits)
    }

    /// Whether the node of `key` may be folded.
    fn may_hold(&self, key: u64) -> bool {
        let k = key as usize & 1023;
        self.0[k / 64] & (1 << (k % 64)) != 0
    }
}
