//! Basic widgets (slice UI-R10, first half): functions that return a [`Widget`], a declaration
//! subtree with the router properties, layout, behaviour and accessibility data of its nodes, and
//! the [`Widgets`] driver that binds them to a tree and reacts to the router's actions.
//!
//! Widgets are data, not stateful objects: what the person changed lives in the view-state store
//! (the selected tab), the style flags (checked, hovered) or the model (a slider value, which the
//! host reads from [`WidgetEvent`]s and declares again). Texts are localisation keys. A text
//! field ([`text_field`]) is declared here; its editing lives in the host's field system
//! (`atlas-ui-text`), which reads the [`FieldInput`]s of [`WidgetEvent::Field`].

mod chrome;
mod controls;
mod drive;
mod drive_keys;
mod driver;
mod field;
mod menu;
mod placement;
mod range;
mod spec;
mod tabs;

pub use chrome::{split, split_handle};
pub use controls::{
    button, checkbox, icon, icon_button, label, progress, radio_group, separator, switch,
    toggle_button, ButtonStyle, Choice, CommandCall,
};
pub use driver::{Output, WidgetEvent, Widgets, DEFAULT_TOOLTIP_DELAY_MS};
pub use field::{
    rect_style, text_field, FieldInput, FieldKind, FIELD_CARET, FIELD_SELECTION, FIELD_TEXT,
    MULTI_CLICK_MS,
};
pub use menu::{
    menu, menu_bar, menu_button, menu_item, popup, tooltip_host, with_tooltip, MenuEntry,
    MenuItemSpec,
};
pub use placement::{place, Side};
pub use range::{fraction, scroll_bar, slider, snap};
pub use spec::{Access, Behavior, Metrics, Role, Widget};
pub use tabs::{panel_chrome, tabs};

#[cfg(test)]
mod controls_tests;
#[cfg(test)]
mod field_tests;
#[cfg(test)]
mod golden_tests;
#[cfg(test)]
mod menu_look_tests;
#[cfg(test)]
mod menu_tests;
#[cfg(test)]
mod range_tests;
#[cfg(test)]
mod scenario_tests;
#[cfg(test)]
mod test_support;
