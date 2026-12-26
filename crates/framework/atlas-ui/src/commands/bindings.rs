//! The binding table: key sequences bound to command ids, in three layers (default, user,
//! project; the last layer wins), with an optional scope and `when` clause. The table is data:
//! a deterministic text form with a version, and a coded refusal of damaged input.
//!
//! Resolution of a pressed sequence: bindings whose scope is the active scope come before global
//! ones; then the higher layer wins; then the later binding of a layer. `unbind` writes a
//! tombstone that hides the same sequence and command of the lower layers.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use atlas_core::{err, Result};

use super::chord::{Chord, Sequence};
use super::when::{Context, When};
use crate::errors::BINDINGS_DAMAGED;

/// The context key that names the active scope (a popup, a text editor).
pub const SCOPE_KEY: &str = "scope"; // fixed: the reserved context key of the active scope

/// The header line of the text form.
const HEADER: &str = "atlas-bindings 1"; // fixed: the version of the text form

/// Where a binding comes from; a later layer wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    /// Shipped with the engine or a package.
    Default,
    /// The person's own.
    User,
    /// Belongs to the open project.
    Project,
}

impl Layer {
    fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::User => "user",
            Self::Project => "project",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        [Self::Default, Self::User, Self::Project]
            .into_iter()
            .find(|l| l.name() == name)
    }
}

/// One row of the table.
#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    /// The layer of the row.
    pub layer: Layer,
    /// The keys.
    pub sequence: Sequence,
    /// The command id.
    pub command: String,
    /// The scope that must be active, or none for a global binding.
    pub scope: Option<String>,
    /// The condition, if any.
    pub when: Option<When>,
    /// A tombstone: hides this sequence and command in the lower layers.
    pub remove: bool,
}

/// What a pressed sequence means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution<'a> {
    /// Run this command.
    Run(&'a str),
    /// The sequence starts a longer one: wait for the next chord.
    Prefix,
    /// Nothing is bound.
    None,
}

/// Why two bindings collide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictKind {
    /// The same sequence.
    SameChord,
    /// One sequence is the start of the other.
    Prefix,
}

/// Two bindings of one layer and scope that can apply at the same time.
#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    /// The earlier binding.
    pub first: Binding,
    /// The later binding.
    pub second: Binding,
    /// How they collide.
    pub kind: ConflictKind,
}

/// The shortcuts of one surface or one Studio.
#[derive(Clone, Debug, Default)]
pub struct BindingTable {
    entries: Vec<Binding>,
    /// Row numbers by the first chord of the sequence.
    index: BTreeMap<Chord, Vec<usize>>,
}

impl BindingTable {
    /// An empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many rows (tombstones included).
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there are no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The rows in insertion order.
    #[must_use]
    pub fn entries(&self) -> &[Binding] {
        &self.entries
    }

    fn push(&mut self, binding: Binding) {
        let first = binding.sequence.chords()[0];
        self.index
            .entry(first)
            .or_default()
            .push(self.entries.len());
        self.entries.push(binding);
    }

    fn reindex(&mut self) {
        self.index.clear();
        for (i, e) in self.entries.iter().enumerate() {
            self.index
                .entry(e.sequence.chords()[0])
                .or_default()
                .push(i);
        }
    }

    /// Adds a binding.
    pub fn bind(
        &mut self,
        layer: Layer,
        sequence: Sequence,
        command: &str,
        scope: Option<&str>,
        when: Option<When>,
    ) {
        self.push(Binding {
            layer,
            sequence,
            command: command.to_owned(),
            scope: scope.map(str::to_owned),
            when,
            remove: false,
        });
    }

    /// Removes the binding of this layer and hides the ones of the lower layers.
    pub fn unbind(&mut self, layer: Layer, sequence: &Sequence, command: &str) {
        self.entries.retain(|e| {
            !(e.layer == layer && !e.remove && e.sequence == *sequence && e.command == command)
        });
        self.reindex();
        self.tombstone(layer, sequence, command);
    }

    fn tombstone(&mut self, layer: Layer, sequence: &Sequence, command: &str) {
        let exists = self.entries.iter().any(|e| {
            e.remove && e.layer == layer && e.sequence == *sequence && e.command == command
        });
        if !exists {
            self.push(Binding {
                layer,
                sequence: sequence.clone(),
                command: command.to_owned(),
                scope: None,
                when: None,
                remove: true,
            });
        }
    }

    /// Gives a command one new sequence in this layer: its bindings of the layer are replaced and
    /// the ones of the lower layers are hidden.
    pub fn rebind(&mut self, layer: Layer, command: &str, sequence: Sequence) {
        let lower: Vec<Sequence> = self
            .entries
            .iter()
            .filter(|e| e.layer < layer && !e.remove && e.command == command)
            .map(|e| e.sequence.clone())
            .collect();
        self.entries
            .retain(|e| !(e.layer == layer && !e.remove && e.command == command));
        self.reindex();
        for s in lower {
            self.tombstone(layer, &s, command);
        }
        self.bind(layer, sequence, command, None, None);
    }

    fn applies(e: &Binding, ctx: &Context) -> bool {
        e.scope
            .as_deref()
            .is_none_or(|s| ctx.str(SCOPE_KEY) == Some(s))
            && e.when.as_ref().is_none_or(|w| w.eval(ctx))
    }

    fn hidden(&self, i: usize) -> bool {
        let e = &self.entries[i];
        self.index
            .get(&e.sequence.chords()[0])
            .into_iter()
            .flatten()
            .any(|&j| {
                let r = &self.entries[j];
                r.remove
                    && r.sequence == e.sequence
                    && r.command == e.command
                    && (r.layer, j) > (e.layer, i)
            })
    }

    /// The best row for a pressed sequence: `(scoped, layer, row)` is its rank.
    fn best(&self, chords: &[Chord], ctx: &Context) -> (Option<usize>, bool) {
        let mut best: Option<((bool, Layer, usize), usize)> = None;
        let mut prefix = false;
        let Some(ids) = chords.first().and_then(|c| self.index.get(c)) else {
            return (None, false);
        };
        for &i in ids {
            let e = &self.entries[i];
            if e.remove || !Self::applies(e, ctx) || self.hidden(i) {
                continue;
            }
            let s = e.sequence.chords();
            if s == chords {
                let rank = (e.scope.is_some(), e.layer, i);
                if best.is_none_or(|(r, _)| rank > r) {
                    best = Some((rank, i));
                }
            } else if s.len() > chords.len() && s[..chords.len()] == *chords {
                prefix = true;
            }
        }
        (best.map(|(_, i)| i), prefix)
    }

    /// What the chords pressed so far mean in this context.
    #[must_use]
    pub fn resolve(&self, chords: &[Chord], ctx: &Context) -> Resolution<'_> {
        match self.best(chords, ctx) {
            (Some(i), _) => Resolution::Run(&self.entries[i].command),
            (None, true) => Resolution::Prefix,
            (None, false) => Resolution::None,
        }
    }

    /// The sequence that runs a command now (what a menu shows beside the item).
    #[must_use]
    pub fn chord_for(&self, command: &str, ctx: &Context) -> Option<Sequence> {
        let mut best: Option<((bool, Layer, usize), &Sequence)> = None;
        for (i, e) in self.entries.iter().enumerate() {
            if e.remove || e.command != command {
                continue;
            }
            let runs = matches!(self.resolve(e.sequence.chords(), ctx), Resolution::Run(c) if c == command);
            let rank = (e.scope.is_some(), e.layer, i);
            if runs && best.is_none_or(|(r, _)| rank > r) {
                best = Some((rank, &e.sequence));
            }
        }
        best.map(|(_, s)| s.clone())
    }

    /// The pairs of rows of one layer and scope whose sequences collide and whose conditions can
    /// both hold. Conditions with `||` or other forms are assumed to overlap.
    #[must_use]
    pub fn conflicts(&self) -> Vec<Conflict> {
        let mut pairs: Vec<(usize, usize, ConflictKind)> = Vec::new();
        for ids in self.index.values() {
            for (n, &i) in ids.iter().enumerate() {
                for &j in &ids[n + 1..] {
                    let (a, b) = (&self.entries[i], &self.entries[j]);
                    if a.remove
                        || b.remove
                        || a.layer != b.layer
                        || a.scope != b.scope
                        || a.command == b.command
                        || !may_overlap(a.when.as_ref(), b.when.as_ref())
                    {
                        continue;
                    }
                    let (sa, sb) = (a.sequence.chords(), b.sequence.chords());
                    let kind = if sa == sb {
                        ConflictKind::SameChord
                    } else if sa.starts_with(sb) || sb.starts_with(sa) {
                        ConflictKind::Prefix
                    } else {
                        continue;
                    };
                    pairs.push((i, j, kind));
                }
            }
        }
        pairs.sort_by_key(|(i, j, _)| (*i, *j));
        pairs
            .into_iter()
            .map(|(i, j, kind)| Conflict {
                first: self.entries[i].clone(),
                second: self.entries[j].clone(),
                kind,
            })
            .collect()
    }

    /// The text form: a header, then one row per line in insertion order.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = format!("{HEADER}\n");
        for e in &self.entries {
            let op = if e.remove { "unbind" } else { "bind" };
            let _ = write!(
                out,
                "{} {op} {} => {}",
                e.layer.name(),
                e.sequence,
                e.command
            );
            if let Some(s) = &e.scope {
                let _ = write!(out, " scope {s}");
            }
            if let Some(w) = &e.when {
                let _ = write!(out, " when {w}");
            }
            out.push('\n');
        }
        out
    }

    /// Reads the text form. Blank lines and lines starting with `#` are skipped.
    ///
    /// # Errors
    /// `ATL-UI-0015` with the line of the first fault; nothing is returned.
    pub fn from_text(text: &str) -> Result<Self> {
        let mut lines = text.lines().enumerate().map(|(n, l)| (n + 1, l.trim()));
        let mut rows = lines
            .by_ref()
            .filter(|(_, l)| !l.is_empty() && !l.starts_with('#'));
        match rows.next() {
            Some((_, HEADER)) => {}
            Some((n, _)) => return Err(damaged(n, "not a shortcut table of this version")),
            None => return Err(damaged(1, "the header is missing")),
        }
        let mut table = Self::new();
        for (n, line) in rows {
            table.push(parse_row(line).map_err(|r| damaged(n, r))?);
        }
        Ok(table)
    }
}

fn damaged(line: usize, reason: &str) -> atlas_core::AtlasError {
    err!(BINDINGS_DAMAGED, line = line, reason = reason)
}

fn parse_row(line: &str) -> std::result::Result<Binding, &'static str> {
    let (left, right) = line.split_once(" => ").ok_or("`=>` is missing")?;
    let (layer, rest) = left
        .split_once(' ')
        .ok_or("a layer and an operation are expected")?;
    let layer = Layer::from_name(layer).ok_or("unknown layer")?;
    let (op, keys) = rest.split_once(' ').ok_or("keys are missing")?;
    let remove = match op {
        "bind" => false,
        "unbind" => true,
        _ => return Err("the operation is `bind` or `unbind`"),
    };
    let sequence = Sequence::parse(keys).map_err(|_| "the keys are not a chord sequence")?;
    let right = right.trim();
    let (command, mut rest) = right.split_once(' ').unwrap_or((right, ""));
    if command.is_empty() {
        return Err("the command is missing");
    }
    let mut scope = None;
    if let Some(after) = rest.strip_prefix("scope ") {
        let (name, tail) = after.split_once(' ').unwrap_or((after, ""));
        scope = Some(name.to_owned());
        rest = tail;
    }
    let mut when = None;
    if let Some(expr) = rest.strip_prefix("when ") {
        when = Some(When::parse(expr).map_err(|_| "the `when` expression is not valid")?);
    } else if !rest.is_empty() {
        return Err("unexpected text after the command");
    }
    Ok(Binding {
        layer,
        sequence,
        command: command.to_owned(),
        scope,
        when,
        remove,
    })
}

/// The conjuncts of a condition made only of `&&` over keys, comparisons and negated keys.
fn conjuncts<'a>(w: &'a When, out: &mut Vec<&'a When>) -> bool {
    match w {
        When::And(a, b) => conjuncts(a, out) && conjuncts(b, out),
        When::Key(_) | When::Eq(..) | When::Ne(..) => {
            out.push(w);
            true
        }
        When::Not(inner) if matches!(**inner, When::Key(_)) => {
            out.push(w);
            true
        }
        _ => false,
    }
}

fn contradict(a: &When, b: &When) -> bool {
    match (a, b) {
        (When::Key(k), When::Not(n)) | (When::Not(n), When::Key(k)) => {
            matches!(&**n, When::Key(k2) if k2 == k)
        }
        (When::Eq(k, l), When::Eq(k2, l2)) => k == k2 && l != l2,
        (When::Eq(k, l), When::Ne(k2, l2)) | (When::Ne(k2, l2), When::Eq(k, l)) => {
            k == k2 && l == l2
        }
        _ => false,
    }
}

/// Whether both conditions can hold at once (conservative: unknown forms overlap).
fn may_overlap(a: Option<&When>, b: Option<&When>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return true;
    };
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    if !conjuncts(a, &mut xs) || !conjuncts(b, &mut ys) {
        return true;
    }
    !xs.iter().any(|x| ys.iter().any(|y| contradict(x, y)))
}
