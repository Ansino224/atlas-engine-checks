//! Containers (slice UI-R2b): scroll viewports, virtualised lists, splits and the docking model.

pub mod dock;
mod dock_size;
mod dock_text;
mod dock_ui;
mod fenwick;
pub mod scroll;
pub mod split;
pub mod virtual_list;

pub use dock::{DockNode, DockSide, DockTarget, DockTree, FloatingWindow, TabStack};
pub use dock_ui::{DockLayout, DockSplit};
pub use split::{resize_weights, SplitSpec};
pub use virtual_list::{ListSource, VirtualList, Window};

#[cfg(test)]
mod dock_size_tests;
#[cfg(test)]
mod dock_tests;
#[cfg(test)]
mod property_tests;
#[cfg(test)]
mod scroll_tests;
#[cfg(test)]
mod split_tests;
#[cfg(test)]
mod virtual_list_tests;
