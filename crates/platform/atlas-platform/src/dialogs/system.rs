//! The operating system's dialogs (feature `dialogs`, the message box alone with `message`): the
//! only file that names `rfd`. Built for Windows; elsewhere there are none yet.

use super::Dialogs;
#[cfg(feature = "dialogs")]
use crate::Window;

/// The system's message box, with no window; a dialog of another kind is refused, and so is the
/// message where this build has none.
#[must_use]
pub fn message_dialogs() -> Dialogs {
    #[cfg(windows)]
    return Dialogs::new(windows::Message);
    #[cfg(not(windows))]
    return Dialogs::default();
}

/// The system's dialogs, over `window`; none where this build has none.
#[cfg(all(feature = "dialogs", not(windows)))]
#[must_use]
pub fn system_dialogs(_window: &Window) -> Option<Dialogs> {
    None
}

/// The system's dialogs, over `window`; none where this build has none.
#[cfg(all(feature = "dialogs", windows))]
#[must_use]
pub fn system_dialogs(window: &Window) -> Option<Dialogs> {
    Some(Dialogs::new(windows::Native {
        window: window.clone(),
    }))
}

#[cfg(windows)]
mod windows {
    use atlas_core::{err, Result};

    use crate::dialogs::{DialogBackend, DialogKind, DialogRequest, Pick, ShowCommand};
    use crate::errors::DIALOG_FAILED;
    #[cfg(feature = "dialogs")]
    use crate::Window;

    /// The message box of Windows, with no owner.
    pub(super) struct Message;

    /// A message box, not shown yet.
    fn message(title: &str, text: &str) -> rfd::MessageDialog {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(title)
            .set_description(text)
    }

    /// Shows `message`; that it was closed is its whole answer.
    fn shown(message: rfd::MessageDialog) -> Pick {
        Box::new(move || {
            message.show();
            Some(Vec::new())
        })
    }

    impl DialogBackend for Message {
        fn dialog(&mut self, request: &DialogRequest) -> Result<Pick> {
            match &request.kind {
                DialogKind::Message { text } => Ok(shown(message(&request.title, text))),
                _ => Err(err!(DIALOG_FAILED, reason = "only messages are shown here")),
            }
        }

        fn launch(&mut self, _command: &ShowCommand) -> Result<()> {
            Err(err!(DIALOG_FAILED, reason = "only messages are shown here"))
        }
    }

    /// The dialogs of Windows, owned by the window: it takes no input while one is open.
    #[cfg(feature = "dialogs")]
    pub(super) struct Native {
        pub(super) window: Window,
    }

    #[cfg(feature = "dialogs")]
    impl DialogBackend for Native {
        fn dialog(&mut self, request: &DialogRequest) -> Result<Pick> {
            if let DialogKind::Message { text } = &request.kind {
                return Ok(shown(
                    message(&request.title, text).set_parent(&self.window),
                ));
            }
            let mut dialog = rfd::FileDialog::new()
                .set_parent(&self.window)
                .set_title(&request.title);
            if let Some(start) = &request.start {
                dialog = dialog.set_directory(start);
            }
            for f in &request.filters {
                dialog = dialog.add_filter(&f.name, &f.extensions);
            }
            Ok(match &request.kind {
                DialogKind::Message { .. } => Box::new(|| None),
                DialogKind::Folder => Box::new(move || Some(vec![dialog.pick_folder()?])),
                DialogKind::File => Box::new(move || Some(vec![dialog.pick_file()?])),
                DialogKind::Files => Box::new(move || dialog.pick_files()),
                DialogKind::Save { name } => {
                    let dialog = dialog.set_file_name(name);
                    Box::new(move || Some(vec![dialog.save_file()?]))
                }
            })
        }

        fn launch(&mut self, command: &ShowCommand) -> Result<()> {
            use std::os::windows::process::CommandExt;
            // Not waited for: it lives on its own, and its exit code says nothing.
            std::process::Command::new(&command.program)
                .raw_arg(&command.argument)
                .spawn()
                .map(drop)
                .map_err(|e| err!(DIALOG_FAILED, reason = e))
        }
    }
}
