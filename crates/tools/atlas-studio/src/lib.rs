//! Atlas Studio, the shell: a window (or a screenshot with no window) that shows an `atlas-ui`
//! surface through `atlas-ui-host`: the menu bar, the dock of panels over an open project, the
//! status bar and the command palette.
//!
//! - [`cli`]: the command line, usage errors and the screenshot command.
//! - [`session`]: a host and an app, what the window and the screenshot both run.
//! - [`setup`]: the one-file setup's window and the uninstall window, over `atlas-install`.
//! - [`shell`]: the Studio as a `UiApp`; [`chrome`]: its menu bar, status bar and palette.
//! - [`panel`]: the panel API (`Panel`, `PanelHost`, `Shared`); [`panels`]: the built-in ones.
//! - [`project`]: the open project behind the command dispatcher; [`selection`]: the selection.
//! - [`scripts`]: what the project's behaviour scripts export, read off the frame.
//! - [`commands`]: the Studio's own commands, the catalog, the sink and the shortcuts.
//! - [`play`]: play and stop, the project run in a separate process on a copy of the edit state.
//! - [`gate`]: the Gate A chain (`--gate-a`).
//! - [`demo`]: the demo panel the `--profile` command measures.
//! - [`profile`]: the `--profile` command, the frame time breakdown with no window.
//! - [`start`]: the start screen (recent projects, New project, Open) with no project open.
//! - [`prefs`]: the person's theme, accent and interface scale, saved in the state folder.
//! - [`strings`]: the `en` and `es` catalogues.
//! - [`fonts`]: the bundled faces (Inter, `JetBrains Mono`) and their licence notices.
//! - `window` (feature `window`): the real window and the GPU presenter.
//!
//! System fonts are loaded by the binary only, as fallback faces for scripts the bundled faces
//! lack; the library and the tests take a text system.

pub mod check;
pub mod child;
pub mod chrome;
pub mod cli;
pub mod commands;
pub mod demo;
pub mod editor;
pub mod errors;
pub mod fonts;
#[cfg_attr(
    not(feature = "window"),
    expect(dead_code, reason = "all but the series is the window's")
)]
mod frame_stats;
pub mod gate;
mod gpu_errors;
pub mod history;
pub mod kept;
pub mod layouts;
pub mod live;
pub mod look;
pub mod open;
pub mod panel;
pub mod panels;
pub mod play;
pub mod prefs;
pub mod profile;
pub mod project;
pub mod scripts;
pub mod selection;
pub mod session;
pub mod setup;
pub mod shaders;
pub mod shared;
pub mod shell;
pub mod start;
pub mod state_place;
pub mod strings;
pub mod task;
pub mod viewport;
pub mod wake;
#[cfg(feature = "window")]
pub mod window;

#[cfg(test)]
mod add_tests;
#[cfg(test)]
mod canvas_panels_tests;
#[cfg(test)]
mod child_tests;
#[cfg(test)]
mod component_clipboard_tests;
#[cfg(test)]
mod confirm_tests;
#[cfg(test)]
mod console_lines_tests;
#[cfg(test)]
mod console_tests;
#[cfg(test)]
mod cursor_tests;
#[cfg(test)]
mod dialogs_tests;
#[cfg(test)]
mod dirty_marks_tests;
#[cfg(test)]
mod docking_fit_tests;
#[cfg(test)]
mod docking_layout_tests;
#[cfg(test)]
mod docking_tests;
#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod entity_clipboard_tests;
#[cfg(test)]
mod fields_tests;
#[cfg(test)]
mod files_select_tests;
#[cfg(test)]
mod files_tests;
#[cfg(test)]
mod fonts_tests;
#[cfg(test)]
mod gpu_errors_tests;
#[cfg(test)]
mod header_tests;
#[cfg(test)]
mod history_shell_tests;
#[cfg(test)]
mod hub_tests;
#[cfg(test)]
mod idle_tests;
#[cfg(test)]
mod inspector_canvas_tests;
#[cfg(test)]
mod inspector_look_tests;
#[cfg(test)]
mod inspector_sweep_tests;
#[cfg(test)]
mod kept_tests;
#[cfg(test)]
mod keys_tests;
#[cfg(test)]
mod leak_tests;
#[cfg(test)]
mod list_edit_tests;
#[cfg(test)]
mod long_path_tests;
#[cfg(test)]
mod menus_tests;
#[cfg(test)]
mod multi_edit_tests;
#[cfg(test)]
mod narrow_tests;
#[cfg(test)]
mod open_load_tests;
#[cfg(test)]
mod open_tests;
#[cfg(test)]
mod open_time_tests;
#[cfg(test)]
mod pause_on_error_tests;
#[cfg(test)]
mod play_shell_tests;
#[cfg(test)]
mod play_start_tests;
#[cfg(test)]
mod polish_tests;
#[cfg(test)]
mod prefs_tests;
#[cfg(test)]
mod project_limits_tests;
#[cfg(test)]
mod property_tests;
#[cfg(test)]
mod responsive_tests;
#[cfg(test)]
mod roots_tests;
#[cfg(test)]
mod run_end_tests;
#[cfg(test)]
mod safe_close_tests;
#[cfg(test)]
mod scenes_tests;
#[cfg(test)]
mod script_rows_tests;
#[cfg(test)]
mod selection_commands_tests;
#[cfg(test)]
mod selection_tests;
#[cfg(test)]
mod setup_place_tests;
#[cfg(test)]
mod setup_tests;
#[cfg(test)]
mod shaders_tests;
#[cfg(test)]
mod shell_tests;
#[cfg(test)]
mod shortcuts_tests;
#[cfg(test)]
mod split_tip_tests;
#[cfg(test)]
mod start_list_tests;
#[cfg(test)]
mod start_project_tests;
#[cfg(test)]
mod start_tests;
#[cfg(test)]
mod state_place_tests;
#[cfg(test)]
mod studio_support;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod usability_tests;
#[cfg(test)]
mod visual_tests;

/// Counts what is alive for the leak checks.
#[cfg(test)]
#[global_allocator]
static COUNTING: atlas_memtrack_alloc::Counting = atlas_memtrack_alloc::Counting;
