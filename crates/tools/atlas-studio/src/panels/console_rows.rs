//! The console's lines and the problems of the check as rows: the level, the code, the text over
//! as many lines as it needs, how often it came, and, of the selected line, its fix and the
//! button that opens its source (the entity it names or the file of the project in it).

use std::collections::{BTreeMap, BTreeSet};

use atlas_cli::Problem;
use atlas_reflect::Value;
use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len, Position};
use atlas_ui::widgets::{button, Access, ButtonStyle, Metrics, Role, Widget};
use atlas_ui::{Decl, NodeKind, NodeProps};
use atlas_ui_style::{Component, StudioIcon, Theme};

use super::console::{Console, Level, COPY, OPEN};
use crate::chrome::Ruler;
use crate::look::{bar_button, icon, GROUP_BUTTON_H, ICON_LIST};
use crate::panel::{Diagnostic, Shared};
use crate::project::{obj, text};

/// The height of the copy button.
const COPY_H: f32 = 22.0; // fixed: the height of a row of one line
/// The room a line's text keeps beside its code; with less it goes under it.
const TEXT_W: f32 = 140.0; // fixed: some twenty characters of the label face

/// Where a line comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Source {
    /// An entity of the open scene.
    Entity {
        /// Its id.
        id: String,
        /// Its name.
        name: String,
    },
    /// A file of the project.
    File {
        /// Its project path.
        path: String,
        /// The path with the place the line gives (`scripts/a.as:3:1`).
        label: String,
    },
}

/// The file of the project a word names, with the place after it.
fn file_in(root: &std::path::Path, word: &str) -> Option<(Source, bool)> {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '_');
    let word = word.strip_prefix("script:").unwrap_or(word);
    let mut parts = word.split(':');
    let path = parts.next().filter(|p| p.contains('.'))?;
    let inside = std::path::Path::new(path)
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)));
    if !inside || !root.join(path).is_file() {
        return None;
    }
    let digits = |p: &&str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let place: Vec<&str> = parts.take_while(digits).take(2).collect();
    let mut label = path.to_owned();
    for p in &place {
        label.push(':');
        label.push_str(p);
    }
    let path = path.to_owned();
    Some((Source::File { path, label }, !place.is_empty()))
}

/// The source of a line: a place in a file, else the entity, else a file.
pub(super) fn source_of(shared: &Shared, d: &Diagnostic) -> Option<Source> {
    let project = shared.project.as_ref()?;
    let files: Vec<(Source, bool)> = match project.root() {
        Some(root) => d
            .message
            .split_whitespace()
            .filter_map(|w| file_in(root, w))
            .collect(),
        None => Vec::new(),
    };
    let place = files.iter().find(|(_, place)| *place);
    if let Some((Source::File { path, label }, _)) = place {
        // The cause of a kept version names the same line with its column.
        let nearer = format!("{label}:");
        let fuller = files.iter().find_map(|(s, _)| match s {
            Source::File { label, .. } if label.starts_with(&nearer) => Some(label),
            _ => None,
        });
        return Some(Source::File {
            path: path.clone(),
            label: fuller.unwrap_or(label).clone(),
        });
    }
    let words = || d.message.split_whitespace();
    let named = words()
        .zip(words().skip(1))
        .find(|(word, _)| *word == "entity")
        .map(|(_, id)| id.trim_end_matches([':', ',']).to_owned());
    let entity = d.entity.clone().or(named).and_then(|id| {
        let name = project.scene()?.entity(&id)?.name.clone();
        let name = name.unwrap_or_else(|| id.clone());
        Some(Source::Entity { id, name })
    });
    entity.or_else(|| files.into_iter().next().map(|(s, _)| s))
}

/// Opens `source`: the entity is selected, a scene opens, another file opens in the code editor
/// at its place, or is shown in Files without one.
pub(super) fn open(shared: &mut Shared, source: &Source) {
    match source {
        Source::Entity { id, .. } => {
            shared.selection.set(id);
            shared.reveal(id);
            shared.changed = true;
        }
        Source::File { path, label } => {
            let scene = path.starts_with("scenes/") && file_type(path) == Some("atl");
            let mut args = vec![("path", text(path))];
            let mut place = label[path.len()..].split(':').skip(1);
            let command = match place.next() {
                _ if scene => crate::commands::SCENE_OPEN,
                None => crate::commands::FILE_SHOW,
                Some(line) => {
                    args.push(("line", text(line)));
                    args.extend(place.next().map(|column| ("column", text(column))));
                    crate::commands::FILE_EDIT
                }
            };
            let _ = shared.run(command, obj(&args));
        }
    }
}

/// The type of a file, by the end of its name.
fn file_type(path: &str) -> Option<&str> {
    std::path::Path::new(path).extension()?.to_str()
}

/// The text of a line without what its row shows apart: the run's prefix, the level and the code.
fn message_of(d: &Diagnostic) -> &str {
    let run = d.message.strip_prefix("atlas run: ");
    let mut text = run.unwrap_or(&d.message);
    for level in ["error: ", "warning: "] {
        text = text.strip_prefix(level).unwrap_or(text);
    }
    let code = text.strip_prefix(d.code.as_str());
    code.filter(|_| !d.code.is_empty())
        .and_then(|t| t.strip_prefix(": "))
        .unwrap_or(text)
}

/// What happened, then what to do, as two sentences.
fn with_fix(message: &str, fix: &str) -> String {
    let stop = if message.ends_with(['.', '!', '?', ':', ';']) {
        ""
    } else {
        "."
    };
    format!("{message}{stop} {fix}")
}

fn row_style() -> LayoutStyle {
    let mut row = LayoutStyle::row();
    row.shrink = 0.0;
    row.padding = Edges::xy(Len::Px(6.0), Len::Px(2.0));
    if let Container::Stack(s) = &mut row.container {
        s.gap = Len::Px(ROW_GAP);
        s.align = Align::Start;
    }
    row
}

/// The gap between the parts of a row.
const ROW_GAP: f32 = 8.0; // fixed: the table row's gap
/// The padding of a row at both sides.
const ROW_PAD: f32 = 12.0; // fixed: twice the row's 6

/// The text of a row with its line breaks, and its width.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Wrapped {
    /// What the breaks were found for.
    from: (String, u32),
    /// The text.
    text: String,
    /// The width of its label.
    width: f32,
}

/// The width a row has beside its icon, in a list `width` wide, after `rest` at its end.
fn beside_icon(width: f32, rest: f32) -> f32 {
    (width - ROW_PAD - ICON_LIST - ROW_GAP - rest).max(0.0)
}

/// The width of a text in a row with `room` after parts `before` wide: beside them, else under.
fn text_room(room: f32, before: f32) -> f32 {
    if room - before >= TEXT_W {
        room - before
    } else {
        room
    }
}

impl Wrapped {
    /// Finds the breaks of `text` for a label `width` wide, unless it has them.
    fn set(&mut self, ruler: &Ruler<'_>, text: &str, width: f32) {
        let from = (text.to_owned(), width.to_bits());
        if self.from != from {
            self.text = ruler.wrap(Component::Text, text, width);
            self.width = width;
            self.from = from;
        }
    }

    fn label(&self, name: &str) -> Widget {
        let mut style = LayoutStyle::for_kind(NodeKind::Label);
        style.width = Len::Px(self.width);
        style.shrink = 0.0;
        Widget::new(
            Decl::named(name, NodeKind::Label)
                .component(Component::Text)
                .text(self.text.as_str()),
        )
        .with_layout(style)
    }
}

/// A label of one line.
fn label(name: &str, component: Component, shown: &str) -> Widget {
    let mut style = LayoutStyle::for_kind(NodeKind::Label);
    style.shrink = 0.0;
    Widget::new(
        Decl::named(name, NodeKind::Label)
            .component(component)
            .text(shown),
    )
    .with_layout(style)
}

/// The code and the text of a line side by side, the text under the code in a narrow console.
fn head(name: &str, children: impl IntoIterator<Item = Widget>) -> Widget {
    let mut style = LayoutStyle::row();
    if let Container::Stack(s) = &mut style.container {
        s.gap = Len::Px(ROW_GAP);
        s.wrap = true;
        s.align = Align::Start;
    }
    Widget::new(Decl::named(name, NodeKind::Container))
        .with_layout(style)
        .children(children)
}

/// The part of a row beside its icon.
fn body(children: impl IntoIterator<Item = Widget>) -> Widget {
    let mut style = LayoutStyle::column();
    style.grow = 1.0;
    style.basis = Len::Px(0.0);
    style.min_width = Len::Px(0.0);
    if let Container::Stack(s) = &mut style.container {
        s.gap = Len::Px(2.0);
    }
    Widget::new(Decl::named("body", NodeKind::Container))
        .with_layout(style)
        .children(children)
}

impl Console {
    /// Finds the line breaks of the lines `shown` in a list `width` wide, as far as they changed.
    pub(super) fn wrap_lines(&mut self, shared: &Shared, ruler: &Ruler<'_>, width: f32) {
        let mut wraps = std::mem::take(&mut self.wraps);
        let mut kept = BTreeMap::new();
        let shown: BTreeSet<u64> = self.shown.iter().copied().collect();
        for d in shared.diagnostics.iter() {
            if !shown.contains(&d.id) {
                continue;
            }
            let (mut text, mut fix) = wraps.remove(&d.id).unwrap_or_default();
            let times = if d.count > 1 {
                ruler.label(Component::Badge, &d.count.to_string()) + ROW_GAP
            } else {
                0.0
            };
            let room = beside_icon(width, times);
            let code = if d.code.is_empty() {
                0.0
            } else {
                ruler.label(Component::ErrorText, &d.code) + ROW_GAP
            };
            text.set(ruler, &self.line_of_row(d), text_room(room, code));
            if let Some(f) = &d.fix {
                fix.set(ruler, f, room);
            }
            kept.insert(d.id, (text, fix));
        }
        self.wraps = kept;
    }

    /// Whether the row of `d` shows all of itself.
    fn opens(&self, d: &Diagnostic) -> bool {
        self.selected.contains(&d.id) && self.anchor == Some(d.id)
    }

    /// The text of the row of `d`: its message and, unless the row shows it apart, its fix.
    fn line_of_row(&self, d: &Diagnostic) -> String {
        let message = message_of(d);
        match d.fix.as_ref().filter(|_| !self.opens(d)) {
            Some(fix) => with_fix(message, fix),
            None => message.to_owned(),
        }
    }

    /// The row of the line `d`.
    pub(super) fn row(
        &self,
        shared: &Shared,
        shown: usize,
        d: &Diagnostic,
        m: &Metrics,
        theme: &Theme,
    ) -> Widget {
        let selected = self.selected.contains(&d.id);
        let line = self.line_of_row(d);
        let none = <(Wrapped, Wrapped)>::default();
        let (text, fix) = self.wraps.get(&d.id).unwrap_or(&none);
        let code = (!d.code.is_empty()).then(|| label("code", Component::ErrorText, &d.code));
        let mut parts = vec![head("head", code.into_iter().chain([text.label("text")]))];
        // Only the line the last click chose shows the rest of itself.
        if self.opens(d) {
            if d.fix.is_some() {
                parts.push(head("more", [fix.label("fix")]));
            }
            if let Some(source) = source_of(shared, d) {
                parts.push(open_button(&source, theme));
            }
        }
        let mut w = Widget::new(
            Decl::named(&format!("d{shown}"), NodeKind::Panel).component(Component::TableRow),
        )
        .with_layout(row_style())
        .with_props(NodeProps::new().reacts())
        .with_access(Access {
            selected: Some(selected),
            ..Access::new(Role::Label, &line)
        })
        .child(icon("level", Level::of(d.level).icon(), ICON_LIST, theme))
        .child(body(parts));
        if d.count > 1 {
            w = w.child(label("times", Component::Badge, &d.count.to_string()));
        }
        if self.hovered == Some(d.id) {
            // Over the end of the line: the text stays where it is.
            let mut style = LayoutStyle::for_kind(NodeKind::Button);
            style.height = Len::Px(COPY_H);
            style.position = Position::Absolute(Edges {
                start: Len::Auto,
                end: Len::Px(2.0),
                top: Len::Px(1.0),
                bottom: Len::Auto,
            });
            let title = shared.text("console.copy", &[]);
            let copy = button(COPY, m, ButtonStyle::Secondary, &title, None, None);
            w = w.child(copy.with_layout(style));
        }
        w
    }
}

/// The button that opens the source of the selected line.
fn open_button(source: &Source, theme: &Theme) -> Widget {
    let (kind, name) = match source {
        Source::Entity { name, .. } => (StudioIcon::Entity, name),
        Source::File { label, .. } => (StudioIcon::File, label),
    };
    let access = Access::new(Role::Button, name);
    let none: Option<(&str, Value)> = None;
    head(
        "source",
        [bar_button(
            OPEN,
            Some((kind, ICON_LIST)),
            name,
            access,
            none,
            theme,
            GROUP_BUTTON_H,
        )],
    )
}

/// One problem of the check: its icon, code, document and message with the fix.
pub(super) fn problem_row(
    i: usize,
    p: &Problem,
    (ruler, width): (&Ruler<'_>, f32),
    theme: &Theme,
) -> Widget {
    // The message starts with its code, which the row shows apart.
    let message = p
        .message
        .strip_prefix(&format!("{}: ", p.code))
        .unwrap_or(&p.message);
    let line = if p.hint.is_empty() {
        message.to_owned()
    } else {
        with_fix(message, &p.hint)
    };
    let before = ruler.label(Component::ErrorText, &p.code)
        + ruler.label(Component::Text, &p.path)
        + 2.0 * ROW_GAP;
    let mut text = Wrapped::default();
    text.set(ruler, &line, text_room(beside_icon(width, 0.0), before));
    Widget::new(Decl::named(&format!("p{i}"), NodeKind::Panel).component(Component::TableRow))
        .with_layout(row_style())
        .with_props(NodeProps::new().reacts())
        .with_access(Access::new(Role::Label, &line))
        .child(icon("level", StudioIcon::Error, ICON_LIST, theme))
        .child(body([head(
            "head",
            [
                label("code", Component::ErrorText, &p.code),
                label("path", Component::Text, &p.path),
                text.label("text"),
            ],
        )]))
}
