//! The locals of a Lua file that can hold state (SV-2, save-games design 19.4).
//!
//! The engine cannot read the locals of a file: Lua gives them only to its `debug` library,
//! which the sandbox does not have. So a script that keeps state in one is told when it loads
//! ([`held_locals`], `ATL-LUA-0011`). A local declared outside every function can hold state
//! when a function assigns it, or when a function uses it and its first value is a table or a
//! call (which can give one). One marked `<const>` is said not to be state.
//!
//! The text is one that Lua compiled, so this reads it by its tokens and the blocks they open,
//! without a parser; a text Lua refuses gives any answer, and never fails.

use atlas_core::Diagnostic;

use crate::errors::LOCAL_STATE;
use crate::scan::{blank, line_end, long_close, long_open, number_end, short_close};

/// A token as the checks of a text see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Token<'t> {
    Name(&'t str),
    Word(&'t str),
    Text,
    Number,
    /// `==`, `::` and the other marks of two or three characters are one token, so a `=` is
    /// always an assignment.
    Mark(&'t str),
}

/// The words of Lua that are not names.
const WORDS: [&str; 22] = [
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in",
    "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
]; // fixed: the reserved words of Lua 5.4

/// The marks of more than one character, the longest first.
const MARKS: [&str; 10] = ["...", "..", "==", "~=", "<=", ">=", "//", "::", "<<", ">>"]; // fixed: the operators of Lua 5.4

/// A token with the index of its first byte and the one after its last.
pub(crate) type Placed<'t> = (Token<'t>, usize, usize);

/// The tokens of `bytes`, a text that Lua compiles (one it does not gives any tokens). A string
/// may hold any bytes; the rest is ASCII.
pub(crate) fn tokens(bytes: &[u8]) -> Vec<Placed<'_>> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let start = i;
        if blank(b) {
            i += 1;
            continue;
        }
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            i = match long_open(bytes, i + 2) {
                Some((open, level)) => long_close(bytes, i + 2 + open, level),
                None => line_end(bytes, i),
            };
            continue;
        }
        let digit = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_digit);
        let word = |from: usize, to: usize| {
            let word = bytes.get(from..to).unwrap_or_default();
            std::str::from_utf8(word).unwrap_or_default()
        };
        let token = if b == b'"' || b == b'\'' {
            i = short_close(bytes, i);
            Token::Text
        } else if let Some((open, level)) = long_open(bytes, i) {
            i = long_close(bytes, i + open, level);
            Token::Text
        } else if digit(i) || (b == b'.' && digit(i + 1)) {
            i = number_end(bytes, i);
            Token::Number
        } else if b.is_ascii_alphabetic() || b == b'_' {
            let is_name = |c: &u8| c.is_ascii_alphanumeric() || *c == b'_';
            i += bytes.iter().skip(i).take_while(|c| is_name(c)).count();
            let name = word(start, i);
            if WORDS.contains(&name) {
                Token::Word(name)
            } else {
                Token::Name(name)
            }
        } else {
            let rest = bytes.get(i..).unwrap_or_default();
            let long = MARKS.iter().find(|m| rest.starts_with(m.as_bytes()));
            i += long.map_or(1, |m| m.len());
            Token::Mark(word(start, i))
        };
        // An escape at the end of a text that Lua refuses may go past it.
        i = i.clamp(start + 1, bytes.len());
        out.push((token, start, i));
    }
    out
}

/// A local declared outside every function.
struct Held<'t> {
    name: &'t str,
    at: usize,
    /// Its first value has a table or a call in it.
    made: bool,
    /// A function names it.
    used: bool,
    /// A function assigns it.
    assigned: bool,
}

/// What a name means in a scope: a local of the file (its place in [`Reader::held`]) or one
/// that cannot hold state for this check (inside a function, a parameter, `<const>`).
type Meaning = Option<usize>;

/// The names a statement or a loop declares.
type Names<'t> = Vec<(&'t str, Meaning)>;

/// What opened a level.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    /// A block of statements.
    Block,
    /// The body of a function.
    Function,
    /// `(`, `[` or `{`.
    Bracket,
}

struct Reader<'t> {
    tokens: Vec<Placed<'t>>,
    held: Vec<Held<'t>>,
    /// The levels open, each with the names it declares.
    levels: Vec<(Level, Names<'t>)>,
    /// Locals whose statement has not ended, with the count of levels it is in: their names do
    /// not count in their own values.
    waiting: Vec<(usize, Names<'t>)>,
    /// The names of the loops whose `do` is to come, in the same way.
    loops: Vec<(usize, Names<'t>)>,
}

impl<'t> Reader<'t> {
    fn token(&self, at: usize) -> Option<Token<'t>> {
        self.tokens.get(at).map(|(token, ..)| *token)
    }

    fn is(&self, at: usize, mark: &str) -> bool {
        self.token(at) == Some(Token::Mark(mark))
    }

    /// The token before `at`.
    fn before(&self, at: usize) -> Option<Token<'t>> {
        at.checked_sub(1).and_then(|at| self.token(at))
    }

    fn in_function(&self) -> bool {
        self.levels
            .iter()
            .any(|(level, _)| *level == Level::Function)
    }

    fn open(&mut self, level: Level) {
        self.levels.push((level, Vec::new()));
    }

    fn close(&mut self) {
        self.end_statement();
        // The level of the file stays, whatever the text does.
        if self.levels.len() > 1 {
            self.levels.pop();
        }
    }

    fn declare(&mut self, name: &'t str, meaning: Meaning) {
        if let Some((_, names)) = self.levels.last_mut() {
            names.push((name, meaning));
        }
    }

    /// The names of a `local` whose values are done are known from here on.
    fn end_statement(&mut self) {
        let level = self.levels.len();
        while let Some((_, names)) = self.waiting.pop_if(|(at, _)| *at >= level) {
            for (name, meaning) in names {
                self.declare(name, meaning);
            }
        }
    }

    /// Whether the token before `at` ends a value, so a name at `at` starts a new statement.
    fn after_value(&self, at: usize) -> bool {
        match self.before(at) {
            Some(Token::Name(_) | Token::Text | Token::Number) => true,
            Some(Token::Word(word)) => matches!(word, "end" | "nil" | "true" | "false"),
            Some(Token::Mark(mark)) => matches!(mark, ")" | "]" | "}" | "..."),
            None => false,
        }
    }

    /// The local of the file that `name` is, seen from a function.
    fn find(&mut self, name: &str) -> Option<&mut Held<'t>> {
        if !self.in_function() {
            return None;
        }
        let meaning = self.levels.iter().rev().find_map(|(_, names)| {
            let found = names.iter().rev().find(|(n, _)| *n == name);
            found.map(|(_, meaning)| *meaning)
        });
        self.held.get_mut(meaning??)
    }

    /// `local` at `at`: declares what it names. Returns where to read on.
    fn local(&mut self, at: usize) -> usize {
        self.end_statement();
        let outside = !self.in_function();
        if self.token(at + 1) == Some(Token::Word("function")) {
            if let Some(Token::Name(name)) = self.token(at + 2) {
                let meaning = outside.then(|| self.hold(name, at + 2, false));
                self.declare(name, meaning);
                return self.function(at + 3);
            }
            return at + 1;
        }
        let mut names = Vec::new();
        let mut i = at + 1;
        while let Some(Token::Name(name)) = self.token(i) {
            let place = i;
            i += 1;
            let marked = self.is(i, "<");
            if marked {
                i += 3;
            }
            names.push((name, place, marked));
            if !self.is(i, ",") {
                break;
            }
            i += 1;
        }
        let values = if self.is(i, "=") {
            self.values(i + 1)
        } else {
            Vec::new()
        };
        let names = names
            .into_iter()
            .enumerate()
            .map(|(n, (name, place, marked))| {
                // More names than values: the last value is a call that gives the rest.
                let made = values.get(n).or(values.last()).copied().unwrap_or(false);
                let meaning = (outside && !marked).then(|| self.hold(name, place, made));
                (name, meaning)
            })
            .collect();
        self.waiting.push((self.levels.len(), names));
        if self.is(i, "=") {
            i + 1
        } else {
            self.end_statement();
            i
        }
    }

    fn hold(&mut self, name: &'t str, place: usize, made: bool) -> usize {
        self.held.push(Held {
            name,
            at: self.tokens.get(place).map_or(0, |(_, at, _)| *at),
            made,
            used: false,
            assigned: false,
        });
        self.held.len() - 1
    }

    /// Whether each value of the list that starts at `at` has a table or a call in it, not
    /// counting the bodies of functions.
    fn values(&self, at: usize) -> Vec<bool> {
        let mut out = vec![false];
        let (mut depth, mut blocks) = (0_usize, 0_usize);
        for i in at.. {
            let Some(token) = self.token(i) else {
                break;
            };
            if blocks > 0 {
                match token {
                    Token::Word("function" | "do" | "if" | "repeat") => blocks += 1,
                    Token::Word("end" | "until") => blocks -= 1,
                    _ => {}
                }
                continue;
            }
            let after = i > at && self.after_value(i);
            match token {
                Token::Word("function") => blocks = 1,
                Token::Word("and" | "or" | "not" | "nil" | "true" | "false") => {}
                // Two values side by side, or a statement word: the list ended.
                Token::Word(_) | Token::Mark(";" | ")" | "]" | "}") if depth == 0 => break,
                Token::Name(_) | Token::Number if after && depth == 0 => break,
                Token::Mark(",") if depth == 0 => out.push(false),
                Token::Mark(")" | "]" | "}") => depth -= 1,
                Token::Mark(open @ ("(" | "[" | "{")) => {
                    depth += 1;
                    if open == "{" || (open == "(" && after) {
                        out.iter_mut()
                            .last()
                            .into_iter()
                            .for_each(|made| *made = true);
                    }
                }
                Token::Text if after => {
                    out.iter_mut()
                        .last()
                        .into_iter()
                        .for_each(|made| *made = true);
                }
                _ => {}
            }
        }
        out
    }

    /// The parameters of a function and its body, from the `(` at `at`.
    fn function(&mut self, at: usize) -> usize {
        self.open(Level::Function);
        let mut i = at + 1;
        while let Some(token) = self.token(i) {
            i += 1;
            match token {
                Token::Name(name) => self.declare(name, None),
                Token::Mark(")") => break,
                _ => {}
            }
        }
        i
    }

    /// The names that the `=` at `at` assigns, read backwards: `a, b.c, d[i] = ...` assigns `a`.
    fn assigned(&mut self, at: usize) {
        let mut i = at;
        loop {
            let field = |at: usize| {
                let before = at.checked_sub(1);
                before.is_some_and(|b| self.is(b, ".") || self.is(b, ":"))
            };
            let Some(last) = i.checked_sub(1) else {
                return;
            };
            let mut first = last;
            let whole = matches!(self.token(last), Some(Token::Name(_))) && !field(last);
            if !whole {
                // Over `x.y[z](w).v` to its first name.
                loop {
                    match self.token(first) {
                        Some(Token::Mark("]" | ")" | "}")) => {
                            let mut depth = 0_usize;
                            loop {
                                match self.token(first) {
                                    Some(Token::Mark("]" | ")" | "}")) => depth += 1,
                                    Some(Token::Mark("[" | "(" | "{")) => depth -= 1,
                                    _ => {}
                                }
                                if depth == 0 {
                                    break;
                                }
                                let Some(next) = first.checked_sub(1) else {
                                    return;
                                };
                                first = next;
                            }
                            // A bracket follows what it indexes or calls, unless it starts it.
                            if !self.after_value(first) {
                                break;
                            }
                            first -= 1;
                        }
                        Some(Token::Name(_)) if field(first) => first = first.saturating_sub(2),
                        Some(Token::Text) if self.after_value(first) => first -= 1,
                        _ => break,
                    }
                }
            } else if let Some(Token::Name(name)) = self.token(last) {
                if let Some(held) = self.find(name) {
                    held.assigned = true;
                }
            }
            if first == 0 || !self.is(first - 1, ",") {
                return;
            }
            i = first - 1;
        }
    }

    fn read(&mut self) {
        let mut i = 0;
        while let Some(token) = self.token(i) {
            let bracket = self
                .levels
                .last()
                .is_some_and(|(l, _)| *l == Level::Bracket);
            match token {
                Token::Word("local") => {
                    i = self.local(i);
                    continue;
                }
                Token::Word("function") => {
                    // `function name.of:it(...)`, or a value that is a function.
                    if let (false, Some(Token::Name(name))) = (bracket, self.token(i + 1)) {
                        self.end_statement();
                        if self.is(i + 2, "(") {
                            if let Some(held) = self.find(name) {
                                held.assigned = true;
                            }
                        } else if let Some(held) = self.find(name) {
                            held.used = true;
                        }
                    }
                    let mut open = i + 1;
                    while self.token(open).is_some_and(|t| t != Token::Mark("(")) {
                        open += 1;
                    }
                    i = self.function(open);
                    continue;
                }
                Token::Word("for") => {
                    self.end_statement();
                    // The names of the loop belong to the block that its `do` opens.
                    let mut names = Vec::new();
                    i += 1;
                    while let Some(Token::Name(name)) = self.token(i) {
                        names.push((name, None));
                        i += if self.is(i + 1, ",") { 2 } else { 1 };
                    }
                    // Past the `=` or the `in`; the values are read as any other.
                    i += 1;
                    self.loops.push((self.levels.len(), names));
                    continue;
                }
                Token::Word("do") => {
                    self.end_statement();
                    self.open(Level::Block);
                    let here = self.levels.len() - 1;
                    if self.loops.last().is_some_and(|(level, _)| *level == here) {
                        for (name, meaning) in self.loops.pop().into_iter().flat_map(|(_, n)| n) {
                            self.declare(name, meaning);
                        }
                    }
                }
                Token::Word("then" | "repeat") => {
                    self.end_statement();
                    self.open(Level::Block);
                }
                Token::Word("else") => {
                    self.close();
                    self.open(Level::Block);
                }
                Token::Word("end" | "elseif" | "until") | Token::Mark(")" | "]" | "}") => {
                    self.close();
                }
                Token::Word("if" | "while" | "return" | "break" | "goto")
                | Token::Mark(";" | "::") => {
                    self.end_statement();
                }
                Token::Mark("(" | "[" | "{") => self.open(Level::Bracket),
                Token::Mark("=") if !bracket => self.assigned(i),
                Token::Name(name) => {
                    if !bracket && self.after_value(i) {
                        self.end_statement();
                    }
                    let field = matches!(self.before(i), Some(Token::Mark("." | ":")));
                    // `{ name = value }` names a field too.
                    let key = bracket && self.is(i + 1, "=");
                    if !field && !key {
                        if let Some(held) = self.find(name) {
                            held.used = true;
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
}

/// The warnings `ATL-LUA-0011` of the script `text` of `file`: one for each local declared
/// outside every function that can hold state, with its name and its line, in the order of the
/// file. The text is one that loaded.
#[must_use]
pub fn held_locals(file: &str, text: &str) -> Vec<Diagnostic> {
    let mut reader = Reader {
        tokens: tokens(text.as_bytes()),
        held: Vec::new(),
        levels: vec![(Level::Block, Vec::new())],
        loops: Vec::new(),
        waiting: Vec::new(),
    };
    reader.read();
    let line = |at: usize| {
        let before = text.as_bytes().iter().take(at);
        1 + before.filter(|b| **b == b'\n').count()
    };
    let held = reader.held.iter();
    held.filter(|h| h.assigned || (h.used && h.made))
        .map(|h| {
            let line = line(h.at).to_string();
            let args = [
                ("script", file.to_owned()),
                ("name", h.name.to_owned()),
                ("line", line.clone()),
            ];
            // Its own subject, so the hub keeps a line for each.
            let subject = format!("script:{file}/{}:{line}", h.name);
            Diagnostic::new(&LOCAL_STATE, &args).with_subject(subject)
        })
        .collect()
}

#[cfg(test)]
#[path = "locals_tests.rs"]
mod tests;
