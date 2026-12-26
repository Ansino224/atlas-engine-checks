//! The engine's own `string.find`, `string.match`, `string.gmatch` and `string.gsub`
//! (L-script-lua-01): Lua 5.4's pattern matching, step for step (`lstrlib.c` was the
//! specification, not copied), with every step charged to the call's instruction budget, so a
//! pattern that backtracks for a very long time stops at the budget like a Lua loop does. The
//! stock C functions count no steps. A step that reads or writes many bytes (a long
//! set, a copy, a plain search) also pays by their count.
//!
//! The results, errors and edge cases equal the stock ones (the tests use them as an oracle);
//! a `gsub` result larger than the state's memory limit is a memory error, as it is in Lua.

use std::sync::Arc;

use mlua::{Error as LuaError, IntoLua, Lua, LuaString, Table, Value, Variadic};

mod replace;

use self::replace::gsub;
use crate::sandbox::{Budget, BYTES_PER_STEP};

/// The escape character of patterns.
const ESC: u8 = b'%'; // fixed: Lua's L_ESC
/// Bytes that make a pattern more than plain text.
const SPECIALS: &[u8] = b"^$*+?.([%-"; // fixed: Lua's SPECIALS
/// Nesting of the matcher (a `?`, a capture, an expansion each nest once).
const MAX_DEPTH: usize = 200; // fixed: Lua's MAXCCALLS
/// Captures of one pattern.
const MAX_CAPTURES: usize = 32; // fixed: Lua's LUA_MAXCAPTURES
/// Steps counted before they are charged to the budget together.
const CHARGE_EVERY: u64 = 1024; // fixed: keeps the shared counter off the hot loop

/// The iterator of `string.gmatch` around one step of it: what it remembers is values of Lua, so
/// Lua counts them against the memory limit and frees them.
const GMATCH: &str = r"
local first, step = ...
return function(s, p, init)
    local at, last
    s, p, at = first(s, p, init)
    local function keep(place, ...)
        at, last = place, place
        return ...
    end
    return function()
        return keep(step(s, p, at, last))
    end
end
"; // fixed: part of this module

/// The length of a capture.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Len {
    Unfinished,
    Position,
    Bytes(usize),
}

type Found = Result<Option<usize>, LuaError>;

/// One match attempt over `src` with `pat` (which no longer has its `^` anchor).
struct Matcher<'a> {
    src: &'a [u8],
    pat: &'a [u8],
    depth: usize,
    captures: Vec<(usize, Len)>,
    pending: u64,
    budget: &'a Budget,
}

fn fail(message: &str) -> LuaError {
    LuaError::runtime(message)
}

/// The C locale's character classes.
fn class(c: u8, cl: u8) -> bool {
    let res = match cl.to_ascii_lowercase() {
        b'a' => c.is_ascii_alphabetic(),
        b'c' => c.is_ascii_control(),
        b'd' => c.is_ascii_digit(),
        b'g' => c.is_ascii_graphic(),
        b'l' => c.is_ascii_lowercase(),
        b'p' => c.is_ascii_punctuation(),
        b's' => matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r'),
        b'u' => c.is_ascii_uppercase(),
        b'w' => c.is_ascii_alphanumeric(),
        b'x' => c.is_ascii_hexdigit(),
        b'z' => c == 0,
        _ => return cl == c,
    };
    if cl.is_ascii_uppercase() {
        !res
    } else {
        res
    }
}

impl<'a> Matcher<'a> {
    fn new(src: &'a [u8], pat: &'a [u8], budget: &'a Budget) -> Self {
        Self {
            src,
            pat,
            depth: MAX_DEPTH,
            captures: Vec::new(),
            pending: 0,
            budget,
        }
    }

    /// The pattern byte at `p`, or 0 past the end (C reads the terminating zero there).
    fn at(&self, p: usize) -> u8 {
        self.pat.get(p).copied().unwrap_or(0)
    }

    /// Counts one step; charges the budget every [`CHARGE_EVERY`] steps.
    fn step(&mut self) -> Result<(), LuaError> {
        self.pending += 1;
        if self.pending >= CHARGE_EVERY {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), LuaError> {
        let steps = std::mem::take(&mut self.pending);
        self.budget.charge(steps)
    }

    /// Counts the work of reading `bytes` bytes `times` times.
    fn read(&mut self, bytes: usize, times: u64) {
        self.pending += bytes as u64 * times / BYTES_PER_STEP;
    }

    /// Starts a new attempt at another position.
    fn reset(&mut self) {
        self.captures.clear();
        self.depth = MAX_DEPTH;
    }

    /// The index after the single-character class at `p`.
    fn class_end(&self, mut p: usize) -> Result<usize, LuaError> {
        let c = self.at(p);
        p += 1;
        if c == ESC {
            if p >= self.pat.len() {
                return Err(fail("malformed pattern (ends with '%')"));
            }
            return Ok(p + 1);
        }
        if c == b'[' {
            if self.at(p) == b'^' {
                p += 1;
            }
            loop {
                if p >= self.pat.len() {
                    return Err(fail("malformed pattern (missing ']')"));
                }
                let cc = self.pat[p];
                p += 1;
                if cc == ESC && p < self.pat.len() {
                    p += 1;
                }
                if self.at(p) == b']' {
                    return Ok(p + 1);
                }
            }
        }
        Ok(p)
    }

    /// Whether `c` is in the set `[...]` that starts at `p` and whose `]` is at `end`.
    fn in_set(&self, c: u8, mut p: usize, end: usize) -> bool {
        let mut yes = true;
        if self.at(p + 1) == b'^' {
            yes = false;
            p += 1;
        }
        loop {
            p += 1;
            if p >= end {
                return !yes;
            }
            if self.at(p) == ESC {
                p += 1;
                if class(c, self.at(p)) {
                    return yes;
                }
            } else if self.at(p + 1) == b'-' && p + 2 < end {
                p += 2;
                if self.at(p - 2) <= c && c <= self.at(p) {
                    return yes;
                }
            } else if self.at(p) == c {
                return yes;
            }
        }
    }

    /// Whether the subject byte at `s` matches the class from `p` to `ep`.
    fn single(&self, s: usize, p: usize, ep: usize) -> bool {
        let Some(&c) = self.src.get(s) else {
            return false;
        };
        match self.at(p) {
            b'.' => true,
            ESC => class(c, self.at(p + 1)),
            b'[' => self.in_set(c, p, ep - 1),
            other => other == c,
        }
    }

    fn do_match(&mut self, s: usize, p: usize) -> Found {
        if self.depth == 0 {
            return Err(fail("pattern too complex"));
        }
        self.depth -= 1;
        let result = self.match_here(s, p);
        self.depth += 1;
        result
    }

    fn match_here(&mut self, mut s: usize, mut p: usize) -> Found {
        loop {
            self.step()?;
            if p == self.pat.len() {
                return Ok(Some(s));
            }
            match self.at(p) {
                b'(' => {
                    return if self.at(p + 1) == b')' {
                        self.start_capture(s, p + 2, Len::Position)
                    } else {
                        self.start_capture(s, p + 1, Len::Unfinished)
                    };
                }
                b')' => return self.end_capture(s, p + 1),
                b'$' if p + 1 == self.pat.len() => {
                    return Ok((s == self.src.len()).then_some(s));
                }
                ESC if self.at(p + 1) == b'b' => match self.balance(s, p + 2)? {
                    Some(next) => {
                        s = next;
                        p += 4;
                        continue;
                    }
                    None => return Ok(None),
                },
                ESC if self.at(p + 1) == b'f' => {
                    p += 2;
                    if self.at(p) != b'[' {
                        return Err(fail("missing '[' after '%f' in pattern"));
                    }
                    let ep = self.class_end(p)?;
                    self.read(ep - p, 3);
                    let before = if s == 0 { 0 } else { self.src[s - 1] };
                    let here = self.src.get(s).copied().unwrap_or(0);
                    if !self.in_set(before, p, ep - 1) && self.in_set(here, p, ep - 1) {
                        p = ep;
                        continue;
                    }
                    return Ok(None);
                }
                ESC if self.at(p + 1).is_ascii_digit() => {
                    match self.back_reference(s, self.at(p + 1))? {
                        Some(next) => {
                            s = next;
                            p += 2;
                            continue;
                        }
                        None => return Ok(None),
                    }
                }
                _ => {}
            }
            let ep = self.class_end(p)?;
            self.read(ep - p, 2);
            let quantifier = self.at(ep);
            if !self.single(s, p, ep) {
                if matches!(quantifier, b'*' | b'?' | b'-') {
                    p = ep + 1;
                    continue;
                }
                return Ok(None);
            }
            match quantifier {
                b'?' => {
                    if let Some(end) = self.do_match(s + 1, ep + 1)? {
                        return Ok(Some(end));
                    }
                    p = ep + 1;
                }
                b'+' => return self.max_expand(s + 1, p, ep),
                b'*' => return self.max_expand(s, p, ep),
                b'-' => return self.min_expand(s, p, ep),
                _ => {
                    s += 1;
                    p = ep;
                }
            }
        }
    }

    fn max_expand(&mut self, s: usize, p: usize, ep: usize) -> Found {
        let mut i = 0;
        while self.single(s + i, p, ep) {
            self.step()?;
            self.read(ep - p, 1);
            i += 1;
        }
        loop {
            if let Some(end) = self.do_match(s + i, ep + 1)? {
                return Ok(Some(end));
            }
            if i == 0 {
                return Ok(None);
            }
            i -= 1;
        }
    }

    fn min_expand(&mut self, mut s: usize, p: usize, ep: usize) -> Found {
        loop {
            if let Some(end) = self.do_match(s, ep + 1)? {
                return Ok(Some(end));
            }
            self.read(ep - p, 1);
            if self.single(s, p, ep) {
                s += 1;
            } else {
                return Ok(None);
            }
        }
    }

    fn start_capture(&mut self, s: usize, p: usize, len: Len) -> Found {
        if self.captures.len() >= MAX_CAPTURES {
            return Err(fail("too many captures"));
        }
        self.captures.push((s, len));
        let result = self.do_match(s, p)?;
        if result.is_none() {
            self.captures.pop();
        }
        Ok(result)
    }

    fn end_capture(&mut self, s: usize, p: usize) -> Found {
        let Some(open) = self
            .captures
            .iter()
            .rposition(|(_, len)| *len == Len::Unfinished)
        else {
            return Err(fail("invalid pattern capture"));
        };
        self.captures[open].1 = Len::Bytes(s - self.captures[open].0);
        let result = self.do_match(s, p)?;
        if result.is_none() {
            self.captures[open].1 = Len::Unfinished;
        }
        Ok(result)
    }

    fn balance(&mut self, mut s: usize, p: usize) -> Found {
        if p + 1 >= self.pat.len() {
            return Err(fail("malformed pattern (missing arguments to '%b')"));
        }
        let (open, close) = (self.pat[p], self.pat[p + 1]);
        if self.src.get(s) != Some(&open) {
            return Ok(None);
        }
        let mut depth = 1;
        s += 1;
        while let Some(&c) = self.src.get(s) {
            self.step()?;
            if c == close {
                depth -= 1;
                if depth == 0 {
                    return Ok(Some(s + 1));
                }
            } else if c == open {
                depth += 1;
            }
            s += 1;
        }
        Ok(None)
    }

    fn back_reference(&mut self, s: usize, digit: u8) -> Found {
        let index = usize::from(digit).wrapping_sub(usize::from(b'1'));
        let (start, len) = match self.captures.get(index) {
            Some(&(start, Len::Bytes(len))) => (start, len),
            Some(&(_, Len::Position)) => return Ok(None),
            _ => return Err(capture_index(index)),
        };
        self.pending += len as u64;
        let wanted = &self.src[start..start + len];
        Ok(self
            .src
            .get(s..s + len)
            .is_some_and(|here| here == wanted)
            .then_some(s + len))
    }

    /// The value of capture `index` of the match `s..e` (the whole match when the pattern has
    /// no capture and `index` is 0).
    fn capture(&self, lua: &Lua, index: usize, s: usize, e: usize) -> mlua::Result<Value> {
        match self.captures.get(index) {
            None if index == 0 => Ok(Value::String(lua.create_string(&self.src[s..e])?)),
            None => Err(capture_index(index)),
            Some(&(_, Len::Unfinished)) => Err(fail("unfinished capture")),
            Some(&(start, Len::Position)) => Ok(Value::Integer(position(start))),
            Some(&(start, Len::Bytes(len))) => Ok(Value::String(
                lua.create_string(&self.src[start..start + len])?,
            )),
        }
    }

    /// Every capture of the match, or the whole match when there is none and `whole`.
    fn all(&self, lua: &Lua, s: usize, e: usize, whole: bool) -> mlua::Result<Vec<Value>> {
        let count = if self.captures.is_empty() && whole {
            1
        } else {
            self.captures.len()
        };
        (0..count).map(|i| self.capture(lua, i, s, e)).collect()
    }
}

fn capture_index(index: usize) -> LuaError {
    fail(&format!("invalid capture index %{}", index.wrapping_add(1)))
}

/// A 0-based byte position as Lua's 1-based integer.
fn position(at: usize) -> i64 {
    i64::try_from(at).map_or(i64::MAX, |v| v + 1)
}

/// The text of argument `n` of `name` (a string, or a number made into one).
fn text(lua: &Lua, value: Value, n: usize, name: &str) -> mlua::Result<LuaString> {
    let kind = value.type_name();
    lua.coerce_string(value)?.ok_or_else(|| {
        fail(&format!(
            "bad argument #{n} to '{name}' (string expected, got {kind})"
        ))
    })
}

/// Optional integer argument `n` of `name`.
fn integer(
    (lua, budget): (&Lua, &Budget),
    value: Value,
    n: usize,
    name: &str,
    default: i64,
) -> mlua::Result<i64> {
    if value.is_nil() {
        return Ok(default);
    }
    let kind = value.type_name();
    if let Value::String(text) = &value {
        budget.charge_bytes(text.as_bytes().len())?;
    }
    lua.coerce_integer(value)?.ok_or_else(|| {
        let reason = if kind == "number" || kind == "string" {
            "number has no integer representation".to_owned()
        } else {
            format!("number expected, got {kind}")
        };
        fail(&format!("bad argument #{n} to '{name}' ({reason})"))
    })
}

/// The 0-based start of a search from Lua's `init` (negative counts from the end).
fn start(init: i64, len: usize) -> usize {
    let len_i = i64::try_from(len).unwrap_or(i64::MAX);
    let one_based = if init > 0 {
        init
    } else if init == 0 || init < -len_i {
        1
    } else {
        len_i + init + 1
    };
    usize::try_from(one_based - 1).unwrap_or(usize::MAX)
}

/// The pattern without its `^` and whether it had one.
fn anchored(pat: &[u8]) -> (&[u8], bool) {
    match pat.split_first() {
        Some((b'^', rest)) => (rest, true),
        _ => (pat, false),
    }
}

/// The first place of the plain text `pat` in `src` from `from` on, each compared byte paid.
fn plain_find(budget: &Budget, src: &[u8], pat: &[u8], from: usize) -> Found {
    let mut paid = Matcher::new(src, pat, budget);
    for at in from..=src.len() {
        paid.step()?;
        let here = &src[at..];
        if here.len() < pat.len() {
            break;
        }
        let same = here.iter().zip(pat).take_while(|(a, b)| a == b).count();
        paid.read(same, 1);
        if same == pat.len() {
            paid.flush()?;
            return Ok(Some(at));
        }
    }
    paid.flush()?;
    Ok(None)
}

/// `string.find` (`find` true) and `string.match`.
fn find_aux(
    lua: &Lua,
    budget: &Budget,
    args: Variadic<Value>,
    find: bool,
) -> mlua::Result<Variadic<Value>> {
    let name = if find { "find" } else { "match" };
    let mut args = args.into_iter();
    let src = text(lua, args.next().unwrap_or(Value::Nil), 1, name)?;
    let pat = text(lua, args.next().unwrap_or(Value::Nil), 2, name)?;
    let init = integer((lua, budget), args.next().unwrap_or(Value::Nil), 3, name, 1)?;
    let plain = args
        .next()
        .is_some_and(|v| v.as_boolean() != Some(false) && !v.is_nil());
    let (src, pat) = (src.as_bytes(), pat.as_bytes());
    budget.charge_bytes(pat.len())?;
    let init = start(init, src.len());
    if init > src.len() {
        return Ok(Variadic::from_iter([Value::Nil]));
    }
    if find && (plain || !pat.iter().any(|b| SPECIALS.contains(b))) {
        return Ok(match plain_find(budget, &src, &pat, init)? {
            Some(at) => Variadic::from_iter([
                Value::Integer(position(at)),
                Value::Integer(position(at + pat.len()) - 1),
            ]),
            None => Variadic::from_iter([Value::Nil]),
        });
    }
    let (pat, anchor) = anchored(&pat);
    let mut m = Matcher::new(&src, pat, budget);
    let mut s = init;
    loop {
        m.reset();
        if let Some(e) = m.do_match(s, 0)? {
            m.flush()?;
            let mut out = Vec::new();
            if find {
                out.push(Value::Integer(position(s)));
                out.push(Value::Integer(position(e) - 1));
                out.extend(m.all(lua, s, e, false)?);
            } else {
                out = m.all(lua, s, e, true)?;
            }
            return Ok(Variadic::from_iter(out));
        }
        s += 1;
        if s > src.len() || anchor {
            break;
        }
    }
    m.flush()?;
    Ok(Variadic::from_iter([Value::Nil]))
}

/// The text, the pattern and the first place of a `gmatch`.
fn gmatch_first(
    lua: &Lua,
    budget: &Budget,
    args: Variadic<Value>,
) -> mlua::Result<(LuaString, LuaString, usize)> {
    let mut args = args.into_iter();
    let src = text(lua, args.next().unwrap_or(Value::Nil), 1, "gmatch")?;
    let pat = text(lua, args.next().unwrap_or(Value::Nil), 2, "gmatch")?;
    let init = integer(
        (lua, budget),
        args.next().unwrap_or(Value::Nil),
        3,
        "gmatch",
        1,
    )?;
    let len = src.as_bytes().len();
    let at = start(init, len).min(len + 1);
    Ok((src, pat, at))
}

/// One turn of a `gmatch` from the place `at`, after a match that ended at `last`: where this one
/// ends, then the captures; past the text and no captures at the end.
fn gmatch_step(
    lua: &Lua,
    budget: &Budget,
    (src, pat, mut at, last): (LuaString, LuaString, usize, Option<usize>),
) -> mlua::Result<Variadic<Value>> {
    let (src, pat) = (src.as_bytes(), pat.as_bytes());
    let mut m = Matcher::new(&src, &pat, budget);
    while at <= src.len() {
        m.reset();
        match m.do_match(at, 0)? {
            Some(e) if Some(e) != last => {
                m.flush()?;
                let mut out = m.all(lua, at, e, true)?;
                out.insert(0, e.into_lua(lua)?);
                return Ok(Variadic::from_iter(out));
            }
            _ => at += 1,
        }
    }
    m.flush()?;
    Ok(Variadic::from_iter([at.into_lua(lua)?]))
}

/// Puts the own `find`, `match`, `gmatch` and `gsub` in `string` (the table the string
/// metatable's `__index` also reaches), charging `budget`; `memory` bounds a `gsub` result.
pub(crate) fn install(
    lua: &Lua,
    string: &Table,
    budget: &Arc<Budget>,
    memory: usize,
) -> mlua::Result<()> {
    let b = Arc::clone(budget);
    string.raw_set(
        "find",
        lua.create_function(move |lua, args| find_aux(lua, &b, args, true))?,
    )?;
    let b = Arc::clone(budget);
    string.raw_set(
        "match",
        lua.create_function(move |lua, args| find_aux(lua, &b, args, false))?,
    )?;
    let b = Arc::clone(budget);
    let step = lua.create_function(move |lua, args| gmatch_step(lua, &b, args))?;
    let b = Arc::clone(budget);
    let first = lua.create_function(move |lua, args| gmatch_first(lua, &b, args))?;
    let gmatch: Value = lua.load(GMATCH).set_name("=sandbox").call((first, step))?;
    string.raw_set("gmatch", gmatch)?;
    let b = Arc::clone(budget);
    string.raw_set(
        "gsub",
        lua.create_function(move |lua, args| gsub(lua, &b, memory, args))?,
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "pattern_tests.rs"]
mod tests;
