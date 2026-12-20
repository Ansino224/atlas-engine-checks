//! The system dialogs in the shell (package HS-5): Choose in the open field and in the New
//! project form, and Show in folder. A dialog is open off the frame; its answer is taken in the
//! frame it wakes. Without dialogs (a script, a hidden window) there are no buttons.

use std::path::{Path, PathBuf};

use atlas_core::Result;
use atlas_platform::{DialogKind, DialogRequest, Dialogs};
use atlas_reflect::Value;
use atlas_ui_host::Ui;

use super::Studio;
use crate::commands::{FOLDER_CHOOSE, SHOW_IN_FOLDER};
use crate::panel::{arg_text, Diagnostic};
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
        self.shared.dialogs = true;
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
            Choice::New => "start.new_path",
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
                // Asked from nowhere on the screen: the field shows why it did not open.
                let refused = self.leaving.refused.is_some();
                self.leaving.show_field |=
                    refused && self.shared.project.is_some() && !self.open_popup;
            }
            Choice::New => {
                self.dialogs.new_path = dir.to_string_lossy().into_owned();
                self.focus_after = Some((None, CREATE.to_owned()));
            }
        }
    }
}
