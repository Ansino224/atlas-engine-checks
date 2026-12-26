//! The string literals of a script (L-assets-16), so the cook packs the project files a script
//! names: an `.as`, an `.ats` and a `.lua` file (ADR 0047) are scanned for their literals, skipping
//! comments.
//!
//! | Language | Literals | Comments |
//! |---|---|---|
//! | `.as` | `"..."`, `'...'`, `"""..."""` | `// ...`, `/* ... */` |
//! | `.ats` | `"..."` | `# ...` |
//! | Lua | `"..."`, `'...'`, `[[...]]`, `[==[...]==]` | `-- ...`, `--[[ ... ]]`, `--[==[ ... ]==]` |
//!
//! A quoted literal with an escape (`\`) is skipped: a project path has none. So is a text of
//! `AtlasScript` with a value in it (`"{n}"`). A literal or a
//! comment that is not closed ends the scan there. The scan does not compile the script: a name
//! the script builds at run time (`"sounds/" .. name`) is not a literal, and only its pieces are
//! found; such files are declared by `pack.include` of the settings.

/// A string literal of a script: the line it opens on (from 1) and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Literal {
    /// The line it opens on, from 1.
    pub(crate) line: usize,
    /// Its text.
    pub(crate) text: String,
}

/// The extension of an `AtlasScript` file.
const ATS: &str = ".ats"; // fixed: the AtlasScript extension of ADR 0047
/// The extension of a Lua script.
const LUA: &str = ".lua"; // fixed: the Lua extension of ADR 0047

/// A cursor over the characters of a script that counts lines.
struct Cursor<'a> {
    chars: &'a [char],
    at: usize,
    line: usize,
}

impl Cursor<'_> {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    fn starts_with(&self, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(i, c)| self.peek(i) == Some(c))
    }

    /// Moves `count` characters on.
    fn skip(&mut self, count: usize) {
        for _ in 0..count {
            if let Some(c) = self.peek(0) {
                if c == '\n' {
                    self.line += 1;
                }
                self.at += 1;
            }
        }
    }

    /// Moves past the next `end`, and gives what was before it; `None` at the end of the text.
    fn until(&mut self, end: &str) -> Option<String> {
        let mut text = String::new();
        while !self.starts_with(end) {
            text.push(self.peek(0)?);
            self.skip(1);
        }
        self.skip(end.chars().count());
        Some(text)
    }

    /// Moves to the end of the line, the line break kept.
    fn rest_of_line(&mut self) {
        while self.peek(0).is_some_and(|c| c != '\n') {
            self.skip(1);
        }
    }

    /// The quoted literal opened by the quote at the cursor: skipped when it has an escape, and
    /// skipped to the end of its line when it is not closed there.
    fn quoted(&mut self) -> Step {
        let Some(quote) = self.peek(0) else {
            return Step::End;
        };
        self.skip(1);
        let mut text = String::new();
        let mut escaped = false;
        loop {
            match self.peek(0) {
                None | Some('\n') => {
                    // An unclosed quote ends at its line; the next line is scanned.
                    self.rest_of_line();
                    return Step::Skipped;
                }
                Some('\\') => {
                    escaped = true;
                    self.skip(2);
                }
                Some(c) if c == quote => {
                    self.skip(1);
                    return if escaped {
                        Step::Skipped
                    } else {
                        Step::Literal(text)
                    };
                }
                Some(c) => {
                    text.push(c);
                    self.skip(1);
                }
            }
        }
    }

    /// The level of a Lua long bracket at the cursor (`[[` is 0, `[==[` is 2), if there is one.
    fn long_bracket(&self) -> Option<usize> {
        if self.peek(0) != Some('[') {
            return None;
        }
        let mut level = 0;
        while self.peek(1 + level) == Some('=') {
            level += 1;
        }
        (self.peek(1 + level) == Some('[')).then_some(level)
    }

    /// The text of the Lua long bracket of `level` at the cursor, without a line break right after
    /// its opening; `None` when it is not closed.
    fn long(&mut self, level: usize) -> Option<String> {
        self.skip(level + 2);
        if self.peek(0) == Some('\r') && self.peek(1) == Some('\n') {
            self.skip(2);
        } else if self.peek(0) == Some('\n') {
            self.skip(1);
        }
        self.until(&format!("]{}]", "=".repeat(level)))
    }
}

/// The string literals of the script `text` of the file `path` (read by its extension, as an
/// `.as` script for any it does not know), in order.
pub(crate) fn script_strings(path: &str, text: &str) -> Vec<Literal> {
    let chars: Vec<char> = text.chars().collect();
    let mut cursor = Cursor {
        chars: &chars,
        at: 0,
        line: 1,
    };
    let path = path.to_ascii_lowercase();
    let step = if path.ends_with(LUA) {
        lua_step
    } else if path.ends_with(ATS) {
        atlasscript_step
    } else {
        angelscript_step
    };
    let mut out = Vec::new();
    while let Some(c) = cursor.peek(0) {
        let line = cursor.line;
        match step(&mut cursor, c) {
            Step::Literal(text) => out.push(Literal { line, text }),
            Step::Skipped => {}
            Step::End => break,
        }
    }
    out
}

/// What one step of the scan found.
enum Step {
    Literal(String),
    Skipped,
    /// A literal or a comment that is not closed: the scan ends.
    End,
}

fn angelscript_step(cursor: &mut Cursor<'_>, c: char) -> Step {
    if cursor.starts_with("//") {
        cursor.rest_of_line();
        Step::Skipped
    } else if cursor.starts_with("/*") {
        cursor.skip(2);
        cursor.until("*/").map_or(Step::End, |_| Step::Skipped)
    } else if cursor.starts_with("\"\"\"") {
        cursor.skip(3);
        cursor.until("\"\"\"").map_or(Step::End, Step::Literal)
    } else if c == '"' || c == '\'' {
        cursor.quoted()
    } else {
        cursor.skip(1);
        Step::Skipped
    }
}

/// A `{` in a text begins a value, which can hold a text of its own: such a text is no path.
fn atlasscript_step(cursor: &mut Cursor<'_>, c: char) -> Step {
    if c == '#' {
        cursor.rest_of_line();
        Step::Skipped
    } else if c == '"' {
        match cursor.quoted() {
            Step::Literal(text) if text.contains('{') => Step::Skipped,
            found => found,
        }
    } else {
        cursor.skip(1);
        Step::Skipped
    }
}

fn lua_step(cursor: &mut Cursor<'_>, c: char) -> Step {
    if cursor.starts_with("--") {
        cursor.skip(2);
        if let Some(level) = cursor.long_bracket() {
            cursor.long(level).map_or(Step::End, |_| Step::Skipped)
        } else {
            cursor.rest_of_line();
            Step::Skipped
        }
    } else if let Some(level) = cursor.long_bracket() {
        cursor.long(level).map_or(Step::End, Step::Literal)
    } else if c == '"' || c == '\'' {
        cursor.quoted()
    } else {
        cursor.skip(1);
        Step::Skipped
    }
}
