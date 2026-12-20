//! Error registry for the `PLATFORM` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    EVENT_LOOP_FAILED = "PLATFORM", 1, Environment, Error, "The window event loop could not be created or failed: {reason}", "A display is required (no desktop session, or a remote session without one); use the headless platform for servers and tests.";
    WINDOW_FAILED = "PLATFORM", 2, Environment, Error, "The window could not be created: {reason}", "Check that the display is available and that the requested size is supported.";
    GAMEPAD_FAILED = "PLATFORM", 3, Environment, Error, "The controller system could not be opened: {reason}", "Controllers are optional: run without the `gamepad` feature, or check the operating system's controller service.";
    CLIPBOARD_FAILED = "PLATFORM", 4, Environment, Error, "The clipboard could not be used: {reason}", "The clipboard needs a desktop session; copy again, or check that another program is not holding the clipboard.";
    DIALOG_BUSY = "PLATFORM", 5, Usage, Error, "A system dialog is open already", "Answer or cancel the open dialog first: there is one at a time.";
    DIALOG_FAILED = "PLATFORM", 6, Environment, Error, "The system could not show it: {reason}", "Type the path instead, or try again; the dialogs need a desktop session.";
    SHOW_FAILED = "PLATFORM", 7, Usage, Error, "`{path}` cannot be shown in the file manager: {reason}", "Check that the file or folder is still there; a moved project is found again with Locate on the start screen.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
