//! The count of a script's steps, written into its text when it loads (LUA-2).
//!
//! Lua can call a hook every so many instructions, but while one is set it takes a detour at each
//! of them. So the text itself counts: at the start of each function, at each turn of a loop and
//! at each `goto` that goes back, it takes away what the statements there cost, about half a step
//! for a token. Whatever else a script does ends by itself.
//!
//! One instruction of Lua can also work by the length of its values, and nothing would see it:
//! - a comparison of two texts goes through a function that pays for them, unless one side is
//!   sure to be a literal, a number, a flag or nil;
//! - a `...` costs a step for each of its values wherever it stands, and a call at the end of a
//!   longer `return` pays for the values it hands on;
//! - the key of a read goes through a function that pays for a long text, under the same rule;
//! - what is written to a field or a global goes through a function too ([`places`]), as a new key
//!   may make Lua build the table again, and some keys of a metatable make it work by itself;
//! - the bounds of a numeric `for` are multiplied by one, so a text there is read as a number by
//!   the sandbox, which pays.
//!
//! Everything is put between the tokens of the script and on their lines, so an error names the
//! line it always did. The text is one that Lua compiled: this parser only finds the places, and
//! a text it cannot read to its end is refused.
//!
//! What the text uses, all in names no script may have: `__atlas_c`, the table of the state
//! ([`crate::sandbox`]), whose first entry is the steps left until the host looks; `__atlas_n`,
//! the steps of a loop not yet taken from it; `__atlas_k`, the number of values of `...`;
//! `__atlas_v`, a value that is written.

use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::locals::{tokens, Placed, Token};
use crate::sandbox::SLICE;

mod places;
mod values;

use places::Twice;
use values::Kind;

/// How the names of the count start.
const OURS: &str = "__atlas_"; // fixed: a name no script may have
/// The longest name or text that costs one token.
const LONG: usize = 256; // fixed: the bytes a call of the sandbox moves for nothing
/// Bytes of a longer one for a token.
const BYTES: usize = 8; // fixed: half of a step, as a token is

/// What is counted.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Count {
    /// All, for the text of a script.
    Script,
    /// The turns of loops only, for the text of the sandbox: its functions pay by themselves.
    Loops,
}

/// Why a text cannot be counted, with the line.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// It has a name that starts as ours do.
    Name(String, usize),
    /// This parser does not know what it reads. No text that Lua compiles is known to do this.
    Unread(usize),
}

/// The text of a function that takes the table of the count and returns the chunk of `text`,
/// which Lua compiles, with its count.
pub(crate) fn counted(text: &[u8], count: Count) -> Result<Vec<u8>, Refused> {
    let line = |at: usize| 1 + text.iter().take(at).filter(|b| **b == b'\n').count();
    let tokens = tokens(text);
    for (token, at, _) in &tokens {
        if let Token::Name(name) = token {
            if name.starts_with(OURS) {
                return Err(Refused::Name((*name).to_owned(), line(*at)));
            }
        }
    }
    let mut reader = Reader::new(&tokens, count);
    if reader.chunk().is_none() {
        let at = tokens.get(reader.at).map_or(text.len(), |(_, at, _)| *at);
        return Err(Refused::Unread(line(at)));
    }
    Ok(reader.write(text))
}

/// A place that needs a change unless its values are plain.
enum Site<'t> {
    /// The comparison with its operator at this token.
    Compare(&'static str, usize, Kind, Kind),
    /// A bound of a numeric `for`.
    Bound(Kind),
    /// The key of a read.
    Key(Kind),
    /// A write, to a key of this kind of what an error calls so.
    Write(Kind, String, Option<Twice<'t>>),
}

/// What the tokens of a function's or a loop's body cost, without those inside it.
#[derive(Clone, Copy, Default)]
struct Price {
    tokens: usize,
    /// How many times it uses `...`.
    dots: usize,
}

impl Price {
    /// The price as Lua text.
    fn text(self) -> String {
        let steps = (self.tokens / 2).max(1);
        match self.dots {
            0 => steps.to_string(),
            dots => format!("{steps}+{dots}*__atlas_k"),
        }
    }
}

struct Label {
    /// Whether it is in a loop of its function.
    in_loop: bool,
    /// The count of the function up to it.
    spent: Price,
}

/// A function that is open.
#[derive(Default)]
struct Open<'t> {
    /// Its tokens so far, with those of its loops.
    spent: Price,
    /// Whether a loop of it is open.
    in_loop: bool,
    /// It has a variable to close, so a `return` of a call is no tail call.
    closes: bool,
    /// The labels in sight.
    labels: BTreeMap<&'t str, Label>,
    /// The `goto`s inside a loop whose label is still to come.
    waiting: BTreeMap<&'t str, Vec<usize>>,
}

struct Reader<'t> {
    tokens: &'t [Placed<'t>],
    at: usize,
    script: bool,
    functions: Vec<Open<'t>>,
    prices: Vec<Price>,
    /// The locals in sight by name, the last the inner one.
    names: BTreeMap<&'t str, Vec<usize>>,
    /// The names declared, in order.
    declared: Vec<&'t str>,
    /// Of each local, whether it has been given a value that is not plain.
    mixed: Vec<bool>,
    /// Of each local, how many functions are around it.
    around: Vec<usize>,
    /// The locals that are plain only while the first is: (this one, that one).
    needs: Vec<(usize, usize)>,
    sites: Vec<(usize, usize, Site<'t>)>,
    /// What goes before and after tokens for the statements.
    before: Vec<(usize, Cow<'static, str>)>,
    after: Vec<(usize, Cow<'static, str>)>,
    /// What stands in the place of tokens.
    instead: BTreeMap<usize, Cow<'static, str>>,
}

impl<'t> Reader<'t> {
    fn new(tokens: &'t [Placed<'t>], count: Count) -> Self {
        Self {
            tokens,
            at: 0,
            script: count == Count::Script,
            functions: Vec::new(),
            prices: Vec::new(),
            names: BTreeMap::new(),
            declared: Vec::new(),
            mixed: Vec::new(),
            around: Vec::new(),
            needs: Vec::new(),
            sites: Vec::new(),
            before: Vec::new(),
            after: Vec::new(),
            instead: BTreeMap::new(),
        }
    }

    fn token(&self) -> Option<Token<'t>> {
        self.tokens.get(self.at).map(|(token, ..)| *token)
    }

    fn is(&self, mark: &str) -> bool {
        self.token() == Some(Token::Mark(mark))
    }

    fn is_word(&self, word: &str) -> bool {
        self.token() == Some(Token::Word(word))
    }

    /// Goes past a token, which the innermost body pays for; its place.
    fn step(&mut self) -> Option<usize> {
        let (_, start, end) = self.tokens.get(self.at)?;
        let length = end - start;
        let tokens = if length > LONG { 1 + length / BYTES } else { 1 };
        self.pay(Price { tokens, dots: 0 });
        self.at += 1;
        Some(self.at - 1)
    }

    fn pay(&mut self, price: Price) {
        let dots = if self.script { price.dots } else { 0 };
        let prices = self.prices.last_mut().into_iter();
        let spent = self.functions.last_mut().map(|f| &mut f.spent);
        for sum in prices.chain(spent) {
            sum.tokens += price.tokens;
            sum.dots += dots;
        }
    }

    fn mark(&mut self, mark: &str) -> Option<usize> {
        if self.is(mark) {
            self.step()
        } else {
            None
        }
    }

    fn word(&mut self, word: &str) -> Option<usize> {
        if self.is_word(word) {
            self.step()
        } else {
            None
        }
    }

    fn name(&mut self) -> Option<&'t str> {
        let Some(Token::Name(name)) = self.token() else {
            return None;
        };
        self.step().map(|_| name)
    }

    /// Declares a local that starts with a value of `kind`.
    fn declare(&mut self, name: &'t str, kind: Kind) {
        let local = self.mixed.len();
        self.mixed.push(false);
        self.around.push(self.functions.len());
        self.names.entry(name).or_default().push(local);
        self.declared.push(name);
        self.give(local, kind);
    }

    fn local(&self, name: &str) -> Option<usize> {
        self.names
            .get(name)
            .and_then(|locals| locals.last().copied())
    }

    /// Forgets the locals declared since there were `count`.
    fn leave(&mut self, count: usize) {
        for name in self.declared.drain(count..) {
            if let Some(locals) = self.names.get_mut(name) {
                locals.pop();
            }
        }
    }

    /// The whole text.
    fn chunk(&mut self) -> Option<()> {
        self.functions.push(Open::default());
        self.prices.push(Price::default());
        self.block()?;
        (self.at == self.tokens.len()).then_some(())
    }

    /// A block and its scope.
    fn block(&mut self) -> Option<()> {
        let count = self.declared.len();
        self.statements(Self::nothing)?;
        self.leave(count);
        Some(())
    }

    /// Reads nothing: a block that ends where its statements do.
    #[expect(clippy::unnecessary_wraps, reason = "it stands where a reader does")]
    fn nothing(_: &mut Self) -> Option<()> {
        Some(())
    }

    /// The statements of a block, then what `end` reads with their locals in sight.
    fn statements(&mut self, end: fn(&mut Self) -> Option<()>) -> Option<()> {
        let start = self.at;
        let mut labels = Vec::new();
        while let Some(token) = self.token() {
            match token {
                Token::Word("end" | "else" | "elseif" | "until") => break,
                Token::Mark("::") => labels.push(self.label(start)?),
                _ => self.statement(token)?,
            }
        }
        end(self)?;
        if let Some(function) = self.functions.last_mut() {
            for label in labels {
                function.labels.remove(label);
            }
        }
        Some(())
    }

    /// A label of the block that starts at `block`.
    fn label(&mut self, block: usize) -> Option<&'t str> {
        self.mark("::")?;
        let name = self.name()?;
        self.mark("::")?;
        let function = self.functions.last_mut()?;
        let label = Label {
            in_loop: function.in_loop,
            spent: function.spent,
        };
        // A `goto` before the block is for another label of this name.
        if let Some(waiting) = function.waiting.get_mut(name) {
            while let Some(from) = waiting.pop_if(|from| *from >= block) {
                // It leaves its loop, and what that has not yet taken away.
                if !label.in_loop {
                    self.before.push((from, FLUSH.into()));
                }
            }
        }
        function.labels.insert(name, label);
        Some(name)
    }

    fn statement(&mut self, token: Token<'t>) -> Option<()> {
        match token {
            Token::Mark(";") => self.step().map(|_| ()),
            Token::Word("if") => {
                loop {
                    self.step()?;
                    self.expression(0)?;
                    self.word("then")?;
                    self.block()?;
                    if !self.is_word("elseif") {
                        break;
                    }
                }
                if self.word("else").is_some() {
                    self.block()?;
                }
                self.word("end").map(|_| ())
            }
            Token::Word("while") => {
                let outer = self.open_loop()?;
                self.prices.push(Price::default());
                self.expression(0)?;
                let body = self.word("do")?;
                self.block()?;
                self.count_turn(body)?;
                let end = self.word("end")?;
                self.close_loop(outer, end)
            }
            Token::Word("repeat") => {
                let outer = self.open_loop()?;
                let body = self.at - 1;
                self.prices.push(Price::default());
                let count = self.declared.len();
                self.statements(|reader| {
                    reader.word("until")?;
                    reader.expression(0).map(|_| ())
                })?;
                self.leave(count);
                self.count_turn(body)?;
                self.close_loop(outer, self.at - 1)
            }
            Token::Word("for") => self.for_loop(),
            Token::Word("do") => {
                self.step()?;
                self.block()?;
                self.word("end").map(|_| ())
            }
            Token::Word("function") => self.named_function(),
            Token::Word("local") => self.local_statement(),
            Token::Word("return") => self.return_statement(),
            Token::Word("break") => self.step().map(|_| ()),
            Token::Word("goto") => self.goto(),
            _ => self.assignment(),
        }
    }

    fn for_loop(&mut self) -> Option<()> {
        let outer = self.open_loop()?;
        let first = self.name()?;
        let count = self.declared.len();
        let body;
        if self.mark("=").is_some() {
            let bounds = self.list()?;
            body = self.word("do")?;
            if self.script {
                let bounds = bounds.into_iter();
                let sites = bounds.map(|b| (b.first, b.last, Site::Bound(b.kind)));
                self.sites.extend(sites);
            }
            self.declare(first, Kind::plain());
        } else {
            let mut names = vec![first];
            while self.mark(",").is_some() {
                names.push(self.name()?);
            }
            self.word("in")?;
            self.list()?;
            body = self.word("do")?;
            for name in names {
                self.declare(name, Kind::Any);
            }
        }
        // Its bounds are read once, so what is around the loop pays for them.
        self.prices.push(Price::default());
        self.block()?;
        self.leave(count);
        self.count_turn(body)?;
        let end = self.word("end")?;
        self.close_loop(outer, end)
    }

    /// Goes past the first word of a loop; whether it is an outermost one of its function, which
    /// has the local that the turns of all inside it are counted in.
    fn open_loop(&mut self) -> Option<bool> {
        let start = self.step()?;
        let function = self.functions.last_mut()?;
        let outer = !std::mem::replace(&mut function.in_loop, true);
        if outer {
            self.before.push((start, " do local __atlas_n=0 ".into()));
        }
        Some(outer)
    }

    /// The body of a loop is read: its count goes after the token that opens it.
    fn count_turn(&mut self, body: usize) -> Option<()> {
        let price = self.prices.pop()?;
        self.after.push((body, turn(price).into()));
        Some(())
    }

    /// After the last token of an outermost loop, what is left of its count is taken away.
    fn close_loop(&mut self, outer: bool, end: usize) -> Option<()> {
        if outer {
            self.after.push((end, format!("{FLUSH}end ").into()));
            self.functions.last_mut()?.in_loop = false;
        }
        Some(())
    }

    fn goto(&mut self) -> Option<()> {
        let at = self.step()?;
        let name = self.name()?;
        let function = self.functions.last_mut()?;
        let Some(label) = function.labels.get(name) else {
            if function.in_loop {
                function.waiting.entry(name).or_default().push(at);
            }
            return Some(());
        };
        let price = Price {
            tokens: function.spent.tokens - label.spent.tokens,
            dots: function.spent.dots - label.spent.dots,
        };
        // It goes back, so it is a turn.
        let text = match (function.in_loop, label.in_loop) {
            (true, true) => turn(price),
            (true, false) => format!("{FLUSH}{}", taken(price)),
            _ => taken(price),
        };
        self.before.push((at, text.into()));
        Some(())
    }

    fn local_statement(&mut self) -> Option<()> {
        self.step()?;
        if self.word("function").is_some() {
            let name = self.name()?;
            self.declare(name, Kind::Literal);
            return self.function(false);
        }
        let mut names = Vec::new();
        loop {
            names.push(self.name()?);
            if self.mark("<").is_some() {
                if self.name()? == "close" {
                    self.functions.last_mut()?.closes = true;
                }
                self.mark(">")?;
            }
            if self.mark(",").is_none() {
                break;
            }
        }
        if self.mark("=").is_none() {
            // They are nil.
            for name in names {
                self.declare(name, Kind::plain());
            }
            return Some(());
        }
        let mut values = self.list()?.into_iter();
        for name in names {
            let kind = values.next().map_or(Kind::Any, |value| value.kind);
            self.declare(name, kind);
        }
        Some(())
    }

    fn return_statement(&mut self) -> Option<()> {
        let at = self.step()?;
        let function = self.functions.last()?;
        let (in_loop, closes) = (function.in_loop, function.closes);
        if in_loop {
            self.before.push((at, FLUSH.into()));
        }
        let over = |t| {
            matches!(
                t,
                Token::Mark(";") | Token::Word("end" | "else" | "elseif" | "until")
            )
        };
        if self.token().is_none_or(over) {
            return Some(());
        }
        let values = self.list()?;
        let passes = values.len() > 1 || closes;
        if let (true, Some(last)) = (self.script && passes, values.last().filter(|v| v.call)) {
            // Not a tail call: the values are moved once more here.
            self.before.push((last.first, "__atlas_c.v(".into()));
            self.after.push((last.last, ")".into()));
        }
        Some(())
    }

    /// The parameters and the body of a function, from its `(`.
    fn function(&mut self, method: bool) -> Option<()> {
        self.functions.push(Open::default());
        self.prices.push(Price::default());
        let count = self.declared.len();
        if method {
            self.declare("self", Kind::Any);
        }
        self.mark("(")?;
        while !self.is(")") {
            if self.mark("...").is_none() {
                let name = self.name()?;
                self.declare(name, Kind::Any);
            }
            if self.mark(",").is_none() {
                break;
            }
        }
        let head = self.mark(")")?;
        self.block()?;
        self.word("end")?;
        self.leave(count);
        let price = self.prices.pop()?;
        let function = self.functions.pop()?;
        if self.script {
            self.after.push((head, entry(price, &function).into()));
        }
        Some(())
    }

    /// The text with the count of what was read.
    fn write(mut self, text: &[u8]) -> Vec<u8> {
        self.settle();
        // Of what goes at one token, the inner parts were read first: they stay the nearest.
        let (mut before, mut after) = (Vec::new(), Vec::new());
        for (first, last, site) in &self.sites {
            match site {
                Site::Compare(name, at, a, b) => {
                    if self.may_be_long(a) && self.may_be_long(b) {
                        before.push((*first, format!("(__atlas_c.{name}(").into()));
                        after.push((*last, "))".into()));
                        self.instead.insert(*at, ",".into());
                    }
                }
                Site::Bound(kind) => {
                    if self.may_be_long(kind) {
                        before.push((*first, "(".into()));
                        after.push((*last, ")*1 ".into()));
                    }
                }
                Site::Write(kind, of, twice) => match twice {
                    Some(twice) if self.is_plain(kind) => {
                        let (write, equal) = twice.text(self.tokens, text, of);
                        before.push((*first, " do local __atlas_v=".into()));
                        after.push((*last, write.into()));
                        let gone = (*first..=equal).map(|at| (at, "".into()));
                        self.instead.extend(gone);
                    }
                    _ => {
                        let writer = if self.is_plain(kind) { "f" } else { "s" };
                        before.push((*first, format!(" __atlas_c.{writer}(\"{of}\",").into()));
                        after.push((*last, ")".into()));
                    }
                },
                Site::Key(kind) => {
                    if self.may_be_long(kind) {
                        before.push((*first, "__atlas_c.i(".into()));
                        after.push((*last, ")".into()));
                    }
                }
            }
        }
        before.append(&mut self.before);
        before.reverse();
        after.append(&mut self.after);
        before.sort_by_key(|(at, _)| *at);
        after.sort_by_key(|(at, _): &(usize, Cow<'_, str>)| *at);
        let (mut before, mut after) = (before.into_iter().peekable(), after.into_iter().peekable());

        let mut out = b"local __atlas_c=... return function(...)".to_vec();
        if let (true, [price], [main]) = (self.script, &*self.prices, &*self.functions) {
            out.extend_from_slice(entry(*price, main).as_bytes());
        }
        let mut done = 0;
        for (n, (_, start, end)) in self.tokens.iter().enumerate() {
            out.extend_from_slice(text.get(done..*start).unwrap_or_default());
            while let Some((_, part)) = before.next_if(|(at, _)| *at == n) {
                out.extend_from_slice(part.as_bytes());
            }
            let token = text.get(*start..*end).unwrap_or_default();
            let token = self.instead.get(&n).map_or(token, |part| part.as_bytes());
            out.extend_from_slice(token);
            while let Some((_, part)) = after.next_if(|(at, _)| *at == n) {
                out.extend_from_slice(part.as_bytes());
            }
            done = *end;
        }
        out.extend_from_slice(text.get(done..).unwrap_or_default());
        out.extend_from_slice(b"\nend");
        out
    }
}

/// Takes the count of a loop from the table, where the loop is left.
const FLUSH: &str = " __atlas_c[1]=__atlas_c[1]-__atlas_n "; // fixed: part of the counted text

/// The count of one turn of a loop: a local, as nothing is faster.
fn turn(price: Price) -> String {
    let price = price.text();
    format!(
        " __atlas_n=__atlas_n+{price} if __atlas_n>{SLICE} then __atlas_n=__atlas_c.m(__atlas_n) end "
    )
}

/// The count of what has no loop around it.
fn taken(price: Price) -> String {
    let price = price.text();
    format!(" do local l=__atlas_c[1]-({price}) __atlas_c[1]=l if l<0 then __atlas_c.m(0) end end ")
}

/// The count at the start of a function that costs `price` without its loops.
fn entry(price: Price, function: &Open<'_>) -> String {
    let values = match function.spent.dots {
        0 => "",
        _ => " local __atlas_k=__atlas_c.k('#',...)",
    };
    format!("{values}{}", taken(price))
}

#[cfg(test)]
#[path = "steps_tests.rs"]
mod tests;
