//! The right card of the start screen: the selected project's picture and block (name, pin,
//! more, Open or Locate, folder, last open), the New project view's block, and the more menu.

use super::{
    button, icon_button, label, menu, no_fill, obj, path_arg, picture, px, reason_block, row_of,
    size, sp, spacer, state_action, text, text_field, when, width_of, Align, ButtonStyle,
    CanvasSize, ColorRole, Component, Decl, Edges, FieldKind, HitMode, LayoutStyle, Len, Look,
    MenuEntry, MenuItemSpec, Metrics, NodeKind, NodeProps, RecentProject, Shared, Space, Start,
    StudioIcon, StyleOverrides, Theme, TypeStep, Widget, Width, BLOCK, CHOOSE, CREATE, DETAIL,
    FOLDER_CHOOSE, FOR_NEW, ITEM_COPY, ITEM_NO_SCENE, ITEM_PIN, ITEM_REMOVE, ITEM_SHOW, KEY,
    LOCATE, MORE, MORE_MENU, NAME, NEW_PATH, OPEN, PICTURE_SHARE, PIN, PROJECT_CREATE, PROP_FOLDER,
    PROP_OPENED, RECENT_PIN, RECENT_REMOVE, SHOW, SHOW_IN_FOLDER, START_COPY_PATH, START_MORE,
    START_SCENE, TITLE, VALUE,
};

/// A property row: its key and its value (`value` gets the row's room).
fn prop(name: &str, key: &str, value: Widget, shared: &Shared, theme: &Theme) -> Widget {
    let mut s = row_of(Len::ZERO, Align::Center);
    s.height = sp(Space::X2l);
    s.shrink = 0.0;
    let mut ks = LayoutStyle::for_kind(NodeKind::Label);
    ks.width = px(CanvasSize::HubKey);
    ks.shrink = 0.0;
    let key = label(
        KEY,
        &shared.text(key, &[]),
        ColorRole::TextMuted,
        None,
        theme,
    )
    .with_layout(ks);
    Widget::new(Decl::named(name, NodeKind::Container).overrides(no_fill(theme)))
        .with_layout(s)
        .child(key)
        .child(value)
}

/// The value part of a property row: a row that takes the room left.
fn value_box(theme: &Theme) -> Widget {
    let mut s = row_of(sp(Space::Sm), Align::Center);
    s.grow = 1.0;
    s.min_width = Len::ZERO;
    Widget::new(Decl::named(VALUE, NodeKind::Container).overrides(no_fill(theme))).with_layout(s)
}

/// The title line: the name (heading), then `rest`.
fn title_line(t: &str, rest: Vec<Widget>, theme: &Theme) -> Widget {
    let mut s = row_of(sp(Space::Xs), Align::Center);
    s.shrink = 0.0;
    s.margin = Edges {
        bottom: sp(Space::Md),
        ..Edges::all(Len::ZERO)
    };
    let mut ns = LayoutStyle::for_kind(NodeKind::Label);
    ns.shrink = 1.0;
    ns.min_width = Len::ZERO;
    ns.margin = Edges {
        end: px(CanvasSize::PanelGap),
        ..Edges::all(Len::ZERO)
    };
    let name = label(NAME, t, ColorRole::Text, Some(TypeStep::Heading), theme).with_layout(ns);
    Widget::new(Decl::named(TITLE, NodeKind::Container).overrides(no_fill(theme)))
        .with_layout(s)
        .child(name)
        .children(rest)
}

/// A primary action of the block at the mockup's size; the painter sets a button's own text at
/// the top, so the text is a child label the row centres (as the bar's buttons do).
fn big(mut w: Widget, theme: &Theme) -> Widget {
    let mut s = row_of(Len::ZERO, Align::Center);
    s.height = px(CanvasSize::HubOpen);
    s.shrink = 0.0;
    s.padding = Edges::xy(px(CanvasSize::HubBlockPad), Len::ZERO);
    let text = std::mem::take(&mut w.decl.text);
    let tone = theme.color(ColorRole::TextOnAccent);
    let clear = atlas_ui_style::Rgba { a: 0, ..tone };
    let mut ls = LayoutStyle::for_kind(NodeKind::Label);
    ls.shrink = 0.0;
    let label = Widget::new(Decl::named("label", NodeKind::Label).text(text).overrides(
        StyleOverrides {
            fg: Some(tone),
            bg: Some(clear),
            border: Some(clear),
            ..StyleOverrides::NONE
        },
    ))
    .with_layout(ls)
    .with_props(NodeProps::new().hit(HitMode::Pass));
    w.with_layout(s).child(label)
}

/// The block of the selected project: title line, folder and last open.
fn project_block(
    shared: &Shared,
    start: &Start,
    e: &RecentProject,
    look: &Look<'_>,
    m: &Metrics,
) -> Vec<Widget> {
    let theme = look.theme;
    let present = start.present(e);
    let mut rest = Vec::new();
    if present {
        let (icon_key, tone) = if e.pinned {
            ("start.unpin", ColorRole::Accent)
        } else {
            ("start.pin", ColorRole::TextMuted)
        };
        let mut pin = icon_button(
            PIN,
            StudioIcon::Pin,
            icon_key,
            Some((RECENT_PIN, path_arg(&e.path))),
            theme,
        );
        if let Some(icon) = pin.decl.children.first_mut() {
            icon.overrides = Some(StyleOverrides {
                fg: Some(theme.color(tone)),
                ..no_fill(theme)
            });
        }
        rest.push(pin);
    }
    rest.push(icon_button(
        MORE,
        StudioIcon::More,
        "start.more",
        Some((START_MORE, obj(&[]))),
        theme,
    ));
    rest.push(spacer("space", theme));
    let primary = if present { OPEN } else { LOCATE };
    rest.push(big(state_action(primary, shared, e, present, m), theme));
    let mut out = vec![title_line(&e.name, rest, theme)];
    if let Some(reason) = look.refused {
        let width = look
            .size
            .map_or(size(CanvasSize::HubBreakList), |s| s[0] / 2.0);
        out.push(reason_block(reason, width, theme));
    }
    let tone = if present {
        ColorRole::Text
    } else {
        ColorRole::TextDanger
    };
    let mut path = label(VALUE, &e.path, tone, None, theme);
    path.decl.component = Some(Component::MonoText);
    let mut vs = LayoutStyle::for_kind(NodeKind::Label);
    vs.grow = 1.0;
    vs.min_width = Len::ZERO;
    let mut folder = prop(
        PROP_FOLDER,
        "start.folder",
        path.with_layout(vs),
        shared,
        theme,
    );
    if *shared.dialogs && present {
        let show = (SHOW_IN_FOLDER, path_arg(&e.path));
        folder = folder.child(icon_button(
            SHOW,
            StudioIcon::Folder,
            "start.show",
            Some(show),
            theme,
        ));
    }
    out.push(folder);
    let opened = label(
        VALUE,
        &when(shared, e.opened, *shared.clock_s),
        ColorRole::Text,
        None,
        theme,
    );
    out.push(prop(PROP_OPENED, "start.opened", opened, shared, theme));
    out
}

/// The block of the New project view: title with Create and the folder field; a project has no
/// code kind (`hub.md` section 11.6).
fn new_block(shared: &Shared, look: &Look<'_>, m: &Metrics) -> Vec<Widget> {
    let theme = look.theme;
    let create = big(
        button(
            CREATE,
            m,
            ButtonStyle::Primary,
            &shared.text("start.create", &[]),
            None,
            Some((PROJECT_CREATE, obj(&[]))),
        ),
        theme,
    );
    let mut out = vec![title_line(
        &shared.text("start.new", &[]),
        vec![spacer("space", theme), create],
        theme,
    )];
    if let Some(reason) = look.refused {
        let width = look
            .size
            .map_or(size(CanvasSize::HubBreakList), |s| s[0] / 2.0);
        out.push(reason_block(reason, width, theme));
    }
    let mut fs = LayoutStyle::row();
    fs.grow = 1.0;
    fs.min_width = Len::ZERO;
    fs.height = sp(Space::X2l);
    let field = text_field(
        NEW_PATH,
        m,
        "start.new_path",
        &shared.text("start.new_path", &[]),
        FieldKind::Text,
        false,
        false,
    )
    .with_layout(fs);
    let folder = value_box(theme)
        .child(field)
        .children(choose(shared, FOR_NEW, m));
    out.push(prop(PROP_FOLDER, "start.folder", folder, shared, theme));
    out
}

/// The Choose button of the field for a folder (`new`, the New project view's; else the open
/// field), when the system's dialogs are there.
pub(crate) fn choose(shared: &Shared, what: &str, m: &Metrics) -> Option<Widget> {
    shared.dialogs.then(|| {
        let command = (FOLDER_CHOOSE, obj(&[("for", text(what))]));
        let label = shared.text("start.choose", &[]);
        button(
            CHOOSE,
            m,
            ButtonStyle::Secondary,
            &label,
            None,
            Some(command),
        )
    })
}

/// The right card: the picture (from 960 wide) and the block.
pub(super) fn detail(shared: &Shared, start: &Start, look: &Look<'_>, m: &Metrics) -> Widget {
    let theme = look.theme;
    let mut s = LayoutStyle::column();
    s.grow = 1.0;
    s.basis = Len::ZERO;
    s.min_width = Len::ZERO;
    s.min_height = Len::ZERO;
    let mut card =
        Widget::new(Decl::named(DETAIL, NodeKind::Panel).component(Component::DockPanel))
            .with_layout(s)
            .with_props(NodeProps::new().clip(true));
    let selected = start.selected_entry().filter(|_| !start.form);
    let new_view = start.form || selected.is_none();
    let width = look.size.map_or(Width::Wide, |s| width_of(s[0]));
    if width >= Width::Mid {
        let mut ps = LayoutStyle::column();
        ps.shrink = 0.0;
        ps.width = Len::Pct(1.0);
        // 16:9 of the card's width, at most a share of its height (hub.md 4.1 and 4.2).
        let gaps = 3.0 * size(CanvasSize::PanelGap);
        let card_w = look
            .size
            .map_or(0.0, |s| s[0] - size(CanvasSize::HubList) - gaps);
        ps.height = Len::Px(card_w * 9.0 / 16.0);
        let share = if width == Width::Mid {
            PICTURE_SHARE[1]
        } else {
            PICTURE_SHARE[0]
        };
        ps.max_height = Len::Pct(share);
        let handle = selected.and(look.panel);
        let dim = selected.is_some_and(|e| !start.present(e));
        // The cover of the selected project; the New project view's empty tile has none.
        let letters = selected
            .filter(|_| !new_view)
            .map(|e| super::initials(&e.name));
        let big = u8::try_from(CanvasSize::HubMonogram.px()).unwrap_or(u8::MAX);
        let cover = letters.as_deref().map(|l| (l, big));
        let mut pic = picture(handle.filter(|_| !new_view), ps, cover, dim, theme);
        if new_view {
            let input = theme.color(ColorRole::BgInput);
            pic.decl.overrides = Some(StyleOverrides {
                bg: Some(input),
                border: Some(input),
                ..StyleOverrides::NONE
            });
        }
        card = card.child(pic);
    }
    let mut bs = LayoutStyle::column();
    bs.padding = Edges::all(px(CanvasSize::HubBlockPad));
    bs.shrink = 0.0;
    let block = Widget::new(Decl::named(BLOCK, NodeKind::Container).overrides(no_fill(theme)))
        .with_layout(bs);
    let parts = match selected {
        Some(e) if !new_view => project_block(shared, start, e, look, m),
        _ => new_block(shared, look, m),
    };
    card.child(block.children(parts))
}

/// The more menu of the selected project.
pub(super) fn more_menu(shared: &Shared, start: &Start, m: &Metrics) -> Widget {
    let mut entries = Vec::new();
    if let Some(e) = start.selected_entry() {
        let item = |id: &str, key: &str, command: &str| {
            let mut spec = MenuItemSpec::new(id, &shared.text(key, &[]));
            spec.command = Some((command.to_owned(), path_arg(&e.path)));
            MenuEntry::Item(spec)
        };
        if start.present(e) {
            entries.push(item(ITEM_NO_SCENE, "start.no_scene", START_SCENE));
            let pin = if e.pinned { "start.unpin" } else { "start.pin" };
            entries.push(item(ITEM_PIN, pin, RECENT_PIN));
            if *shared.dialogs {
                entries.push(item(ITEM_SHOW, "start.show", SHOW_IN_FOLDER));
            }
        }
        entries.push(item(ITEM_COPY, "start.copy_path", START_COPY_PATH));
        entries.push(MenuEntry::Separator);
        entries.push(item(ITEM_REMOVE, "start.remove", RECENT_REMOVE));
    }
    menu(MORE_MENU, m, &entries)
}
