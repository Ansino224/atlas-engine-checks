//! The layouts in the window's chrome (CU-1): the menu of layouts under the title bar's button, View > Panels and View > Layout, the field of a
//! layout's name, and what the empty window shows when every panel is closed; and File > Open
//! Recent (SE-1), the other submenu built from the shell's state.

use atlas_ui::commands::{BindingTable, Context};
use atlas_ui::layout::{Align, Container, Edges, Justify, LayoutStyle, Len};
use atlas_ui::widgets::{
    button, menu, popup, text_field, ButtonStyle, FieldKind, MenuEntry, MenuItemSpec, Metrics,
    Widget,
};
use atlas_ui::{Decl, NodeKind};
use atlas_ui_style::Component;

use super::item;
use crate::commands::{
    Catalog, LAYOUT_APPLY, LAYOUT_REMOVE, LAYOUT_RESET, LAYOUT_SAVE, LAYOUT_SAVE_PROJECT,
    PROJECT_CLOSE, RECENT_OPEN, TOGGLE_PANEL,
};
use crate::layouts::Preset;
use crate::panel::{PanelHost, Shared};
use crate::project::{obj, text};
use crate::start::recent::same_folder;
use std::path::Path;

/// The name of the menu of layouts (a popup of the window).
pub const LAYOUT_MENU: &str = "layoutmenu";
/// The name of the popup that asks for a layout's name.
pub const NAME_POPUP: &str = "layoutname";
/// The name of its field.
pub const LAYOUT_NAME: &str = "layout_name";
/// The name of what the empty window shows.
pub const REOPEN: &str = "reopen";
/// The size of the popup that asks for a layout's name, logical pixels.
pub const NAME_SIZE: [f32; 2] = [320.0, 40.0]; // fixed: one field

/// What the chrome reads to show the menus of commands.
#[derive(Clone, Copy, Debug)]
pub struct Menus<'a> {
    /// The document model.
    pub shared: &'a Shared,
    /// The panels.
    pub panels: &'a PanelHost,
    /// The commands.
    pub catalog: &'a Catalog,
    /// The keys.
    pub table: &'a BindingTable,
    /// The context.
    pub ctx: &'a Context,
    /// The start screen, whose recent list File > Open Recent shows.
    pub recent: Option<&'a crate::start::Start>,
}

/// Most projects File > Open Recent lists.
const RECENT_SHOWN: usize = 10; // fixed: studio-essentials section 4, File

impl Menus<'_> {
    pub(super) fn item(&self, id: &str) -> MenuEntry {
        item(
            self.shared,
            self.catalog,
            self.table,
            self.ctx,
            id,
            obj(&[]),
        )
    }

    /// File > Open Recent (SE-1): the first projects of the recent list (pinned first, then the
    /// last opened), the open one ticked, a missing folder disabled; then More..., which shows
    /// the whole list on the start screen (Close Project until SE-3's Go to Hub).
    #[must_use]
    pub fn recent_menu(&self) -> MenuEntry {
        let open = self.shared.project.as_ref().and_then(|p| p.root());
        let listed = self.recent.map_or(&[][..], |s| s.recent.entries());
        let mut entries: Vec<MenuEntry> = listed
            .iter()
            .take(RECENT_SHOWN)
            .enumerate()
            .map(|(i, e)| {
                let mut spec = MenuItemSpec::new(&format!("r{i}"), &e.name);
                let here = Path::new(&e.path);
                spec.checked = Some(open.is_some_and(|root| same_folder(root, here)));
                spec.enabled = self.recent.is_some_and(|s| s.present(e));
                spec.command = Some((RECENT_OPEN.to_owned(), obj(&[("path", text(&e.path))])));
                MenuEntry::Item(spec)
            })
            .collect();
        let mut more = self.item(PROJECT_CLOSE);
        if let MenuEntry::Item(spec) = &mut more {
            "more".clone_into(&mut spec.id);
            spec.title_key = self.shared.text("menu.recent.more", &[]);
            spec.shortcut = None;
        }
        if !entries.is_empty() {
            entries.push(MenuEntry::Separator);
        }
        entries.push(more);
        MenuEntry::Submenu {
            id: "recent".to_owned(),
            title_key: self.shared.text("menu.recent", &[]),
            entries,
        }
    }

    /// View > Panels: every panel, ticked while it is shown.
    #[must_use]
    pub fn panels_menu(&self) -> MenuEntry {
        let entries = self
            .panels
            .panels()
            .map(|p| {
                let name = p.id().replace('.', "_");
                let mut spec = MenuItemSpec::new(&name, &self.shared.text(p.title_key(), &[]));
                spec.checked = Some(self.panels.is_open(p.id()));
                spec.command = Some((TOGGLE_PANEL.to_owned(), obj(&[("panel", text(p.id()))])));
                MenuEntry::Item(spec)
            })
            .collect();
        MenuEntry::Submenu {
            id: "panels".to_owned(),
            title_key: self.shared.text("menu.panels", &[]),
            entries,
        }
    }

    /// The presets (the shown one ticked), the person's named layouts, then save and reset.
    #[must_use]
    pub fn layout_entries(&self) -> Vec<MenuEntry> {
        let shown = self.panels.preset();
        let mut entries: Vec<MenuEntry> = Preset::ALL
            .into_iter()
            .map(|p| {
                let mut entry = self.item(p.command());
                if let MenuEntry::Item(spec) = &mut entry {
                    spec.title_key = self.shared.text(&format!("workspace.{}", p.word()), &[]);
                    spec.checked = Some(shown == Some(p));
                }
                entry
            })
            .collect();
        let named = |prefix: &str, command: &str| -> Vec<MenuEntry> {
            let of = |(i, n): (usize, &crate::layouts::Named)| {
                let mut spec = MenuItemSpec::new(&format!("{prefix}{i}"), &n.name);
                spec.command = Some((command.to_owned(), obj(&[("name", text(&n.name))])));
                MenuEntry::Item(spec)
            };
            self.panels.named().iter().enumerate().map(of).collect()
        };
        if !self.panels.named().is_empty() {
            entries.push(MenuEntry::Separator);
            entries.extend(named("layout_", LAYOUT_APPLY));
        }
        entries.push(MenuEntry::Separator);
        entries.push(self.item(LAYOUT_SAVE));
        entries.push(self.item(LAYOUT_SAVE_PROJECT));
        if !self.panels.named().is_empty() {
            entries.push(MenuEntry::Submenu {
                id: "remove_layout".to_owned(),
                title_key: self.shared.text("cmd.studio.layout.remove", &[]),
                entries: named("remove_", LAYOUT_REMOVE),
            });
        }
        entries.push(self.item(LAYOUT_RESET));
        entries
    }

    /// View > Layout.
    #[must_use]
    pub fn layouts_menu(&self) -> MenuEntry {
        MenuEntry::Submenu {
            id: "layouts".to_owned(),
            title_key: self.shared.text("menu.layout", &[]),
            entries: self.layout_entries(),
        }
    }

    /// The menu under the layout button.
    #[must_use]
    pub fn layout_popup(&self) -> Widget {
        menu(LAYOUT_MENU, &Metrics::default(), &self.layout_entries())
    }
}

/// The popup that asks for a layout's name.
#[must_use]
pub fn name_popup(shared: &Shared, m: &Metrics) -> Widget {
    let field = text_field(
        LAYOUT_NAME,
        m,
        "layout.name",
        &shared.text("layout.name", &[]),
        FieldKind::Text,
        false,
        false,
    )
    .with_layout(super::field_style(m));
    let mut col = LayoutStyle::column();
    col.padding = Edges::all(Len::Px(4.0));
    let content = Widget::new(Decl::named("box", NodeKind::Container))
        .with_layout(col)
        .child(field);
    popup(NAME_POPUP, content, NAME_SIZE)
}

/// What the window shows when every panel is closed: the button that brings the layout back.
#[must_use]
pub fn reopen(shared: &Shared, m: &Metrics) -> Widget {
    let mut style = LayoutStyle::column();
    style.grow = 1.0;
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.justify = Justify::Center;
    }
    Widget::new(Decl::named(REOPEN, NodeKind::Container).component(Component::EmptyState))
        .with_layout(style)
        .child(button(
            "reset",
            m,
            ButtonStyle::Secondary,
            &shared.text("cmd.studio.layout.reset", &[]),
            None,
            Some((LAYOUT_RESET, obj(&[]))),
        ))
}
