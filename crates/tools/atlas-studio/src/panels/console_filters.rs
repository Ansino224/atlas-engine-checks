//! What one person hides in the console ([log levels](../../../../../docs/design/foundations/log-levels.md)
//! section 5.1): the `debug` and `trace` lines (two items of the panel's menu, off at first),
//! the codes, categories and sources hidden from a row or the search words (`cat:phys`,
//! `code:ATL-PROJECT-0036`, `src:run`, each with a `-` before it to hide instead of keep), and
//! the search. The chips count the lines left after the hides; the status bar counts every
//! error. It is kept per person and per project in [`FILTERS_FILE`], never in the project's
//! settings.

use std::collections::BTreeSet;
use std::path::Path;

use atlas_core::{err, Result, Severity};
use atlas_project::errors::PROJECT_IO;
use atlas_reflect::Value;
use atlas_ui::input::HitMode;
use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len};
use atlas_ui::widgets::{menu, Access, MenuEntry, MenuItemSpec, Metrics, Role, Widget};
use atlas_ui::{Decl, NodeKind, NodeProps};
use atlas_ui_style::{Component, StudioIcon, Theme};

use crate::look::icon_button;
use crate::panel::{arg_text, Diagnostic, Shared};
use crate::project::{obj, text};

/// The file of the person's console filters in a project (the user layer, like the play mode).
pub const FILTERS_FILE: &str = ".atlas/studio-console.atl"; // fixed: the design's file (section 5.1)
/// The first line of the filters file, with its version.
const HEADER: &str = "atlas-console 1"; // fixed: the version of the filters file

/// What a search word or a hide names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// The line's code.
    Code,
    /// The line's category, with the categories under it (`game` holds `game.ai`).
    Category,
    /// Who wrote the line: `studio`, `run`, `script`, `console`, `check`.
    Source,
}

impl Part {
    /// The word of the part in a search and in the file.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Category => "cat",
            Self::Source => "src",
        }
    }

    fn from_word(word: &str) -> Option<Self> {
        [Self::Code, Self::Category, Self::Source]
            .into_iter()
            .find(|p| p.word() == word)
    }

    /// Whether `value` names this part of `d`.
    fn names(self, d: &Diagnostic, value: &str) -> bool {
        match self {
            Self::Code => d.code.eq_ignore_ascii_case(value),
            Self::Category => {
                d.category == value
                    || d.category
                        .strip_prefix(value)
                        .is_some_and(|rest| rest.starts_with('.'))
            }
            Self::Source => d.origin == value,
        }
    }
}

/// The search split into its words (`cat:`, `-code:`, ...) and the rest of the text.
#[derive(Debug, Default, PartialEq, Eq)]
struct Query {
    /// `(part, value, hide)`.
    words: Vec<(Part, String, bool)>,
    text: String,
}

fn query(search: &str) -> Query {
    let mut out = Query::default();
    let mut rest = Vec::new();
    for word in search.split_whitespace() {
        let (hide, body) = match word.strip_prefix('-') {
            Some(body) => (true, body),
            None => (false, word),
        };
        let part = body
            .split_once(':')
            .and_then(|(p, v)| Part::from_word(p).map(|p| (p, v)))
            .filter(|(_, v)| !v.is_empty());
        match part {
            Some((part, value)) => out.words.push((part, value.to_owned(), hide)),
            None => rest.push(word),
        }
    }
    out.text = rest.join(" ").to_lowercase();
    out
}

/// The person's console filters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConsoleFilters {
    /// Show the `debug` lines.
    pub debug: bool,
    /// Show the `trace` lines.
    pub trace: bool,
    /// The hides made from a row: what they name and the value.
    pub hidden: BTreeSet<(Part, String)>,
    /// *Only this category*: the one category shown.
    pub only: Option<String>,
    /// The search field's text.
    pub search: String,
}

impl ConsoleFilters {
    /// Hides every line whose `part` is `value` (a row's *Hide this code* or *Hide this
    /// category*).
    pub fn hide(&mut self, part: Part, value: &str) {
        if !value.is_empty() {
            self.hidden.insert((part, value.to_owned()));
        }
    }

    /// Takes a hide away (the close mark of its chip).
    pub fn unhide(&mut self, part: Part, value: &str) {
        self.hidden.remove(&(part, value.to_owned()));
    }

    /// Whether the menu item of `level` lets its lines through: `debug` and `trace` only when
    /// ticked; the other levels are the chips'.
    #[must_use]
    pub fn shows_level(&self, level: Severity) -> bool {
        match level {
            Severity::Trace => self.trace,
            Severity::Debug => self.debug,
            _ => true,
        }
    }

    /// Whether `d` is hidden by a level item, a hide, *Only this category* or a search word
    /// (not by the chips or the search text): the lines a chip counts are those not hidden.
    #[must_use]
    pub fn hides(&self, d: &Diagnostic) -> bool {
        if !self.shows_level(d.level) {
            return true;
        }
        if self.hidden.iter().any(|(part, value)| part.names(d, value)) {
            return true;
        }
        if let Some(only) = &self.only {
            if !Part::Category.names(d, only) {
                return true;
            }
        }
        let words = query(&self.search).words;
        words
            .iter()
            .any(|(part, value, hide)| part.names(d, value) == *hide)
    }

    /// Whether the search text (the search without its words) finds `d`.
    #[must_use]
    pub fn finds(&self, d: &Diagnostic) -> bool {
        let text = query(&self.search).text;
        let texts = [Some(&d.code), Some(&d.message), d.fix.as_ref()];
        text.is_empty()
            || texts
                .into_iter()
                .flatten()
                .any(|t| t.to_lowercase().contains(&text))
    }

    /// The text of the filters file.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = format!("{HEADER}\n");
        for (on, name) in [(self.debug, "debug"), (self.trace, "trace")] {
            if on {
                out.push_str("show ");
                out.push_str(name);
                out.push('\n');
            }
        }
        for (part, value) in &self.hidden {
            out.push_str("hide ");
            out.push_str(part.word());
            out.push(' ');
            out.push_str(value);
            out.push('\n');
        }
        if let Some(only) = &self.only {
            out.push_str("only cat ");
            out.push_str(only);
            out.push('\n');
        }
        if !self.search.is_empty() {
            out.push_str("search ");
            out.push_str(&self.search.replace('\n', " "));
            out.push('\n');
        }
        out
    }

    /// The filters of a file's `text`; the defaults for a damaged file or another version, and
    /// a line it does not know is left out.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut lines = text.lines();
        if lines.next() != Some(HEADER) {
            return Self::default();
        }
        let mut out = Self::default();
        for line in lines {
            let mut words = line.splitn(3, ' ');
            match (words.next(), words.next(), words.next()) {
                (Some("show"), Some("debug"), None) => out.debug = true,
                (Some("show"), Some("trace"), None) => out.trace = true,
                (Some("hide"), Some(part), Some(value)) => {
                    if let Some(part) = Part::from_word(part) {
                        out.hide(part, value);
                    }
                }
                (Some("only"), Some("cat"), Some(value)) => out.only = Some(value.to_owned()),
                (Some("search"), Some(first), rest) => {
                    out.search = rest.map_or_else(|| first.to_owned(), |r| format!("{first} {r}"));
                }
                _ => {}
            }
        }
        out
    }

    /// The filters saved in the project at `root`; the defaults when none are saved.
    #[must_use]
    pub fn load(root: &Path) -> Self {
        std::fs::read_to_string(root.join(FILTERS_FILE))
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    /// Saves the filters in the project at `root`.
    ///
    /// # Errors
    /// `ATL-PROJECT-0005` naming the file when it cannot be written.
    pub fn save(&self, root: &Path) -> Result<()> {
        let path = root.join(FILTERS_FILE);
        path.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, self.text()))
            .map_err(|e| {
                err!(
                    PROJECT_IO,
                    action = "write",
                    path = path.display(),
                    reason = e
                )
            })
    }

    /// Carries out a filter command of a row's menu or of an applied chip; whether `id` is one.
    pub(super) fn command(&mut self, id: &str, args: &Value) -> bool {
        let arg = |name: &str| arg_text(args, name).unwrap_or_default();
        match id {
            HIDE_CODE => self.hide(Part::Code, &arg("code")),
            HIDE_CATEGORY => self.hide(Part::Category, &arg("category")),
            ONLY_CATEGORY => {
                let category = arg("category");
                self.only = (!category.is_empty()).then_some(category);
            }
            REMOVE => match Part::from_word(&arg("part")) {
                Some(part) => self.unhide(part, &arg("value")),
                None if arg("part") == ONLY => self.only = None,
                None => {}
            },
            _ => return false,
        }
        true
    }

    /// The hides and *Only this category* applied, as their chips show them: the part's word
    /// (or `only`) and the value.
    pub(super) fn applied(&self) -> Vec<(&'static str, &str)> {
        let hides = self.hidden.iter().map(|(p, v)| (p.word(), v.as_str()));
        let only = self.only.iter().map(|c| (ONLY, c.as_str()));
        hides.chain(only).collect()
    }

    /// The chips of the hides applied, named `hide0`, `hide1`...: the search word that hides
    /// the same (`-code:ATL-PROJECT-0036`, `cat:game` for *Only this category*) and a close
    /// mark that takes the hide away.
    pub(super) fn chips(&self, shared: &Shared, m: &Metrics, theme: &Theme) -> Vec<Widget> {
        let tip = shared.text("console.unhide", &[]);
        let applied = self.applied().into_iter().enumerate();
        applied
            .map(|(i, (part, value))| {
                let shown = match part {
                    ONLY => format!("{}:{value}", Part::Category.word()),
                    _ => format!("-{part}:{value}"),
                };
                let mut chip = LayoutStyle::row();
                chip.shrink = 0.0;
                chip.height = Len::Px(m.control);
                chip.padding = Edges::xy(Len::Px(8.0), Len::Px(0.0));
                if let Container::Stack(s) = &mut chip.container {
                    s.align = Align::Center;
                    s.gap = Len::Px(4.0);
                }
                let mut label = LayoutStyle::for_kind(NodeKind::Label);
                label.shrink = 0.0;
                let remove = obj(&[("part", text(part)), ("value", text(value))]);
                Widget::new(
                    Decl::named(&format!("hide{i}"), NodeKind::Panel)
                        .component(Component::FilterChip),
                )
                .with_layout(chip)
                .with_access(Access::new(Role::Label, &shown))
                .child(
                    Widget::new(
                        Decl::named("value", NodeKind::Label)
                            .component(Component::Text)
                            .text(shown.as_str()),
                    )
                    .with_layout(label)
                    .with_props(NodeProps::new().hit(HitMode::Pass)),
                )
                .child(icon_button(
                    "remove",
                    StudioIcon::Close,
                    &tip,
                    Some((REMOVE, remove)),
                    theme,
                ))
            })
            .collect()
    }
}

/// The menu items that show the `debug` and the `trace` lines.
pub const SHOW_DEBUG: &str = "console.show.debug";
/// See [`SHOW_DEBUG`].
pub const SHOW_TRACE: &str = "console.show.trace";
/// A row's *Hide this code* (argument `code`).
pub const HIDE_CODE: &str = "console.row.hide_code";
/// A row's *Hide This Code in the Project*: the project command that adds the code to the
/// project's `log.mute`, one undo step (LOG-5).
pub const MUTE_IN_PROJECT: &str = "settings.mute";
/// A row's *Hide this category* (argument `category`).
pub const HIDE_CATEGORY: &str = "console.row.hide_category";
/// A row's *Only this category* (argument `category`).
pub const ONLY_CATEGORY: &str = "console.row.only_category";
/// The close mark of an applied chip (arguments `part`: `code`, `cat`, `src` or `only`, and
/// `value`).
pub const REMOVE: &str = "console.filter.remove";
/// The filter commands, which are not in the panel's menu.
pub(super) const FILTER_COMMANDS: [&str; 4] = [HIDE_CODE, HIDE_CATEGORY, ONLY_CATEGORY, REMOVE]; // fixed: the row menu and the chips
/// The name of a row's menu.
pub const ROW_MENU: &str = "row_menu";
/// The `part` of *Only this category* in [`REMOVE`].
const ONLY: &str = "only"; // fixed: the word of the file and of the chip

/// The menu of the line `d` (right-click on a row): hide its code, hide its category, only its
/// category, each offered when the line has one.
pub(super) fn row_menu(shared: &Shared, d: Option<&Diagnostic>, m: &Metrics) -> Widget {
    let mut entries = Vec::new();
    if let Some(d) = d {
        let offers = [
            (HIDE_CODE, "code", &d.code),
            (MUTE_IN_PROJECT, "code", &d.code),
            (HIDE_CATEGORY, "category", &d.category),
            (ONLY_CATEGORY, "category", &d.category),
        ];
        for (command, arg, value) in offers {
            if value.is_empty() {
                continue;
            }
            let title = shared.text(&format!("cmd.{command}"), &[]);
            let name = command.rsplit('.').next().unwrap_or(command);
            let mut spec = MenuItemSpec::new(name, &title);
            spec.command = Some((command.to_owned(), obj(&[(arg, text(value))])));
            entries.push(MenuEntry::Item(spec));
        }
    }
    menu(ROW_MENU, m, &entries)
}
