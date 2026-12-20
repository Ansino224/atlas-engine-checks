//! The person's code editor: a file of the project opened at a line, from a link of the Console
//! (`inspector-scripts.md` 6.4). The command is the `editor` field of the person's preferences
//! (`code -g {file}:{line}:{column}`); without one, the first editor found on `PATH`, then the
//! system's plain-text editor. The program is started directly, never through a shell, and never
//! the program the system gives a file type, which for some files would run them.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use atlas_core::{err, Result};
use atlas_format::{parse, Limits};
use atlas_reflect::Value;

use crate::errors::EDITOR_START;

/// A place in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The full path of the file.
    pub path: PathBuf,
    /// The line, from 1.
    pub line: u32,
    /// The column, from 1, when it is known.
    pub column: Option<u32>,
}

/// Opens a place; `false` when there is no editor to open it with.
pub type Editor = Box<dyn FnMut(&Place) -> Result<bool>>;

/// The editors looked for on `PATH`, with their arguments, the first found first.
const KNOWN: [(&str, &[&str]); 4] = [
    ("code", &["-g", "{file}:{line}:{column}"]),
    ("codium", &["-g", "{file}:{line}:{column}"]),
    ("zed", &["{file}:{line}:{column}"]),
    ("subl", &["{file}:{line}:{column}"]),
]; // fixed: each opens a file at a place given like this

/// What a program's file name ends with here, in the order they are tried.
const ENDINGS: &[&str] = if cfg!(windows) {
    &[".exe", ".cmd"]
} else {
    &[""]
}; // fixed: the editors install a `.cmd` on Windows

/// The editor of the person whose preferences are at `prefs`, read at each use.
#[must_use]
pub fn of_person(prefs: Option<PathBuf>) -> Editor {
    Box::new(move |place| {
        let said = prefs.as_deref().and_then(setting);
        let path = std::env::var_os("PATH").unwrap_or_default();
        let folders: Vec<PathBuf> = std::env::split_paths(&path).collect();
        let Some(command) = command_for(said.as_deref(), &folders) else {
            return Ok(false);
        };
        start(&command, place)
    })
}

/// The `editor` field of the preferences at `file`; a file that does not read has none (the
/// preferences tell why at the start).
fn setting(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    let document = parse(&file.to_string_lossy(), &text, &Limits::default()).ok()?;
    match document.value.field("editor") {
        Some(Value::Str(command)) if !command.trim().is_empty() => Some(command.clone()),
        _ => None,
    }
}

/// The program and the arguments to open a place with, its marks not yet filled in.
fn command_for(said: Option<&str>, folders: &[PathBuf]) -> Option<Vec<String>> {
    if let Some(said) = said {
        let mut words = split(said);
        if !words.iter().any(|w| w.contains("{file}")) {
            words.push("{file}".to_owned());
        }
        if let Some(found) = words.first().and_then(|p| find(p, folders)) {
            words[0] = found;
        }
        return Some(words);
    }
    let known = KNOWN.iter().find_map(|(name, args)| {
        let mut words = vec![find(name, folders)?];
        words.extend(args.iter().map(|a| (*a).to_owned()));
        Some(words)
    });
    known.or_else(plain_text)
}

/// The words of a command line; a part between double quotes is kept whole.
fn split(line: &str) -> Vec<String> {
    let (mut words, mut word, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    for c in line.chars() {
        match c {
            '"' => (quoted, any) = (!quoted, true),
            c if c.is_whitespace() && !quoted => {
                if any {
                    words.push(std::mem::take(&mut word));
                }
                any = false;
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    words
}

/// The full path of the program `name` in `folders`; none for a name with a folder in it.
fn find(name: &str, folders: &[PathBuf]) -> Option<String> {
    if Path::new(name).components().count() != 1 {
        return None;
    }
    let folders = folders.iter().filter(|f| f.is_absolute());
    let mut files = folders.flat_map(|f| ENDINGS.iter().map(move |e| f.join(format!("{name}{e}"))));
    files
        .find(|f| f.is_file())
        .map(|f| f.to_string_lossy().into_owned())
}

/// The system's plain-text editor, which knows no line.
fn plain_text() -> Option<Vec<String>> {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot")?;
        let notepad = Path::new(&root).join("System32").join("notepad.exe");
        return Some(vec![
            notepad.to_string_lossy().into_owned(),
            "{file}".into(),
        ]);
    }
    let open = || {
        ["/usr/bin/open", "-t", "{file}"]
            .map(str::to_owned)
            .to_vec()
    };
    cfg!(target_os = "macos").then(open)
}

/// `word` with the marks of `place` filled in.
fn fill(word: &str, place: &Place) -> String {
    let column = place.column.unwrap_or(1).to_string();
    word.replace("{line}", &place.line.to_string())
        .replace("{column}", &column)
        .replace("{file}", &place.path.to_string_lossy())
}

/// Starts `command` at `place`; it is not waited for.
///
/// # Errors
/// `ATL-STUDIO-0020` when the program does not start.
pub fn start(command: &[String], place: &Place) -> Result<bool> {
    let Some((program, args)) = command.split_first() else {
        return Ok(false);
    };
    crate::child::command(program)
        .args(args.iter().map(|a| fill(a, place)))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| err!(EDITOR_START, program = program, reason = e))?;
    Ok(true)
}

#[cfg(test)]
#[path = "editor_tests.rs"]
mod tests;
