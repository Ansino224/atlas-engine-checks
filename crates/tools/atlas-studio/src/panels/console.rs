//! The console panel (`atlas.console`): the diagnostics of the session (refused commands, the
//! run's output), newest first, each with its code, message and fix line. Clicking a line selects
//! it (Ctrl adds or removes one, Shift a range) and, when it names an entity, selects the entity.
//! Lines are copied as plain text `time level code message source`
//! ([`Diagnostic::plain`](crate::panel::Diagnostic::plain)), oldest first: the copy button of the
//! line under the pointer, the copy-all button, or Ctrl+C for the selected lines. Each line
//! carries its level's icon; the chips show and hide the errors, the warnings and the other
//! messages, with their counts (warnings and errors are shown at first, decision 7 of the owner
//! reference). The clear button empties the console. The line selected last shows its fix on lines
//! of its own and a button that opens its source: the entity it names, or the file of the project
//! in it (a scene opens, another file is shown in Files). The search field keeps the lines that
//! have its text. Equal lines are one, with how often it came. The `debug` and `trace` lines wait
//! for their items in the panel's menu; a row's right-click menu hides its code or its category
//! or keeps only its category, each hide an applied chip with a close mark, and the chips count
//! what is left ([`ConsoleFilters`], kept per person in the project's `.atlas` folder).
//!
//! The chips, copy-all and clear sit in the panel's header row, after its tabs (studio-ux-v2
//! section 6, row 11): the bar is laid over the header from the content, placed with the
//! header's layout of the frame before. The Problems tab there lists the problems of the project
//! check (`atlas check`, [`atlas_cli::check_folder`]) over the files on disk, run when the tab is
//! chosen, then the session's errors and warnings (the status bar's count); the tab again goes
//! back to the log. The problem badge of a hierarchy row opens it with that entity's problems
//! alone and a chip that names the entity (HO-4).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use atlas_cli::Problem;
use atlas_command::CommandSpec;
use atlas_core::Severity;
use atlas_reflect::Value;
use atlas_ui::input::{Button, EventKind, Key, Modifiers, PointerKind};
use atlas_ui::layout::{Edges, LayoutStyle, Len};
use atlas_ui::widgets::{Metrics, Widget};
use atlas_ui::{Action, Decl, LocalKey, NodeKind, NodeProps, UiNode};
use atlas_ui_style::{StudioIcon, Theme};
use atlas_ui_text::FieldEvent;

use super::console_bar::{place, Act, Place, COMMANDS};
use super::console_filters::{row_menu, ConsoleFilters, FILTER_COMMANDS, ROW_MENU};
use super::console_rows::{open, problem_row, source_of, Source, Wrapped};
use crate::chrome::Ruler;
use crate::look::{empty_state, filter_chip, CHIP_PAD};
use crate::panel::{Diagnostic, Panel, PanelCx, PanelDecl, PanelEvent, PanelView, Shared, CONTENT};

/// The slot id.
pub const ID: &str = "atlas.console";
/// The name of the list.
pub const LIST: &str = "list";
/// The copy button of the line under the pointer.
pub const COPY: &str = "copy";
/// The copy-all button.
pub const COPY_ALL: &str = "copy_all";
/// The bar of the level chips and the copy-all button.
pub const FILTER: &str = "bar";
/// The chip of the errors.
pub const ERRORS: &str = "errors";
/// The chip of the warnings.
pub const WARNINGS: &str = "warnings";
/// The chip of the other messages.
pub const MESSAGES: &str = "messages";
/// The clear button.
pub const CLEAR: &str = "clear";
/// The tab of the project check's problems.
pub const PROBLEMS_TAB: &str = "problems_tab";
/// The search field.
pub const SEARCH: &str = "search";
/// The number of lines the search found.
pub const FOUND: &str = "found";
/// The button of the selected line that opens its source.
pub const OPEN: &str = "open";
/// The row of the search field over the lines, where the bar has no room for it.
pub const SEARCH_ROW: &str = "search_row";
/// The list of the project check's problems.
pub const PROBLEMS: &str = "problems";

/// The command that shows or hides the problems; with [`shown_problems`] it shows them.
pub const SHOW_PROBLEMS: &str = "console.show.problems";

/// The row over the problems that names the only entity they are of.
pub const ONLY_ENTITY: &str = "only_entity";

/// The arguments of [`SHOW_PROBLEMS`] that show the problems whatever the view was: every one,
/// or only those of `entity`.
#[must_use]
pub fn shown_problems(entity: Option<&str>) -> Value {
    let mut args = vec![("show", Value::Bool(true))];
    args.extend(entity.map(|id| ("entity", crate::project::text(id))));
    crate::project::obj(&args)
}

/// What the panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum View {
    /// The session's diagnostics.
    #[default]
    Log,
    /// The problems of the project check.
    Problems,
}

/// The three levels a chip shows or hides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Level {
    Errors,
    Warnings,
    Messages,
}

impl Level {
    pub(super) const ALL: [Self; 3] = [Self::Errors, Self::Warnings, Self::Messages];

    pub(super) fn of(severity: Severity) -> Self {
        match severity {
            Severity::Error | Severity::Fatal => Self::Errors,
            Severity::Warning => Self::Warnings,
            Severity::Info | Severity::Debug | Severity::Trace => Self::Messages,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Errors => ERRORS,
            Self::Warnings => WARNINGS,
            Self::Messages => MESSAGES,
        }
    }

    pub(super) fn icon(self) -> StudioIcon {
        match self {
            Self::Errors => StudioIcon::Error,
            Self::Warnings => StudioIcon::Warning,
            Self::Messages => StudioIcon::Info,
        }
    }

    pub(super) fn index(self) -> usize {
        self as usize
    }

    /// Shown before its chip is switched.
    fn shown_at_first(self) -> bool {
        self != Self::Messages
    }
}

/// The console panel.
#[derive(Debug, Default)]
pub struct Console {
    /// The ids of the lines shown, newest first.
    pub(super) shown: Vec<u64>,
    /// The levels whose chip was switched from its first state (warnings and errors shown,
    /// the other messages hidden).
    switched: [bool; 3],
    /// The line under the pointer, by id.
    pub(super) hovered: Option<u64>,
    /// The selected lines, by id.
    pub(super) selected: BTreeSet<u64>,
    /// The line a Shift-click extends from, which shows all of itself while it is selected.
    pub(super) anchor: Option<u64>,
    /// The modifiers of the last press (a click carries none).
    pressed: Modifiers,
    /// The count of the last [`Shared::console_focus`] request carried out.
    focused: u64,
    /// The log or the problems.
    pub(super) view: View,
    /// The problems of the last project check.
    problems: Vec<Problem>,
    /// The entity whose problems alone are shown, none for every problem.
    entity: Option<String>,
    /// The text of each line shown, and of its fix, with their line breaks.
    pub(super) wraps: BTreeMap<u64, (Wrapped, Wrapped)>,
    /// Where the bar lies, as the panel was last shown.
    at: Option<Place>,
    /// The width of the panel, as it was last shown.
    width: f32,
    /// What this person hides, and the search.
    pub(super) filters: ConsoleFilters,
    /// The project the filters were loaded from.
    root: Option<PathBuf>,
    /// The line whose menu was opened last.
    menu_line: Option<u64>,
    /// The search was asked for in a console whose bar has no room for it.
    pub(super) searching: bool,
}

/// The problems of the project check over the open project's files (empty with no project); a
/// check that cannot run is one problem of the project.
fn check(shared: &Shared) -> Vec<Problem> {
    let Some(root) = shared.project.as_ref().and_then(|p| p.root()) else {
        return Vec::new();
    };
    match atlas_cli::check_folder(root, atlas_cli::Mode::Check) {
        Ok(summary) => atlas_cli::problems(&summary),
        Err(e) => vec![Problem {
            code: crate::project::code(&e),
            path: "(project)".to_owned(),
            message: e.to_string(),
            hint: String::new(),
        }],
    }
}

/// Whether `node` or one of its parents is named `name`.
fn within(cx: &PanelCx<'_>, node: Option<UiNode>, name: &str) -> bool {
    let key = LocalKey::named(name);
    let mut n = node;
    while let Some(at) = n {
        if cx.tree.local_key(at) == Some(key) {
            return true;
        }
        n = cx.tree.parent(at);
    }
    false
}

/// The line with this id and its place (oldest first).
fn line(shared: &Shared, id: u64) -> Option<(usize, &Diagnostic)> {
    let mut all = shared.diagnostics.iter().enumerate();
    all.find(|(_, d)| d.id == id)
}

/// The lines `ids` as text, oldest first, one per line.
fn lines(shared: &Shared, ids: &BTreeSet<u64>) -> String {
    let kept = shared.diagnostics.iter().filter(|d| ids.contains(&d.id));
    kept.map(Diagnostic::plain).collect::<Vec<_>>().join("\n")
}

impl Console {
    /// Whether the lines of `level` are shown.
    pub(super) fn shows(&self, level: Level) -> bool {
        level.shown_at_first() != self.switched[level.index()]
    }

    /// The shown line whose row is `n` itself.
    fn row_at(&self, cx: &PanelCx<'_>, n: UiNode) -> Option<usize> {
        let key = cx.tree.local_key(n)?;
        let parent = cx.tree.parent(n)?;
        if cx.tree.local_key(parent) != Some(LocalKey::named(LIST))
            && cx.tree.local_key(parent) != Some(LocalKey::named(PROBLEMS))
        {
            return None;
        }
        (0..self.shown.len()).find(|i| key == LocalKey::named(&format!("d{i}")))
    }

    /// The problem of the check a node is in.
    fn problem_of(&self, cx: &PanelCx<'_>, node: Option<UiNode>) -> Option<&Problem> {
        let list = LocalKey::named(PROBLEMS);
        let mut n = node?;
        loop {
            let parent = cx.tree.parent(n)?;
            if cx.tree.local_key(parent) == Some(list) {
                let key = cx.tree.local_key(n)?;
                let mut all = self.problems.iter().enumerate();
                return all
                    .find(|(i, _)| key == LocalKey::named(&format!("p{i}")))
                    .map(|(_, p)| p);
            }
            n = parent;
        }
    }

    /// The lines of the view, newest first: the log's at the levels its chips show, or the
    /// issues the check does not have; with the text searched for.
    fn find_lines(&self, shared: &Shared) -> Vec<u64> {
        let f = &self.filters;
        let shows = |d: &Diagnostic| match self.view {
            View::Log => self.shows(Level::of(d.level)) && !f.hides(d) && f.finds(d),
            View::Problems => match &self.entity {
                Some(id) => d.is_issue() && d.entity.as_ref() == Some(id),
                None => d.is_issue() && d.origin != crate::shell::CHECK_ORIGIN,
            },
        };
        let newest = shared.diagnostics.iter().rev();
        newest.filter(|d| shows(d)).map(|d| d.id).collect()
    }

    /// The shown line a node is in, and whether it is the line's copy button.
    fn line_of(&self, cx: &PanelCx<'_>, node: Option<UiNode>) -> Option<(usize, bool)> {
        let copy = LocalKey::named(COPY);
        let mut on_copy = false;
        let mut n = node?;
        loop {
            if let Some(at) = self.row_at(cx, n) {
                return Some((at, on_copy));
            }
            on_copy |= cx.tree.local_key(n) == Some(copy);
            n = cx.tree.parent(n)?;
        }
    }

    fn select(&mut self, cx: &mut PanelCx<'_>, id: u64) {
        if self.pressed.contains(Modifiers::CTRL) {
            if !self.selected.remove(&id) {
                self.selected.insert(id);
            }
            self.anchor = Some(id);
        } else if let (true, Some(anchor)) = (self.pressed.contains(Modifiers::SHIFT), self.anchor)
        {
            let at = |id: u64| self.shown.iter().position(|s| *s == id);
            if let (Some(a), Some(b)) = (at(anchor), at(id)) {
                self.selected = self.shown[a.min(b)..=a.max(b)].iter().copied().collect();
            }
        } else {
            self.selected = BTreeSet::from([id]);
            self.anchor = Some(id);
        }
        let entity = line(cx.shared, id).and_then(|(_, d)| d.entity.clone());
        if let Some(entity) = entity {
            let exists = cx
                .shared
                .project
                .as_ref()
                .and_then(|p| p.scene())
                .is_some_and(|s| s.entity(&entity).is_some());
            if exists {
                cx.shared.selection.set(&entity);
            }
        }
    }

    /// Opens the source of the line `id`.
    fn open_line(cx: &mut PanelCx<'_>, id: u64) {
        let source = line(cx.shared, id).and_then(|(_, d)| source_of(cx.shared, d));
        if let Some(source) = source {
            open(cx.shared, &source);
        }
    }

    /// Shows the problems, every one or those of `entity`, or the log. The check's problems
    /// name no entity.
    fn show(&mut self, cx: &mut PanelCx<'_>, view: View, entity: Option<String>) {
        self.view = view;
        self.problems = match view {
            View::Problems if entity.is_none() => check(cx.shared),
            _ => Vec::new(),
        };
        self.entity = entity;
        self.hovered = None;
    }

    /// Does what a part of the bar, or its command in the panel's menu, does.
    fn act(&mut self, cx: &mut PanelCx<'_>, act: Act) {
        match act {
            Act::Problems => {
                let next = match self.view {
                    View::Log => View::Problems,
                    View::Problems => View::Log,
                };
                self.show(cx, next, None);
            }
            Act::Search => {
                self.searching = true;
                self.view = View::Log;
                cx.focus_field = Some(SEARCH.to_owned());
            }
            Act::Copy => {
                let all = self.shown.iter().copied().collect();
                cx.copy = Some(lines(cx.shared, &all));
            }
            Act::Clear => {
                cx.shared.diagnostics.clear();
                self.selected.clear();
                self.anchor = None;
                self.hovered = None;
            }
            Act::Level(level) => {
                self.switched[level.index()] = !self.switched[level.index()];
                self.hovered = None;
            }
            Act::Detail(level) => {
                let f = &mut self.filters;
                match level {
                    Severity::Trace => f.trace = !f.trace,
                    _ => f.debug = !f.debug,
                }
                self.keep(cx.shared);
            }
        }
    }

    /// Saves the filters in the open project; a failed write is reported.
    fn keep(&self, shared: &mut Shared) {
        let root = shared.project.as_ref().and_then(|p| p.root());
        if let Some(Err(e)) = root.map(|r| self.filters.save(r)) {
            shared.report(Diagnostic::of(&e, None));
        }
    }

    /// Loads the person's filters when the open project is another.
    fn load(&mut self, root: Option<&Path>) {
        if self.root.as_deref() != root {
            self.root = root.map(Path::to_path_buf);
            self.filters = root.map(ConsoleFilters::load).unwrap_or_default();
        }
    }

    /// The level whose chip `node` is in, if any.
    fn chip_of(cx: &PanelCx<'_>, node: Option<UiNode>) -> Option<Level> {
        let mut n = node?;
        loop {
            let key = cx.tree.local_key(n)?;
            if let Some(level) = Level::ALL
                .into_iter()
                .find(|l| key == LocalKey::named(l.name()))
            {
                return Some(level);
            }
            n = cx.tree.parent(n)?;
        }
    }
}

impl Panel for Console {
    fn id(&self) -> &'static str {
        ID
    }

    fn title_key(&self) -> &'static str {
        "panel.console"
    }

    fn commands(&self) -> Vec<CommandSpec> {
        let menu = COMMANDS.iter().map(|(id, _)| *id);
        menu.chain(FILTER_COMMANDS)
            .map(|id| {
                let title = format!("cmd.{id}");
                crate::commands::spec(id, &title)
                    .title(&title)
                    .category("view")
            })
            .collect()
    }

    fn menu(&self, _shared: &Shared) -> Option<Vec<(&'static str, Option<bool>)>> {
        let ticked = |act: Act| match act {
            Act::Problems => Some(self.view == View::Problems),
            Act::Level(level) => Some(self.shows(level)),
            Act::Detail(level) => Some(self.filters.shows_level(level)),
            _ => None,
        };
        Some(COMMANDS.iter().map(|(id, a)| (*id, ticked(*a))).collect())
    }

    fn on_command(&mut self, cx: &mut PanelCx<'_>, id: &str, args: &Value) -> bool {
        // The status bar's count and a row's badge show the problems, whatever the view was.
        if id == SHOW_PROBLEMS && args.field("show").is_some() {
            self.show(cx, View::Problems, crate::panel::arg_text(args, "entity"));
            return true;
        }
        if self.filters.command(id, args) {
            self.hovered = None;
            self.keep(cx.shared);
            return true;
        }
        let act = COMMANDS.iter().find(|(c, _)| *c == id).map(|(_, a)| *a);
        if let Some(act) = act {
            self.act(cx, act);
        }
        act.is_some()
    }

    fn declare(&mut self, view: &PanelView<'_>) -> PanelDecl {
        let m = Metrics::default();
        let shared = view.shared;
        let mut list_style = LayoutStyle::column();
        list_style.grow = 1.0;
        list_style.basis = Len::Px(0.0);
        list_style.min_height = Len::Px(0.0);
        let theme = view.tree.style_context().theme();
        if let Some((n, id)) = shared.console_focus {
            if n != self.focused {
                self.focused = n;
                self.selected = BTreeSet::from([id]);
                self.anchor = Some(id);
            }
        }
        self.load(shared.project.as_ref().and_then(|p| p.root()));
        self.shown = self.find_lines(shared);
        let shown: BTreeSet<u64> = self.shown.iter().copied().collect();
        self.selected.retain(|id| shown.contains(id));
        // Behind another tab the panel has no size: the bar and the lines stay as they were.
        let laid = view.node.and_then(|n| view.tree.layout_rect(n));
        if let Some(r) = laid.filter(|r| r.w > 0.0) {
            self.at = place(view);
            self.width = r.w;
        }
        let (at, width) = (self.at, self.width);
        let ruler = Ruler {
            text: view.text,
            tree: view.tree,
            width,
        };
        self.wrap_lines(shared, &ruler, width);
        let newest = shared.diagnostics.iter().rev();
        let rows = newest
            .filter(|d| shown.contains(&d.id))
            .enumerate()
            .map(|(i, d)| self.row(shared, i, d, &m, theme));
        let mut content = LayoutStyle::column();
        content.grow = 1.0;
        let mut fields = Vec::new();
        let only = self
            .entity
            .as_deref()
            .filter(|_| self.view == View::Problems);
        let only = only.map(|id| only_entity(shared, id, theme));
        let search = self.search_row(shared, Self::fits(shared, at), &mut fields, &m);
        // With no lines the log is blank (the interface rule); no problem is an answer.
        let body = match self.view {
            View::Problems if !self.problems.is_empty() || !shown.is_empty() => {
                let checked = self.problems.iter().enumerate();
                Widget::new(Decl::named(PROBLEMS, NodeKind::Scroll))
                    .with_layout(list_style)
                    .children(checked.map(|(i, p)| problem_row(i, p, (&ruler, width), theme)))
                    .children(rows)
            }
            View::Problems => {
                let none = shared.text("console.no_problems", &[]);
                empty_state([Widget::new(
                    Decl::named("none", NodeKind::Label)
                        .component(atlas_ui_style::Component::Text)
                        .text(none),
                )
                .with_layout(LayoutStyle::for_kind(NodeKind::Label))])
            }
            View::Log if !shown.is_empty() => Widget::new(Decl::named(LIST, NodeKind::Scroll))
                .with_layout(list_style)
                .with_props(NodeProps::new().focusable(true))
                .children(rows),
            View::Log => empty_state([]),
        };
        let bar = self.bar(shared, at, &mut fields, &m, theme);
        let pressed = self
            .menu_line
            .and_then(|id| line(shared, id))
            .map(|(_, d)| d);
        let menu = row_menu(shared, pressed, &m);
        // The bar lies over the header row, outside the content: it is hit there too.
        let widget = Widget::new(Decl::named(CONTENT, NodeKind::Container))
            .with_layout(content)
            .with_props(NodeProps::new().overflow())
            .children(search)
            .children(only)
            .child(body)
            .child(bar)
            .child(menu);
        PanelDecl {
            widget,
            fields,
            scroll: None,
        }
    }

    fn on_event(&mut self, cx: &mut PanelCx<'_>, event: &PanelEvent<'_>) {
        if let PanelEvent::Field { event, .. } = event {
            let (FieldEvent::Changed { text, .. }
            | FieldEvent::Committed { text, .. }
            | FieldEvent::Reverted { text, .. }) = event;
            self.filters.search.clone_from(text);
            self.searching &= matches!(event, FieldEvent::Changed { .. });
            if !matches!(event, FieldEvent::Changed { .. }) {
                self.keep(cx.shared);
            }
            return;
        }
        let PanelEvent::Action(Action::Event(d)) = event else {
            return;
        };
        let node = cx.tree.find(d.target);
        match &d.event {
            EventKind::Pointer(p) if p.kind == PointerKind::Down => {
                self.pressed = p.modifiers;
                let row = node.and_then(|n| self.line_of(cx, Some(n)));
                let id = row.and_then(|(shown, _)| self.shown.get(shown).copied());
                if let (Some(id), Some(Button::Right)) = (id, p.button) {
                    self.menu_line = Some(id);
                    cx.open_menu = Some((vec![ROW_MENU.to_owned()], p.position));
                }
            }
            EventKind::Enter { .. } => {
                if let Some(shown) = node.and_then(|n| self.row_at(cx, n)) {
                    self.hovered = self.shown.get(shown).copied();
                }
            }
            EventKind::Leave { .. } => {
                let shown = node.and_then(|n| self.row_at(cx, n));
                let left = shown.and_then(|s| self.shown.get(s).copied());
                if left.is_some() && left == self.hovered {
                    self.hovered = None;
                }
            }
            EventKind::Click {
                button: Button::Left,
            } => {
                let chip = Self::chip_of(cx, node).map(Act::Level);
                let act = [
                    (PROBLEMS_TAB, Act::Problems),
                    (COPY_ALL, Act::Copy),
                    (CLEAR, Act::Clear),
                ]
                .into_iter()
                .find(|(name, _)| within(cx, node, name));
                if let Some(act) = act.map(|(_, a)| a).or(chip) {
                    self.act(cx, act);
                    return;
                }
                let path = self.problem_of(cx, node).map(|p| p.path.clone());
                if let Some(path) = path {
                    let label = path.clone();
                    open(cx.shared, &Source::File { path, label });
                    return;
                }
                let Some((shown, copy)) = self.line_of(cx, node) else {
                    return;
                };
                let Some(id) = self.shown.get(shown).copied() else {
                    return;
                };
                if copy {
                    cx.copy = Some(lines(cx.shared, &BTreeSet::from([id])));
                } else if within(cx, node, OPEN) {
                    Self::open_line(cx, id);
                } else {
                    self.select(cx, id);
                }
            }
            EventKind::Key(k)
                if k.pressed
                    && k.modifiers.contains(Modifiers::CTRL)
                    && matches!(k.key, Key::Char('c' | 'C'))
                    && !self.selected.is_empty() =>
            {
                cx.copy = Some(lines(cx.shared, &self.selected));
            }
            _ => {}
        }
    }
}

/// The row over the problems of one entity: its name in a chip, whose close button shows every
/// problem again.
fn only_entity(shared: &Shared, id: &str, theme: &Theme) -> Widget {
    let scene = shared.project.as_ref().and_then(|p| p.scene());
    let name = scene
        .and_then(|s| s.entity(id)?.name.as_deref())
        .unwrap_or(id);
    let mut style = LayoutStyle::row();
    style.shrink = 0.0;
    style.padding = Edges::xy(Len::Px(CHIP_PAD[0]), Len::Px(CHIP_PAD[1]));
    let tip = shared.text("console.unhide", &[]);
    let all = (SHOW_PROBLEMS, shown_problems(None));
    Widget::new(Decl::named(ONLY_ENTITY, NodeKind::Container))
        .with_layout(style)
        .child(filter_chip("chip", name, false, &tip, all, theme))
}
