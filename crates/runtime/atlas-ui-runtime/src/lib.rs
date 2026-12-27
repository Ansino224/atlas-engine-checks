//! The game interface (v0): screens and HUDs as project documents, drawn with the interface
//! runtime the Studio uses (`atlas-ui`, `atlas-ui-text`, `atlas-ui-style`, `atlas-ui-host`), so
//! the game and the editor share one layout, text and paint core.
//!
//! - [`document`]: [`UiDocument`], one `.atl` file (`//! atlas ui 1`) per screen: panels,
//!   labels, images, buttons and bars, flex layout, anchors, a reference size, a safe area and
//!   a theme ([`GameTheme`]) apart from the Studio's.
//! - [`binding`]: [`UiSources`], what bindings name (components of scene entities, resources
//!   the project registers), resolved at load and read only.
//! - [`model`]: [`UiModel`], the simulation side: reads the bindings and the `UiScreen`
//!   components once per tick into a [`UiState`].
//! - [`view`]: [`GameUiView`], the frame side: draws a state at any window size with the
//!   software painter and returns the commands of clicked buttons (an input action, or `ui:`
//!   and an event name) for the next tick. Text draws with the theme's font file, else the
//!   bundled default font ([`text_for`]).
//! - [`focus`]: [`UiNav`], keyboard and gamepad focus moves the view applies with the router
//!   of `atlas-ui` (explicit neighbours, spatial moves, modal scopes), no code per widget.
//! - [`images`]: [`UiImages`], the pictures of image elements; an element that names a view
//!   texture (`view:<name>`) leaves its place transparent for the host ([`GameUiView::views`]).
//! - [`list`]: [`ListRows`], lists bound to a list field, one row per item drawn from a
//!   template; the view declares only the rows that show and scrolls by wheel, drag and focus.
//!
//! Nothing here writes the world: buttons raise commands, systems and scripts act on them.
//! With the feature `present`, [`Presenter`] and [`Layer`] of `atlas-ui-host` draw the picture
//! over a 3D view in a window.

pub mod binding;
mod cells;
pub mod document;
pub mod errors;
pub mod focus;
pub mod images;
pub mod list;
mod list_view;
pub mod model;
mod screens;
pub mod theme;
pub mod view;

pub use binding::UiSources;
pub use document::{
    parse_document, row_command, split_row_command, AnchorSpec, BindMax, BindSource, BindSpec,
    Element, ElementKind, ElementLayout, ElementNav, Press, UiDocument, DOC_TYPE, DOC_VERSION,
    EVENT_PREFIX, ROW_HEIGHT, ROW_SEPARATOR,
};
pub use focus::UiNav;
pub use images::{picture_files, UiImages};
pub use list::ListRows;
pub use model::{BoundValue, Screen, UiModel, UiState};
pub use theme::GameTheme;
pub use view::{
    default_text, pointer_events, test_text, text_for, text_with_font, GameUiView, ShownView,
    UiFrame,
};

pub use atlas_ui::layout::PhysRect;
#[cfg(feature = "present")]
pub use atlas_ui_host::{Layer, Presenter};
