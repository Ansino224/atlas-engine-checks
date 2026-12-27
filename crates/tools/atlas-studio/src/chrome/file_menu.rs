//! The end of the File menu with a project open (studio-essentials section 4): Show Project
//! Folder (SE-2), then Quit.

use atlas_ui::widgets::MenuEntry;

use crate::commands::{PROJECT_SHOW, QUIT};

/// The last items of the File menu, each made by `it` from its command id.
pub(super) fn tail(it: impl Fn(&str) -> MenuEntry) -> [MenuEntry; 4] {
    [
        MenuEntry::Separator,
        it(PROJECT_SHOW),
        MenuEntry::Separator,
        it(QUIT),
    ]
}
