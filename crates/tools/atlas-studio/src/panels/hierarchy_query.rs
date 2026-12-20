//! The query of the hierarchy's filter (HO-5, hierarchy-organisation 5.1): a text of terms
//! separated by spaces, every one of which an entity must match. A term is a word (its name or
//! id holds it, in any case) or a key and a value: `t:` a kind or a comma list of them, `c:` the
//! start of a component's name, `tag:` a component with no fields, `is:` a state, `in:` the name
//! of an entity above it. A minus before a term turns it round, quotes hold spaces, and a key
//! that is not known filters nothing. Reading a text never fails, and the text of a query reads
//! back as the same terms.

use std::fmt;
use std::ops::Range;

use atlas_core::Severity;
use atlas_project::EntityRow;
use atlas_reflect::Value;
use atlas_scene::Kind;

use super::index::TreeIndex;

#[cfg(test)]
#[path = "hierarchy_query_tests.rs"]
mod tests;

/// What a term with a value asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// The kind of the entity.
    Type,
    /// A component of it.
    Component,
    /// A component of it with no fields.
    Tag,
    /// A state it is in.
    State,
    /// An entity above it.
    In,
}

impl Key {
    /// Every key.
    pub const ALL: [Self; 5] = [
        Self::Type,
        Self::Component,
        Self::Tag,
        Self::State,
        Self::In,
    ]; // fixed: the terms of the design

    /// Its word before the colon.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Type => "t",
            Self::Component => "c",
            Self::Tag => "tag",
            Self::State => "is",
            Self::In => "in",
        }
    }
}

/// A state `is:` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Hidden in the viewport by the person.
    Hidden,
    /// Locked by the person.
    Locked,
    /// An error or a warning names it.
    Problem,
    /// The root of a prefab instance.
    Prefab,
    /// Selected.
    Selected,
}

impl State {
    /// Every state.
    pub const ALL: [Self; 5] = [
        Self::Hidden,
        Self::Locked,
        Self::Problem,
        Self::Prefab,
        Self::Selected,
    ]; // fixed: the states of the design

    /// Its word after `is:`.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Hidden => "hidden",
            Self::Locked => "locked",
            Self::Problem => "problem",
            Self::Prefab => "prefab",
            Self::Selected => "selected",
        }
    }
}

/// What a term asks of an entity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Test {
    /// Its name or id holds this text.
    Word(String),
    /// A key of the design and its value.
    Keyed(Key, String),
    /// A key that is not one of them, and its value.
    Unknown(String, String),
}

/// One term of a query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Term {
    /// Keeps what does not match.
    pub not: bool,
    /// What it asks.
    pub test: Test,
}

/// A [`Test`] ready to run over many entities, its texts in lowercase.
enum Check {
    Word(String),
    Kinds(Vec<Kind>),
    Component(String),
    Tag(String),
    State(State),
    In(String),
}

impl Term {
    /// The kinds `value` names: each part of a comma list the kind of that name, else (while it
    /// is typed) those that start with it.
    #[must_use]
    pub fn kinds(value: &str) -> Vec<Kind> {
        let mut kinds = Vec::new();
        for part in value.to_lowercase().split(',').filter(|p| !p.is_empty()) {
            if let Some(kind) = Kind::from_name(part) {
                kinds.push(kind);
            } else {
                let starts = |k: &Kind| k.name().starts_with(part);
                kinds.extend(Kind::ALL.into_iter().filter(starts));
            }
        }
        kinds
    }

    /// The state `value` names.
    #[must_use]
    pub fn state(value: &str) -> Option<State> {
        let mut all = State::ALL.into_iter();
        all.find(|s| s.word().eq_ignore_ascii_case(value))
    }

    fn check(&self) -> Option<Check> {
        Some(match &self.test {
            Test::Word(word) => Check::Word(word.to_lowercase()),
            Test::Keyed(_, value) if value.is_empty() => return None,
            Test::Keyed(key, value) => match key {
                Key::Type => {
                    let kinds = Self::kinds(value);
                    if kinds.is_empty() {
                        return None;
                    }
                    Check::Kinds(kinds)
                }
                Key::Component => Check::Component(value.to_lowercase()),
                Key::Tag => Check::Tag(value.to_lowercase()),
                Key::State => Check::State(Self::state(value)?),
                Key::In => Check::In(value.to_lowercase()),
            },
            Test::Unknown(..) => return None,
        })
    }

    /// Whether it asks for a state, which changes with no change of the scene.
    fn is_state(&self) -> bool {
        matches!(self.test, Test::Keyed(Key::State, _))
    }

    /// Whether every entity it matches matches `other` too: the same term, or one that goes on
    /// from it as it is typed.
    fn narrows(&self, other: &Self) -> bool {
        let longer = match (&self.test, &other.test) {
            (Test::Word(new), Test::Word(old)) => new.to_lowercase().contains(&old.to_lowercase()),
            (Test::Keyed(Key::Component, new), Test::Keyed(Key::Component, old)) => {
                new.to_lowercase().starts_with(&old.to_lowercase())
            }
            _ => false,
        };
        self == other || (!self.not && !other.not && longer)
    }

    /// Whether it has a value but means nothing: an unknown key, kind or state. It is skipped.
    #[must_use]
    pub fn is_unknown(&self) -> bool {
        let waits = matches!(&self.test, Test::Keyed(_, value) if value.is_empty());
        !waits && self.check().is_none()
    }
}

/// Whether the lowercase of `name` is `text` (in lowercase), the `whole` of it or its start.
fn lower_is(name: &str, text: &str, whole: bool) -> bool {
    if !name.is_ascii() {
        let name = name.to_lowercase();
        return name.starts_with(text) && (!whole || name.len() == text.len());
    }
    let part = name.get(..text.len());
    part.is_some_and(|p| p.eq_ignore_ascii_case(text)) && (!whole || name.len() == text.len())
}

/// `text` as a value after a colon, in quotes when it has a space.
fn value(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    if text.contains(char::is_whitespace) {
        write!(f, "\"{text}\"")
    } else {
        f.write_str(text)
    }
}

impl fmt::Display for Term {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.not {
            f.write_str("-")?;
        }
        match &self.test {
            // Quotes keep a word that looks like another term a word.
            Test::Word(w) if w.contains(':') || w.starts_with('-') => write!(f, "\"{w}\""),
            Test::Word(w) => value(f, w),
            Test::Keyed(key, v) => {
                write!(f, "{}:", key.word())?;
                value(f, v)
            }
            Test::Unknown(key, v) => {
                write!(f, "{key}:")?;
                value(f, v)
            }
        }
    }
}

/// A piece of a text between spaces.
struct Token {
    /// Its bytes in the text.
    range: Range<usize>,
    /// Its letters without the quotes, each with whether it was in them.
    letters: Vec<(char, bool)>,
    /// A space follows it.
    ended: bool,
}

impl Token {
    fn term(&self) -> Option<Term> {
        let mut letters = self.letters.as_slice();
        let not = letters.len() > 1 && letters[0] == ('-', false);
        if not {
            letters = &letters[1..];
        }
        let of = |part: &[(char, bool)]| part.iter().map(|(c, _)| *c).collect::<String>();
        let colon = letters.iter().position(|l| *l == (':', false));
        let key = colon.filter(|at| *at > 0 && letters[..*at].iter().all(|(_, q)| !q));
        let word = || Test::Word(of(letters));
        let test = match key {
            None if letters.is_empty() => return None,
            None => word(),
            Some(at) => {
                let (key, value) = (of(&letters[..at]), of(&letters[at + 1..]));
                let mut known = Key::ALL.into_iter();
                match known.find(|k| k.word().eq_ignore_ascii_case(&key)) {
                    Some(known) => Test::Keyed(known, value),
                    // A name may end in a colon.
                    None if value.is_empty() => word(),
                    None => Test::Unknown(key, value),
                }
            }
        };
        Some(Term { not, test })
    }
}

fn tokens(text: &str) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    let (mut quoted, mut open) = (false, false);
    for (at, c) in text.char_indices() {
        if c.is_whitespace() && !quoted {
            if let Some(last) = out.last_mut().filter(|_| open) {
                last.ended = true;
            }
            open = false;
            continue;
        }
        if !open {
            out.push(Token {
                range: at..at,
                letters: Vec::new(),
                ended: false,
            });
            open = true;
        }
        if let Some(last) = out.last_mut() {
            last.range.end = at + c.len_utf8();
            if c == '"' {
                quoted = !quoted;
            } else {
                last.letters.push((c, quoted));
            }
        }
    }
    out
}

/// What the person asks the hierarchy to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    /// Every one must match.
    pub terms: Vec<Term>,
}

impl fmt::Display for Query {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, term) in self.terms.iter().enumerate() {
            if i > 0 {
                f.write_str(" ")?;
            }
            write!(f, "{term}")?;
        }
        Ok(())
    }
}

impl Query {
    /// The query of `text`.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        Self {
            terms: tokens(text).iter().filter_map(Token::term).collect(),
        }
    }

    /// The finished terms with a key of `text` (a space follows them) and the text without them.
    #[must_use]
    pub fn take_finished(text: &str) -> (Vec<Term>, String) {
        let (mut terms, mut rest, mut from) = (Vec::new(), String::new(), 0);
        for token in tokens(text).into_iter().filter(|t| t.ended) {
            let Some(term) = token.term() else { continue };
            let finished = match &term.test {
                Test::Word(_) => false,
                Test::Keyed(_, value) | Test::Unknown(_, value) => !value.is_empty(),
            };
            if finished {
                terms.push(term);
                rest.push_str(&text[from..token.range.start]);
                // The space after it goes with it.
                let after = text[token.range.end..].chars().next();
                from = token.range.end + after.map_or(0, char::len_utf8);
            }
        }
        rest.push_str(&text[from..]);
        (terms, rest)
    }

    /// The word of a query that is one word alone, which the index finds faster.
    #[must_use]
    pub fn only_word(&self) -> Option<&str> {
        match self.terms.as_slice() {
            [Term {
                not: false,
                test: Test::Word(word),
            }] => Some(word),
            _ => None,
        }
    }

    /// Whether what it finds can change with no change of the scene.
    #[must_use]
    pub fn asks_a_state(&self) -> bool {
        self.terms.iter().any(Term::is_state)
    }

    /// The nodes of `index` (over `entities`) every term matches, in tree order; `is` says
    /// whether an entity is hidden, locked or selected. With `among`, only those nodes are tested.
    pub fn find(
        &self,
        entities: &[EntityRow],
        index: &TreeIndex,
        is: &dyn Fn(State, &str) -> bool,
        among: Option<&[usize]>,
    ) -> Vec<usize> {
        let checks: Vec<(bool, Check)> = self
            .terms
            .iter()
            .filter_map(|t| Some((t.not, t.check()?)))
            .collect();
        let nodes = index.nodes();
        // The nodes under an entity of each name asked for, marked in one walk down.
        let under = |name: &str| {
            let mut inside = vec![false; nodes.len()];
            for (at, node) in nodes.iter().enumerate() {
                let holds = |p: usize| inside[p] || index.lower_name(&nodes[p]) == name;
                inside[at] = node.parent().is_some_and(holds);
            }
            inside
        };
        let inside: Vec<Vec<bool>> = checks
            .iter()
            .map(|(_, check)| match check {
                Check::In(name) => under(name),
                _ => Vec::new(),
            })
            .collect();
        let holds = |at: usize, i: usize, check: &Check| {
            let node = &nodes[at];
            let components = || {
                let fields = entities.get(node.entity()).map(|e| e.fields.as_slice());
                let all = fields.unwrap_or_default().iter();
                all.filter_map(|(name, value)| match value {
                    Value::Struct(fields) => Some((name.as_str(), fields.is_empty())),
                    _ => None,
                })
            };
            match check {
                Check::Word(word) => index.holds(node, word),
                Check::Kinds(kinds) => kinds.contains(&node.kind),
                Check::Component(start) => components().any(|(n, _)| lower_is(n, start, false)),
                Check::Tag(name) => components().any(|(n, empty)| empty && lower_is(n, name, true)),
                Check::State(State::Problem) => node.own >= Some(Severity::Warning),
                Check::State(state) => is(*state, index.id(node)),
                Check::In(_) => inside[i][at],
            }
        };
        let matches = |at: &usize| {
            let mut all = checks.iter().enumerate();
            all.all(|(i, (not, check))| holds(*at, i, check) != *not)
        };
        match among {
            Some(among) => among.iter().copied().filter(matches).collect(),
            None => (0..nodes.len()).filter(matches).collect(),
        }
    }

    /// The letters of `name` its words match, in order and joined where they touch; none for a
    /// name whose lowercase has other lengths.
    #[must_use]
    pub fn marks(&self, name: &str) -> Vec<Range<usize>> {
        let low = name.to_lowercase();
        let mut found: Vec<Range<usize>> = Vec::new();
        for term in self.terms.iter().filter(|t| !t.not) {
            if let Test::Word(word) = &term.test {
                let word = word.to_lowercase();
                let at = low.match_indices(&word);
                found.extend(at.map(|(i, w)| i..i + w.len()));
            }
        }
        found.sort_by_key(|r| (r.start, r.end));
        let mut out: Vec<Range<usize>> = Vec::new();
        for r in found {
            match out.last_mut() {
                Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
                _ => out.push(r),
            }
        }
        let whole = low.len() == name.len() && out.iter().all(|r| name.get(r.clone()).is_some());
        if whole {
            out
        } else {
            Vec::new()
        }
    }
}

/// Finds what a query asks for and keeps what its terms found, so the same query tests nothing
/// again and one that goes on from it tests only those. States are asked every time.
#[derive(Debug, Default)]
pub struct Finder {
    /// The index and the terms of `found`, none of them a state.
    built: u64,
    terms: Vec<Term>,
    found: Option<Vec<usize>>,
    /// How many nodes the last query tested for its terms, its states apart.
    pub tested: usize,
}

impl Finder {
    /// What [`Query::find`] gives for `query`; `built` tells one index from another.
    pub fn find(
        &mut self,
        query: &Query,
        entities: &[EntityRow],
        index: &TreeIndex,
        built: u64,
        is: &dyn Fn(State, &str) -> bool,
    ) -> Vec<usize> {
        let (states, terms): (Vec<Term>, Vec<Term>) =
            query.terms.iter().cloned().partition(Term::is_state);
        let narrower = |old: &Term| terms.iter().any(|new| new.narrows(old));
        let last = self.found.take();
        let last = last.filter(|_| self.built == built && self.terms.iter().all(narrower));
        let found = match last {
            Some(last) if self.terms == terms => {
                self.tested = 0;
                last
            }
            last => {
                self.tested = last.as_ref().map_or(index.nodes().len(), Vec::len);
                // What the last terms found matches those that stay.
                let stays = |t: &&Term| last.is_some() && self.terms.contains(t);
                let terms = terms.iter().filter(|t| !stays(t)).cloned().collect();
                let terms = Query { terms };
                terms.find(entities, index, is, last.as_deref())
            }
        };
        (self.built, self.terms) = (built, terms);
        let found = self.found.insert(found);
        if states.is_empty() {
            return found.clone();
        }
        Query { terms: states }.find(entities, index, is, Some(found))
    }
}
