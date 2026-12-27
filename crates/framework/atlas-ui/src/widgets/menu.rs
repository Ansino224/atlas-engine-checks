//! Menus, popups and tooltips as data: a menu is a hidden popup with a column of items; a menu
//! bar is a row of titles, each with the popup it opens; the tooltip host is the one node a
//! tooltip appears in. The driver opens and closes them (`Widgets::open_popup`).

use atlas_reflect::Value;
use atlas_ui_style::{Component, Rgba, StudioIcon};

use super::spec::{stack, Access, Behavior, Metrics, Role, Widget};
use crate::input::{HitMode, NodeProps};
use crate::key::LocalKey;
use crate::layout::{Align, Axis, Edges, LayoutStyle, Len, Position};
use crate::{Decl, NodeKind, StyleOverrides};

/// The least and the greatest width of a menu in logical pixels.
const MENU_WIDTH: [f32; 2] = [220.0, 420.0]; // fixed: a readable menu width; the host may restyle the popup
/// The room of a character of a title or a shortcut, logical pixels.
const CHAR: f32 = 7.5; // fixed: over the mean advance of the 13 px label face
/// The room of a menu item beside its texts (the padding of the row and of its labels).
const ITEM_ROOM: f32 = 48.0; // fixed: the paddings of the row and of two labels
/// The padding of an item at its two ends, logical pixels.
const ITEM_PAD: f32 = 8.0; // fixed: studio-visual-language, the row's padding
/// The side of the tick and of the mark of a submenu, logical pixels.
const MARK: f32 = 16.0; // fixed: the small icons of the canvas

/// One command item of a menu.
#[derive(Clone, Debug)]
pub struct MenuItemSpec {
    /// The stable id (the local key).
    pub id: String,
    /// The localisation key of the title.
    pub title_key: String,
    /// The command a choice runs, with arguments.
    pub command: Option<(String, Value)>,
    /// The shortcut text beside the title (from the binding table or the catalog).
    pub shortcut: Option<String>,
    /// The icon name.
    pub icon: Option<String>,
    /// The character that jumps to the item.
    pub mnemonic: Option<char>,
    /// Checked or not; none when the item is not checkable.
    pub checked: Option<bool>,
    /// Whether the item can be chosen.
    pub enabled: bool,
}

impl MenuItemSpec {
    /// An enabled item with an id and a title key.
    #[must_use]
    pub fn new(id: &str, title_key: &str) -> Self {
        Self {
            id: id.to_owned(),
            title_key: title_key.to_owned(),
            command: None,
            shortcut: None,
            icon: None,
            mnemonic: None,
            checked: None,
            enabled: true,
        }
    }
}

/// An entry of a menu.
#[derive(Clone, Debug)]
pub enum MenuEntry {
    /// A command item.
    Item(MenuItemSpec),
    /// A line between groups.
    Separator,
    /// An item that opens another menu.
    Submenu {
        /// The stable id.
        id: String,
        /// The localisation key of the title.
        title_key: String,
        /// The entries of the submenu.
        entries: Vec<MenuEntry>,
    },
}

fn popup_node(name: &str, component: Component) -> Widget {
    let mut w = Widget::new(Decl::named(name, NodeKind::Popup).component(component));
    let root = w.root();
    root.hidden = true;
    root.behavior = Some(Behavior::Popup);
    root.props = Some(NodeProps::new().overflow().directional().takes_keys());
    w
}

/// No fill and no edge: the row shows through.
fn clear() -> StyleOverrides {
    let none = Rgba {
        a: 0,
        ..Rgba::rgb(0, 0, 0)
    };
    StyleOverrides {
        bg: Some(none),
        border: Some(none),
        ..StyleOverrides::NONE
    }
}

/// A mark of an item: an icon in the tone of its text, or (no icon) its room.
fn mark(name: &str, icon: StudioIcon, shown: bool) -> Widget {
    let decl = Decl::named(name, NodeKind::Image)
        .component(Component::Text)
        .overrides(clear())
        .text(if shown { icon.name() } else { "" });
    let mut layout = super::spec::fixed(LayoutStyle::column(), MARK, MARK);
    layout.padding = Edges::all(Len::ZERO);
    let mut w = Widget::new(decl);
    w.root().layout = Some(layout);
    w.root().props = Some(NodeProps::new().hit(HitMode::Pass));
    w
}

/// Whether any item of `entries` is checkable: every one keeps the room of the tick then.
fn ticks(entries: &[MenuEntry]) -> bool {
    entries
        .iter()
        .any(|e| matches!(e, MenuEntry::Item(spec) if spec.checked.is_some()))
}

/// The width of a menu of `entries`: what its longest title and shortcut need.
fn width(entries: &[MenuEntry]) -> f32 {
    let chars = |t: &str| t.chars().count() as f32 * CHAR;
    let needed = entries.iter().map(|e| match e {
        MenuEntry::Item(spec) => {
            chars(&spec.title_key) + spec.shortcut.as_deref().map_or(0.0, chars)
        }
        MenuEntry::Submenu { title_key, .. } => chars(title_key) + MARK,
        MenuEntry::Separator => 0.0,
    });
    let marks = if ticks(entries) { MARK } else { 0.0 };
    let [least, most] = MENU_WIDTH;
    (needed.fold(0.0, f32::max) + marks + ITEM_ROOM).clamp(least, most)
}

/// An item, after the room of a tick when its menu has one.
fn item(m: &Metrics, spec: &MenuItemSpec, tick: bool) -> Widget {
    let mut w = Widget::new(Decl::named(&spec.id, NodeKind::Panel).component(Component::MenuItem));
    if tick {
        w = w.child(mark("check", StudioIcon::Check, spec.checked == Some(true)));
    }
    if let Some(i) = &spec.icon {
        w = w.child(Widget::new(
            Decl::named("icon", NodeKind::Image).text(i.as_str()),
        ));
    }
    // The title takes the room, so the shortcuts of a menu end in one column.
    let mut layout = LayoutStyle::for_kind(NodeKind::Label);
    layout.grow = 1.0;
    layout.min_width = Len::ZERO;
    let mut title = Widget::new(
        Decl::named("title", NodeKind::Label)
            .component(Component::Text)
            .text(spec.title_key.as_str()),
    );
    title.root().layout = Some(layout);
    w = w.child(title);
    if let Some(s) = &spec.shortcut {
        let mut layout = LayoutStyle::for_kind(NodeKind::Label);
        layout.shrink = 0.0;
        let mut keys = Widget::new(Decl::named("shortcut", NodeKind::Label).text(s.as_str()));
        keys.root().layout = Some(layout);
        w = w.child(keys);
    }
    let (role, checked) = match spec.checked {
        Some(c) => (Role::MenuItemCheckbox, Some(c)),
        None => (Role::MenuItem, None),
    };
    let mut access = Access::new(role, &spec.title_key);
    access.checked = checked;
    access.disabled = !spec.enabled;
    let mut props = NodeProps::new().focusable(true);
    // A disabled item keeps no command: the state of the command does not enable it again.
    let command = spec.command.as_ref().filter(|_| spec.enabled);
    if let Some((id, _)) = command {
        props = props.command(id.as_str());
    }
    let mut layout = stack(Axis::Row, m.gap, Align::Center);
    layout.height = Len::Px(m.row);
    layout.shrink = 0.0;
    layout.padding = Edges::xy(Len::Px(ITEM_PAD), Len::ZERO);
    let e = w.root();
    e.layout = Some(layout);
    e.props = Some(props);
    e.behavior = Some(Behavior::MenuItem {
        submenu: None,
        mnemonic: spec.mnemonic,
    });
    e.access = Some(access);
    e.command = command.cloned();
    w
}

/// One menu item outside [`menu`], for a host that composes its own popup (a search field
/// above a scrolling list): choosing it closes every popup and runs its command.
#[must_use]
pub fn menu_item(m: &Metrics, spec: &MenuItemSpec) -> Widget {
    item(m, spec, spec.checked.is_some())
}

/// The line between two groups of a menu, with its room above and below.
fn separator(name: &str, m: &Metrics) -> Widget {
    let mut layout = stack(Axis::Column, 0.0, Align::Stretch);
    layout.height = Len::Px(separator_height(m));
    layout.shrink = 0.0;
    layout.padding = Edges::xy(Len::ZERO, Len::Px(m.gap / 2.0));
    let decl = Decl::named(name, NodeKind::Container)
        .component(Component::Text)
        .overrides(clear());
    let mut w = Widget::new(decl);
    w.root().layout = Some(layout);
    w.root().props = Some(NodeProps::new().hit(HitMode::Pass));
    w.child(super::controls::separator("line", Axis::Row))
}

fn separator_height(m: &Metrics) -> f32 {
    m.gap + 1.0
}

/// A menu as a hidden popup: its items in a column, submenus as popups of their own among the
/// children. Open it with `Widgets::open_popup` (the menu bar and the context menu do).
#[must_use]
pub fn menu(name: &str, m: &Metrics, entries: &[MenuEntry]) -> Widget {
    menu_with(name, m, entries, Component::ContextMenu)
}

fn menu_with(name: &str, m: &Metrics, entries: &[MenuEntry], component: Component) -> Widget {
    let mut pop = popup_node(name, component);
    let mut height = m.gap;
    let mut subs: Vec<Widget> = Vec::new();
    let tick = ticks(entries);
    for entry in entries {
        match entry {
            MenuEntry::Item(spec) => {
                height += m.row;
                pop = pop.child(item(m, spec, tick));
            }
            MenuEntry::Separator => {
                height += separator_height(m);
                let name = format!("sep{}", pop.decl.children.len());
                pop = pop.child(separator(&name, m));
            }
            MenuEntry::Submenu {
                id,
                title_key,
                entries,
            } => {
                height += m.row;
                let sub_key = format!("{id}_menu");
                let mut it = item(m, &MenuItemSpec::new(id, title_key), tick).child(mark(
                    "sub",
                    StudioIcon::ChevronRight,
                    true,
                ));
                let r = it.root();
                r.behavior = Some(Behavior::MenuItem {
                    submenu: Some(LocalKey::named(&sub_key)),
                    mnemonic: None,
                });
                if let Some(a) = r.access.as_mut() {
                    a.expanded = Some(false);
                }
                pop = pop.child(it);
                subs.push(menu_with(&sub_key, m, entries, Component::Submenu));
            }
        }
    }
    let mut layout = stack(Axis::Column, 0.0, Align::Stretch);
    layout.width = Len::Px(width(entries));
    layout.height = Len::Px(height);
    layout.shrink = 0.0;
    let pad = m.gap / 2.0;
    layout.padding = crate::layout::Edges::all(Len::Px(pad));
    pop.root().layout = Some(layout);
    if let Some(a) = pop.root().access.as_mut() {
        a.value = None;
    }
    pop.root().access = Some(Access::new(Role::Menu, name));
    pop.children(subs)
}

/// A menu bar: a row of titles; each title opens the menu of the same position.
#[must_use]
pub fn menu_bar(
    name: &str,
    m: &Metrics,
    name_key: &str,
    menus: &[(&str, &str, Vec<MenuEntry>)],
) -> Widget {
    let mut bar = Widget::new(Decl::named(name, NodeKind::Container).component(Component::MenuBar));
    let root = bar.root();
    root.layout = Some(stack(Axis::Row, 0.0, Align::Stretch));
    root.props = Some(NodeProps::new().overflow().directional());
    root.access = Some(Access::new(Role::MenuBar, name_key));
    let mut popups = Vec::new();
    for (id, title_key, entries) in menus {
        let popup_key = format!("{id}_menu");
        let mut title = Widget::new(
            Decl::named(id, NodeKind::Button)
                .component(Component::MenuItem)
                .text(*title_key),
        );
        let mut access = Access::new(Role::MenuItem, title_key);
        access.expanded = Some(false);
        let mut layout = stack(Axis::Row, m.gap, Align::Center);
        layout.min_height = Len::Px(m.control);
        layout.min_width = Len::Px(m.control * 2.0);
        // The title is as wide as its text (a longer translation is not cut).
        layout.measured = true;
        let e = title.root();
        e.layout = Some(layout);
        e.props = Some(NodeProps::new().keeps_focus());
        e.behavior = Some(Behavior::MenuTitle {
            popup: LocalKey::named(&popup_key),
        });
        e.access = Some(access);
        bar = bar.child(title);
        popups.push(menu_with(&popup_key, m, entries, Component::ContextMenu));
    }
    bar.children(popups)
}

/// A menu bar of one menu whose title is an icon, `size` logical pixels: a button that opens a
/// menu (what does not fit a bar). Its parts are `open` and `open_menu`; `title` names it for a
/// screen reader and `tip` is the key of its tooltip.
#[must_use]
pub fn menu_button(
    name: &str,
    m: &Metrics,
    icon: Widget,
    size: [f32; 2],
    title: &str,
    tip: &str,
    entries: &[MenuEntry],
) -> Widget {
    let mut bar = Widget::new(Decl::named(name, NodeKind::Container).component(Component::MenuBar));
    let mut layout = stack(Axis::Row, 0.0, Align::Stretch);
    layout.shrink = 0.0;
    let root = bar.root();
    root.layout = Some(layout);
    root.props = Some(NodeProps::new().overflow().directional());
    root.access = Some(Access::new(Role::MenuBar, title));
    let mut open =
        Widget::new(Decl::named("open", NodeKind::Button).component(Component::ButtonIcon));
    let mut layout = super::spec::fixed(stack(Axis::Row, 0.0, Align::Center), size[0], size[1]);
    if let crate::layout::Container::Stack(s) = &mut layout.container {
        s.justify = crate::layout::Justify::Center;
    }
    let mut access = Access::new(Role::MenuItem, title);
    access.expanded = Some(false);
    let e = open.root();
    e.layout = Some(layout);
    e.props = Some(NodeProps::new().keeps_focus());
    e.behavior = Some(Behavior::MenuTitle {
        popup: LocalKey::named("open_menu"),
    });
    e.access = Some(access);
    e.tooltip = Some(tip.to_owned());
    bar.child(open.child(icon))
        .child(menu_with("open_menu", m, entries, Component::ContextMenu))
}

/// A popup around any content, sized `size`; hidden until `Widgets::open_popup`.
#[must_use]
pub fn popup(name: &str, content: Widget, size: [f32; 2]) -> Widget {
    let mut w = popup_node(name, Component::Popover).child(content);
    let mut layout = LayoutStyle::column();
    layout.width = Len::Px(size[0]);
    layout.height = Len::Px(size[1]);
    layout.shrink = 0.0;
    w.root().layout = Some(layout);
    w
}

/// The node tooltips appear in: one per surface, hidden, never hit. Put the text key of the
/// current tooltip in its `text` child when `Widgets::tooltip` says one shows.
#[must_use]
pub fn tooltip_host(name: &str, m: &Metrics) -> Widget {
    let decl = Decl::named(name, NodeKind::Tooltip)
        .component(Component::Tooltip)
        .child(Decl::named("text", NodeKind::Label));
    let mut w = Widget::new(decl);
    let mut layout = stack(Axis::Row, 0.0, Align::Center);
    layout.min_height = Len::Px(m.row);
    layout.min_width = Len::Px(m.row);
    // Out of the flow always: a tooltip takes no room (`Widgets::place_tooltip` moves it).
    layout.position = Position::Absolute(Edges {
        start: Len::ZERO,
        end: Len::Auto,
        top: Len::ZERO,
        bottom: Len::Auto,
    });
    let root = w.root();
    root.layout = Some(layout);
    root.hidden = true;
    root.behavior = Some(Behavior::TooltipHost);
    root.props = Some(NodeProps::new().hit(HitMode::Pass));
    root.access = Some(Access::new(Role::Tooltip, ""));
    w
}

/// Gives a node of a widget a tooltip: the text key shows after the delay of the driver.
pub fn with_tooltip(mut w: Widget, text_key: &str) -> Widget {
    w.root().tooltip = Some(text_key.to_owned());
    w
}
