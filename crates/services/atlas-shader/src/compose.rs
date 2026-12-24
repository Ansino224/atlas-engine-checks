//! The composer: WGSL modules joined through `import` lines, with `@if` items removed or kept.
//!
//! The syntax is a subset of WESL: a line `import <package>::<module>;` brings in a whole module
//! (once, before the module that imports it), and `@if(<condition>)` before a declaration or a
//! statement keeps it when the condition holds and removes it when it does not. A condition is
//! option names, `true`, `false`, `!`, `&&`, `||` and parentheses. Everything else is plain WGSL
//! and passes through unchanged, so a module without imports or `@if` composes to itself.
//!
//! An option may also be chosen later, by a constant of the pipeline or a value of the material
//! ([`Options::later`]): then `@if(<condition>) { .. }` inside a function becomes
//! `if (<condition>) { .. }`, and a declaration under such a condition stays.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{AtlasError, Diagnostic, Location, Result};

use crate::errors;
use crate::source_map::SourceMap;

/// Deepest nesting of `!` and parentheses in one condition.
const MAX_DEPTH: usize = 64; // fixed: far past any real condition, keeps a hostile one off the stack

/// The modules a shader may import, by name (`atlas::lit_common`).
#[derive(Clone, Debug, Default)]
pub struct Library {
    modules: BTreeMap<String, Module>,
}

#[derive(Clone, Debug)]
struct Module {
    file: String,
    text: String,
}

/// The options that are on and the ones chosen later; every other option name is off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    on: BTreeSet<String>,
    later: BTreeMap<String, String>,
}

impl Options {
    /// No option on.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The same options with `name` on.
    #[must_use]
    pub fn with(mut self, name: &str) -> Self {
        self.on.insert(name.to_owned());
        self
    }

    /// The same options with `name` on or off.
    pub(crate) fn with_if(self, name: &str, on: bool) -> Self {
        if on {
            self.with(name)
        } else {
            self
        }
    }

    /// The same options with `name` chosen when the shader runs, by the WGSL `expression`.
    #[must_use]
    pub fn later(mut self, name: &str, expression: &str) -> Self {
        self.later.insert(name.to_owned(), expression.to_owned());
        self
    }

    /// Whether `name` is on.
    #[must_use]
    pub fn is_on(&self, name: &str) -> bool {
        self.on.contains(name)
    }

    fn of(&self, name: &str) -> Truth {
        match self.later.get(name) {
            Some(expression) => Truth::Later(expression.clone()),
            None => Truth::Known(self.is_on(name)),
        }
    }
}

/// What a condition comes to: known now, or an expression of the shader.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Truth {
    Known(bool),
    Later(String),
}

impl Truth {
    /// `self || other` when `stops` is true, `self && other` when it is false: the value that
    /// decides alone.
    fn join(self, other: Self, stops: bool) -> Self {
        let sign = if stops { "||" } else { "&&" };
        match (self, other) {
            (Self::Known(known), rest) | (rest, Self::Known(known)) => {
                if known == stops {
                    Self::Known(stops)
                } else {
                    rest
                }
            }
            (Self::Later(a), Self::Later(b)) => Self::Later(format!("({a} {sign} {b})")),
        }
    }

    fn negated(self) -> Self {
        match self {
            Self::Known(known) => Self::Known(!known),
            Self::Later(expression) => Self::Later(format!("!({expression})")),
        }
    }
}

/// A composed shader: plain WGSL and the map of its lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Composed {
    text: String,
    map: SourceMap,
    named: BTreeSet<String>,
}

impl Composed {
    /// The composed WGSL.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The file and line of every composed line.
    #[must_use]
    pub fn source_map(&self) -> &SourceMap {
        &self.map
    }

    /// Every option name an `@if` of its modules has.
    #[must_use]
    pub fn named_options(&self) -> &BTreeSet<String> {
        &self.named
    }
}

/// A module after its scan: what it imports and the lines it keeps.
struct Prepared<'a> {
    file: &'a str,
    imports: Vec<(String, u32)>,
    lines: Vec<(String, u32)>,
    named: BTreeSet<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Visit {
    Open,
    Done,
}

impl Library {
    /// An empty library.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds (or replaces) the module `name`, read from `file`, with its text.
    pub fn add(&mut self, name: &str, file: &str, text: &str) {
        self.modules.insert(
            name.to_owned(),
            Module {
                file: file.to_owned(),
                text: text.to_owned(),
            },
        );
    }

    /// The file and the text of the module `name`.
    pub(crate) fn module(&self, name: &str) -> Option<(&str, &str)> {
        self.modules.get(name).map(|m| (&*m.file, &*m.text))
    }

    /// Every module, by name: its name, its file and its text.
    pub(crate) fn modules(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        let all = self.modules.iter();
        all.map(|(name, m)| (&**name, &*m.file, &*m.text))
    }

    /// Whether `file` is the file of a module of `package` (`project`, `atlas`).
    pub(crate) fn has_file(&self, package: &str, file: &str) -> bool {
        self.modules
            .iter()
            .any(|(name, m)| m.file == file && name.split("::").next() == Some(package))
    }

    /// Composes the module `root`: its imports first, each once, then the module.
    ///
    /// # Errors
    /// `ATL-SHADER-0001` for an unknown module or import, an import cycle or a malformed `@if`,
    /// at the file and line of the module where it is.
    pub fn compose(&self, root: &str, options: &Options) -> Result<Composed> {
        let mut seen = BTreeMap::new();
        let mut order = Vec::new();
        self.visit(root, None, options, &mut seen, &mut order)?;
        let mut text = String::new();
        let mut map = SourceMap::default();
        let mut named = BTreeSet::new();
        for module in order {
            named.extend(module.named);
            for (line, at) in module.lines {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(&line);
                map.push(module.file, at);
            }
        }
        Ok(Composed { text, map, named })
    }

    fn visit<'a>(
        &'a self,
        name: &str,
        from: Option<(&str, u32)>,
        options: &Options,
        seen: &mut BTreeMap<&'a str, Visit>,
        order: &mut Vec<Prepared<'a>>,
    ) -> Result<()> {
        let (file, line) = from.unwrap_or((name, 0));
        let Some((key, module)) = self.modules.get_key_value(name) else {
            return Err(compose_error(file, line, format!("no module `{name}`")));
        };
        match seen.get(key.as_str()) {
            Some(Visit::Done) => return Ok(()),
            Some(Visit::Open) => {
                return Err(compose_error(
                    file,
                    line,
                    format!("import cycle through `{name}`"),
                ))
            }
            None => {}
        }
        seen.insert(key, Visit::Open);
        let prepared = prepare(&module.file, &module.text, options)?;
        for (import, at) in &prepared.imports {
            self.visit(import, Some((&module.file, *at)), options, seen, order)?;
        }
        seen.insert(key, Visit::Done);
        order.push(prepared);
        Ok(())
    }
}

/// The modules the text of a module imports, in order; none for a text whose `@if` or `import`
/// is malformed, which composing it reports.
#[must_use]
pub fn imports_of(text: &str) -> Vec<String> {
    prepare("", text, &Options::new()).map_or_else(
        |_| Vec::new(),
        |module| module.imports.into_iter().map(|(name, _)| name).collect(),
    )
}

/// The file of a project's module: `project::a::b` is `shaders/a/b.wgsl`. `None` for a module of
/// another package.
#[must_use]
pub fn project_module_file(name: &str) -> Option<String> {
    let inner = name.strip_prefix("project::")?;
    Some(format!("shaders/{}.wgsl", inner.replace("::", "/")))
}

/// `ATL-SHADER-0001` at `file:line`.
pub(crate) fn compose_error(file: &str, line: u32, reason: String) -> AtlasError {
    AtlasError::coded(
        Diagnostic::new(
            &errors::COMPOSE,
            &[
                ("file", file.to_owned()),
                ("line", line.to_string()),
                ("reason", reason),
            ],
        )
        .at(Location::new(file, line, 1)),
    )
}

/// The byte offsets where each line starts.
struct Lines(Vec<usize>);

impl Lines {
    fn of(text: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        Self(starts)
    }

    /// The 1-based line of a byte offset.
    fn at(&self, offset: usize) -> u32 {
        u32::try_from(self.0.partition_point(|&s| s <= offset)).unwrap_or(u32::MAX)
    }
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The end of the comment starting at `i`, or `i` when no comment starts there.
pub(crate) fn skip_comment(b: &[u8], i: usize) -> usize {
    match (b.get(i), b.get(i + 1)) {
        (Some(b'/'), Some(b'/')) => b[i..]
            .iter()
            .position(|&c| c == b'\n')
            .map_or(b.len(), |n| i + n),
        (Some(b'/'), Some(b'*')) => {
            let (mut k, mut depth) = (i + 2, 1usize);
            while k < b.len() && depth > 0 {
                match (b[k], b.get(k + 1)) {
                    (b'/', Some(b'*')) => (depth, k) = (depth + 1, k + 2),
                    (b'*', Some(b'/')) => (depth, k) = (depth - 1, k + 2),
                    _ => k += 1,
                }
            }
            k
        }
        _ => i,
    }
}

/// Scans one module: finds its imports, evaluates its `@if` items and keeps the lines left.
fn prepare<'a>(file: &'a str, text: &str, options: &Options) -> Result<Prepared<'a>> {
    let b = text.as_bytes();
    let lines = Lines::of(text);
    let mut keep = vec![true; b.len()];
    let mut imports = Vec::new();
    let mut import_lines = BTreeSet::new();
    // What takes the place of an `@if` whose option is chosen later, by its offset.
    let mut written: BTreeMap<usize, String> = BTreeMap::new();
    let mut named = BTreeSet::new();
    let mut braces = 0_usize;
    let fail = |at: usize, reason: String| compose_error(file, lines.at(at), reason);
    let (mut i, mut line_start) = (0, true);
    while i < b.len() {
        let after_comment = skip_comment(b, i);
        if after_comment > i {
            (i, line_start) = (after_comment, false);
            continue;
        }
        let c = b[i];
        if c == b'\n' {
            (i, line_start) = (i + 1, true);
        } else if c.is_ascii_whitespace() {
            i += 1;
        } else if c == b'@'
            && b[i + 1..].starts_with(b"if")
            && !b.get(i + 3).is_some_and(|&n| is_ident(n))
        {
            let (close, truth) =
                condition(b, i, options, &mut named).map_err(|reason| fail(i, reason))?;
            let whole =
                || item_end(b, close).ok_or_else(|| fail(i, "the `@if` item has no end".into()));
            let end = match truth {
                Truth::Known(true) => close,
                Truth::Known(false) => whole()?,
                // A declaration may be needed, so it stays.
                Truth::Later(_) if braces == 0 => close,
                Truth::Later(expression) => {
                    let start = next_token(b, close);
                    let block = b.get(start) == Some(&b'{') && whole()? == block_end(b, start);
                    if !block {
                        return Err(fail(i, LATER_NEEDS_BLOCK.to_owned()));
                    }
                    written.insert(i, format!("if ({expression})"));
                    close
                }
            };
            for (kept, &byte) in keep[i..end].iter_mut().zip(&b[i..end]) {
                *kept = byte == b'\n';
            }
            (i, line_start) = (end, false);
        } else if line_start
            && b[i..].starts_with(b"import")
            && b.get(i + 6).is_some_and(u8::is_ascii_whitespace)
        {
            let end = b[i..]
                .iter()
                .position(|&n| n == b'\n')
                .map_or(b.len(), |n| i + n);
            let name = import_name(&text[i + 6..end]).ok_or_else(|| {
                fail(
                    i,
                    format!(
                        "`{}` is not `import <package>::<module>;`",
                        text[i..end].trim()
                    ),
                )
            })?;
            imports.push((name.to_owned(), lines.at(i)));
            import_lines.insert(lines.at(i));
            (i, line_start) = (end, false);
        } else {
            match c {
                b'{' => braces += 1,
                b'}' => braces = braces.saturating_sub(1),
                _ => {}
            }
            (i, line_start) = (i + 1, false);
        }
    }
    Ok(Prepared {
        file,
        imports,
        lines: kept_lines(text, &keep, &import_lines, &written),
        named,
    })
}

/// The lines of `text` that are left, with their numbers: without the bytes `keep` says no to,
/// the lines of the imports, and with what is `written` in the place of an `@if`.
fn kept_lines(
    text: &str,
    keep: &[bool],
    import_lines: &BTreeSet<u32>,
    written: &BTreeMap<usize, String>,
) -> Vec<(String, u32)> {
    let b = text.as_bytes();
    let mut kept_lines = Vec::new();
    let mut offset = 0;
    for (index, original) in text.split_inclusive('\n').enumerate() {
        let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
        let range = offset..offset + original.len();
        offset = range.end;
        if import_lines.contains(&number) {
            continue;
        }
        if keep[range.clone()].iter().all(|&k| k) {
            kept_lines.push((original.to_owned(), number));
            continue;
        }
        // What an `@if` removed before the rest of its line leaves its width, so a column of the
        // composed line is the one of the file; after an `if` written in its place it is not.
        let mut kept = Vec::with_capacity(range.len());
        let mut over = 0_usize;
        for k in range {
            if let Some(text) = written.get(&k) {
                kept.extend_from_slice(text.as_bytes());
                over = text.len();
            }
            if keep[k] {
                kept.push(b[k]);
            } else if over > 0 {
                over -= 1;
            } else {
                kept.push(b' ');
            }
        }
        let kept = String::from_utf8_lossy(&kept);
        let kept = kept.trim_end();
        if !kept.is_empty() {
            let end = if original.ends_with('\n') { "\n" } else { "" };
            kept_lines.push((format!("{kept}{end}"), number));
        }
    }
    kept_lines
}

/// The module name of an import line after `import`: `a::b;` with only space after the `;`.
fn import_name(rest: &str) -> Option<&str> {
    let (name, tail) = rest.split_once(';')?;
    let name = name.trim();
    let valid = name.contains("::")
        && name
            .split("::")
            .all(|part| !part.is_empty() && part.bytes().all(is_ident));
    (valid && tail.trim().is_empty()).then_some(name)
}

/// Why an `@if` whose option is chosen later is refused.
const LATER_NEEDS_BLOCK: &str = "this option is not `static`, so it is chosen when the shader runs: inside a function write `@if(..) { .. }`, with no `else` after it, or give the option `mode: \"static\", pinned: true`"; // fixed: the words of a message

/// Reads the `@if(...)` at `at`: the offset after its `)` and what the condition comes to. The
/// option names it has go into `named`.
fn condition(
    b: &[u8],
    at: usize,
    options: &Options,
    named: &mut BTreeSet<String>,
) -> std::result::Result<(usize, Truth), String> {
    let mut k = at + 3;
    while b.get(k).is_some_and(u8::is_ascii_whitespace) {
        k += 1;
    }
    if b.get(k) != Some(&b'(') {
        return Err("`@if` needs a condition in parentheses".into());
    }
    let open = k;
    let mut depth = 0usize;
    let close = loop {
        match b.get(k) {
            None => return Err("the `@if` condition has no closing parenthesis".into()),
            Some(b'(') => depth += 1,
            Some(b')') => {
                depth -= 1;
                if depth == 0 {
                    break k;
                }
            }
            Some(_) => {}
        }
        k += 1;
    };
    let text = String::from_utf8_lossy(&b[open + 1..close]).into_owned();
    let mut parser = Condition {
        tokens: tokens(&text).ok_or_else(|| format!("`{text}` is not a condition"))?,
        at: 0,
        options,
        named,
    };
    let value = parser.or(0);
    match value {
        Some(v) if parser.at == parser.tokens.len() => Ok((close + 1, v)),
        _ => Err(format!("`{}` is not a condition", text.trim())),
    }
}

fn tokens(text: &str) -> Option<Vec<String>> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c == b'(' || c == b')' || c == b'!' {
            out.push((c as char).to_string());
            i += 1;
        } else if b[i..].starts_with(b"&&") || b[i..].starts_with(b"||") {
            out.push(text[i..i + 2].to_owned());
            i += 2;
        } else if is_ident(c) {
            let n = b[i..].iter().take_while(|&&n| is_ident(n)).count();
            out.push(text[i..i + n].to_owned());
            i += n;
        } else {
            return None;
        }
    }
    Some(out)
}

/// A recursive-descent reader of one condition: `or := and ('||' and)*`,
/// `and := not ('&&' not)*`, `not := '!' not | '(' or ')' | name`.
struct Condition<'a> {
    tokens: Vec<String>,
    at: usize,
    options: &'a Options,
    named: &'a mut BTreeSet<String>,
}

impl Condition<'_> {
    fn eat(&mut self, token: &str) -> bool {
        let found = self.tokens.get(self.at).is_some_and(|t| t == token);
        if found {
            self.at += 1;
        }
        found
    }

    fn or(&mut self, depth: usize) -> Option<Truth> {
        let mut value = self.and(depth)?;
        while self.eat("||") {
            value = value.join(self.and(depth)?, true);
        }
        Some(value)
    }

    fn and(&mut self, depth: usize) -> Option<Truth> {
        let mut value = self.not(depth)?;
        while self.eat("&&") {
            value = value.join(self.not(depth)?, false);
        }
        Some(value)
    }

    fn not(&mut self, depth: usize) -> Option<Truth> {
        if depth > MAX_DEPTH {
            return None;
        }
        if self.eat("!") {
            return self.not(depth + 1).map(Truth::negated);
        }
        if self.eat("(") {
            let value = self.or(depth + 1)?;
            return self.eat(")").then_some(value);
        }
        let token = self.tokens.get(self.at)?;
        if !token.bytes().all(is_ident) || token.as_bytes()[0].is_ascii_digit() {
            return None;
        }
        self.at += 1;
        Some(match token.as_str() {
            "true" => Truth::Known(true),
            "false" => Truth::Known(false),
            name => {
                self.named.insert(name.to_owned());
                self.options.of(name)
            }
        })
    }
}

/// The end of the declaration or statement starting at `from`: after its `;` or its closing `}`
/// (and the blocks of any `else` after it), outside parentheses and comments.
fn item_end(b: &[u8], from: usize) -> Option<usize> {
    let (mut k, mut braces, mut parens) = (from, 0usize, 0usize);
    while k < b.len() {
        let after_comment = skip_comment(b, k);
        if after_comment > k {
            k = after_comment;
            continue;
        }
        match b[k] {
            b'(' | b'[' => parens += 1,
            b')' | b']' => parens = parens.checked_sub(1)?,
            b'{' => braces += 1,
            b'}' => {
                braces = braces.checked_sub(1)?;
                if braces == 0 && parens == 0 {
                    let next = next_token(b, k + 1);
                    let is_else = b[next..].starts_with(b"else")
                        && !b.get(next + 4).is_some_and(|&n| is_ident(n));
                    if !is_else {
                        return Some(k + 1);
                    }
                    k = next + 4;
                    continue;
                }
            }
            b';' if braces == 0 && parens == 0 => return Some(k + 1),
            _ => {}
        }
        k += 1;
    }
    None
}

/// The end of the block that starts at `from`, without an `else` after it.
fn block_end(b: &[u8], from: usize) -> usize {
    let (mut k, mut braces) = (from, 0_usize);
    while k < b.len() {
        let after_comment = skip_comment(b, k);
        if after_comment > k {
            k = after_comment;
            continue;
        }
        match b[k] {
            b'{' => braces += 1,
            b'}' if braces <= 1 => return k + 1,
            b'}' => braces -= 1,
            _ => {}
        }
        k += 1;
    }
    k
}

/// Whether `text` ends where a declaration does.
pub(crate) fn is_whole(text: &str) -> bool {
    let b = text.as_bytes();
    let mut k = next_token(b, 0);
    while k < b.len() {
        match item_end(b, k) {
            Some(end) => k = next_token(b, end),
            None => return false,
        }
    }
    true
}

/// The offset of the next byte that is not space or comment.
fn next_token(b: &[u8], mut k: usize) -> usize {
    while k < b.len() {
        let after_comment = skip_comment(b, k);
        if after_comment > k {
            k = after_comment;
        } else if b[k].is_ascii_whitespace() {
            k += 1;
        } else {
            break;
        }
    }
    k
}
