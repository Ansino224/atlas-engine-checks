//! The expressions of a text whose steps are counted: where they end, and what is known of their
//! values before the script runs.

use std::collections::BTreeMap;

use super::places::Place;
use super::{Price, Reader, Site};
use crate::locals::Token;

/// What is known of a value before the script runs.
#[derive(Clone, Debug)]
pub(super) enum Kind {
    Any,
    /// A literal text, a table or a function: comparing it costs nothing that its token did not.
    Literal,
    /// A number, a flag or nil, while each of these locals only ever holds one.
    Plain(Vec<usize>),
}

impl Kind {
    pub(super) fn plain() -> Self {
        Self::Plain(Vec::new())
    }

    /// What arithmetic gives: of plain values a number or an error, of others what a metamethod
    /// says.
    fn arithmetic(self, other: Self) -> Self {
        match (self, other) {
            (Self::Plain(mut a), Self::Plain(b)) => {
                a.extend(b);
                Self::Plain(a)
            }
            _ => Self::Any,
        }
    }
}

/// An expression: its first and last token, and what it gives.
pub(super) struct Expr<'t> {
    pub(super) first: usize,
    pub(super) last: usize,
    pub(super) kind: Kind,
    /// It is a call, which gives as many values as its place takes.
    pub(super) call: bool,
    /// It is this name and nothing else.
    pub(super) name: Option<&'t str>,
    /// The field it is.
    pub(super) place: Option<Place<'t>>,
}

/// How strongly an operator of two sides holds its left and its right.
fn strength(token: Token<'_>) -> Option<(u8, u8)> {
    Some(match token {
        Token::Word("or") => (1, 1),
        Token::Word("and") => (2, 2),
        Token::Mark("<" | ">" | "<=" | ">=" | "~=" | "==") => (3, 3),
        Token::Mark("|") => (4, 4),
        Token::Mark("~") => (5, 5),
        Token::Mark("&") => (6, 6),
        Token::Mark("<<" | ">>") => (7, 7),
        Token::Mark("..") => (9, 8),
        Token::Mark("+" | "-") => (10, 10),
        Token::Mark("*" | "/" | "//" | "%") => (11, 11),
        Token::Mark("^") => (14, 13),
        _ => return None,
    })
}

/// The strength of an operator of one side.
const UNARY: u8 = 12; // fixed: Lua 5.4's grammar

/// The function of the table that makes the comparison `mark`.
fn comparison(mark: &str) -> Option<&'static str> {
    Some(match mark {
        "==" => "eq",
        "~=" => "ne",
        "<" => "lt",
        "<=" => "le",
        ">" => "gt",
        ">=" => "ge",
        _ => return None,
    })
}

impl<'t> Reader<'t> {
    /// The local has a value of `kind` at some time.
    pub(super) fn give(&mut self, local: usize, kind: Kind) {
        match kind {
            Kind::Plain(needs) => self.needs.extend(needs.iter().map(|n| (*n, local))),
            _ => self
                .mixed
                .iter_mut()
                .skip(local)
                .take(1)
                .for_each(|m| *m = true),
        }
    }

    /// A list of expressions.
    pub(super) fn list(&mut self) -> Option<Vec<Expr<'t>>> {
        let mut out = vec![self.expression(0)?];
        while self.mark(",").is_some() {
            out.push(self.expression(0)?);
        }
        Some(out)
    }

    /// An expression of operators that hold more strongly than `limit`.
    pub(super) fn expression(&mut self, limit: u8) -> Option<Expr<'t>> {
        let first = self.at;
        let mut left = match self.token()? {
            Token::Word("not") => {
                self.step()?;
                let of = self.expression(UNARY)?;
                self.made(first, of.last, Kind::plain())
            }
            Token::Mark("-" | "~") => {
                self.step()?;
                let of = self.expression(UNARY)?;
                self.made(first, of.last, of.kind.arithmetic(Kind::plain()))
            }
            Token::Mark("#") => {
                self.step()?;
                let of = self.expression(UNARY)?;
                self.made(first, of.last, Kind::Any)
            }
            token => self.simple(token)?,
        };
        while let Some(token) = self.token() {
            let Some((_, holds)) = strength(token).filter(|(left, _)| *left > limit) else {
                break;
            };
            let at = self.step()?;
            let right = self.expression(holds)?;
            let last = right.last;
            let compare = match token {
                Token::Mark(mark) => comparison(mark),
                _ => None,
            };
            let kind = if let Some(name) = compare {
                if self.script {
                    let site = Site::Compare(name, at, left.kind, right.kind);
                    self.sites.push((first, last, site));
                }
                Kind::plain()
            } else if token == Token::Mark("..") {
                Kind::Any
            } else {
                // `and` and `or` give one of their sides.
                left.kind.arithmetic(right.kind)
            };
            left = self.made(first, last, kind);
        }
        Some(left)
    }

    #[expect(clippy::unused_self, reason = "it reads as the other readers")]
    pub(super) fn made(&self, first: usize, last: usize, kind: Kind) -> Expr<'t> {
        Expr {
            first,
            last,
            kind,
            call: false,
            name: None,
            place: None,
        }
    }

    fn simple(&mut self, token: Token<'t>) -> Option<Expr<'t>> {
        let first = self.at;
        let kind = match token {
            Token::Number | Token::Word("nil" | "true" | "false") => {
                self.step()?;
                Kind::plain()
            }
            Token::Text => {
                self.step()?;
                Kind::Literal
            }
            Token::Mark("...") => {
                self.step()?;
                self.pay(Price { tokens: 0, dots: 1 });
                Kind::Any
            }
            Token::Mark("{") => {
                self.table()?;
                Kind::Literal
            }
            Token::Word("function") => {
                self.step()?;
                self.function(false)?;
                Kind::Literal
            }
            _ => return self.suffixed(),
        };
        Some(self.made(first, self.at - 1, kind))
    }

    fn table(&mut self) -> Option<()> {
        self.mark("{")?;
        while !self.is("}") {
            if self.mark("[").is_some() {
                self.key()?;
                self.mark("]")?;
                self.mark("=")?;
            } else if let (Some(Token::Name(_)), Some((Token::Mark("="), ..))) =
                (self.token(), self.tokens.get(self.at + 1))
            {
                self.step()?;
                self.step()?;
            }
            self.expression(0)?;
            if self.mark(",").is_none() && self.mark(";").is_none() {
                break;
            }
        }
        self.mark("}").map(|_| ())
    }

    /// A name or an expression in parentheses, with the fields and the calls after it.
    pub(super) fn suffixed(&mut self) -> Option<Expr<'t>> {
        let first = self.at;
        let mut of = if self.mark("(").is_some() {
            let kind = self.expression(0)?.kind;
            let last = self.mark(")")?;
            self.made(first, last, kind)
        } else {
            let name = self.name()?;
            let kind = self.local(name).map_or(Kind::Any, |n| Kind::Plain(vec![n]));
            Expr {
                name: Some(name),
                ..self.made(first, first, kind)
            }
        };
        loop {
            let mut place = None;
            let mut call = false;
            match self.token() {
                Some(Token::Mark(".")) => {
                    let table = of.name.filter(|name| self.local(name).is_some());
                    let of = self.called(&of);
                    let mark = self.step()?;
                    let name = self.name()?;
                    place = Some(Place::Name {
                        of,
                        table,
                        mark,
                        name,
                    });
                }
                Some(Token::Mark("[")) => {
                    let table = of.name.filter(|name| self.local(name).is_some());
                    let of = self.called(&of);
                    let open = self.step()?;
                    let (site, kind) = self.key()?;
                    let close = self.mark("]")?;
                    place = Some(Place::Key {
                        of,
                        table,
                        open,
                        close,
                        site,
                        kind,
                    });
                }
                Some(Token::Mark(":")) => {
                    self.step()?;
                    self.name()?;
                    self.arguments()?;
                    call = true;
                }
                Some(Token::Mark("(" | "{") | Token::Text) => {
                    self.arguments()?;
                    call = true;
                }
                _ => return Some(of),
            }
            of = Expr {
                call,
                place,
                ..self.made(first, self.at - 1, Kind::Any)
            };
        }
    }

    /// The key between two brackets: the place of its site, and what is known of it.
    fn key(&mut self) -> Option<(usize, Kind)> {
        let key = self.expression(0)?;
        let kind = if self.script {
            key.kind.clone()
        } else {
            Kind::Literal
        };
        self.sites.push((key.first, key.last, Site::Key(kind)));
        Some((self.sites.len() - 1, key.kind))
    }

    fn arguments(&mut self) -> Option<()> {
        match self.token()? {
            Token::Text => self.step().map(|_| ()),
            Token::Mark("{") => self.table(),
            _ => {
                self.mark("(")?;
                if !self.is(")") {
                    self.list()?;
                }
                self.mark(")").map(|_| ())
            }
        }
    }

    /// Of each local, whether it may hold a value that is not plain, now that all is read.
    pub(super) fn settle(&mut self) {
        let mut users: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (needed, user) in self.needs.drain(..) {
            users.entry(needed).or_default().push(user);
        }
        let marked = self.mixed.iter().enumerate().filter(|(_, m)| **m);
        let mut left: Vec<usize> = marked.map(|(local, _)| local).collect();
        while let Some(local) = left.pop() {
            for user in users.remove(&local).unwrap_or_default() {
                if let Some(mixed @ false) = self.mixed.get_mut(user) {
                    *mixed = true;
                    left.push(user);
                }
            }
        }
    }

    /// Whether a value of `kind` is a number, a flag or nil.
    pub(super) fn is_plain(&self, kind: &Kind) -> bool {
        matches!(kind, Kind::Plain(_)) && !self.may_be_long(kind)
    }

    /// Whether comparing a value of `kind` can cost by its length.
    pub(super) fn may_be_long(&self, kind: &Kind) -> bool {
        match kind {
            Kind::Any => true,
            Kind::Literal => false,
            Kind::Plain(needs) => {
                let mut needs = needs.iter();
                needs.any(|local| self.mixed.get(*local).copied().unwrap_or(true))
            }
        }
    }
}
