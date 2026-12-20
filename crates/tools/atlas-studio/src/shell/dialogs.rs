//! The system dialogs in the shell (package HS-5): Choose in the open field and in the New
//! project form, Open Project's picker and Show Project Folder (SE-2), Show in folder, and the
//! file of Save Scene As (SE-8). A dialog is open off the frame; its answer is taken in the frame it
//! wakes. Without dialogs (a script, a hidden window) there are no buttons and Open Project shows
//! the typed field.
//!
//! The Studio's own confirmation (package FB-3, studio-ux 9.1): an action the Studio cannot undo
//! (a delete, a discard, an overwrite, a revert) asks once through `studio.confirm`, in the box of
//! the question of unsaved work; a command the project can undo (a scene edit) never asks.
//! `Enter` confirms (the action has the focus), `Escape` cancels; no shortcut runs under it.

use std::path::{Path, PathBuf};

use atlas_core::Result;
use atlas_platform::{DialogKind, DialogRequest, Dialogs};
use atlas_reflect::Value;
use atlas_ui::layout::{LayoutStyle, Len};
use atlas_ui::widgets::{button, ButtonStyle, Metrics, Widget};
use atlas_ui::{Decl, NodeKind, StyleOverrides};
use atlas_ui_host::Ui;
use atlas_ui_style::{ColorRole, Component, Theme};

use super::leaving::{dialog_box, BODY_W, CHAR_W, LINE_H};
use super::Studio;
use crate::commands::{
    CONFIRM, CONFIRM_ACCEPT, FOLDER_CHOOSE, LEAVE_CANCEL, PROJECT_SHOW, SHOW_IN_FOLDER,
};
use crate::panel::{arg_text, Diagnostic, Shared};
use crate::project::obj;
use crate::start::view::CREATE;

/// The word of [`FOLDER_CHOOSE`] for the folder of a new project.
pub(crate) const FOR_NEW: &str = "new"; // fixed: a word of the command's arguments

/// What the open dialog's folder is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    /// A project to open (or the one Locate looks for).
    Open,
    /// The folder of the New project form.
    New,
    /// The file Save Scene As writes (SE-8).
    SceneAs,
}

/// The dialogs of the shell.
#[derive(Debug, Default)]
pub(super) struct DialogShell {
    system: Dialogs,
    asked: Option<Choice>,
    /// The text of the New project form's folder field.
    pub(super) new_path: String,
}

impl Studio {
    /// Sets the dialogs (the window gives the system's; a test gives a fake one).
    pub fn set_dialogs(&mut self, dialogs: Dialogs) {
        self.dialogs.system = dialogs;
        self.shared.dialogs.assign(true);
        self.redeclare.dirty = true;
    }

    /// Whether a dialog is open.
    #[must_use]
    pub fn dialog_open(&self) -> bool {
        self.dialogs.system.is_open()
    }

    /// Whether the open field is shown.
    #[cfg(test)]
    pub(crate) fn open_field_shown(&self) -> bool {
        self.open_popup
    }

    /// Shows the open field on the next frame, as a refused pick does.
    #[cfg(test)]
    pub(crate) fn show_open_field_for_tests(&mut self) {
        self.leaving.show_field = true;
        self.redeclare.dirty = true;
    }

    /// Where a dialog starts: beside the project Locate looks for, else the last one opened.
    fn dialog_start(&self) -> Option<PathBuf> {
        let start = self.start.screen.as_ref()?;
        let newest = || start.recent.entries().iter().max_by_key(|e| e.opened);
        let path = match &start.locating {
            Some(path) => path,
            None => &newest()?.path,
        };
        Path::new(path).parent().map(Path::to_path_buf)
    }

    fn choose_folder(&mut self, choice: Choice) -> Result<()> {
        let title = match choice {
            Choice::Open => "open.path",
            Choice::New | Choice::SceneAs => "start.new_path",
        };
        let request = DialogRequest {
            kind: DialogKind::Folder,
            title: self.shared.text(title, &[]),
            start: self.dialog_start(),
            filters: Vec::new(),
        };
        let wake = self.shared.wake.clone().unwrap_or_default();
        self.dialogs.system.open(&request, move || wake.wake())?;
        self.dialogs.asked = Some(choice);
        Ok(())
    }

    /// Asks where Save Scene As writes: the save dialog in the open scene's folder, with its name.
    ///
    /// # Errors
    /// The dialog's (one is open already, none can be shown).
    pub(super) fn choose_scene_file(&mut self, folder: PathBuf, name: String) -> Result<()> {
        let request = DialogRequest {
            kind: DialogKind::Save { name },
            title: self.shared.text("cmd.studio.scene.save_as", &[]),
            start: Some(folder),
            filters: Vec::new(),
        };
        let wake = self.shared.wake.clone().unwrap_or_default();
        self.dialogs.system.open(&request, move || wake.wake())?;
        self.dialogs.asked = Some(Choice::SceneAs);
        Ok(())
    }

    /// Shows `path` in the file manager, else the folder of the open project.
    fn show_in_folder(&mut self, path: Option<String>) -> Result<()> {
        let root = || self.shared.project.as_ref()?.root().map(Path::to_path_buf);
        match path.map(PathBuf::from).or_else(root) {
            Some(path) => self.dialogs.system.show_in_folder(&path),
            None => Ok(()),
        }
    }

    /// Carries out a command of the dialogs; `false` when `id` is not one.
    pub(super) fn dialog_intent(&mut self, id: &str, args: &Value) -> bool {
        let done = match id {
            FOLDER_CHOOSE => {
                self.leaving.refused = None;
                let new = arg_text(args, "for").as_deref() == Some(FOR_NEW);
                self.choose_folder(if new { Choice::New } else { Choice::Open })
            }
            SHOW_IN_FOLDER => self.show_in_folder(arg_text(args, "path")),
            // The manifest selected puts the file manager inside the project's folder.
            PROJECT_SHOW => match self.shared.project.as_ref().and_then(|p| p.root()) {
                Some(root) => {
                    let manifest = root.join(atlas_project::MANIFEST_FILE);
                    self.dialogs.system.show_in_folder(&manifest)
                }
                None => Ok(()),
            },
            _ => return false,
        };
        if let Err(e) = done {
            // The start screen shows the reason; a project shows it in its console.
            if self.shared.project.is_none() {
                self.refuse(&e);
            } else {
                self.shared.report(Diagnostic::of(&e, None));
            }
        }
        true
    }

    /// Takes the answer of the open dialog when it is there; a cancel changes nothing.
    pub(super) fn dialog_frame(&mut self, ui: &mut Ui<'_>) {
        let Some(answer) = self.dialogs.system.poll() else {
            return;
        };
        let asked = self.dialogs.asked.take();
        let picked = match answer {
            Ok(paths) => paths.into_iter().next(),
            Err(e) => return self.refuse(&e),
        };
        let (Some(choice), Some(dir)) = (asked, picked) else {
            return;
        };
        self.redeclare.dirty = true;
        match choice {
            Choice::Open => {
                self.open_field(ui, &dir);
                // Asked from nowhere on the screen (`Ctrl+O`, the menu, the start screen's Open
                // folder): the field shows why it did not open.
                let refused = self.leaving.refused.is_some();
                self.leaving.show_field |= refused && !self.open_popup;
            }
            Choice::New => {
                self.dialogs.new_path = dir.to_string_lossy().into_owned();
                self.focus_after = Some((None, CREATE.to_owned()));
            }
            Choice::SceneAs => self.save_scene_to(&dir),
        }
    }
}

/// The name of a confirmation's action button.
pub(super) const ACCEPT: &str = "accept";
/// The names a confirmation lists before it gives a count of the rest.
pub(crate) const SHOWN: usize = 10; // fixed: studio-ux 9.1, at most ten names then a count

/// What a confirmation asks before: the actions the Studio cannot undo (studio-ux 9.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// Files or folders go to the Recycle Bin.
    Delete,
    /// Unsaved changes are dropped.
    Discard,
    /// A file is written over.
    Overwrite,
    /// The project goes back to an earlier state.
    Revert,
}

impl Act {
    fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "delete" => Self::Delete,
            "discard" => Self::Discard,
            "overwrite" => Self::Overwrite,
            "revert" => Self::Revert,
            _ => return None,
        })
    }

    fn word(self) -> &'static str {
        match self {
            Self::Delete => "delete",
            Self::Discard => "discard",
            Self::Overwrite => "overwrite",
            Self::Revert => "revert",
        }
    }
}

/// A question asked once before an action the Studio cannot undo: the action, what it reaches,
/// the documents that still name them, and the command that runs on the answer.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Confirm {
    act: Act,
    names: Vec<String>,
    referrers: Vec<String>,
    then: String,
    with: Value,
}

/// The texts of a list field of `args` (absent: none).
fn texts(args: &Value, field: &str) -> Vec<String> {
    let Some(Value::List(items)) = args.field(field) else {
        return Vec::new();
    };
    let text = |v: &Value| match v {
        Value::Str(s) => Some(s.clone()),
        _ => None,
    };
    items.iter().filter_map(text).collect()
}

/// The first [`SHOWN`] of `items` and how many more there are.
pub(crate) fn shown(items: &[String]) -> (&[String], usize) {
    let n = items.len().min(SHOWN);
    (&items[..n], items.len() - n)
}

/// `name` in at most `most` characters: a longer one keeps its end (a path's file name).
pub(crate) fn fit(name: &str, most: usize) -> String {
    let count = name.chars().count();
    if count <= most {
        return name.to_owned();
    }
    let kept = most.saturating_sub(3);
    let tail: String = name.chars().skip(count - kept).collect();
    format!("...{tail}")
}

impl Confirm {
    /// The question of `studio.confirm`'s arguments; `None` when they ask nothing (an unknown
    /// action, no names, no command, or the confirmation itself).
    pub(super) fn from_args(args: &Value) -> Option<Self> {
        let act = Act::parse(&arg_text(args, "action")?)?;
        let then = arg_text(args, "then")?;
        let names = texts(args, "names");
        if names.is_empty() || then == CONFIRM || then == CONFIRM_ACCEPT {
            return None;
        }
        Some(Self {
            act,
            names,
            referrers: texts(args, "referrers"),
            then,
            with: args.field("with").cloned().unwrap_or_else(|| obj(&[])),
        })
    }

    /// The dialog: the action as its title, the names (more than one), the documents that
    /// still name them, then Cancel and the action (`button_danger`).
    pub(super) fn widget(&self, shared: &Shared, theme: &Theme) -> Widget {
        let word = self.act.word();
        let title = match self.names.as_slice() {
            [one] => shared.text(&format!("dialog.confirm.{word}.one"), &[("name", one)]),
            many => {
                let count = many.len().to_string();
                let key = format!("dialog.confirm.{word}.many");
                shared.text(&key, &[("count", &count)])
            }
        };
        let mut body = Vec::new();
        if self.names.len() > 1 {
            body.push(list(shared, "names", None, &self.names, theme));
        }
        if !self.referrers.is_empty() {
            let label = shared.text("dialog.confirm.referrers", &[]);
            body.push(list(
                shared,
                "referrers",
                Some(&label),
                &self.referrers,
                theme,
            ));
        }
        let m = Metrics::default();
        let cancel = shared.text(&format!("cmd.{LEAVE_CANCEL}"), &[]);
        let action = shared.text(&format!("dialog.confirm.{word}"), &[]);
        let buttons = vec![
            button(
                "cancel",
                &m,
                ButtonStyle::Secondary,
                &cancel,
                None,
                Some((LEAVE_CANCEL, obj(&[]))),
            ),
            button(
                ACCEPT,
                &m,
                ButtonStyle::Danger,
                &action,
                None,
                Some((CONFIRM_ACCEPT, obj(&[]))),
            ),
        ];
        dialog_box(&title, body, buttons, theme)
    }
}

/// One line of a confirmation's body.
fn line(name: &str, text: &str, color: ColorRole, theme: &Theme) -> Widget {
    let mut style = LayoutStyle::for_kind(NodeKind::Label);
    style.shrink = 0.0;
    style.height = Len::Px(LINE_H);
    Widget::new(
        Decl::named(name, NodeKind::Label)
            .component(Component::Text)
            .text(text)
            .overrides(StyleOverrides {
                fg: Some(theme.color(color)),
                ..crate::look::no_fill(theme)
            }),
    )
    .with_layout(style)
}

/// A block of the body: an optional label, at most [`SHOWN`] items, then the count of the rest.
fn list(
    shared: &Shared,
    name: &str,
    label: Option<&str>,
    items: &[String],
    theme: &Theme,
) -> Widget {
    let mut style = LayoutStyle::column();
    style.shrink = 0.0;
    style.width = Len::Px(BODY_W);
    let mut block = Widget::new(
        Decl::named(name, NodeKind::Container)
            .component(Component::Text)
            .overrides(crate::look::no_fill(theme)),
    )
    .with_layout(style);
    if let Some(label) = label {
        block = block.child(line("label", label, ColorRole::TextMuted, theme));
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a positive number of characters; `as` saturates"
    )]
    let most = (BODY_W / CHAR_W) as usize;
    let (first, rest) = shown(items);
    for (i, item) in first.iter().enumerate() {
        block = block.child(line(
            &format!("n{i}"),
            &fit(item, most),
            ColorRole::Text,
            theme,
        ));
    }
    if rest > 0 {
        let more = shared.count_text("dialog.confirm.more", rest as u64);
        block = block.child(line("more", &more, ColorRole::TextMuted, theme));
    }
    block
}

impl Studio {
    /// Whether `id` is a project command that can be undone (a scene edit): it never asks.
    fn undoable(&self, id: &str) -> bool {
        let project = self.shared.project.as_ref();
        project
            .and_then(|p| p.dispatcher().spec(id))
            .is_some_and(|s| s.undoable)
    }

    /// Runs `id` as the person asked it: a project command through the project, any other
    /// through the shell and the panels.
    fn run_asked(&mut self, ui: &mut Ui<'_>, id: &str, args: Value) {
        let project = self.shared.project.as_ref();
        if project.is_some_and(|p| p.dispatcher().spec(id).is_some()) {
            let _ = self.shared.run(id, args);
        } else {
            self.intent(ui, id, &args);
        }
    }

    /// `studio.confirm`: asks once before the command, unless the Studio can undo it (then it
    /// runs at once: a scene edit never asks). Asked while another question asks, nothing
    /// changes.
    pub(super) fn ask_confirm(&mut self, ui: &mut Ui<'_>, args: &Value) {
        let Some(confirm) = Confirm::from_args(args) else {
            return;
        };
        if self.undoable(&confirm.then) {
            return self.run_asked(ui, &confirm.then, confirm.with);
        }
        if self.leaving.asks() {
            return;
        }
        self.give_input_back();
        self.close_menus(ui);
        self.leaving.confirm = Some(confirm);
        self.leaving.reopen();
        self.redeclare.dirty = true;
    }

    /// The action of the confirmation: the dialog closes and its command runs once.
    pub(super) fn accept_confirm(&mut self, ui: &mut Ui<'_>) {
        let Some(confirm) = self.leaving.confirm.take() else {
            return;
        };
        self.redeclare.dirty = true;
        self.close_menus(ui);
        self.run_asked(ui, &confirm.then, confirm.with);
    }
}
