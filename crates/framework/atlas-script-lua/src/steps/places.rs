//! What is written to a field or a global of a counted text goes through a function of the
//! sandbox: `t.x = v` is `f(what, t, "x", v)`, where `what` names `t` for an error. Where `t` is a
//! local and the key a name, a number or a local that holds one, the text looks by itself whether
//! that is needed (`v` is nil, or a write to `t` pays), as the call costs more than most writes.
//!
//! An assignment to a local stays as it is. One of several values to several places first reads
//! the places, then the values, and then writes from the last to the first, as Lua does.

use std::borrow::Cow;
use std::fmt::Write as _;

use super::values::{Expr, Kind};
use super::{Reader, Site};
use crate::locals::{Placed, Token};

/// The entries of a metatable that make Lua work by itself.
const FOLLOWED: [&str; 4] = ["__call", "__index", "__mode", "__newindex"]; // fixed: `special` of the sandbox

/// The end of the text of an expression that names a field.
pub(super) enum Place<'t> {
    /// `.name`, with the place of its mark.
    Name {
        of: String,
        /// The local before the mark.
        table: Option<&'t str>,
        mark: usize,
        name: &'t str,
    },
    /// `[key]`, with the site of the key.
    Key {
        of: String,
        table: Option<&'t str>,
        open: usize,
        close: usize,
        site: usize,
        kind: Kind,
    },
}

/// A place that is read twice for nothing: a local, and a name, a number or a local as its key.
pub(super) struct Twice<'t> {
    table: &'t str,
    /// The token of the key, and whether it is a name.
    key: usize,
    named: bool,
    /// The token `=`.
    equal: usize,
}

impl Twice<'_> {
    /// The text after the value that is written, and the last token before it.
    pub(super) fn text(&self, tokens: &[Placed<'_>], text: &[u8], of: &str) -> (String, usize) {
        let (start, end) = tokens
            .get(self.key)
            .map_or((0, 0), |(_, start, end)| (*start, *end));
        let key = String::from_utf8_lossy(text.get(start..end).unwrap_or_default());
        let table = self.table;
        let (given, place) = if self.named {
            (format!("\"{key}\""), format!("{table}.{key}"))
        } else {
            (key.to_string(), format!("{table}[{key}]"))
        };
        let after = format!(
            " if __atlas_v==nil or __atlas_c.w[{table}] then \
             __atlas_c.f(\"{of}\",{table},{given},__atlas_v) else {place}=__atlas_v end end "
        );
        (after, self.equal)
    }
}

/// What is known of the name of a field as a key. One that Lua follows is as any text; the others
/// need no look, as a number needs none.
fn named(name: &str) -> Kind {
    if FOLLOWED.contains(&name) {
        Kind::Literal
    } else {
        Kind::plain()
    }
}

/// How an error of Lua names the table of the globals.
const GLOBALS: &str = " (upvalue '_ENV')"; // fixed: as Lua says it

impl<'t> Reader<'t> {
    /// How an error of Lua names this value: ` (local 't')`, or nothing.
    pub(super) fn called(&self, of: &Expr<'t>) -> String {
        match (&of.place, of.name) {
            (Some(Place::Name { name, .. }), _) => format!(" (field '{name}')"),
            (Some(Place::Key { .. }), _) => " (field '?')".to_owned(),
            (None, Some(name)) => {
                let around = self.local(name).and_then(|local| self.around.get(local));
                let kind = match around {
                    Some(around) if *around == self.functions.len() => "local",
                    Some(_) => "upvalue",
                    None => "global",
                };
                format!(" ({kind} '{name}')")
            }
            (None, None) => String::new(),
        }
    }

    /// The name of a global, written to in the table `_ENV`. That table is itself a variable.
    fn global(&self, target: &Expr<'t>) -> Option<&'t str> {
        let name = target.name?;
        (self.local(name).is_none() && name != "_ENV").then_some(name)
    }

    fn swap(&mut self, at: usize, text: impl Into<Cow<'static, str>>) {
        self.instead.insert(at, text.into());
    }

    /// An assignment or a call.
    pub(super) fn assignment(&mut self) -> Option<()> {
        let mut targets = vec![self.suffixed()?];
        while self.mark(",").is_some() {
            targets.push(self.suffixed()?);
        }
        if targets.len() == 1 && !self.is("=") {
            return Some(());
        }
        let equal = self.mark("=")?;
        let values = self.list()?;
        let last = values.last()?.last;
        let mut kinds = values.into_iter().map(|value| value.kind);
        for target in &targets {
            let kind = kinds.next().unwrap_or(Kind::Any);
            if let Some(local) = target.name.and_then(|name| self.local(name)) {
                self.give(local, kind);
            }
        }
        let ours = |target: &Expr<'t>| target.place.is_some() || self.global(target).is_some();
        if !self.script || !targets.iter().any(ours) {
            return Some(());
        }
        match targets.as_slice() {
            [target] => self.one(target, equal, last),
            _ => self.several(&targets, equal, last),
        }
        Some(())
    }

    /// Makes the end of `target` two arguments, the table before it and the key; what is known of
    /// the key, and the name of the table for its error.
    fn split(&mut self, target: &Expr<'t>) -> (Kind, String) {
        match &target.place {
            Some(Place::Name { of, mark, name, .. }) => {
                self.swap(*mark, ",");
                self.swap(target.last, format!("\"{name}\""));
                (named(name), of.clone())
            }
            Some(Place::Key {
                of,
                open,
                close,
                site,
                kind,
                ..
            }) => {
                // The function pays for the key.
                if let Some((.., key)) = self.sites.get_mut(*site) {
                    *key = Site::Key(Kind::Literal);
                }
                self.swap(*open, ",");
                self.swap(*close, "");
                (kind.clone(), of.clone())
            }
            None => (Kind::Any, String::new()),
        }
    }

    fn twice(&self, target: &Expr<'t>, equal: usize) -> Option<Twice<'t>> {
        let made = |table, key, named| Twice {
            table,
            key,
            named,
            equal,
        };
        match &target.place {
            None => Some(made("_ENV", target.last, true)),
            Some(Place::Name { table, .. }) => table.map(|t| made(t, target.last, true)),
            Some(Place::Key {
                table, open, close, ..
            }) => {
                let key = open + 1;
                // Of the names, only a local can be known to hold a number.
                let simple = matches!(self.tokens.get(key)?.0, Token::Name(_) | Token::Number);
                table
                    .filter(|_| simple && key + 1 == *close)
                    .map(|t| made(t, key, false))
            }
        }
    }

    fn one(&mut self, target: &Expr<'t>, equal: usize, last: usize) {
        let twice = self.twice(target, equal);
        let (kind, of) = if let Some(name) = self.global(target) {
            self.swap(target.last, format!("_ENV,\"{name}\""));
            (named(name), GLOBALS.to_owned())
        } else {
            self.split(target)
        };
        self.swap(equal, ",");
        let site = Site::Write(kind, of, twice);
        self.sites.push((target.first, last, site));
    }

    fn several(&mut self, targets: &[Expr<'t>], equal: usize, last: usize) {
        let (mut head, mut values, mut end) = (String::new(), String::new(), String::new());
        for (n, target) in targets.iter().enumerate() {
            let comma = if n == 0 { "" } else { "," };
            let _ = write!(values, "{comma}__atlas_v{n}");
            let write = if target.place.is_some() {
                let _ = write!(head, "{comma}__atlas_t{n},__atlas_k{n}");
                let (_, of) = self.split(target);
                format!(" __atlas_c.s(\"{of}\",__atlas_t{n},__atlas_k{n},__atlas_v{n})")
            } else {
                // A name is no value to read, so one stands in its place.
                let _ = write!(head, "{comma}__atlas_t{n}");
                self.swap(target.last, "0");
                match self.global(target) {
                    Some(name) => {
                        format!(" __atlas_c.s(\"{GLOBALS}\",_ENV,\"{name}\",__atlas_v{n})")
                    }
                    None => format!(" {}=__atlas_v{n}", target.name.unwrap_or_default()),
                }
            };
            end.insert_str(0, &write);
        }
        let first = targets.first().map_or(equal, |target| target.first);
        let head = format!(" do local {head}=");
        self.before.push((first, head.into()));
        self.swap(equal, format!(" local {values}="));
        self.after.push((last, format!("{end} end ").into()));
    }

    /// `function a.b:c() end`, which writes to `c`.
    pub(super) fn named_function(&mut self) -> Option<()> {
        let word = self.step()?;
        let at = self.at;
        let name = self.name()?;
        let mut of = Expr {
            name: Some(name),
            ..self.made(at, at, Kind::Any)
        };
        let mut method = false;
        while !method && (self.is(".") || self.is(":")) {
            method = self.is(":");
            let called = self.called(&of);
            let mark = self.step()?;
            let name = self.name()?;
            of = Expr {
                place: Some(Place::Name {
                    of: called,
                    table: None,
                    mark,
                    name,
                }),
                ..self.made(at, self.at - 1, Kind::Any)
            };
        }
        if let (None, Some(local)) = (&of.place, self.local(name)) {
            self.give(local, Kind::Literal);
            return self.function(false);
        }
        if !self.script || name == "_ENV" && of.place.is_none() {
            return self.function(method);
        }
        let (kind, called) = if let Some(Place::Name { name, .. }) = &of.place {
            let split = self.split(&of);
            self.swap(of.last, format!("\"{name}\",function"));
            split
        } else {
            self.swap(of.last, format!("_ENV,\"{name}\",function"));
            (named(name), GLOBALS.to_owned())
        };
        self.swap(word, "");
        let open = self.at;
        if method {
            let next = self.tokens.get(open + 1).map(|(token, ..)| *token);
            let none = next == Some(crate::locals::Token::Mark(")"));
            let own = if none { "self" } else { "self," };
            self.after.push((open, own.into()));
        }
        self.function(method)?;
        let site = Site::Write(kind, called, None);
        self.sites.push((word, self.at - 1, site));
        Some(())
    }
}
