//! The `when` language: a small deterministic expression over named context keys, parsed once
//! into a tree and evaluated against a [`Context`] the host fills. Evaluation allocates nothing.
//!
//! ```text
//! expr    = or
//! or      = and { "||" and }
//! and     = unary { "&&" unary }
//! unary   = "!" unary | primary
//! primary = "(" expr ")" | key [ ("==" | "!=") 'literal' ]
//! ```
//!
//! A bare key is true when it is the boolean `true` or a string that is not empty; a missing key
//! is false and compares as the empty string; a boolean compares as `true` or `false`.

use std::collections::BTreeMap;
use std::fmt;

use atlas_core::{err, Result};

use crate::errors::WHEN_INVALID;

/// How deeply parentheses and `!` may nest.
const MAX_DEPTH: usize = 32; // fixed: bounds the recursion of the parser on hostile text

/// The value of a context key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// A flag.
    Bool(bool),
    /// A name (the focused panel, the selection kind).
    Str(String),
}

/// What the host knows right now: the keys `when` expressions read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    values: BTreeMap<String, Value>,
}

impl Context {
    /// No keys.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets a flag.
    pub fn set_bool(&mut self, key: &str, value: bool) {
        self.values.insert(key.to_owned(), Value::Bool(value));
    }

    /// Sets a string.
    pub fn set_str(&mut self, key: &str, value: &str) {
        self.values
            .insert(key.to_owned(), Value::Str(value.to_owned()));
    }

    /// Removes a key.
    pub fn remove(&mut self, key: &str) {
        self.values.remove(key);
    }

    /// The value of a key.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    /// The string of a key (`None` for a flag or a missing key).
    #[must_use]
    pub fn str(&self, key: &str) -> Option<&str> {
        match self.values.get(key) {
            Some(Value::Str(s)) => Some(s),
            _ => None,
        }
    }

    fn truthy(&self, key: &str) -> bool {
        match self.values.get(key) {
            Some(Value::Bool(b)) => *b,
            Some(Value::Str(s)) => !s.is_empty(),
            None => false,
        }
    }

    fn equals(&self, key: &str, literal: &str) -> bool {
        match self.values.get(key) {
            Some(Value::Bool(b)) => literal == if *b { "true" } else { "false" },
            Some(Value::Str(s)) => s == literal,
            None => literal.is_empty(),
        }
    }
}

/// A parsed expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum When {
    /// A key read as a flag.
    Key(String),
    /// Negation.
    Not(Box<When>),
    /// Both.
    And(Box<When>, Box<When>),
    /// Either.
    Or(Box<When>, Box<When>),
    /// The key equals the literal.
    Eq(String, String),
    /// The key differs from the literal.
    Ne(String, String),
}

impl When {
    /// Parses an expression.
    ///
    /// # Errors
    /// `ATL-UI-0013` for text that is not an expression of the language.
    pub fn parse(text: &str) -> Result<Self> {
        let mut p = Parser {
            text,
            pos: 0,
            depth: 0,
        };
        let out = p.or().and_then(|e| {
            p.skip();
            if p.pos == text.len() {
                Ok(e)
            } else {
                Err("unexpected text after the expression")
            }
        });
        out.map_err(|reason| err!(WHEN_INVALID, text = text, reason = reason))
    }

    /// Whether the expression holds in the context; no allocation.
    #[must_use]
    pub fn eval(&self, ctx: &Context) -> bool {
        match self {
            Self::Key(k) => ctx.truthy(k),
            Self::Not(a) => !a.eval(ctx),
            Self::And(a, b) => a.eval(ctx) && b.eval(ctx),
            Self::Or(a, b) => a.eval(ctx) || b.eval(ctx),
            Self::Eq(k, l) => ctx.equals(k, l),
            Self::Ne(k, l) => !ctx.equals(k, l),
        }
    }

    /// Every key the expression reads, in order of appearance (what a host must keep current).
    pub fn keys(&self, out: &mut Vec<String>) {
        match self {
            Self::Key(k) | Self::Eq(k, _) | Self::Ne(k, _) => out.push(k.clone()),
            Self::Not(a) => a.keys(out),
            Self::And(a, b) | Self::Or(a, b) => {
                a.keys(out);
                b.keys(out);
            }
        }
    }

    fn precedence(&self) -> u8 {
        match self {
            Self::Or(..) => 1,
            Self::And(..) => 2,
            _ => 3,
        }
    }

    fn write_child(f: &mut fmt::Formatter<'_>, child: &Self, min: u8) -> fmt::Result {
        if child.precedence() < min {
            write!(f, "({child})")
        } else {
            write!(f, "{child}")
        }
    }
}

impl fmt::Display for When {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Key(k) => f.write_str(k),
            Self::Eq(k, l) => write!(f, "{k} == '{l}'"),
            Self::Ne(k, l) => write!(f, "{k} != '{l}'"),
            Self::Not(a) => {
                f.write_str("!")?;
                Self::write_child(f, a, 3)
            }
            Self::And(a, b) => {
                Self::write_child(f, a, 2)?;
                f.write_str(" && ")?;
                Self::write_child(f, b, 3)
            }
            Self::Or(a, b) => {
                Self::write_child(f, a, 1)?;
                f.write_str(" || ")?;
                Self::write_child(f, b, 2)
            }
        }
    }
}

struct Parser<'a> {
    text: &'a str,
    pos: usize,
    depth: usize,
}

type Step<T> = std::result::Result<T, &'static str>;

impl Parser<'_> {
    fn skip(&mut self) {
        while self.text[self.pos..].starts_with(char::is_whitespace) {
            self.pos += self.text[self.pos..]
                .chars()
                .next()
                .map_or(1, char::len_utf8);
        }
    }

    fn eat(&mut self, token: &str) -> bool {
        self.skip();
        if self.text[self.pos..].starts_with(token) {
            self.pos += token.len();
            true
        } else {
            false
        }
    }

    fn enter(&mut self) -> Step<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("nested too deeply");
        }
        Ok(())
    }

    fn or(&mut self) -> Step<When> {
        let mut left = self.and()?;
        while self.eat("||") {
            left = When::Or(Box::new(left), Box::new(self.and()?));
        }
        Ok(left)
    }

    fn and(&mut self) -> Step<When> {
        let mut left = self.unary()?;
        while self.eat("&&") {
            left = When::And(Box::new(left), Box::new(self.unary()?));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Step<When> {
        self.skip();
        if self.text[self.pos..].starts_with('!') && !self.text[self.pos..].starts_with("!=") {
            self.pos += 1;
            self.enter()?;
            let inner = self.unary();
            self.depth -= 1;
            return Ok(When::Not(Box::new(inner?)));
        }
        self.primary()
    }

    fn primary(&mut self) -> Step<When> {
        if self.eat("(") {
            self.enter()?;
            let inner = self.or();
            self.depth -= 1;
            let inner = inner?;
            if !self.eat(")") {
                return Err("a closing parenthesis is missing");
            }
            return Ok(inner);
        }
        let key = self.key()?;
        let op = if self.eat("==") {
            true
        } else if self.eat("!=") {
            false
        } else {
            return Ok(When::Key(key));
        };
        let literal = self.literal()?;
        Ok(if op {
            When::Eq(key, literal)
        } else {
            When::Ne(key, literal)
        })
    }

    fn key(&mut self) -> Step<String> {
        self.skip();
        let rest = &self.text[self.pos..];
        let len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-'))
            .unwrap_or(rest.len());
        let word = &rest[..len];
        if !word.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
            return Err("a key was expected");
        }
        self.pos += len;
        Ok(word.to_owned())
    }

    fn literal(&mut self) -> Step<String> {
        self.skip();
        let rest = &self.text[self.pos..];
        let body = rest
            .strip_prefix('\'')
            .ok_or("a quoted string was expected")?;
        let end = body.find('\'').ok_or("a quoted string is not closed")?;
        self.pos += end + 2;
        Ok(body[..end].to_owned())
    }
}
