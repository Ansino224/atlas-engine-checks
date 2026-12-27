//! The look the panels share: the panel cards of the dock and the header on top of each panel
//! (grip, pill tabs, the panel's menu), the icons of the Studio set (image nodes whose strokes
//! the painter draws) and icon buttons, and the empty state of a panel (an action, never a
//! sentence).

use atlas_ui::input::{HitMode, NodeProps};
use atlas_ui::layout::{Align, Container, Edges, Justify, LayoutStyle, Len};
use atlas_ui::widgets::{Access, Role, Widget};
use atlas_ui::{Decl, NodeKind, StyleOverrides};
use atlas_ui_style::{ColorRole, Component, Rgba, StudioIcon, Theme};

/// The name of the strip on top of a panel.
pub const HEADER: &str = "header";
/// The name of the line under a panel's header.
pub const RULE: &str = "rule";
/// The name of the grip at the left of a panel's header.
pub const GRIP: &str = "grip";
/// The name of the button that opens a panel's menu.
pub const MORE: &str = "more";
/// The name of the button that lists the tabs that do not fit.
pub const TABS: &str = "tabs";
/// The name of the menu of a panel's header (a popup of the window, over every panel).
pub const PANEL_MENU: &str = "panelmenu";
/// The name of the empty state of a panel.
pub const EMPTY: &str = "empty";
/// The height of the strip in logical pixels.
pub const HEADER_H: f32 = 36.0; // fixed: the panel header of the approved canvas
/// The padding of a panel's header at its start (before the grip) and at its end.
pub const HEADER_PAD: [f32; 2] = [4.0, 6.0]; // fixed: studio-visual-language 5.6, the canvas header
/// The prefix of a tab's name; the panel id follows.
pub const TAB_PREFIX: &str = "tab:"; // fixed: the name of a tab node
/// The gap between the panels of the dock and around them (the dock's splitter strips).
pub const PANEL_GAP: f32 = 6.0; // fixed: studio-visual-language 5.6, the panel gap
/// The edge of a panel card, which its panel stays inside.
pub const CARD_EDGE: f32 = 1.0; // fixed: studio-visual-language 7.4, a hairline edge
/// The width of the default layout's left column (Scene over Files).
pub const LEFT_COLUMN_W: f32 = 270.0; // fixed: studio-visual-language 5.6, the canvas left column
/// The width of the default layout's inspector column.
pub const INSPECTOR_W: f32 = 330.0; // fixed: studio-visual-language 5.6, the canvas inspector
/// The height of the default layout's console under the viewport.
pub const CONSOLE_H: f32 = 220.0; // fixed: studio-visual-language 5.6, the canvas console
/// The heights of the left column's panels, top to bottom, as shares.
pub const LEFT_SHARES: [f32; 2] = [3.0, 2.0]; // fixed: studio-visual-language 5.6, Scene over Files
/// The smallest width and height of a pane of the dock: the header with its grip, a short tab and
/// its button; the header and a row under it.
pub const PANE_MIN: [f32; 2] = [160.0, 72.0]; // fixed: three columns in 1024 pixels at 200 percent
/// The height of a row of a list (hierarchy, files).
pub const ROW_H: f32 = 28.0; // fixed: studio-visual-language 5.6, the row height
/// The indent of a list row per level, and the start padding of a top-level row.
pub const ROW_INDENT: [f32; 2] = [18.0, 4.0]; // fixed: studio-visual-language 5.6, the canvas tree
/// The side of the unsaved dot on a scene tab.
pub const DOT: f32 = 6.0; // fixed: studio-visual-language 5.6, the dirty dot of a scene tab

/// The name of the tab of panel `id`.
#[must_use]
pub fn tab_name(id: &str) -> String {
    format!("{TAB_PREFIX}{id}")
}

/// A tab of a panel's header.
#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    /// The panel id.
    pub id: String,
    /// The translated title (a scene tab shows the scene's file name).
    pub title: String,
    /// Whether it is the active tab of its stack.
    pub active: bool,
    /// The icon before the title (a scene tab's).
    pub icon: Option<StudioIcon>,
    /// Show the unsaved dot after the title.
    pub dirty: bool,
}

/// The header of a panel (the canvas's): the grip, one pill tab per panel of the stack, the
/// active one filled, the button of the tabs that do not fit (`all` names it), and at the right
/// end the button that opens the panel's menu (`more` names it, for a screen reader and its
/// tooltip). The grip and the tabs drag the panel.
#[must_use]
pub fn header(tabs: &[Tab], all: Option<&str>, more: &str, theme: &Theme) -> Widget {
    let mut style = LayoutStyle::row();
    style.height = Len::Px(HEADER_H);
    style.min_height = Len::Px(HEADER_H);
    style.shrink = 0.0;
    style.padding = Edges {
        start: Len::Px(HEADER_PAD[0]),
        end: Len::Px(HEADER_PAD[1]),
        top: Len::Px(0.0),
        bottom: Len::Px(0.0),
    };
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(GROUP_GAP);
    }
    let grip = icon_in(
        GRIP,
        StudioIcon::Grip,
        ICON_LIST,
        theme.color(ColorRole::TextDisabled),
    )
    .with_props(drags());
    let mut strip = Widget::new(Decl::named(HEADER, NodeKind::Container).overrides(no_fill(theme)))
        .with_layout(style)
        .with_props(NodeProps::new().hit(HitMode::Children).overflow())
        .child(grip);
    for t in tabs {
        strip = strip.child(tab(t, theme));
    }
    if let Some(all) = all {
        strip = strip.child(
            icon_button(TABS, StudioIcon::ChevronDown, all, None, theme)
                .with_props(NodeProps::new().keeps_focus()),
        );
    }
    strip.child(spacer("fill", theme)).child(
        icon_button(MORE, StudioIcon::More, more, None, theme)
            .with_props(NodeProps::new().keeps_focus()),
    )
}

/// What a drag starts on: the press is its own until the button goes up, and the focus stays
/// where it is (the text being typed goes on).
fn drags() -> NodeProps {
    NodeProps::new()
        .hit(HitMode::Solid)
        .capture_on_press()
        .focusable(true)
        .tab_index(-1)
        .keeps_focus()
}

/// One pill tab: the icon, the title and the unsaved dot.
fn tab(t: &Tab, theme: &Theme) -> Widget {
    let mut style = LayoutStyle::row();
    style.height = Len::Px(GROUP_BUTTON_H);
    style.shrink = 0.0;
    style.padding = Edges::xy(Len::Px(BAR_PAD), Len::Px(0.0));
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(BAR_BUTTON_GAP);
    }
    let access = Access {
        selected: Some(t.active),
        ..Access::new(Role::Tab, &t.title)
    };
    let mut w = Widget::new(
        Decl::named(&tab_name(&t.id), NodeKind::Container).component(Component::DockTab),
    )
    .with_layout(style)
    .with_access(access)
    .with_props(drags().reacts());
    if let Some(i) = t.icon {
        w = w.child(icon("icon", i, ICON_LIST, theme));
    }
    // The title follows the tab: the text tone on the active one, the secondary tone otherwise.
    let tone = theme.color(if t.active {
        ColorRole::Text
    } else {
        ColorRole::TextMuted
    });
    let clear = Rgba { a: 0, ..tone };
    let mut s = LayoutStyle::for_kind(NodeKind::Label);
    s.shrink = 0.0;
    w = w.child(
        Widget::new(
            Decl::named("name", NodeKind::Label)
                .component(Component::Text)
                .text(t.title.as_str())
                .overrides(StyleOverrides {
                    fg: Some(tone),
                    bg: Some(clear),
                    border: Some(clear),
                    ..StyleOverrides::NONE
                }),
        )
        .with_layout(s)
        .with_props(NodeProps::new().hit(HitMode::Pass)),
    );
    if t.dirty {
        w = w.child(dot(theme));
    }
    w
}

/// The unsaved dot of a scene tab: 6 px in the warning tone.
fn dot(theme: &Theme) -> Widget {
    let mut style = LayoutStyle::column();
    for side in [
        &mut style.width,
        &mut style.height,
        &mut style.min_width,
        &mut style.min_height,
    ] {
        *side = Len::Px(DOT);
    }
    style.shrink = 0.0;
    let warning = theme.color(ColorRole::Warning);
    Widget::new(
        Decl::named("dot", NodeKind::Panel).overrides(StyleOverrides {
            bg: Some(warning),
            border: Some(warning),
            ..StyleOverrides::NONE
        }),
    )
    .with_layout(style)
    .with_props(NodeProps::new().hit(HitMode::Pass))
}

/// The hairline under a panel's header, in the divider tone.
#[must_use]
pub fn rule(theme: &Theme) -> Decl {
    let edge = theme.color(ColorRole::Border);
    Decl::named(RULE, NodeKind::Panel).overrides(StyleOverrides {
        bg: Some(edge),
        border: Some(edge),
        ..StyleOverrides::NONE
    })
}

/// The layout style of the line under a panel's header.
#[must_use]
pub fn rule_style() -> LayoutStyle {
    let mut style = LayoutStyle::column();
    style.height = Len::Px(1.0);
    style.min_height = Len::Px(1.0);
    style.shrink = 0.0;
    style
}

/// Gives the dock's declaration the canvas's look: every stack a rounded card
/// ([`Component::DockPanel`]), and the splits, their dividers and the panel slots without a
/// fill of their own, so the app tone shows between the cards.
pub fn dock_look(decl: &mut Decl, theme: &Theme) {
    match decl.kind {
        NodeKind::TabGroup => {
            decl.component = Some(Component::DockPanel);
            for slot in &mut decl.children {
                slot.overrides = Some(no_fill(theme));
            }
        }
        NodeKind::Split => {
            decl.overrides = Some(no_fill(theme));
            for child in &mut decl.children {
                if child.kind == NodeKind::Container {
                    child.overrides = Some(no_fill(theme));
                }
                dock_look(child, theme);
            }
        }
        _ => {}
    }
}

/// Makes the layout nodes of a panel's content (containers, scroll areas and lists that name no
/// component and no colours) draw no surface of their own: the card is the panel's surface, so
/// the old boxes inside it go. Popups keep theirs.
pub fn plain_surfaces(decl: &mut Decl, theme: &Theme) {
    if decl.kind == NodeKind::Popup {
        return;
    }
    let layout_only = matches!(
        decl.kind,
        NodeKind::Container | NodeKind::Scroll | NodeKind::List
    );
    if layout_only && decl.component.is_none() && decl.overrides.is_none() {
        decl.overrides = Some(no_fill(theme));
    }
    for child in &mut decl.children {
        plain_surfaces(child, theme);
    }
}

/// The fill of the area the dock's cards sit on: the app tone.
#[must_use]
pub fn app_fill(theme: &Theme) -> StyleOverrides {
    let app = theme.color(ColorRole::BgApp);
    StyleOverrides {
        bg: Some(app),
        border: Some(app),
        ..StyleOverrides::NONE
    }
}

/// The side of an icon in a list row, logical pixels.
pub const ICON_LIST: f32 = 16.0; // fixed: studio-visual-language, list icons
/// The side of an icon in a bar (title bar, tool strip), logical pixels.
pub const ICON_BAR: f32 = 18.0; // fixed: studio-visual-language, bar icons
/// The side of a square icon button, logical pixels.
pub const ICON_BUTTON: f32 = 28.0; // fixed: the canvas's 28 px buttons

/// The height of the window's title bar (the header), logical pixels.
pub const TITLE_BAR_H: f32 = 44.0; // fixed: studio-visual-language 5.6, the canvas header
/// The height of the toolbar row under the title bar.
pub const TOOLBAR_H: f32 = 48.0; // fixed: studio-visual-language 5.6, the canvas toolbar row
/// The height of a button of a bar (a menu title, a tool with its label).
pub const BAR_BUTTON_H: f32 = 32.0; // fixed: the canvas's 32 px bar buttons
/// The height of a button inside a group of a bar (workspaces, play, Global and Local).
pub const GROUP_BUTTON_H: f32 = 28.0; // fixed: the canvas's 28 px grouped buttons
/// The padding of a group of a bar around its buttons.
pub const GROUP_PAD: f32 = 3.0; // fixed: the canvas's 3 px group padding
/// The side padding of a bar and of a button with a label.
pub const BAR_PAD: f32 = 10.0; // fixed: the canvas's 10 px bar and button padding
/// The side padding of a button inside a group of a bar.
pub const GROUP_PAD_X: f32 = 8.0; // fixed: 2 px under the canvas, so the Spanish bar fits 1280 px
/// The width of the accent Play button.
pub const PLAY_W: f32 = 36.0; // fixed: the canvas's wide Play button
/// The width of the command search field.
pub const SEARCH_W: f32 = 260.0; // fixed: the canvas's search field
/// The narrowest the command search field gets when the row is too long.
pub const SEARCH_MIN_W: f32 = 160.0; // fixed: the icon, a short hint and the key still fit
/// The size of a separator between groups of a bar.
pub const SEPARATOR: [f32; 2] = [1.0, 22.0]; // fixed: the canvas's 1 by 22 px bar separator
/// The space on each side of a separator of a bar.
pub const SEPARATOR_MARGIN: f32 = 6.0; // fixed: the canvas's 6 px around a bar separator
/// The gap between the parts of the title bar: 6, not the canvas's 8, because its two spacers
/// add four gaps and the Spanish bar must fit a 1280 px window.
pub const TITLE_BAR_GAP: f32 = 6.0; // fixed: the canvas title bar, tightened for 1280 px
/// The gap between the parts of the toolbar row.
pub const TOOLBAR_GAP: f32 = 4.0; // fixed: the canvas's toolbar row
/// The gap between the buttons of a group of a bar (the tools, the workspaces, the play group).
pub const GROUP_GAP: f32 = 2.0; // fixed: the canvas's grouped buttons
/// The gap between the icon and the label of a bar button, and between the parts of a tab.
pub const BAR_BUTTON_GAP: f32 = 6.0; // fixed: the canvas's bar buttons
/// The gap between the badges of the run's chip.
pub const CHIP_GAP: f32 = 4.0; // fixed: two badges side by side
/// The gap between the icon, the hint and the key of the command search field.
pub const SEARCH_GAP: f32 = 8.0; // fixed: the canvas's search field

/// A button of a bar: an optional icon of `side` pixels and a label, as a ghost button that runs
/// `command` when given. `access` names it, says whether it is the shown one (`selected`) and
/// whether it can be used (`disabled`); a disabled button draws its icon and label disabled. It is
/// `height` pixels high ([`BAR_BUTTON_H`] in a bar, [`GROUP_BUTTON_H`] in a group).
#[must_use]
pub fn bar_button(
    name: &str,
    icon_of: Option<(StudioIcon, f32)>,
    text: &str,
    access: Access,
    command: Option<(&str, atlas_reflect::Value)>,
    theme: &Theme,
    height: f32,
) -> Widget {
    let m = atlas_ui::widgets::Metrics::default();
    let mut style = LayoutStyle::row();
    style.height = Len::Px(height);
    style.shrink = 0.0;
    // A grouped button is a little tighter, so the bar fits a 1280 px window in Spanish.
    let pad = if height < BAR_BUTTON_H {
        GROUP_PAD_X
    } else {
        BAR_PAD
    };
    style.padding = Edges::xy(Len::Px(pad), Len::Px(0.0));
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(BAR_BUTTON_GAP);
    }
    let disabled = access.disabled;
    let tone = if disabled {
        theme.color(ColorRole::TextDisabled)
    } else {
        theme.color(ColorRole::Text)
    };
    let mut w = atlas_ui::widgets::button(
        name,
        &m,
        atlas_ui::widgets::ButtonStyle::Ghost,
        "",
        None,
        command,
    )
    .with_layout(style)
    .with_access(access);
    if let Some((i, side)) = icon_of {
        let color = if disabled { tone } else { icon_color(theme, i) };
        w = w.child(icon_in("icon", i, side, color));
    }
    if !text.is_empty() {
        let mut s = LayoutStyle::for_kind(NodeKind::Label);
        s.shrink = 0.0;
        let clear = Rgba { a: 0, ..tone };
        w = w.child(
            Widget::new(Decl::named("label", NodeKind::Label).text(text).overrides(
                StyleOverrides {
                    fg: Some(tone),
                    bg: Some(clear),
                    border: Some(clear),
                    ..StyleOverrides::NONE
                },
            ))
            .with_layout(s)
            .with_props(NodeProps::new().hit(HitMode::Pass)),
        );
    }
    w
}

/// A separator between groups of a bar, in the edge colour.
#[must_use]
pub fn bar_separator(name: &str, theme: &Theme) -> Widget {
    let mut style = LayoutStyle::column();
    style.width = Len::Px(SEPARATOR[0]);
    style.height = Len::Px(SEPARATOR[1]);
    style.min_width = Len::Px(SEPARATOR[0]);
    style.shrink = 0.0;
    style.margin = Edges::xy(Len::Px(SEPARATOR_MARGIN), Len::Px(0.0));
    let edge = theme.color(ColorRole::Border);
    Widget::new(
        Decl::named(name, NodeKind::Panel).overrides(StyleOverrides {
            bg: Some(edge),
            border: Some(edge),
            ..StyleOverrides::NONE
        }),
    )
    .with_layout(style)
    .with_props(NodeProps::new().hit(HitMode::Pass))
}

/// A group of a bar: its buttons in a row on the panel tone with an edge (the workspaces, the
/// play group, Global and Local).
#[must_use]
pub fn bar_group(name: &str, gap: f32, theme: &Theme) -> Widget {
    let mut style = LayoutStyle::row();
    style.shrink = 0.0;
    style.padding = Edges::all(Len::Px(GROUP_PAD));
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(gap);
    }
    Widget::new(
        Decl::named(name, NodeKind::Container)
            .component(Component::Toolbar)
            .overrides(StyleOverrides {
                bg: Some(theme.color(ColorRole::BgPanel)),
                border: Some(theme.color(ColorRole::BgRaised)),
                ..StyleOverrides::NONE
            }),
    )
    .with_layout(style)
    .with_props(NodeProps::new().hit(HitMode::Children).overflow())
}

/// The fill of the title bar and the toolbar row: the panel tone, which a ghost control at rest
/// shows as its own surface, so the bars' buttons are not boxes (the canvas draws the bars on
/// the app tone; L-studio-29).
#[must_use]
pub fn bar_fill(theme: &Theme) -> StyleOverrides {
    let panel = theme.color(ColorRole::BgPanel);
    StyleOverrides {
        bg: Some(panel),
        border: Some(panel),
        ..StyleOverrides::NONE
    }
}

/// No fill and no edge: a node that only lays out its children.
#[must_use]
pub fn no_fill(theme: &Theme) -> StyleOverrides {
    let clear = Rgba {
        a: 0,
        ..theme.color(ColorRole::BgPanel)
    };
    StyleOverrides {
        bg: Some(clear),
        border: Some(clear),
        ..StyleOverrides::NONE
    }
}

/// A menu bar placed in a bar of the window: no fill of its own, and its titles drawn as the
/// bar's ghost buttons (the canvas's menus), which still open their menus.
#[must_use]
pub fn in_bar(mut menus: Widget, theme: &Theme) -> Widget {
    menus.decl.overrides = Some(no_fill(theme));
    for title in &mut menus.decl.children {
        if title.kind == NodeKind::Button {
            title.component = Some(Component::ButtonGhost);
        }
    }
    menus
}

/// A node that takes the free room of a row.
#[must_use]
pub fn spacer(name: &str, theme: &Theme) -> Widget {
    let mut style = LayoutStyle::row();
    style.grow = 1.0;
    style.basis = Len::Px(0.0);
    style.min_width = Len::Px(0.0);
    Widget::new(Decl::named(name, NodeKind::Container).overrides(no_fill(theme)))
        .with_layout(style)
        .with_props(NodeProps::new().hit(HitMode::Pass))
}

/// The colour an icon is drawn in: its type or state colour, else the secondary text tone.
#[must_use]
pub fn icon_color(theme: &Theme, icon: StudioIcon) -> Rgba {
    theme.color(icon.tint().unwrap_or(ColorRole::TextMuted))
}

/// `color` as the renderer takes the lines of the picture: linear channels.
#[must_use]
pub fn linear(color: Rgba) -> [f32; 4] {
    let srgb = [color.r, color.g, color.b, color.a].map(|c| f64::from(c) / 255.0);
    let mut out = [1.0; 4];
    for (to, from) in out.iter_mut().zip(crate::panels::number::to_linear(&srgb)) {
        #[expect(clippy::cast_possible_truncation, reason = "a channel from 0 to 1")]
        {
            *to = from as f32;
        }
    }
    out
}

/// An icon of the Studio set `side` pixels square, named `name`, in `color`; it never takes the
/// pointer (the painter draws its strokes, see `atlas_ui_style::stroke_icons`).
#[must_use]
pub fn icon_in(name: &str, icon: StudioIcon, side: f32, color: Rgba) -> Widget {
    let mut style = LayoutStyle::column();
    style.width = Len::Px(side);
    style.height = Len::Px(side);
    style.min_width = Len::Px(side);
    style.min_height = Len::Px(side);
    style.shrink = 0.0;
    let clear = Rgba { a: 0, ..color };
    Widget::new(
        Decl::named(name, NodeKind::Image)
            .text(icon.name())
            .overrides(StyleOverrides {
                fg: Some(color),
                bg: Some(clear),
                border: Some(clear),
                ..StyleOverrides::NONE
            }),
    )
    .with_layout(style)
    .with_props(NodeProps::new().hit(HitMode::Pass))
}

/// An icon in its own colour (see [`icon_color`]).
#[must_use]
pub fn icon(name: &str, icon: StudioIcon, side: f32, theme: &Theme) -> Widget {
    icon_in(name, icon, side, icon_color(theme, icon))
}

/// A square button that shows `icon`, runs `command` when given, and says `name_key`'s text to
/// a screen reader and in its tooltip.
#[must_use]
pub fn icon_button(
    name: &str,
    icon_of: StudioIcon,
    tip: &str,
    command: Option<(&str, atlas_reflect::Value)>,
    theme: &Theme,
) -> Widget {
    let mut style = LayoutStyle::row();
    style.width = Len::Px(ICON_BUTTON);
    style.height = Len::Px(ICON_BUTTON);
    style.shrink = 0.0;
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.justify = Justify::Center;
    }
    let m = atlas_ui::widgets::Metrics::default();
    let mut w = atlas_ui::widgets::icon_button(name, &m, icon_of.name(), tip, command);
    w.decl.children.clear();
    let w = w
        .with_layout(style)
        .child(icon("icon", icon_of, ICON_LIST, theme));
    atlas_ui::widgets::with_tooltip(w, tip)
}

/// The height of the chip of a filter in use.
pub const CHIP_H: f32 = 24.0; // fixed: studio-visual-language, "Filter chips"
/// The padding of a chip at its two ends and the gap between its parts.
pub const CHIP_PAD: [f32; 2] = [8.0, 4.0]; // fixed: studio-visual-language, "Filter chips"

/// The chip of a filter in use: its words `shown` and a close button (`tip` names it) that runs
/// `remove`. One that filters nothing (`unknown`) has the warning icon and tone instead.
#[must_use]
pub fn filter_chip(
    name: &str,
    shown: &str,
    unknown: bool,
    tip: &str,
    remove: (&str, atlas_reflect::Value),
    theme: &Theme,
) -> Widget {
    let mut style = LayoutStyle::row();
    style.height = Len::Px(CHIP_H);
    style.shrink = 0.0;
    style.padding = Edges::xy(Len::Px(CHIP_PAD[0]), Len::Px(0.0));
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(CHIP_PAD[1]);
    }
    let mut label = LayoutStyle::for_kind(NodeKind::Label);
    label.shrink = 0.0;
    let mut value = Decl::named("value", NodeKind::Label)
        .component(Component::Text)
        .text(shown);
    let mut mark = None;
    if unknown {
        let tone = theme.color(ColorRole::Warning);
        mark = Some(icon_in("mark", StudioIcon::Warning, ICON_LIST, tone));
        value = value.overrides(StyleOverrides {
            fg: Some(tone),
            ..StyleOverrides::NONE
        });
    }
    // The close button is the whole height of the chip; its margin takes back the padding a button
    // has, so its icon stands as far from the words and from the edge as the chip says.
    let mut close = LayoutStyle::row();
    close.width = Len::Px(CHIP_H);
    close.height = Len::Px(CHIP_H);
    close.shrink = 0.0;
    close.margin = Edges::xy(Len::Px((ICON_LIST - CHIP_H) / 2.0), Len::Px(-1.0));
    if let Container::Stack(s) = &mut close.container {
        s.align = Align::Center;
        s.justify = Justify::Center;
    }
    let mut button = icon_button("remove", StudioIcon::Close, tip, Some(remove), theme);
    // No plate of its own over the fill of the chip.
    button.decl = button.decl.overrides(no_fill(theme));
    Widget::new(Decl::named(name, NodeKind::Panel).component(Component::FilterChip))
        .with_layout(style)
        .with_access(Access {
            selected: Some(!unknown),
            ..Access::new(Role::Label, shown)
        })
        .children(mark)
        .child(
            Widget::new(value)
                .with_layout(label)
                .with_props(NodeProps::new().hit(HitMode::Pass)),
        )
        .child(
            button
                .with_layout(close)
                .with_props(NodeProps::new().keeps_focus()),
        )
}

/// The text of a node, or of the labels it holds (a name with some letters marked is several).
#[must_use]
pub fn shown_text(tree: &atlas_ui::UiTree, node: atlas_ui::UiNode) -> Option<String> {
    let of = |n| tree.text(n).map(str::to_owned);
    let parts = || tree.children(node).filter_map(of).collect::<String>();
    of(node)
        .filter(|t| !t.is_empty())
        .or_else(|| Some(parts()).filter(|t| !t.is_empty()))
}

/// The empty state of a panel around `children` (an action), centred.
#[must_use]
pub fn empty_state(children: impl IntoIterator<Item = Widget>) -> Widget {
    let mut style = LayoutStyle::column();
    style.grow = 1.0;
    style.min_height = Len::Px(0.0);
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.justify = Justify::Center;
        s.gap = Len::Px(12.0);
    }
    Widget::new(Decl::named(EMPTY, NodeKind::Container).component(Component::EmptyState))
        .with_layout(style)
        .children(children)
}
