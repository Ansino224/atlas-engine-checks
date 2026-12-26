//! `string.gsub`: the matches of the parent module, and the text they make, which is written only
//! where it is paid and has its room.

use mlua::{Error as LuaError, Lua, LuaString, Value, Variadic};

use super::{anchored, fail, integer, position, text, Matcher, ESC};
use crate::sandbox::Budget;

/// Bytes written before they are charged together.
const PAY_EVERY: usize = 4096; // fixed: keeps the shared counter off the short copies

/// The text a `gsub` builds: every byte of it is paid, and has its room inside the
/// memory limit before it is written.
struct Built<'a> {
    text: Vec<u8>,
    /// Bytes written since the last charge.
    unpaid: usize,
    lua: &'a Lua,
    budget: &'a Budget,
    memory: usize,
    /// How long `text` may be, as of the last look at the memory in use.
    room: usize,
}

impl Built<'_> {
    fn push(&mut self, bytes: &[u8]) -> mlua::Result<()> {
        self.unpaid += bytes.len();
        if self.unpaid >= PAY_EVERY {
            self.pay()?;
        }
        let len = self.text.len().saturating_add(bytes.len());
        if len > self.room {
            self.look();
            if len > self.room {
                // What is in use may be garbage; Lua too collects before it refuses.
                self.budget.charge_bytes(self.lua.used_memory())?;
                self.lua.gc_collect()?;
                self.look();
            }
            if len > self.room {
                return Err(LuaError::MemoryError("not enough memory".to_owned()));
            }
        }
        self.text.extend_from_slice(bytes);
        Ok(())
    }

    fn pay(&mut self) -> mlua::Result<()> {
        self.budget.charge_bytes(std::mem::take(&mut self.unpaid))
    }

    /// Reads the room again: what Lua code took since the last look counts.
    fn look(&mut self) {
        self.room = self.memory.saturating_sub(self.lua.used_memory());
    }
}

/// `string.gsub`.
pub(super) fn gsub(
    lua: &Lua,
    budget: &Budget,
    memory: usize,
    args: Variadic<Value>,
) -> mlua::Result<(LuaString, i64)> {
    let mut args = args.into_iter();
    let src = text(lua, args.next().unwrap_or(Value::Nil), 1, "gsub")?;
    let pat = text(lua, args.next().unwrap_or(Value::Nil), 2, "gsub")?;
    let repl = args.next().unwrap_or(Value::Nil);
    if !matches!(
        repl,
        Value::Integer(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Table(_)
            | Value::Function(_)
    ) {
        return Err(fail(&format!(
            "bad argument #3 to 'gsub' (string/function/table expected, got {})",
            repl.type_name()
        )));
    }
    let (src, pat) = (src.as_bytes(), pat.as_bytes());
    let most = integer(
        (lua, budget),
        args.next().unwrap_or(Value::Nil),
        4,
        "gsub",
        position(src.len()),
    )?;
    let repl_text = match &repl {
        Value::Integer(_) | Value::Number(_) | Value::String(_) => lua
            .coerce_string(repl.clone())?
            .map(|s| s.as_bytes().to_vec()),
        _ => None,
    };
    budget.charge_bytes(repl_text.as_ref().map_or(0, Vec::len))?;
    let (pat, anchor) = anchored(&pat);
    let mut m = Matcher::new(&src, pat, budget);
    let mut out = Built {
        text: Vec::new(),
        unpaid: 0,
        lua,
        budget,
        memory,
        room: 0,
    };
    let (mut s, mut last, mut count) = (0_usize, None, 0_i64);
    while count < most {
        m.reset();
        match m.do_match(s, 0)? {
            Some(e) if Some(e) != last => {
                count += 1;
                m.flush()?;
                match &repl_text {
                    Some(text) => add_text(&m, text, s, e, &mut out)?,
                    None => add_value(&m, &repl, s, e, &mut out)?,
                }
                out.look();
                s = e;
                last = Some(e);
            }
            _ if s < src.len() => {
                out.push(&src[s..=s])?;
                s += 1;
            }
            _ => break,
        }
        if anchor {
            break;
        }
    }
    m.flush()?;
    out.push(&src[s.min(src.len())..])?;
    out.pay()?;
    Ok((lua.create_string(&out.text)?, count))
}

/// Appends a replacement string with its `%0` to `%9` and `%%`.
fn add_text(
    m: &Matcher<'_>,
    text: &[u8],
    s: usize,
    e: usize,
    out: &mut Built<'_>,
) -> mlua::Result<()> {
    let mut parts = text.split(|b| *b == ESC);
    out.push(parts.next().unwrap_or_default())?;
    while let Some(part) = parts.next() {
        let Some((&d, plain)) = part.split_first() else {
            // Nothing between two escapes: `%%`, and the text after them is plain.
            let plain = parts.next();
            let plain = plain.ok_or_else(|| fail("invalid use of '%' in replacement string"))?;
            out.push(&[ESC])?;
            out.push(plain)?;
            continue;
        };
        match d {
            b'0' => out.push(&m.src[s..e])?,
            b'1'..=b'9' => match m.capture(out.lua, usize::from(d - b'1'), s, e)? {
                Value::String(capture) => out.push(&capture.as_bytes())?,
                Value::Integer(at) => out.push(at.to_string().as_bytes())?,
                _ => {}
            },
            _ => return Err(fail("invalid use of '%' in replacement string")),
        }
        out.push(plain)?;
    }
    Ok(())
}

/// Appends what a table or a function gives for the match (the match itself for `nil` or
/// `false`).
fn add_value(
    m: &Matcher<'_>,
    repl: &Value,
    s: usize,
    e: usize,
    out: &mut Built<'_>,
) -> mlua::Result<()> {
    let lua = out.lua;
    let value: Value = match repl {
        Value::Table(table) => {
            let key = m.capture(lua, 0, s, e)?;
            if let Value::String(text) = &key {
                out.budget.charge_bytes(text.as_bytes().len())?;
            }
            table.get(key)?
        }
        Value::Function(f) => f.call(Variadic::from_iter(m.all(lua, s, e, true)?))?,
        _ => Value::Nil,
    };
    match value {
        Value::Nil | Value::Boolean(false) => out.push(&m.src[s..e])?,
        Value::String(_) | Value::Integer(_) | Value::Number(_) => {
            if let Some(text) = lua.coerce_string(value)? {
                out.push(&text.as_bytes())?;
            }
        }
        other => {
            return Err(fail(&format!(
                "invalid replacement value (a {})",
                other.type_name()
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "replace_tests.rs"]
mod tests;
