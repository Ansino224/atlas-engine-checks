//! The toolbar row of the approved canvas (studio-ux-v2 section 6, row 2) under the title bar:
//! the select, move, rotate and scale tools with icon and label (the key is in the tooltip),
//! Global and Local, the pivot, the snap magnet with its steps, the Add menu, and the command
//! search field with the palette's key at the right. The viewport's commands do the work; the
//! row only shows their state.

use atlas_reflect::Value;
use atlas_ui::input::HitMode;
use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len, Position};
use atlas_ui::widgets::{
    menu_bar, Access, ButtonStyle, MenuEntry, MenuItemSpec, Metrics, Role, Widget,
};
use atlas_ui::{Decl, NodeKind, NodeProps, StyleOverrides};
use atlas_ui_style::{ColorRole, Component, StudioIcon, Theme};

use super::fold::{fold, Part, Ruler, Step};
use super::{label, Menus, ADD, SEARCH, SPACE, TOOLBAR, TOOLS};
use crate::commands::{PALETTE, SPACE_SET};
use crate::look::{
    bar_button, bar_group, bar_separator, icon_in, spacer, BAR_BUTTON_H, BAR_PAD, GROUP_BUTTON_H,
    ICON_BAR, ICON_LIST, SEARCH_MIN_W, SEARCH_W, SEPARATOR, SEPARATOR_MARGIN, TITLE_BAR_H,
    TOOLBAR_H,
};
use crate::panel::Shared;
use crate::viewport::gizmo::{PivotMode, Space, Tool};
use crate::viewport::panel::{PIVOT_TOGGLE, SPACE_TOGGLE, TOOLS as TOOL_COMMANDS};
use crate::viewport::snap::{StepKind, SNAP_STEP, SNAP_TOGGLE};

/// The label key and icon of each tool, in the order of the viewport's tool commands.
pub(super) fn tool_look(tool: Tool) -> (&'static str, &'static str, StudioIcon) {
    match tool {
        Tool::Select => ("select", "toolbar.select", StudioIcon::Select),
        Tool::Move => ("move", "toolbar.move", StudioIcon::Move),
        Tool::Rotate => ("rotate", "toolbar.rotate", StudioIcon::Rotate),
        Tool::Scale => ("scale", "toolbar.scale", StudioIcon::Scale),
    }
}

fn none() -> Value {
    Value::Struct(Vec::new())
}

/// The parts of the row, by place.
const PART_TOOLS: usize = 0; // fixed: the place in the row
const PART_SPACE: usize = 1; // fixed: the place in the row
const PART_PIVOT: usize = 2; // fixed: the place in the row
const PART_SNAP: usize = 3; // fixed: the place in the row
const PART_ADD: usize = 4; // fixed: the place in the row
const PART_SEARCH: usize = 5; // fixed: the place in the row

/// What the row gives up, in order, until it fits: labels before icons, the tools last.
const STEPS: [Step; 9] = [
    (PART_SEARCH, 1),
    (PART_TOOLS, 1),
    (PART_SNAP, 1),
    (PART_PIVOT, 1),
    (PART_SPACE, 1),
    (PART_SNAP, 2),
    (PART_SEARCH, 2),
    (PART_ADD, 1),
    (PART_TOOLS, 2),
]; // fixed: SA-7's order

/// The toolbar row, laid over the root under the title bar and declared after the body (its
/// menus overflow it): its parts in the forms that fit, and the menu of what does not.
#[must_use]
pub fn toolbar(of: &Menus<'_>, ruler: &Ruler<'_>, theme: &Theme, m: &Metrics) -> Widget {
    let shared = of.shared;
    let mut style = LayoutStyle::row();
    style.height = Len::Px(TOOLBAR_H);
    style.padding = Edges::xy(Len::Px(BAR_PAD), Len::Px(0.0));
    style.position = Position::Absolute(Edges {
        start: Len::Px(0.0),
        end: Len::Px(0.0),
        top: Len::Px(TITLE_BAR_H),
        bottom: Len::Auto,
    });
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(crate::look::TOOLBAR_GAP);
    }
    let row = Widget::new(
        Decl::named(TOOLBAR, NodeKind::Container).overrides(crate::look::bar_fill(theme)),
    )
    .with_layout(style)
    .with_props(NodeProps::new().hit(HitMode::Children).overflow());
    let part = |forms: Vec<Widget>, folded: Vec<MenuEntry>| Part {
        fold_at: forms.len(),
        forms,
        folded,
    };
    let (add, new) = add_menu(of, theme, m);
    let mut snap_part = part(
        vec![snap(shared, true, theme), snap(shared, false, theme)],
        snap_entries(shared),
    );
    // The steps are in the menu when the magnet stays alone.
    snap_part.fold_at = 1;
    let parts = vec![
        part(
            vec![tools(shared, true, theme), tools(shared, false, theme)],
            tool_entries(shared),
        ),
        part(vec![space(shared, theme)], space_entries(shared)),
        part(vec![pivot(shared, theme)], vec![pivot_entry(shared)]),
        snap_part,
        part(vec![add], vec![new]),
        part(
            vec![search(of, true, theme), search(of, false, theme)],
            vec![search_entry(of)],
        ),
    ];
    let gap = crate::look::TOOLBAR_GAP;
    // Two separators and the spacer before the search, each with its gap.
    let between = 2.0 * (SEPARATOR[0] + 2.0 * SEPARATOR_MARGIN) + 3.0 * gap;
    let room = ruler.width - 2.0 * BAR_PAD - between;
    let folded = fold(parts, &STEPS, (gap, room), ruler, shared, theme);
    let mut row = row;
    for (i, part) in folded.parts.into_iter().enumerate() {
        match i {
            PART_SPACE => row = row.child(bar_separator("sep_tools", theme)),
            PART_ADD => row = row.child(bar_separator("sep_snap", theme)),
            PART_SEARCH => row = row.child(spacer("fill", theme)),
            _ => {}
        }
        row = row.children(part);
    }
    row.children(folded.more)
}

/// An item of the row's menu.
fn entry(name: &str, title: &str, command: &str, args: Value, checked: Option<bool>) -> MenuEntry {
    let mut spec = MenuItemSpec::new(name, title);
    spec.command = Some((command.to_owned(), args));
    spec.checked = checked;
    MenuEntry::Item(spec)
}

fn tool_entries(shared: &Shared) -> Vec<MenuEntry> {
    let shown = shared.view.gizmo().tool;
    TOOL_COMMANDS
        .into_iter()
        .map(|(id, tool, _, title)| {
            let name = tool_look(tool).0;
            let title = shared.text(title, &[]);
            entry(name, &title, id, none(), Some(tool == shown))
        })
        .collect()
}

fn space_entries(shared: &Shared) -> Vec<MenuEntry> {
    let shown = shared.view.gizmo().space;
    SPACES
        .into_iter()
        .map(|(name, key, space)| {
            let title = shared.text(key, &[]);
            entry(
                name,
                &title,
                SPACE_SET,
                space_args(name),
                Some(space == shown),
            )
        })
        .collect()
}

fn pivot_entry(shared: &Shared) -> MenuEntry {
    let title = shared.text(pivot_key(shared), &[]);
    entry("pivot", &title, PIVOT_TOGGLE, none(), None)
}

fn snap_entries(shared: &Shared) -> Vec<MenuEntry> {
    let snap = shared.view.snap();
    let title = shared.text(SNAP_TITLE, &[]);
    let mut entries = vec![entry("snap", &title, SNAP_TOGGLE, none(), Some(snap.on))];
    for kind in StepKind::ALL {
        // The tool it is the step of, and the step: a menu has no room for the tooltip's words.
        let title = shared.text(&format!("toolbar.{}", kind.key()), &[]);
        let title = format!("{title}: {}", snap.label(kind));
        let name = format!("snap_{}", kind.key());
        entries.push(entry(&name, &title, SNAP_STEP, step_args(kind), None));
    }
    entries
}

fn search_entry(of: &Menus<'_>) -> MenuEntry {
    let mut palette = of.item(PALETTE);
    if let MenuEntry::Item(spec) = &mut palette {
        SEARCH.clone_into(&mut spec.id);
    }
    palette
}

/// The four tools, the shown one selected; with their names when `named`.
fn tools(shared: &Shared, named: bool, theme: &Theme) -> Widget {
    let shown = shared.view.gizmo().tool;
    let mut style = LayoutStyle::row();
    style.shrink = 0.0;
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(crate::look::GROUP_GAP);
    }
    let mut group =
        Widget::new(Decl::named(TOOLS, NodeKind::Container).overrides(crate::look::no_fill(theme)))
            .with_layout(style)
            .with_props(NodeProps::new().hit(HitMode::Children));
    for (id, tool, _, title) in TOOL_COMMANDS {
        let (name, key, icon) = tool_look(tool);
        let access = Access {
            selected: Some(tool == shown),
            ..Access::new(Role::Button, title)
        };
        let b = bar_button(
            name,
            Some((icon, ICON_BAR)),
            &if named {
                shared.text(key, &[])
            } else {
                String::new()
            },
            access,
            Some((id, none())),
            theme,
            BAR_BUTTON_H,
        );
        group = group.child(atlas_ui::widgets::with_tooltip(b, title));
    }
    group
}

/// The two spaces: name, title key and space.
const SPACES: [(&str, &str, Space); 2] = [
    ("global", "viewport.space.global", Space::Global),
    ("local", "viewport.space.local", Space::Local),
]; // fixed: the two spaces

fn space_args(name: &str) -> Value {
    Value::Struct(vec![("space".into(), Value::Str(name.into()))])
}

/// Global and Local: the shown space is selected; each sets its space (`studio.space.set`).
fn space(shared: &Shared, theme: &Theme) -> Widget {
    let shown = shared.view.gizmo().space;
    let mut group = bar_group(SPACE, crate::look::GROUP_GAP, theme);
    for (name, key, space) in SPACES {
        let on = space == shown;
        let access = Access {
            selected: Some(on),
            ..Access::new(Role::Button, key)
        };
        // Both buttons always carry the command: a declaration that drops a command does not
        // unbind it in the driver, so a toggle left on the shown button would flip it back.
        let command = Some((SPACE_SET, space_args(name)));
        let b = bar_button(
            name,
            None,
            &shared.text(key, &[]),
            access,
            command,
            theme,
            GROUP_BUTTON_H,
        );
        group = group.child(atlas_ui::widgets::with_tooltip(
            b,
            &format!("cmd.{SPACE_TOGGLE}"),
        ));
    }
    group
}

/// The title key of the shown pivot.
fn pivot_key(shared: &Shared) -> &'static str {
    match shared.view.gizmo().pivot_mode {
        PivotMode::Pivot => "viewport.pivot.pivot",
        PivotMode::Center => "viewport.pivot.center",
    }
}

/// The pivot switch: the last selected entity or the centre of the selection.
fn pivot(shared: &Shared, theme: &Theme) -> Widget {
    let key = pivot_key(shared);
    let tip = format!("cmd.{PIVOT_TOGGLE}");
    let b = bar_button(
        "pivot",
        None,
        &shared.text(key, &[]),
        Access::new(Role::Button, &tip),
        Some((PIVOT_TOGGLE, none())),
        theme,
        BAR_BUTTON_H,
    );
    atlas_ui::widgets::with_tooltip(b, &tip)
}

/// The title key of the magnet.
const SNAP_TITLE: &str = "cmd.viewport.snap.toggle"; // fixed: a string key

fn step_args(kind: StepKind) -> Value {
    Value::Struct(vec![("kind".into(), Value::Str(kind.key().into()))])
}

/// The snap magnet (selected while snapping is on) and, when `steps`, its steps, each a button
/// that takes the next preset (studio-ux-v2 TT-2).
fn snap(shared: &Shared, steps: bool, theme: &Theme) -> Widget {
    let snap = shared.view.snap();
    let title = SNAP_TITLE;
    let mut style = LayoutStyle::row();
    style.shrink = 0.0;
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(crate::look::TOOLBAR_GAP);
    }
    let mut row = Widget::new(
        Decl::named("snaps", NodeKind::Container).overrides(crate::look::no_fill(theme)),
    )
    .with_layout(style)
    .with_props(NodeProps::new().hit(HitMode::Children));
    let access = Access {
        selected: Some(snap.on),
        ..Access::new(Role::ToggleButton, title)
    };
    let magnet = bar_button(
        "snap",
        Some((StudioIcon::Snap, ICON_BAR)),
        "",
        access,
        Some((SNAP_TOGGLE, none())),
        theme,
        BAR_BUTTON_H,
    );
    row = row.child(atlas_ui::widgets::with_tooltip(magnet, title));
    for kind in StepKind::ALL.into_iter().filter(|_| steps) {
        let b = bar_button(
            &format!("snap_{}", kind.key()),
            None,
            &snap.label(kind),
            Access::new(Role::Button, kind.tooltip()),
            Some((SNAP_STEP, step_args(kind))),
            theme,
            BAR_BUTTON_H,
        );
        row = row.child(atlas_ui::widgets::with_tooltip(b, kind.tooltip()));
    }
    row
}

/// The Add menu: what the scene can take from here (a new entity, primitives, lights, a camera, a
/// model, the preview look); as the row's button and as a part of its menu.
fn add_menu(of: &Menus<'_>, theme: &Theme, m: &Metrics) -> (Widget, MenuEntry) {
    let mut entries = Vec::new();
    let create = [crate::panels::hierarchy::CREATE];
    for id in create.into_iter().chain(crate::panels::add::ITEMS) {
        if atlas_ui::commands::CommandCatalog::info(of.catalog, id).is_some() {
            entries.push(of.item(id));
        }
    }
    let title = of.shared.text("toolbar.add", &[]);
    let mut style = LayoutStyle::row();
    style.shrink = 0.0;
    style.height = Len::Px(BAR_BUTTON_H);
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
    }
    let bar =
        menu_bar(ADD, m, "toolbar.add", &[("new", &title, entries.clone())]).with_layout(style);
    let folded = MenuEntry::Submenu {
        id: "new".to_owned(),
        title_key: title,
        entries,
    };
    (crate::look::in_bar(bar, theme), folded)
}

/// The command search field at the right end of the row: a press opens the palette, which holds
/// the query; it shows the palette's key. Without its words (`named`) it is an icon button.
fn search(of: &Menus<'_>, named: bool, theme: &Theme) -> Widget {
    let (shared, m) = (of.shared, Metrics::default());
    if !named {
        let command = Some((PALETTE, none()));
        let b = bar_button(
            SEARCH,
            Some((StudioIcon::Search, ICON_LIST)),
            "",
            Access::new(Role::Button, "cmd.studio.palette"),
            command,
            theme,
            BAR_BUTTON_H,
        )
        .with_props(NodeProps::new().keeps_focus());
        return atlas_ui::widgets::with_tooltip(b, "cmd.studio.palette");
    }
    let mut style = LayoutStyle::row();
    style.width = Len::Px(SEARCH_W);
    style.height = Len::Px(BAR_BUTTON_H);
    // It gives up room first when a translation makes the row too long.
    style.shrink = 1.0;
    style.min_width = Len::Px(SEARCH_MIN_W);
    style.padding = Edges::xy(Len::Px(BAR_PAD), Len::Px(0.0));
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(crate::look::SEARCH_GAP);
    }
    let mut field = atlas_ui::widgets::button(
        SEARCH,
        &m,
        ButtonStyle::Ghost,
        "",
        None,
        Some((PALETTE, none())),
    )
    .with_layout(style)
    .with_props(NodeProps::new().keeps_focus())
    .with_access(Access::new(Role::Button, "cmd.studio.palette"));
    field.decl.component = Some(Component::SearchField);
    let muted = theme.color(ColorRole::TextTertiary);
    let clear = atlas_ui_style::Rgba { a: 0, ..muted };
    let mut hint = label("hint", &shared.text("toolbar.search", &[]))
        .with_props(NodeProps::new().hit(HitMode::Pass));
    hint.decl.overrides = Some(StyleOverrides {
        fg: Some(muted),
        bg: Some(clear),
        border: Some(clear),
        ..StyleOverrides::NONE
    });
    field = field
        .child(icon_in("icon", StudioIcon::Search, ICON_LIST, muted))
        .child(hint)
        .child(spacer("fill", theme));
    if let Some(chord) = of.table.chord_for(PALETTE, of.ctx) {
        field = field.child(
            Widget::new(
                Decl::named("keys", NodeKind::Label)
                    .component(Component::Keycap)
                    .text(chord.to_string()),
            )
            .with_props(NodeProps::new().hit(HitMode::Pass)),
        );
    }
    field
}
