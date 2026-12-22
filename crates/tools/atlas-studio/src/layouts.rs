//! The layouts of the dock besides the one in use (studio-ux-v2 sections 6.1 and 7.1, CU-1): the
//! presets of the workspaces, the person's named layouts of a project and the project's own
//! layout. Two files share one versioned `.atl` document (`//! atlas layout 1`): `dock` holds the
//! text of one layout (the project's, [`PROJECT_LAYOUT_FILE`]), `named` a list of them (the
//! person's, [`NAMED_FILE`]). A missing file is nothing; a damaged one is a coded problem.

use std::path::Path;

use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, to_text, Document, Limits};
use atlas_reflect::Value;
use atlas_ui::containers::DockTree;

use crate::errors::LAYOUT_DAMAGED;
use crate::panels::hierarchy::view::Sort;

/// The version of the layout document.
pub const LAYOUT_VERSION: u32 = 1; // fixed: the layout document schema; a change is a format upgrade
/// The document type of the header.
const DOC_TYPE: &str = "layout"; // fixed: the header word of the format
/// The project's own layout, in the project's folder: shared with the project.
pub const PROJECT_LAYOUT_FILE: &str = "studio.layout.atl"; // fixed: studio-ux-v2 section 7.1, tier 3
/// The person's named layouts of a project, in its user layer.
pub const NAMED_FILE: &str = ".atlas/studio-layouts.atl"; // fixed: the user layer of the project folder
/// The longest name of a layout, in characters.
pub const NAME_MAX: usize = 40; // fixed: a menu row

/// A workspace that is a layout preset (studio-ux-v2 section 6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// The canvas's columns: the built-in layout.
    Scene,
    /// Files and the hierarchy in one column, the view over the console, no inspector.
    Script,
    /// The columns over the console and Files along the whole bottom.
    Animation,
}

impl Preset {
    /// Every preset, in the order of their keys.
    pub const ALL: [Self; 3] = [Self::Scene, Self::Script, Self::Animation]; // fixed: Ctrl+1, 2 and 3

    /// The word of its command (`studio.layout.<word>`) and of its button.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Scene => "scene",
            Self::Script => "script",
            Self::Animation => "animation",
        }
    }

    /// The command that shows it.
    #[must_use]
    pub fn command(self) -> &'static str {
        match self {
            Self::Scene => crate::commands::LAYOUT_SCENE,
            Self::Script => crate::commands::LAYOUT_SCRIPT,
            Self::Animation => crate::commands::LAYOUT_ANIMATION,
        }
    }

    /// The layout document; none for Scene, which is the host's built-in layout.
    #[must_use]
    pub fn text(self) -> Option<&'static str> {
        match self {
            Self::Scene => None,
            Self::Script => Some(SCRIPT),
            Self::Animation => Some(ANIMATION),
        }
    }
}

/// The Script preset: the canvas's two columns, at the default window's size. The inspector keeps
/// its place at the right for when it is opened.
const SCRIPT: &str = "atlas-dock 2
docked px
  split row 270 656 330
    stack 0 atlas.files atlas.hierarchy
    split column 366 220
      stack 0 atlas.viewport
      stack 0 atlas.console
    stack 0 atlas.inspector
closed atlas.inspector
"; // fixed: the canvas's Script layout

/// The Animation preset: the canvas's three columns over the whole bottom.
const ANIMATION: &str = "atlas-dock 2
docked px
  split column 366 220
    split row 270 656 330
      stack 0 atlas.hierarchy
      stack 0 atlas.viewport
      stack 0 atlas.inspector
    stack 0 atlas.console atlas.files
"; // fixed: the canvas's Animation layout

/// What a layout looks like without its sizes, its active tabs and the panels opened by an action:
/// two layouts of one shape are the same workspace.
#[must_use]
pub fn shape(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let mut words: Vec<&str> = line.split_whitespace().collect();
        words.retain(|w| !crate::panel::ON_DEMAND.contains(w));
        match words.first() {
            Some(&"split") => words.truncate(2),
            Some(&"stack") => {
                words.remove(1);
            }
            Some(&"closed") if words.len() == 1 => continue,
            _ => {}
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        out.push_str(&" ".repeat(indent));
        out.push_str(&words.join(" "));
        out.push('\n');
    }
    out
}

/// The line of the person's layout file with the order of the hierarchy, and a space.
const SORT_LINE: &str = "sort "; // fixed: a word of the person's layout file

/// The line of the person's layout file that shows the component marks of the hierarchy.
const MARKS_LINE: &str = "marks on"; // fixed: a word of the person's layout file

/// How the person sees the hierarchy, which the layout file keeps after the dock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HierarchyLook {
    /// The order of siblings.
    pub sort: Sort,
    /// Whether the rows show the marks of their components.
    pub marks: bool,
}

/// The person's layout file: the text of the dock, then the line `marks on` when the hierarchy
/// shows component marks (HO-4) and the line `sort <mode>` when it is not in scene order (HO-6).
#[must_use]
pub fn person_layout(dock: &str, look: HierarchyLook) -> String {
    let mut text = dock.to_owned();
    if look.marks {
        text.push_str(MARKS_LINE);
        text.push('\n');
    }
    if look.sort != Sort::Scene {
        text.push_str(SORT_LINE);
        text.push_str(look.sort.word());
        text.push('\n');
    }
    text
}

/// What [`person_layout`] joined: the text of the dock (empty when the person changed only the
/// look of the hierarchy) and that look: scene order for a file without its line or with a mode
/// not known, and no marks.
#[must_use]
pub fn split_person(text: &str) -> (String, HierarchyLook) {
    let (mut dock, mut look) = (String::new(), HierarchyLook::default());
    for line in text.split_inclusive('\n') {
        if line.trim_end() == MARKS_LINE {
            look.marks = true;
            continue;
        }
        match line.strip_prefix(SORT_LINE) {
            Some(word) => {
                let mode = Sort::ALL.into_iter().find(|m| m.word() == word.trim());
                look.sort = mode.unwrap_or_default();
            }
            None => dock.push_str(line),
        }
    }
    (dock, look)
}

/// Whether the person's layout file `text` reads in this version: its dock text is empty or one
/// the dock reads ([`crate::kept`] keeps one that does not aside before it is written over).
#[must_use]
pub fn reads_person(text: &str) -> bool {
    let (dock, _) = split_person(text);
    dock.trim().is_empty() || DockTree::from_text(&dock).is_ok()
}

/// A layout the person saved under a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// Its name.
    pub name: String,
    /// The text of the dock.
    pub dock: String,
}

fn damaged(file: &str, place: &str, reason: &str) -> AtlasError {
    err!(LAYOUT_DAMAGED, file = file, place = place, reason = reason)
}

fn document(file: &str, text: &str) -> Result<Value> {
    let document = parse(file, text, &Limits::default())?;
    document.expect_version(file, LAYOUT_VERSION)?;
    if document.header.doc_type != DOC_TYPE {
        return Err(damaged(
            file,
            "header",
            "it is not a layout document (`//! atlas layout 1`)",
        ));
    }
    Ok(document.value)
}

/// The text of a dock in `value`, checked.
fn dock_in(file: &str, place: &str, value: &Value) -> Result<String> {
    let Some(Value::Str(text)) = value.field("dock") else {
        return Err(damaged(file, place, "it must be the text of a dock"));
    };
    DockTree::from_text(text).map_err(|e| damaged(file, place, &e.to_string()))?;
    Ok(text.clone())
}

/// Reads the project's layout document `text` (of `file`): the text of its dock.
///
/// # Errors
/// The parse error of the document (`ATL-FORMAT-0007` for a newer version); `ATL-STUDIO-0015`
/// when it is no layout document or its dock does not read.
pub fn parse_project(file: &str, text: &str) -> Result<String> {
    dock_in(file, "dock", &document(file, text)?)
}

/// Reads the person's named layouts from `text` (of `file`).
///
/// # Errors
/// As [`parse_project`], naming the entry.
pub fn parse_named(file: &str, text: &str) -> Result<Vec<Named>> {
    let value = document(file, text)?;
    let entries = match value.field("named") {
        None => return Ok(Vec::new()),
        Some(Value::List(entries)) => entries,
        Some(_) => return Err(damaged(file, "named", "it must be a list")),
    };
    let mut out: Vec<Named> = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let Some(Value::Str(name)) = entry.field("name") else {
            let place = format!("named[{i}].name");
            return Err(damaged(file, &place, "it must be a text"));
        };
        let dock = dock_in(file, &format!("named[{i}].dock"), entry)?;
        put(&mut out, name, &dock);
    }
    Ok(out)
}

/// Adds a layout under `name`, or replaces the one that has it.
pub fn put(list: &mut Vec<Named>, name: &str, dock: &str) {
    match list.iter_mut().find(|n| n.name == name) {
        Some(n) => dock.clone_into(&mut n.dock),
        None => list.push(Named {
            name: name.to_owned(),
            dock: dock.to_owned(),
        }),
    }
}

/// The name a person typed, when it can be one: trimmed, not empty, no longer than [`NAME_MAX`].
#[must_use]
pub fn name_of(typed: &str) -> Option<String> {
    let name: String = typed.trim().chars().filter(|c| !c.is_control()).collect();
    let fits = !name.is_empty() && name.chars().count() <= NAME_MAX;
    fits.then_some(name)
}

fn entry(named: &Named) -> Value {
    Value::Struct(vec![
        ("name".into(), Value::Str(named.name.clone())),
        ("dock".into(), Value::Str(named.dock.clone())),
    ])
}

/// The canonical text of the person's named layouts.
///
/// # Errors
/// `ATL-FORMAT-0008` (a bug: the field names are fixed).
pub fn named_text(list: &[Named]) -> Result<String> {
    let entries = Value::List(list.iter().map(entry).collect());
    let value = Value::Struct(vec![("named".into(), entries)]);
    to_text(&Document::new(DOC_TYPE, LAYOUT_VERSION, value))
}

/// The canonical text of the project's layout.
///
/// # Errors
/// As [`named_text`].
pub fn project_text(dock: &str) -> Result<String> {
    let value = Value::Struct(vec![("dock".into(), Value::Str(dock.to_owned()))]);
    to_text(&Document::new(DOC_TYPE, LAYOUT_VERSION, value))
}

/// Reads `file` of a project with `read`: nothing when it is missing.
///
/// # Errors
/// What `read` refuses; `ATL-STUDIO-0015` when the file cannot be read.
pub fn load<T>(file: &Path, read: impl Fn(&str, &str) -> Result<T>) -> Result<Option<T>> {
    let name = file.display().to_string();
    match std::fs::read_to_string(file) {
        Ok(text) => read(&name, &text).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(damaged(&name, "file", &e.kind().to_string())),
    }
}
