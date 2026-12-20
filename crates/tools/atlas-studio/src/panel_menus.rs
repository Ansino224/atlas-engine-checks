//! The header of a panel under the pointer: a tab brings its panel to the front, a second click
//! fills the dock with it, the middle button closes it; the panel's menu and the menu of the tabs
//! that did not fit.

use atlas_ui::input::Button;
use atlas_ui::widgets::{menu, MenuEntry, MenuItemSpec, Metrics, Widget};
use atlas_ui::{LocalKey, UiNode, UiTree, WidgetKey};

use super::{path_from, Panel, PanelHost, Shared};
use crate::commands::{PANEL_ACTIVATE, PANEL_MAXIMISE, PANEL_MOVE, TOGGLE_PANEL};
use crate::look::{tab_name, HEADER, MORE, PANEL_MENU, TABS};
use crate::project::{obj, text};

/// The time between the two clicks of a double click on a tab, milliseconds.
const DOUBLE_MS: u64 = 500; // fixed: the router's own double-click time

/// Which menu of a header is open: the panel's, or that of the tabs that did not fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HeaderMenu {
    /// The panel's actions.
    Panel,
    /// The tabs that did not fit.
    Tabs,
}

/// What a click on a tab did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabClick {
    /// It is not a tab.
    None,
    /// The tab is in front; nothing to keep.
    Front,
    /// The layout changed (a tab in front, a panel closed) and is the person's to keep.
    Changed,
}

impl PanelHost {
    /// Does what a click of `button` on a tab does at `time_ms`.
    pub fn click_tab(
        &mut self,
        tree: &UiTree,
        target: WidgetKey,
        button: Button,
        time_ms: u64,
    ) -> TabClick {
        let Some(id) = self.tab_at(tree, target) else {
            return TabClick::None;
        };
        match button {
            Button::Left => {
                let twice = self
                    .last_tab
                    .take()
                    .is_some_and(|(was, at)| was == id && time_ms.saturating_sub(at) <= DOUBLE_MS);
                if twice {
                    let _ = self.toggle_maximise(id);
                    return TabClick::Front;
                }
                self.last_tab = Some((id, time_ms));
                let before = self.layout_text();
                let _ = self.activate(id);
                if self.layout_text() == before {
                    TabClick::Front
                } else {
                    TabClick::Changed
                }
            }
            Button::Middle => {
                let _ = self.dock.hide(id);
                TabClick::Changed
            }
            _ => TabClick::None,
        }
    }

    /// The panel whose tab is under the node at `key`.
    fn tab_at(&self, tree: &UiTree, key: WidgetKey) -> Option<&'static str> {
        let mut node = tree.find(key);
        while let Some(n) = node {
            let local = tree.local_key(n);
            let hit = self
                .ids()
                .into_iter()
                .find(|id| local == Some(LocalKey::named(&tab_name(id))));
            if hit.is_some() {
                return hit;
            }
            node = tree.parent(n);
        }
        None
    }

    /// Opens the menu of a header whose menu button (the panel's or the tabs') is under a click,
    /// after the next configure ([`PanelHost::take_menu`]); `true` when `target` is one.
    pub fn click_menu(&mut self, tree: &UiTree, target: WidgetKey) -> bool {
        let buttons = [
            (LocalKey::named(MORE), HeaderMenu::Panel),
            (LocalKey::named(TABS), HeaderMenu::Tabs),
        ];
        let header = Some(LocalKey::named(HEADER));
        let mut node = tree.find(target);
        while let Some(n) = node {
            let local = tree.local_key(n);
            if let Some((_, kind)) = buttons.iter().find(|(k, _)| local == Some(*k)) {
                let slot = tree
                    .parent(n)
                    .filter(|h| tree.local_key(*h) == header)
                    .and_then(|h| tree.parent(h));
                let index = slot.and_then(|slot| {
                    self.panels
                        .iter()
                        .position(|p| tree.local_key(slot) == Some(LocalKey::named(p.id())))
                });
                if let Some(i) = index {
                    *self.menu_for = Some((i, *kind));
                    self.menu_due = true;
                    return true;
                }
            }
            node = tree.parent(n);
        }
        false
    }

    /// The menu of a header, for the panel whose menu button was pressed last (a popup of the
    /// window, declared over the panels so it is drawn and hit above all of them).
    #[must_use]
    pub fn menu(&self, shared: &Shared) -> Widget {
        let panel = self
            .menu_for
            .and_then(|(i, kind)| Some((self.panels.get(i)?.panel(), kind)));
        let entries = match panel {
            None => Vec::new(),
            Some((p, HeaderMenu::Panel)) => {
                panel_entries(p, shared, self.dock.maximised().is_some())
            }
            Some((p, HeaderMenu::Tabs)) => self.tab_entries(p.id(), shared),
        };
        menu(PANEL_MENU, &Metrics::default(), &entries)
    }

    /// The menu of a header closed: what it lists is read no more.
    pub(crate) fn menu_closed(&mut self) {
        if !self.menu_due {
            self.menu_for.assign(None);
        }
    }

    /// The tabs of a panel's stack, each bringing its panel to the front.
    fn tab_entries(&self, id: &str, shared: &Shared) -> Vec<MenuEntry> {
        let item = |t: &String| {
            let title = self.panels.iter().find(|p| p.id() == t)?.title_key;
            let mut item = MenuItemSpec::new(&t.replace('.', "_"), &shared.text(title, &[]));
            item.checked = Some(t == id);
            item.command = Some((PANEL_ACTIVATE.to_owned(), obj(&[("panel", text(t))])));
            Some(MenuEntry::Item(item))
        };
        self.mates(id).iter().filter_map(item).collect()
    }

    /// The header menu due to open: its popup (`menu` under the window's root) and the rectangle
    /// of the button it opens under.
    pub fn take_menu(
        &mut self,
        tree: &UiTree,
        dock_root: Option<UiNode>,
        menu: Option<UiNode>,
    ) -> Option<(WidgetKey, atlas_ui::layout::Rect)> {
        if !std::mem::take(&mut self.menu_due) {
            return None;
        }
        let (index, kind) = (*self.menu_for)?;
        let slot = Self::panel_node(tree, dock_root, self.panels.get(index)?.id())?;
        let button = match kind {
            HeaderMenu::Panel => MORE,
            HeaderMenu::Tabs => TABS,
        };
        let button = path_from(tree, slot, &[HEADER.to_owned(), button.to_owned()])?;
        Some((tree.key(menu?)?, tree.layout_abs_rect(button)?))
    }
}

/// The menu of a panel: the commands it contributes, then what moves, fills and closes it.
fn panel_entries(panel: &dyn Panel, shared: &Shared, maximised: bool) -> Vec<MenuEntry> {
    let mut entries = Vec::new();
    let specs = panel.commands();
    let listed = panel
        .menu(shared)
        .unwrap_or_else(|| specs.iter().map(|s| (s.id.as_str(), None)).collect());
    for (id, ticked) in listed {
        let Some(spec) = specs.iter().find(|s| s.id == id) else {
            continue;
        };
        let key = spec
            .presentation
            .title_key
            .clone()
            .unwrap_or_else(|| format!("cmd.{}", spec.id));
        let mut item = MenuItemSpec::new(&spec.id.replace('.', "_"), &shared.text(&key, &[]));
        item.command = Some((spec.id.clone(), obj(&[])));
        item.checked = ticked;
        item.shortcut
            .clone_from(&spec.presentation.default_shortcut);
        entries.push(MenuEntry::Item(item));
    }
    if !entries.is_empty() {
        entries.push(MenuEntry::Separator);
    }
    let own = |name: &str, key: &str, command: &str| {
        let mut item = MenuItemSpec::new(name, &shared.text(key, &[]));
        item.command = Some((command.to_owned(), obj(&[("panel", text(panel.id()))])));
        item
    };
    let mut fill = own("maximise", "cmd.studio.panel.maximise", PANEL_MAXIMISE);
    fill.checked = Some(maximised);
    entries.push(MenuEntry::Item(fill));
    let moves = ["left", "right", "up", "down", "tab"]
        .iter()
        .map(|to| {
            let key = format!("panel.move.{to}");
            let mut item = MenuItemSpec::new(to, &shared.text(&key, &[]));
            let args = obj(&[("panel", text(panel.id())), ("to", text(to))]);
            item.command = Some((PANEL_MOVE.to_owned(), args));
            MenuEntry::Item(item)
        })
        .collect();
    entries.push(MenuEntry::Submenu {
        id: "move".to_owned(),
        title_key: shared.text("panel.move", &[]),
        entries: moves,
    });
    entries.push(MenuEntry::Separator);
    entries.push(MenuEntry::Item(own("close", "panel.close", TOGGLE_PANEL)));
    entries
}
