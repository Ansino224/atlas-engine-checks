//! The built-in panels, each built only through the panel API of [`crate::panel`].

pub mod add;
pub mod asset;
mod color_picker;
pub mod console;
mod console_bar;
mod console_filters;
#[cfg(test)]
mod console_filters_tests;
mod console_rows;
mod expression;
pub mod files;
pub mod game;
pub mod hierarchy;
pub mod hierarchy_drop;
pub mod inspector;
pub(crate) mod inspector_asset;
mod inspector_clip;
mod inspector_edit;
mod inspector_fields;
mod inspector_head;
mod inspector_list;
mod inspector_menus;
mod inspector_parts;
mod inspector_range;
mod inspector_rows;
mod inspector_script;
mod inspector_wrap;
mod inspector_write;
pub mod number;
mod pick_list;

use crate::panel::Panel;

/// The built-in panels, in host order.
#[must_use]
pub fn builtin() -> Vec<Box<dyn Panel>> {
    vec![
        Box::new(hierarchy::Hierarchy::default()),
        Box::new(crate::viewport::panel::Viewport::default()),
        Box::new(inspector::Inspector::default()),
        Box::new(console::Console::default()),
        Box::new(files::Files::default()),
        Box::new(game::Game),
    ]
}

#[cfg(test)]
mod game_input_tests;
#[cfg(test)]
mod game_pad_tests;
#[cfg(test)]
mod game_tests;
#[cfg(test)]
mod hierarchy_row_tests;
