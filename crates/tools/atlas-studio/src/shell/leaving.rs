//! Leaving the open work (package SA-5): closing the window (the platform's close event, File >
//! Quit), File > Close Project (SE-1), opening another project (File > Open Recent too) and
//! opening another scene or a new one (SE-8) go through [`Studio::leave`], which
//! asks Save, Discard or Cancel while anything is unsaved, in the Studio's own dialog. The dialog
//! is modal: no shortcut runs under it and no press goes behind it; `Enter` saves, `Escape`
//! cancels. A save that fails closes nothing and shows its coded reason in the dialog. What does
//! not open keeps what is open, and the reason shows by the open field or on the start screen.
//! The same dialog box asks the confirmation of an action the Studio cannot undo (FB-3,
//! [`super::dialogs`]); one question is asked at a time.

use std::path::{Path, PathBuf};

use atlas_core::AtlasError;
use atlas_platform::PlatformEvent;
use atlas_reflect::Value;
use atlas_ui::layout::{Align, Container, Edges, Justify, LayoutStyle, Len};
use atlas_ui::widgets::{button, popup, ButtonStyle, Metrics, Widget};
use atlas_ui::{Decl, NodeKind, StyleOverrides, UiTree};
use atlas_ui_host::Ui;
use atlas_ui_style::{ColorRole, Component, Theme};

use super::dialogs::Confirm;
use super::{key_of, Studio};
use crate::commands;
use crate::panel::{arg_text, Diagnostic, Shared};
use crate::project::obj;
use crate::start::recent::same_folder;

/// The name of the dialog (a popup of the window, over everything).
pub const DIALOG: &str = "leave";
/// The name of its box.
pub(super) const BOX: &str = "box";
/// The name of the row of its buttons.
pub(super) const ACTIONS: &str = "actions";
/// The name of the block with the coded reason of a refusal, here, by the open field and on the
/// start screen.
pub const REASON: &str = "reason";
/// The width of the dialog in logical pixels.
const WIDTH: f32 = 480.0; // fixed: studio-visual-language section 12 (dialogs), the small width
/// The space inside the box and between its rows.
const PAD: f32 = 16.0; // fixed: studio-visual-language, the dialog's padding (`lg`)
/// The height of a line of a reason.
pub(crate) const LINE_H: f32 = 20.0; // fixed: the body text's line height
/// The width a character of a reason is given.
pub(super) const CHAR_W: f32 = 8.0; // fixed: more than the body face's mean character, so a line of a path fits
/// The size of the title's text.
const TITLE_PX: u8 = 16; // fixed: studio-visual-language section 12 (dialogs)

/// What is left for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Leave {
    /// Nothing: the Studio closes.
    Quit,
    /// The start screen in this window (Close Project, SE-1).
    Close,
    /// The project in a folder, with its entry scene or without it.
    Project(PathBuf, bool),
    /// Another scene of the open project, by its path in it.
    Scene(String),
    /// A new, empty scene of the open project (SE-8).
    NewScene,
}

/// What the shell keeps for leaving.
#[derive(Debug, Default)]
pub(super) struct Leaving {
    /// What the dialog asks about.
    pending: Option<Leave>,
    /// The dialog was opened (it is declared first).
    opened: bool,
    /// Why the save it asked for failed.
    failed: Option<String>,
    /// The window asked to close; answered by the next frame's configure.
    close_asked: bool,
    /// Why the last open was refused, until the person asks for something else.
    pub(super) refused: Option<String>,
    /// The open field shows with the reason after the next declaration (it was closed when the
    /// open was refused).
    pub(super) show_field: bool,
    /// The confirmation the dialog asks instead (FB-3).
    pub(super) confirm: Option<Confirm>,
}

impl Leaving {
    /// Whether the dialog asks (unsaved work or a confirmation).
    pub(super) fn asks(&self) -> bool {
        self.pending.is_some() || self.confirm.is_some()
    }

    /// The dialog shows again from its start: declared, then opened with its focus.
    pub(super) fn reopen(&mut self) {
        self.opened = false;
    }
}

/// The lines of a coded reason no wider than `width` pixels (a label does not wrap): broken
/// between words, and inside one that is longer than a line (a path).
pub(crate) fn reason_lines(reason: &str, width: f32) -> Vec<String> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a positive number of characters; `as` saturates"
    )]
    let most = ((width / CHAR_W) as usize).max(1);
    let mut lines: Vec<String> = Vec::new();
    for word in reason.split_whitespace() {
        let letters: Vec<char> = word.chars().collect();
        for (i, part) in letters.chunks(most).enumerate() {
            let fits = lines
                .last()
                .is_some_and(|l| l.chars().count() + 1 + part.len() <= most);
            match lines.last_mut() {
                Some(line) if i == 0 && fits => {
                    line.push(' ');
                    line.extend(part);
                }
                _ => lines.push(part.iter().collect()),
            }
        }
    }
    lines
}

/// A coded reason as lines `width` pixels wide, in the colour of an error.
pub(crate) fn reason_block(reason: &str, width: f32, theme: &Theme) -> Widget {
    let mut style = LayoutStyle::column();
    style.shrink = 0.0;
    style.width = Len::Px(width);
    let mut block = Widget::new(
        Decl::named(REASON, NodeKind::Container)
            .component(Component::Text)
            .overrides(crate::look::no_fill(theme)),
    )
    .with_layout(style);
    for (i, line) in reason_lines(reason, width).into_iter().enumerate() {
        let mut style = LayoutStyle::for_kind(NodeKind::Label);
        style.shrink = 0.0;
        style.height = Len::Px(LINE_H);
        block = block.child(
            Widget::new(
                Decl::named(&format!("l{i}"), NodeKind::Label)
                    .component(Component::Text)
                    .text(line)
                    .overrides(StyleOverrides {
                        fg: Some(theme.color(ColorRole::TextDanger)),
                        ..crate::look::no_fill(theme)
                    }),
            )
            .with_layout(style),
        );
    }
    block
}

/// The question of unsaved work, hidden until it is opened. The buttons stand secondary to
/// primary, Save last.
fn dialog(shared: &Shared, name: &str, failed: Option<&str>, theme: &Theme) -> Widget {
    let m = Metrics::default();
    let none = || obj(&[]);
    let answer = |name: &str, style: ButtonStyle, id: &str| {
        let title = shared.text(&format!("cmd.{id}"), &[]);
        button(name, &m, style, &title, None, Some((id, none())))
    };
    let buttons = vec![
        answer("cancel", ButtonStyle::Secondary, commands::LEAVE_CANCEL),
        answer("discard", ButtonStyle::Danger, commands::LEAVE_DISCARD),
        answer("save", ButtonStyle::Primary, commands::LEAVE_SAVE),
    ];
    let title = shared.text("leave.title", &[("name", name)]);
    let body = failed.map(|reason| reason_block(reason, BODY_W, theme));
    dialog_box(&title, body.into_iter().collect(), buttons, theme)
}

/// The width of a dialog's body: the box less its padding.
pub(super) const BODY_W: f32 = WIDTH - 2.0 * PAD; // fixed: follows the width and the padding

/// The one dialog kind of the shell (studio-visual-language, dialogs): a scrim the size of the
/// window with the box in its middle; in the box the title, the rows of `body` and the
/// right-aligned row of `buttons`.
pub(super) fn dialog_box(
    title: &str,
    body: Vec<Widget>,
    buttons: Vec<Widget>,
    theme: &Theme,
) -> Widget {
    let mut row = LayoutStyle::row();
    row.shrink = 0.0;
    if let Container::Stack(s) = &mut row.container {
        s.justify = Justify::End;
        s.align = Align::Center;
        s.gap = Len::Px(8.0);
    }
    let actions = Widget::new(
        Decl::named(ACTIONS, NodeKind::Container)
            .component(Component::Text)
            .overrides(crate::look::no_fill(theme)),
    )
    .with_layout(row)
    .children(buttons);
    let mut style = LayoutStyle::for_kind(NodeKind::Label);
    style.shrink = 0.0;
    let title = Widget::new(
        Decl::named("title", NodeKind::Label)
            .component(Component::Text)
            .text(title)
            .overrides(StyleOverrides {
                font_size: Some(TITLE_PX),
                ..crate::look::no_fill(theme)
            }),
    )
    .with_layout(style);
    let mut column = LayoutStyle::column();
    column.shrink = 0.0;
    column.width = Len::Px(WIDTH);
    column.padding = Edges::all(Len::Px(PAD));
    if let Container::Stack(s) = &mut column.container {
        s.gap = Len::Px(PAD);
    }
    let content = Widget::new(Decl::named(BOX, NodeKind::Panel).component(Component::Dialog))
        .with_layout(column)
        .child(title)
        .children(body);
    let mut whole = LayoutStyle::column();
    whole.width = Len::Pct(1.0);
    whole.height = Len::Pct(1.0);
    if let Container::Stack(s) = &mut whole.container {
        s.justify = Justify::Center;
        s.align = Align::Center;
    }
    let mut w = popup(DIALOG, content.child(actions), [0.0, 0.0]).with_layout(whole);
    let scrim = theme.color(ColorRole::Scrim);
    w.decl.component = Some(Component::Text);
    w.decl.overrides = Some(StyleOverrides {
        bg: Some(scrim),
        border: Some(atlas_ui_style::Rgba { a: 0, ..scrim }),
        ..StyleOverrides::NONE
    });
    w
}

impl Studio {
    /// The session's look at a frame's window events: the close of the window (its button,
    /// `Alt+F4`, the system) is the Studio's question, never the host's end; the rest goes
    /// through [`Studio::game_input`]. Returns the events the interface gets (`None`: all).
    pub fn window_events(
        &mut self,
        tree: &UiTree,
        events: &[PlatformEvent],
    ) -> Option<Vec<PlatformEvent>> {
        if !events.contains(&PlatformEvent::CloseRequested) {
            return self.input_events(tree, events);
        }
        self.leaving.close_asked = true;
        let rest: Vec<PlatformEvent> = events
            .iter()
            .filter(|e| **e != PlatformEvent::CloseRequested)
            .cloned()
            .collect();
        Some(self.input_events(tree, &rest).unwrap_or(rest))
    }

    /// The events through the game's input and the view's fly.
    fn input_events(
        &mut self,
        tree: &UiTree,
        events: &[PlatformEvent],
    ) -> Option<Vec<PlatformEvent>> {
        let kept = self.game_input(tree, events);
        let flown = self.fly_events(kept.as_deref().unwrap_or(events));
        flown.or(kept)
    }

    /// Whether anything of the open project is unsaved.
    fn unsaved(&self) -> bool {
        let project = self.shared.project.as_ref();
        project.is_some_and(crate::project::Project::is_dirty)
    }

    /// Leaves the open work for `what`: at once with nothing unsaved, else after the dialog's
    /// answer. Asked again while it asks, nothing changes; a confirmation it asks is answered
    /// Cancel.
    pub(super) fn leave(&mut self, ui: &mut Ui<'_>, what: Leave) {
        if self.leaving.confirm.take().is_some() {
            self.leaving.opened = false;
            self.redeclare.dirty = true;
            self.close_menus(ui);
        }
        if self.leaving.asks() {
            return;
        }
        if !self.unsaved() {
            self.go(ui, &what, false);
            // A refused open leaves its field as it is, with the reason.
            if self.leaving.refused.is_none() {
                self.close_menus(ui);
            }
            return;
        }
        self.give_input_back();
        self.close_menus(ui);
        self.leaving.pending = Some(what);
        self.leaving.opened = false;
        self.leaving.failed = None;
        self.redeclare.dirty = true;
    }

    /// Carries out `what`; `discard` drops what is unsaved, once `what` is there.
    fn go(&mut self, ui: &mut Ui<'_>, what: &Leave, discard: bool) {
        match what {
            Leave::Quit => {
                self.close(discard);
                ui.request_exit();
            }
            Leave::Close => self.close_to_start(discard),
            Leave::Project(dir, scene) => {
                // The Hub opens nothing itself: the project's Studio is a new process, and this
                // window closes (beta-installer design section 2.3).
                let opened = match self.hub.as_mut() {
                    Some(hub) => hub.start(dir, *scene).map(|()| ui.request_exit()),
                    None => self.open_replacing(dir, *scene, discard),
                };
                if let Err(e) = opened {
                    self.refuse(&e);
                    self.leaving.show_field = self.shared.project.is_some() && !self.open_popup;
                }
            }
            Leave::Scene(path) => self.change_scene(path, discard),
            Leave::NewScene => self.new_scene(discard),
        }
    }

    /// Close Project: the session ends (a live run stops, the lock is released, undo is dropped)
    /// and this window shows the start screen's list with the closed project selected.
    fn close_to_start(&mut self, discard: bool) {
        let root = self.shared.project.as_ref().and_then(|p| p.root());
        let root = root.map(crate::start::recent::full_path);
        self.close(discard);
        self.leaving.refused = None;
        let shared = &mut self.shared;
        shared.selection.clear();
        shared.versions.clear();
        *shared.armed_restore = None;
        *shared.recovery = None;
        shared.disk_changed.assign(None);
        let (Some(root), Some(s)) = (root, self.start.screen.as_mut()) else {
            return;
        };
        s.form = false;
        let closed = s
            .recent
            .entries()
            .iter()
            .find(|e| same_folder(Path::new(&e.path), &root));
        if let Some(e) = closed {
            s.selected = Some(e.path.clone());
        }
    }

    /// Opens the scene `path` of the project instead of the open one.
    pub(super) fn change_scene(&mut self, path: &str, discard: bool) {
        let Some(project) = self.shared.project.as_mut() else {
            return;
        };
        if let Err(e) = project.change_scene(path, discard) {
            self.shared.report(Diagnostic::of(&e, None));
            return;
        }
        self.shared.selection.clear();
        self.shared.disk_changed.assign(None);
        self.shared.view.reset_scene();
        self.shared.changed = true;
        self.remember_scene(path);
        // The journal starts again from the scene that is open now.
        self.history_saved();
    }

    /// Reports a refused open and keeps its reason to show where the person asked.
    pub(crate) fn refuse(&mut self, e: &AtlasError) {
        let d = Diagnostic::of(e, None);
        self.leaving.refused = Some(format!("{} {}", d.code, d.message));
        self.shared.report(d);
        self.redeclare.dirty = true;
    }

    /// Asks for the project in `dir` as the open field and the start screen do (without its scene
    /// when that option is set). A folder that holds no project is refused before any question;
    /// the folder that is open stays as it is.
    pub(super) fn ask_project(&mut self, ui: &mut Ui<'_>, dir: &Path) {
        self.leaving.refused = None;
        let open = self.shared.project.as_ref().and_then(|p| p.root());
        if open.is_some_and(|root| same_folder(root, dir)) {
            return self.close_menus(ui);
        }
        let start = self.start.screen.as_ref();
        let scene = !start.is_some_and(|s| s.without_scene);
        match crate::start::recent::project_name(dir) {
            Ok(_) => self.leave(ui, Leave::Project(dir.to_path_buf(), scene)),
            Err(e) => self.refuse(&e),
        }
    }

    /// Carries out an answer of the dialog, or the command that opens a scene or asks a
    /// confirmation; `false` when `id` is none of them.
    pub(super) fn leave_intent(&mut self, ui: &mut Ui<'_>, id: &str, args: &Value) -> bool {
        match id {
            commands::SCENE_OPEN => {
                let Some(path) = arg_text(args, "path") else {
                    return true;
                };
                let open = self.shared.project.as_ref().and_then(|p| p.scene());
                if open.is_none_or(|s| s.path() != path) {
                    self.leave(ui, Leave::Scene(path));
                }
            }
            commands::PROJECT_CLOSE => {
                if self.shared.project.is_some() {
                    self.leave(ui, Leave::Close);
                }
            }
            commands::LEAVE_SAVE => self.save_and_leave(ui),
            commands::LEAVE_DISCARD => self.leave_now(ui, true),
            commands::LEAVE_CANCEL => {
                self.leaving.pending = None;
                self.leaving.confirm = None;
                self.close_menus(ui);
            }
            commands::CONFIRM => self.ask_confirm(ui, args),
            commands::CONFIRM_ACCEPT => self.accept_confirm(ui),
            _ => return false,
        }
        true
    }

    /// Save: what does not save keeps everything open, the dialog with the reason.
    fn save_and_leave(&mut self, ui: &mut Ui<'_>) {
        if self.leaving.pending.is_none() {
            return;
        }
        match self.try_save() {
            Ok(()) => self.leave_now(ui, false),
            Err(e) => {
                let d = Diagnostic::of(&e, None);
                self.leaving.failed = Some(format!("{} {}", d.code, d.message));
                self.shared.report(d);
            }
        }
    }

    /// Closes the dialog and goes where it was asked to.
    fn leave_now(&mut self, ui: &mut Ui<'_>, discard: bool) {
        if let Some(what) = self.leaving.pending.take() {
            self.close_menus(ui);
            self.go(ui, &what, discard);
        }
    }

    /// The dialog's popup closed (`Escape`): the answer is Cancel.
    pub(super) fn leave_closed(&mut self) {
        if self.leaving.opened {
            self.leaving.pending = None;
            self.leaving.confirm = None;
        }
    }

    /// The dialog while it asks: the confirmation, else the question of unsaved work.
    pub(super) fn leave_widget(&self) -> Option<Widget> {
        if let Some(c) = &self.leaving.confirm {
            return Some(c.widget(&self.shared, &self.look));
        }
        self.leaving.pending.as_ref()?;
        let name = self.shared.project.as_ref().map_or("", |p| p.name());
        let failed = self.leaving.failed.as_deref();
        Some(dialog(&self.shared, name, failed, &self.look))
    }

    /// After the reconcile: the close the window asked for, the dialog that has just been
    /// declared (`Save` or the confirmation's action has the focus, so `Enter` answers with
    /// it), and the open field of a refused open.
    pub(super) fn leave_configure(&mut self, ui: &mut Ui<'_>) {
        if std::mem::take(&mut self.leaving.close_asked) {
            self.leave(ui, Leave::Quit);
        }
        if std::mem::take(&mut self.leaving.show_field) {
            self.show_open_field(ui);
        }
        if !self.leaving.asks() || self.leaving.opened {
            return;
        }
        if Self::node(ui.tree, &[DIALOG]).is_none() {
            return;
        }
        self.leaving.opened = true;
        self.open_popup_at(ui, &[DIALOG], atlas_ui::layout::Rect::default());
        let first = if self.leaving.confirm.is_some() {
            super::dialogs::ACCEPT
        } else {
            "save"
        };
        let first = Self::node(ui.tree, &[DIALOG, BOX, ACTIONS, first]);
        if let Some(key) = key_of(ui.tree, first) {
            let _ = ui.router.move_focus(ui.tree, key, ui.out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{reason_lines, CHAR_W};

    #[test]
    fn a_reason_breaks_between_words_and_inside_a_long_one() {
        let lines = |text: &str| reason_lines(text, 10.0 * CHAR_W);
        assert_eq!(lines("one two three"), ["one two", "three"]);
        assert_eq!(lines("1234567 12"), ["1234567 12"], "just fits");
        assert_eq!(lines("12345678 12"), ["12345678", "12"]);
        assert_eq!(lines("a 123456789012 b"), ["a", "1234567890", "12 b"]);
        assert!(lines("").is_empty());
        assert_eq!(reason_lines("ab", 0.0), ["a", "b"], "never no room");
    }
}
