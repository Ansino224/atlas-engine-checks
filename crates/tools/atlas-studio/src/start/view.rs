//! The start screen's widgets: the Hub's Projects section in the Studio (`hub.md` section 4.1).
//! Two cards on the app tone: the project list at the left (New, Open folder, the pinned and
//! recent rows) and the selected project at the right (its picture, its name with pin, more and
//! Open, its folder and last open); the New project view in the same two cards. Node names follow
//! the mockup's `data-ui` paths (`docs/design/studio/mockup-kit/hub.html`), sizes come from the
//! tokens of `atlas-ui-style`, and each control runs a Studio command, so the palette and a test
//! press the same thing.

use atlas_ui::input::{HitMode, NodeProps};
use atlas_ui::layout::{Align, Container, Edges, Grid, Justify, LayoutStyle, Len, Place, Track};
use atlas_ui::widgets::{
    button, menu, text_field, Access, ButtonStyle, FieldKind, MenuEntry, MenuItemSpec, Metrics,
    Role, Widget,
};
use atlas_ui::{Decl, NodeKind, StyleOverrides};
use atlas_ui_style::tokens::{CanvasSize, IconSize, Space, TypeStep};
use atlas_ui_style::{ColorRole, Component, Density, StudioIcon, Theme};

use super::recent::RecentProject;
use super::Start;
use crate::chrome::BODY;
use crate::commands::{
    FOLDER_CHOOSE, OPEN as OPEN_FIELD, PROJECT_CREATE, PROJECT_NEW, RECENT_LOCATE, RECENT_OPEN,
    RECENT_PIN, RECENT_REMOVE, SHOW_IN_FOLDER, START_BACK, START_COPY_PATH, START_MORE,
    START_SCENE, START_SELECT, START_UNDO,
};
use crate::look::{app_fill, icon_button, icon_in, no_fill, rule, rule_style, spacer};
use crate::panel::Shared;
use crate::project::{obj, text};
use crate::shell::dialogs::FOR_NEW;
use crate::shell::leaving::reason_block;

mod card;
pub(crate) use card::choose;
use card::{detail, more_menu};

/// The project list (the mockup's `list`); it takes the list keys.
pub const LIST: &str = "list"; // fixed: a node name of the mockup
/// The head of the list (New, Open folder; Back in the New project view).
pub const HEAD: &str = "head"; // fixed: a node name of the mockup
/// The New project button.
pub const NEW: &str = "new"; // fixed: a node name of the mockup
/// The Open button: Open folder in the head, Open in the title line.
pub const OPEN: &str = "open"; // fixed: a node name of the mockup
/// The label over the pinned projects.
pub const LABEL_PINNED: &str = "label:pinned"; // fixed: a node name of the mockup
/// The label over the other projects.
pub const LABEL_RECENT: &str = "label:recent"; // fixed: a node name of the mockup
/// The prefix of a project row's name (`row:<project name>`).
pub const ROW_PREFIX: &str = "row:"; // fixed: a node name of the mockup
/// A picture: a row's, the right panel's.
pub const PICTURE: &str = "picture"; // fixed: a node name of the mockup
/// The name of a project.
pub const NAME: &str = "name"; // fixed: a node name of the mockup
/// The state icon of a row (absent when the project is ready).
pub const STATE: &str = "state"; // fixed: a node name of the mockup
/// The last open of a row.
pub const TIME: &str = "time"; // fixed: a node name of the mockup
/// The folder of a row.
pub const PATH: &str = "path"; // fixed: a node name of the mockup
/// The state's action in the selected row of the narrowest list.
pub const ACTION: &str = "action"; // fixed: a node name
/// The notice of a removed project.
pub const NOTICE: &str = "notice"; // fixed: a node name
/// The Undo button of the notice.
pub const UNDO: &str = "undo"; // fixed: a node name
/// The empty list: one action, New.
pub const EMPTY: &str = "empty"; // fixed: a node name
/// The right panel (the mockup's `detail`).
pub const DETAIL: &str = "detail"; // fixed: a node name of the mockup
/// The block of the right panel under the picture.
pub const BLOCK: &str = "block"; // fixed: a node name of the mockup
/// The title line of the block (name, pin, more, the primary action).
pub const TITLE: &str = "title"; // fixed: a node name
/// The pin button.
pub const PIN: &str = "pin"; // fixed: a node name of the mockup
/// The more button.
pub const MORE: &str = "more"; // fixed: a node name of the mockup
/// The Locate button of a project whose folder is gone.
pub const LOCATE: &str = "locate"; // fixed: a node name
/// The Create button of the New project view.
pub const CREATE: &str = "create"; // fixed: a node name
/// The back button of the New project view.
pub const BACK: &str = "back"; // fixed: a node name
/// The folder property row.
pub const PROP_FOLDER: &str = "prop:folder"; // fixed: a node name of the mockup
/// The last-opened property row.
pub const PROP_OPENED: &str = "prop:opened"; // fixed: a node name of the mockup
/// The key of a property row.
pub const KEY: &str = "key"; // fixed: a node name of the mockup
/// The value of a property row.
pub const VALUE: &str = "value"; // fixed: a node name of the mockup
/// The Show folder button of the folder row.
pub const SHOW: &str = "show"; // fixed: a node name of the mockup
/// The folder field of the New project view.
pub const NEW_PATH: &str = "new_path"; // fixed: a node name
/// The Choose button, beside a field for a folder.
pub const CHOOSE: &str = "choose"; // fixed: a node name
/// The more menu of the selected project.
pub const MORE_MENU: &str = "moremenu"; // fixed: a node name
/// The menu item that opens once without the last scene.
pub const ITEM_NO_SCENE: &str = "no_scene"; // fixed: a menu item id
/// The menu item that pins or unpins.
pub const ITEM_PIN: &str = "pin"; // fixed: a menu item id
/// The menu item that shows the folder.
pub const ITEM_SHOW: &str = "show"; // fixed: a menu item id
/// The menu item that copies the path.
pub const ITEM_COPY: &str = "copy_path"; // fixed: a menu item id
/// The menu item that removes from the list.
pub const ITEM_REMOVE: &str = "remove"; // fixed: a menu item id
/// The letters of a cover (a picture not there yet).
pub const MONOGRAM: &str = "monogram"; // fixed: a node name
/// The colours of a cover: its letters and its tile.
pub const COVER_ROLES: (ColorRole, ColorRole) = (ColorRole::TextMuted, ColorRole::BgRaised); // fixed: hub.md 11.2, AA on the tile (lead, 2026-12-05)
/// The path of the New project folder field from the root.
pub const NEW_PATH_AT: [&str; 6] = [BODY, DETAIL, BLOCK, PROP_FOLDER, VALUE, NEW_PATH]; // fixed: the tree above
/// The path of the Create button from the root.
pub const CREATE_AT: [&str; 5] = [BODY, DETAIL, BLOCK, TITLE, CREATE]; // fixed: the tree above
/// The path of the more button from the root.
pub const MORE_AT: [&str; 5] = [BODY, DETAIL, BLOCK, TITLE, MORE]; // fixed: the tree above

/// The string keys the start screen shows (the months are `start.month.1` to `12`).
pub const KEYS: &[&str] = &[
    "start.new",
    "start.open",
    "start.open_folder",
    "start.pinned",
    "start.recent",
    "start.pin",
    "start.unpin",
    "start.more",
    "start.locate",
    "start.remove",
    "start.no_scene",
    "start.show",
    "start.copy_path",
    "start.removed",
    "start.undo",
    "start.folder",
    "start.opened",
    "start.create",
    "start.back",
    "start.choose",
    "start.new_path",
    "start.today",
    "start.yesterday",
    "start.date",
    "start.date_year",
    "start.state.missing",
]; // fixed: the keys of the screen, checked in both catalogues

/// The tallest share of the right panel's height its picture takes, and under 1100 wide.
const PICTURE_SHARE: [f32; 2] = [0.65, 0.45]; // fixed: hub.md 4.1 and 4.2

/// What the start screen is drawn with beside its state.
#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
    /// The theme.
    pub theme: &'a Theme,
    /// The window's logical size, when it has been laid out.
    pub size: Option<[f32; 2]>,
    /// The image handle of each listed project's row picture, when it has one.
    pub thumbs: &'a [Option<u32>],
    /// The image handle of the selected project's large picture (its row copy until the large
    /// one is read), when it has one.
    pub panel: Option<u32>,
    /// Why the last project did not open.
    pub refused: Option<&'a str>,
}

fn size(s: CanvasSize) -> f32 {
    f32::from(s.px())
}

fn px(s: CanvasSize) -> Len {
    Len::Px(size(s))
}

fn sp(s: Space) -> Len {
    Len::Space(s)
}

/// Pixels of a type step at the Studio's size.
fn type_px(step: TypeStep, theme: &Theme) -> u8 {
    step.size_bumped(Density::Compact, theme.type_bump())
}

fn row_of(gap: Len, align: Align) -> LayoutStyle {
    let mut s = LayoutStyle::row();
    if let Container::Stack(st) = &mut s.container {
        st.gap = gap;
        st.align = align;
    }
    s
}

/// A label `name` showing `t` in `role` at `step` (`None`: the component's own size).
fn label(name: &str, t: &str, role: ColorRole, step: Option<TypeStep>, theme: &Theme) -> Widget {
    let mut s = LayoutStyle::for_kind(NodeKind::Label);
    s.min_width = Len::ZERO;
    s.shrink = 1.0;
    let clear = atlas_ui_style::Rgba {
        a: 0,
        ..theme.color(ColorRole::BgPanel)
    };
    Widget::new(
        Decl::named(name, NodeKind::Label)
            .component(Component::Text)
            .text(t)
            .overrides(StyleOverrides {
                fg: Some(theme.color(role)),
                bg: Some(clear),
                border: Some(clear),
                font_size: step.map(|s| type_px(s, theme)),
                ..StyleOverrides::NONE
            }),
    )
    .with_layout(s)
    .with_props(NodeProps::new().hit(HitMode::Pass))
}

/// The node name of the row of entry `i`: `row:<name>`, with `~<i>` when an earlier entry has
/// the same name.
#[must_use]
pub fn row_name(entries: &[RecentProject], i: usize) -> String {
    let Some(e) = entries.get(i) else {
        return String::new();
    };
    let twin = entries.iter().take(i).any(|o| o.name == e.name);
    if twin {
        format!("{ROW_PREFIX}{}~{i}", e.name)
    } else {
        format!("{ROW_PREFIX}{}", e.name)
    }
}

/// When a project was last opened, in the catalogue's words: today and yesterday with the hour,
/// then the day and month, then the year too (UTC, as every time of the Studio).
#[must_use]
pub fn when(shared: &Shared, opened: u64, now: u64) -> String {
    let civil = crate::chrome::civil_time(opened);
    let field = |range: std::ops::Range<usize>| civil.get(range).unwrap_or("");
    let (year, month, day, time) = (field(0..4), field(5..7), field(8..10), field(11..16));
    let days = |s: u64| s / 86_400;
    if days(opened) == days(now) {
        return shared.text("start.today", &[("time", time)]);
    }
    if days(opened) + 1 == days(now) {
        return shared.text("start.yesterday", &[("time", time)]);
    }
    let month_name = shared.text(
        &format!("start.month.{}", month.trim_start_matches('0')),
        &[],
    );
    let day = day.trim_start_matches('0');
    let this_year = crate::chrome::civil_time(now).get(0..4) == Some(year);
    if this_year {
        shared.text("start.date", &[("day", day), ("month", &month_name)])
    } else {
        let args = [("day", day), ("month", month_name.as_str()), ("year", year)];
        shared.text("start.date_year", &args)
    }
}

fn path_arg(path: &str) -> atlas_reflect::Value {
    obj(&[("path", text(path))])
}

/// How wide the window is, in the steps of `hub.md` 4.2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Width {
    /// The list alone.
    Smallest,
    /// The right panel without the picture.
    Narrow,
    /// The picture capped lower.
    Mid,
    /// The full layout.
    Wide,
}

fn width_of(w: f32) -> Width {
    if w < size(CanvasSize::HubBreakList) {
        Width::Smallest
    } else if w < size(CanvasSize::HubBreakPicture) {
        Width::Narrow
    } else if w < size(CanvasSize::HubBreakWide) {
        Width::Mid
    } else {
        Width::Wide
    }
}

/// The cover's letters of a project `name` (hub.md 11.2): the first letter of each of the first
/// two words, words split on space, `-`, `_` and a lower-to-upper change, in upper case.
#[must_use]
pub fn initials(name: &str) -> String {
    let mut out = String::new();
    let mut words = 0;
    let mut prev: Option<char> = None;
    for c in name.chars() {
        let starts = match prev {
            None => true,
            Some(p) => matches!(p, ' ' | '-' | '_') || (p.is_lowercase() && c.is_uppercase()),
        };
        if starts && c.is_alphanumeric() {
            out.extend(c.to_uppercase());
            words += 1;
            if words == 2 {
                break;
            }
        }
        prev = Some(c);
    }
    out
}

/// The picture: the image `handle`, else the cover (the project's `letters` at `px` on the
/// raised tone; `None` draws the empty tile); `dim` draws it at 40 percent (a missing project).
fn picture(
    handle: Option<u32>,
    style: LayoutStyle,
    letters: Option<(&str, u8)>,
    dim: bool,
    theme: &Theme,
) -> Widget {
    let opacity = dim.then_some(40);
    if handle.is_some() {
        return Widget::new(
            Decl::named(PICTURE, NodeKind::Image).overrides(StyleOverrides {
                opacity_pct: opacity,
                ..StyleOverrides::NONE
            }),
        )
        .with_layout(style)
        .with_props(NodeProps::new().hit(HitMode::Pass));
    }
    let mut s = style;
    if let Container::Stack(st) = &mut s.container {
        st.align = Align::Center;
        st.justify = Justify::Center;
    }
    let (ink, tile) = COVER_ROLES;
    let raised = theme.color(tile);
    let cover = Widget::new(
        Decl::named(PICTURE, NodeKind::Container).overrides(StyleOverrides {
            bg: Some(raised),
            border: Some(raised),
            opacity_pct: opacity,
            ..StyleOverrides::NONE
        }),
    )
    .with_layout(s)
    .with_props(NodeProps::new().hit(HitMode::Pass));
    let Some((letters, px)) = letters else {
        return cover;
    };
    let mut ls = LayoutStyle::for_kind(NodeKind::Label);
    ls.shrink = 0.0;
    let mut mark = label(MONOGRAM, letters, ink, None, theme).with_layout(ls);
    if let Some(o) = mark.decl.overrides.as_mut() {
        o.font_size = Some(px);
    }
    cover.child(mark)
}

/// A grid cell style at `column` and `row` (1-based) spanning `span` columns.
fn cell(kind: NodeKind, column: i16, row: i16, span: u16, align: Align) -> LayoutStyle {
    let mut s = LayoutStyle::for_kind(kind);
    s.column = Place::at(column, span);
    s.row = Place::at(row, 1);
    s.align_self = Some(align);
    s.min_width = Len::ZERO;
    s
}

/// The primary action of an entry's state: Open, or Locate when its folder is gone.
fn state_action(
    name: &str,
    shared: &Shared,
    e: &RecentProject,
    present: bool,
    m: &Metrics,
) -> Widget {
    let (key, command) = if present {
        ("start.open", RECENT_OPEN)
    } else {
        ("start.locate", RECENT_LOCATE)
    };
    button(
        name,
        m,
        ButtonStyle::Primary,
        &shared.text(key, &[]),
        None,
        Some((command, path_arg(&e.path))),
    )
}

/// One project row: picture, name, state, time and folder on a grid, so the columns line up
/// whatever the words; `action` adds the state's action (the narrowest list).
fn project_row(
    shared: &Shared,
    start: &Start,
    i: usize,
    look: &Look<'_>,
    action: bool,
    m: &Metrics,
) -> Option<Widget> {
    let entries = start.recent.entries();
    let e = entries.get(i)?;
    let theme = look.theme;
    let present = start.present(e);
    let selected = start.selected.as_deref() == Some(e.path.as_str());
    let mut style = LayoutStyle::column();
    style.container = Container::Grid(Grid {
        columns: vec![
            Track::Px(size(CanvasSize::HubThumb)),
            Track::Fr(1.0),
            Track::Auto,
            Track::Auto,
        ],
        rows: vec![Track::Fr(1.0), Track::Fr(1.0)],
        gap: px(CanvasSize::PanelGap),
        align: Align::Center,
    });
    style.shrink = 0.0;
    let open_h = size(CanvasSize::HubOpen);
    let row_h = size(CanvasSize::HubRow) + if action { open_h } else { 0.0 };
    style.height = Len::Px(row_h);
    style.margin = Edges::xy(px(CanvasSize::PanelGap), Len::ZERO);
    style.padding = Edges {
        start: px(CanvasSize::PanelGap),
        end: sp(Space::Md),
        top: Len::ZERO,
        bottom: Len::ZERO,
    };
    let mut row = Widget::new(
        Decl::named(&row_name(entries, i), NodeKind::Panel).component(Component::ListRow),
    )
    .with_layout(style)
    .with_command(START_SELECT, path_arg(&e.path))
    // The list keeps the keys; a key moves the focus here, so its ring shows on the selected row
    // (hub.md 11.8). Not a Tab stop of its own.
    .with_props(NodeProps::new().focusable(true).tab_index(-1))
    .with_access(Access {
        selected: Some(selected),
        ..Access::new(Role::Label, &e.name)
    });
    let mut ps = cell(NodeKind::Container, 1, 1, 1, Align::Center);
    ps.row = Place::at(1, 2);
    let thumb_w = size(CanvasSize::HubThumb);
    ps.width = Len::Px(thumb_w);
    ps.height = Len::Px(thumb_w * 9.0 / 16.0);
    ps.margin = Edges {
        end: px(CanvasSize::PanelGap),
        ..Edges::all(Len::ZERO)
    };
    let thumb = look.thumbs.get(i).copied().flatten();
    let letters = initials(&e.name);
    let title = type_px(TypeStep::Title, theme);
    row = row.child(picture(thumb, ps, Some((&letters, title)), !present, theme));
    let mut name = label(NAME, &e.name, ColorRole::Text, None, theme);
    name = name.with_layout(cell(NodeKind::Label, 2, 1, 1, Align::End));
    row = row.child(name);
    if !present {
        let icon = StudioIcon::Error;
        let tone = crate::look::icon_color(theme, icon);
        let side = f32::from(IconSize::Sm.px());
        let mut s = cell(NodeKind::Image, 3, 1, 1, Align::End);
        s.width = Len::Px(side);
        s.height = Len::Px(side);
        row = row.child(
            icon_in(STATE, icon, side, tone)
                .with_layout(s)
                .with_access(Access::new(Role::Icon, "start.state.missing")),
        );
    }
    let caption = Some(TypeStep::Caption);
    let tertiary = ColorRole::TextTertiary;
    let time = label(
        TIME,
        &when(shared, e.opened, *shared.clock_s),
        tertiary,
        caption,
        theme,
    );
    row = row.child(time.with_layout(cell(NodeKind::Label, 4, 1, 1, Align::End)));
    let path = label(PATH, &e.path, tertiary, caption, theme);
    row = row.child(path.with_layout(cell(NodeKind::Label, 2, 2, 2, Align::Start)));
    if action {
        let mut s = cell(NodeKind::Button, 4, 2, 1, Align::Center);
        s.height = sp(Space::X2l);
        s.measured = true;
        row = row.child(state_action(ACTION, shared, e, present, m).with_layout(s));
    }
    Some(row)
}

/// A section label over a group of rows.
fn group_label(name: &str, key: &str, shared: &Shared, theme: &Theme) -> Widget {
    let mut s = row_of(Len::ZERO, Align::End);
    s.height = sp(Space::Xl);
    s.shrink = 0.0;
    s.padding = Edges {
        start: sp(Space::Md),
        end: sp(Space::Md),
        top: Len::ZERO,
        bottom: sp(Space::Xs),
    };
    s.margin = Edges {
        top: sp(Space::Xs),
        ..Edges::all(Len::ZERO)
    };
    let caption = label(
        "text",
        &shared.text(key, &[]),
        ColorRole::TextTertiary,
        Some(TypeStep::Caption),
        theme,
    );
    Widget::new(Decl::named(name, NodeKind::Container).overrides(no_fill(theme)))
        .with_layout(s)
        .child(caption)
}

/// The Open folder button: the system's picker when there is one, else the open field.
fn open_folder(shared: &Shared, theme: &Theme) -> Widget {
    let command = if *shared.dialogs {
        (FOLDER_CHOOSE, obj(&[("for", text("open"))]))
    } else {
        (OPEN_FIELD, obj(&[]))
    };
    icon_button(
        OPEN,
        StudioIcon::Folder,
        "start.open_folder",
        Some(command),
        theme,
    )
}

/// The New button with its plus.
fn new_button(shared: &Shared, theme: &Theme) -> Widget {
    let mut w = crate::look::bar_button(
        NEW,
        Some((StudioIcon::Plus, f32::from(IconSize::Sm.px()))),
        &shared.text("start.new", &[]),
        Access::new(Role::Button, "start.new"),
        Some((PROJECT_NEW, obj(&[]))),
        theme,
        f32::from(Space::X2l.px()),
    );
    w.decl.component = Some(Component::ButtonSecondary);
    w
}

/// The head of the list: New and Open folder; in the New project view, Back (when there are
/// projects to go back to) and Open folder.
fn head(shared: &Shared, start: &Start, theme: &Theme) -> Widget {
    let mut s = row_of(sp(Space::Sm), Align::Center);
    s.padding = Edges::all(sp(Space::Md));
    s.shrink = 0.0;
    let mut head = Widget::new(Decl::named(HEAD, NodeKind::Container).overrides(no_fill(theme)))
        .with_layout(s);
    if start.form {
        if !start.recent.entries().is_empty() {
            let back = (START_BACK, obj(&[]));
            head = head.child(icon_button(
                BACK,
                StudioIcon::ChevronLeft,
                "start.back",
                Some(back),
                theme,
            ));
        }
        head = head
            .child(spacer("space", theme))
            .child(open_folder(shared, theme));
    } else {
        head = head
            .child(new_button(shared, theme))
            .child(open_folder(shared, theme));
    }
    head
}

/// The notice of the project just removed, with Undo.
fn notice(shared: &Shared, removed: &RecentProject, theme: &Theme, m: &Metrics) -> Widget {
    let mut s = row_of(sp(Space::Sm), Align::Center);
    s.padding = Edges::xy(sp(Space::Md), sp(Space::Xs));
    s.shrink = 0.0;
    let words = shared.text("start.removed", &[("name", &removed.name)]);
    let mut text_s = LayoutStyle::for_kind(NodeKind::Label);
    text_s.grow = 1.0;
    text_s.min_width = Len::ZERO;
    Widget::new(Decl::named(NOTICE, NodeKind::Container).overrides(no_fill(theme)))
        .with_layout(s)
        .child(label("text", &words, ColorRole::TextMuted, None, theme).with_layout(text_s))
        .child(button(
            UNDO,
            m,
            ButtonStyle::Ghost,
            &shared.text("start.undo", &[]),
            None,
            Some((START_UNDO, obj(&[]))),
        ))
}

/// The list card.
fn list(shared: &Shared, start: &Start, look: &Look<'_>, m: &Metrics) -> Widget {
    let theme = look.theme;
    let alone = look.size.is_some_and(|s| width_of(s[0]) == Width::Smallest);
    let mut s = LayoutStyle::column();
    s.shrink = 0.0;
    s.min_height = Len::ZERO;
    if alone {
        s.grow = 1.0;
    } else {
        s.width = px(CanvasSize::HubList);
    }
    // A scroll node draws no focus ring (the selected row shows it, hub.md 11.8); the list keeps
    // its height and does not scroll yet (L-studio-91).
    let mut list = Widget::new(Decl::named(LIST, NodeKind::Scroll).component(Component::DockPanel))
        .with_layout(s)
        .with_props(
            NodeProps::new()
                .focusable(true)
                .takes_keys()
                .clip(true)
                .scrollable(false),
        );
    let entries = start.recent.entries();
    if entries.is_empty() && !start.form {
        let mut es = LayoutStyle::column();
        es.grow = 1.0;
        if let Container::Stack(st) = &mut es.container {
            st.align = Align::Center;
            st.justify = Justify::Center;
        }
        let empty = Widget::new(Decl::named(EMPTY, NodeKind::Container).overrides(no_fill(theme)))
            .with_layout(es)
            .child(new_button(shared, theme));
        return list.child(empty);
    }
    list = list.child(head(shared, start, theme));
    list = list.child(Widget::new(rule(theme)).with_layout(rule_style()));
    if let Some(removed) = start.removed.as_ref().filter(|_| !start.form) {
        list = list.child(notice(shared, removed, theme, m));
    }
    if start.form {
        return list;
    }
    let pins = entries.iter().any(|e| e.pinned);
    for (i, e) in entries.iter().enumerate() {
        if pins && i == 0 {
            list = list.child(group_label(LABEL_PINNED, "start.pinned", shared, theme));
        }
        if pins && !e.pinned && entries.get(i.wrapping_sub(1)).is_some_and(|p| p.pinned) {
            list = list.child(group_label(LABEL_RECENT, "start.recent", shared, theme));
        }
        let action = alone && start.selected.as_deref() == Some(e.path.as_str());
        list = list.children(project_row(shared, start, i, look, action, m));
    }
    list
}

/// The start screen in the body.
#[must_use]
pub fn start_screen(shared: &Shared, start: &Start, look: &Look<'_>, m: &Metrics) -> Widget {
    let theme = look.theme;
    let gap = px(CanvasSize::PanelGap);
    let mut style = row_of(gap, Align::Stretch);
    style.grow = 1.0;
    style.basis = Len::ZERO;
    style.min_height = Len::ZERO;
    style.padding = Edges {
        start: gap,
        end: gap,
        top: Len::ZERO,
        bottom: gap,
    };
    let body = Widget::new(Decl::named(BODY, NodeKind::Container).overrides(app_fill(theme)))
        .with_layout(style)
        .child(list(shared, start, look, m));
    let alone = look.size.is_some_and(|s| width_of(s[0]) == Width::Smallest);
    let body = if alone {
        body
    } else {
        body.child(detail(shared, start, look, m))
    };
    body.child(more_menu(shared, start, m))
}
