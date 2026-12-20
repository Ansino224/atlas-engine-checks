//! The shell's own widgets: the title bar with the menu bar (File, Edit, View, Run from
//! registered commands) and the toolbar row of the approved canvas, the status bar, the command
//! palette and the project-open field. Every title is a registered title key, translated here;
//! every shortcut is the live one of the binding table.

use atlas_reflect::Value;
use atlas_ui::commands::{Availability, BindingTable, CommandCatalog, Context};
use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len};
use atlas_ui::widgets::{
    button, menu_bar, popup, text_field, Access, ButtonStyle, FieldKind, MenuEntry, MenuItemSpec,
    Metrics, Role, Widget,
};
use atlas_ui::{Decl, NodeKind, NodeProps};
use atlas_ui_style::{ColorRole, Component, Rgba, Theme};

use crate::commands::{
    needs_selection, result_call, Catalog, DISCARD_RECOVERY, ENTITY_RESULT, LANG, OPEN, PALETTE,
    PANEL_MAXIMISE, PAUSE, PLAY, PLAY_HERE, PLAY_MAXIMISE, PLAY_PAUSE_ON_ERROR, PLAY_RESTART,
    PLAY_SCALE, PROBLEMS_SHOW, QUIT, RECOVER, REDO, SAVE, STEP, STOP, THEME, UNDO, VERSION_RESTORE,
    VERSION_SAVE, ZOOM_IN, ZOOM_OUT, ZOOM_RESET,
};
use crate::panel::Shared;
use crate::panels::hierarchy::several;
use crate::play::TIME_SCALES;
use crate::project::{obj, text};
use crate::shell::leaving::{reason_block, reason_lines, LINE_H};

mod fold;
mod header;
mod layout_menu;
mod toolbar;

pub use fold::{Ruler, MORE};
pub use header::{header, play_chip, run_bar, RunFit, BRAND, TARGET, TARGET_MENU, WORKSPACES};
pub use layout_menu::{
    name_popup, reopen, Menus, LAYOUT_MENU, LAYOUT_NAME, NAME_POPUP, NAME_SIZE, REOPEN,
};
pub use toolbar::toolbar;

/// The name of the title bar (the header of the window).
pub const HEADER: &str = "header";
/// The name of the toolbar row under the title bar.
pub const TOOLBAR: &str = "toolbar";
/// The name of the group of the four tools in the toolbar row.
pub const TOOLS: &str = "tools";
/// The name of the Global and Local switch in the toolbar row.
pub const SPACE: &str = "space";
/// The name of the Add menu in the toolbar row.
pub const ADD: &str = "add";
/// The name of the command search field in the toolbar row.
pub const SEARCH: &str = "search";
/// The name of the layout button at the right end of the title bar.
pub const LAYOUT: &str = "layout";
/// The name of the menu bar (in the title bar).
pub const MENUBAR: &str = "menubar";
/// The name of the body (the dock or the empty state).
pub const BODY: &str = "body";
/// The name of the dock under the body.
pub const DOCK: &str = "dock";
/// The name of the status bar.
pub const STATUS: &str = "status";
/// The name of the palette popup.
pub const PALETTE_POPUP: &str = "palette";
/// The name of the palette's query field.
pub const QUERY: &str = "query";
/// The name of the palette's result list.
pub const RESULTS: &str = "results";
/// The name of the project-open popup.
pub const OPEN_POPUP: &str = "open";
/// The name of a path field (in the empty state and the open popup).
pub const PATH: &str = "path";
/// The name of the tooltip host.
pub const TIPS: &str = "tips";
/// The name of the play group in the title bar (Play, Pause, Stop, the run target).
pub const RUN_BAR: &str = "runbar";
/// The name of the run's chip in the run controls (time, and the tick while paused).
pub const CHIP: &str = "chip";

/// The product's name, last in the window title and first in the title bar.
pub const PRODUCT: &str = "Atlas Studio"; // fixed: the product name

/// What the save marks show (studio-ux-v2 section 5.2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SaveView {
    /// The project differs from its files: the dot, `*` and the unsaved chip.
    pub dirty: bool,
    /// A save or an autosave is in progress: the spinner in the status bar.
    pub saving: bool,
    /// The time of the last save (`HH:MM`), for 3 s after it.
    pub saved: Option<String>,
}

/// The editor's own frame rate, as the status bar shows it (studio-ux-v2 section 5.5).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameRate {
    /// Frames a second.
    pub fps: u32,
    /// The work of a frame, milliseconds.
    pub ms: f32,
}

impl FrameRate {
    /// The rate of a frame drawn `interval` after the one before it, whose work took `work`.
    #[must_use]
    pub fn of(interval: std::time::Duration, work: std::time::Duration) -> Self {
        let secs = interval.as_secs_f64();
        let rate = if secs > 0.0 {
            (1.0 / secs).round()
        } else {
            0.0
        };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a rounded, non-negative rate; `as` saturates"
        )]
        let fps = rate as u32;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the milliseconds of one frame fit an f32"
        )]
        let ms = (work.as_secs_f64() * 1000.0) as f32;
        Self { fps, ms }
    }
}

/// The file name of a project path (`scenes/main.atl` gives `main.atl`).
#[must_use]
pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The size of the palette in logical pixels.
pub const PALETTE_SIZE: [f32; 2] = [460.0, 300.0]; // fixed: a palette wide enough for long titles
/// The size of the open popup in logical pixels.
pub const OPEN_SIZE: [f32; 2] = [460.0, 40.0]; // fixed: one field
/// The padding of the open popup in logical pixels.
const OPEN_PAD: f32 = 4.0; // fixed: like the palette's
/// Most palette results shown.
pub const PALETTE_ROWS: usize = 10; // fixed: what fits the palette at the row height

/// The size of the copy's progress bar in logical pixels.
const COPY_BAR_W: f32 = 96.0; // fixed: a status bar item, about the width of the save marks
/// The height of the copy's progress bar in logical pixels.
const COPY_BAR_H: f32 = 4.0; // fixed: the slider's track height
/// The height of the status bar in logical pixels.
pub const STATUS_H: f32 = 24.0; // fixed: the height of the status bar in logical pixels

fn item(
    shared: &Shared,
    catalog: &Catalog,
    table: &BindingTable,
    ctx: &Context,
    id: &str,
    args: Value,
) -> MenuEntry {
    let title = catalog
        .info(id)
        .map_or_else(|| format!("cmd.{id}"), |i| i.title_key.clone());
    let name = id.replace('.', "_");
    let mut spec = MenuItemSpec::new(&name, &shared.text(&title, &[]));
    // The live key, or (one that acts in another panel) the registered one.
    let registered = || catalog.info(id).and_then(|i| i.shortcut.clone());
    let live = table.chord_for(id, ctx).map(|s| s.to_string());
    spec.shortcut = live.or_else(registered);
    spec.enabled = catalog.availability(id, ctx) == Availability::Enabled
        && (shared.selection.primary().is_some() || !needs_selection(id));
    spec.command = Some((id.to_owned(), args));
    MenuEntry::Item(spec)
}

/// The groups of the Edit menu after Undo and Redo: the entity clipboard, then the entity.
const EDIT_GROUPS: [&[&str]; 2] = [
    &[
        several::CUT,
        several::COPY,
        several::PASTE,
        several::SELECT_ALL,
    ],
    &[
        "scene.entity.rename",
        several::DUPLICATE,
        several::DELETE,
        crate::panels::hierarchy::CREATE,
    ],
]; // fixed: the Edit menu of studio-ux-v2, section 6

/// Most versions the File menu lists.
const VERSIONS_SHOWN: usize = 10; // fixed: the latest versions fit one submenu

/// `YYYY-MM-DD HH:MM` (UTC) of seconds since the Unix epoch.
#[must_use]
pub fn civil_time(secs: u64) -> String {
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rest = secs % 86_400;
    // Days to a civil date (the proleptic Gregorian calendar, H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        rest / 3600,
        rest % 3600 / 60
    )
}

/// File > Versions: the latest versions with their time; choosing one arms its restore, choosing
/// it again restores it.
fn versions_menu(shared: &Shared, catalog: &Catalog, ctx: &Context) -> MenuEntry {
    let enabled = catalog.availability(VERSION_RESTORE, ctx) == Availability::Enabled;
    let entries = shared
        .versions
        .iter()
        .take(VERSIONS_SHOWN)
        .enumerate()
        .map(|(i, v)| {
            let id = v.id.to_string();
            let title = if shared.armed_restore.as_deref() == Some(id.as_str()) {
                shared.text("versions.confirm", &[])
            } else {
                format!("{}  {}", v.name, civil_time(v.time))
            };
            let mut spec = MenuItemSpec::new(&format!("v{i}"), &title);
            spec.enabled = enabled;
            spec.command = Some((VERSION_RESTORE.to_owned(), obj(&[("version", text(&id))])));
            MenuEntry::Item(spec)
        })
        .collect();
    MenuEntry::Submenu {
        id: "versions".to_owned(),
        title_key: shared.text("panel.versions", &[]),
        entries,
    }
}

/// The menus of the menu bar: name, title and entries.
#[must_use]
pub fn menu_lists(of: &Menus<'_>) -> [(&'static str, String, Vec<MenuEntry>); 4] {
    let Menus {
        shared,
        catalog,
        table,
        ctx,
        ..
    } = *of;
    let none = || obj(&[]);
    let it = |id: &str| item(shared, catalog, table, ctx, id, none());
    let mut file = vec![it(OPEN), it(SAVE), it(VERSION_SAVE)];
    if !shared.versions.is_empty() {
        file.push(versions_menu(shared, catalog, ctx));
    }
    if shared.recovery.is_some() {
        file.extend([MenuEntry::Separator, it(RECOVER), it(DISCARD_RECOVERY)]);
    }
    file.extend([MenuEntry::Separator, it(QUIT)]);
    let mut edit = vec![it(UNDO), it(REDO)];
    for group in EDIT_GROUPS {
        let offered = group.iter().filter(|id| catalog.info(id).is_some());
        let items: Vec<MenuEntry> = offered.map(|id| it(id)).collect();
        if !items.is_empty() {
            edit.push(MenuEntry::Separator);
            edit.extend(items);
        }
    }
    let view = vec![
        it(PALETTE),
        it(THEME),
        it(LANG),
        MenuEntry::Separator,
        it(crate::viewport::panel::FRAME),
        MenuEntry::Separator,
        it(ZOOM_IN),
        it(ZOOM_OUT),
        it(ZOOM_RESET),
        MenuEntry::Separator,
        it(PANEL_MAXIMISE),
        of.panels_menu(),
        of.layouts_menu(),
    ];
    let scales = TIME_SCALES
        .iter()
        .map(|&s| {
            let mut entry = item(shared, catalog, table, ctx, PLAY_SCALE, scale_arg(s));
            if let MenuEntry::Item(spec) = &mut entry {
                spec.id = format!("scale_{s}");
                spec.title_key = scale_label(s);
                spec.checked = Some(shared.play.scale() == s);
            }
            entry
        })
        .collect();
    let run = vec![
        it(PLAY),
        it(PLAY_HERE),
        it(PAUSE),
        it(STEP),
        it(STOP),
        it(PLAY_RESTART),
        MenuEntry::Separator,
        of.target_menu(),
        maximise_item(shared, it(PLAY_MAXIMISE)),
        checked(it(PLAY_PAUSE_ON_ERROR), shared.play.pause_on_error()),
        MenuEntry::Submenu {
            id: "scale".to_owned(),
            title_key: shared.text("cmd.studio.play.scale", &[]),
            entries: scales,
        },
    ];
    let title = |key: &str| shared.text(key, &[]);
    [
        ("file", title("menu.file"), file),
        ("edit", title("menu.edit"), edit),
        ("view", title("menu.view"), view),
        ("run", title("menu.run"), run),
    ]
}

/// The menu bar of `lists`.
#[must_use]
pub fn menus(lists: &[(&'static str, String, Vec<MenuEntry>)], m: &Metrics) -> Widget {
    let titled: Vec<(&str, &str, Vec<MenuEntry>)> = lists
        .iter()
        .map(|(name, title, entries)| (*name, title.as_str(), entries.clone()))
        .collect();
    let bar = menu_bar(MENUBAR, m, "menu.bar", &titled);
    // The bar sits in the title bar, which is laid over the top of the root and declared after
    // the body, so its menus, which overflow it, are hit before the panels under them.
    let mut style = LayoutStyle::row();
    style.shrink = 0.0;
    style.height = Len::Px(crate::look::BAR_BUTTON_H);
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
    }
    bar.with_layout(style)
}

/// The `scale` argument of `studio.play.scale` for `percent`.
fn scale_arg(percent: u16) -> Value {
    obj(&[("scale", text(&percent.to_string()))])
}

/// A time scale as the Run menu shows it: `0.25x`, `1x`, `4x` (a number, not a word).
#[must_use]
pub fn scale_label(percent: u16) -> String {
    let whole = percent / 100;
    let rest = percent % 100;
    if rest == 0 {
        format!("{whole}x")
    } else {
        let digits = format!("{rest:02}");
        format!("{whole}.{}x", digits.trim_end_matches('0'))
    }
}

/// A menu item with a check mark, checked while `on`.
fn checked(mut item: MenuEntry, on: bool) -> MenuEntry {
    if let MenuEntry::Item(spec) = &mut item {
        spec.checked = Some(on);
    }
    item
}

/// The Run menu's *Maximise on Play*, checked while it is on.
fn maximise_item(shared: &Shared, mut item: MenuEntry) -> MenuEntry {
    if let MenuEntry::Item(spec) = &mut item {
        spec.checked = Some(shared.play.maximise());
    }
    item
}

fn label(name: &str, t: &str) -> Widget {
    let mut s = LayoutStyle::for_kind(NodeKind::Label);
    s.shrink = 0.0;
    Widget::new(Decl::named(name, NodeKind::Label).text(t)).with_layout(s)
}

/// The mark between two numbers of one status item (`0.50 m · 15°`).
const SEPARATOR: char = '\u{b7}'; // fixed: the canvas status bar's middle dot

/// The right end of the status bar (studio-ux-v2 section 5.5): the active tool and its key, the
/// snap steps while snapping, the entity count of the open scene and the editor's frame rate.
fn status_end(shared: &Shared, mut bar: Widget) -> Widget {
    // Only for transparent fills, which are the same in every theme.
    let theme = Theme::dark();
    bar = bar.child(crate::look::spacer("fill", &theme));
    if let Some(p) = &shared.project {
        let shown = shared.view.gizmo().tool;
        let key = crate::viewport::panel::TOOLS
            .iter()
            .find(|(_, tool, _, _)| *tool == shown)
            .map_or("", |(_, _, key, _)| *key);
        let (_, name, _) = toolbar::tool_look(shown);
        let mut row = LayoutStyle::row();
        row.shrink = 0.0;
        if let Container::Stack(s) = &mut row.container {
            s.gap = Len::Px(6.0);
            s.align = Align::Center;
        }
        bar = bar.child(
            Widget::new(
                Decl::named("tool", NodeKind::Container).overrides(crate::look::no_fill(&theme)),
            )
            .with_layout(row)
            .child(label("name", &shared.text(name, &[])))
            .child(Widget::new(
                Decl::named("key", NodeKind::Label)
                    .component(Component::Keycap)
                    .text(key),
            )),
        );
        let snap = shared.view.snap();
        if snap.on {
            use crate::viewport::snap::StepKind;
            let steps = format!(
                "{} {SEPARATOR} {}",
                snap.label(StepKind::Move),
                snap.label(StepKind::Rotate)
            );
            bar = bar.child(label("snap", &shared.text("status.snap", &[("n", &steps)])));
        }
        if let Some(scene) = p.scene() {
            let n = scene.entities().len().to_string();
            bar = bar.child(label(
                "entities",
                &shared.text("status.entities", &[("count", &n)]),
            ));
        }
    }
    if let Some(rate) = shared.frame {
        let fps = shared.text("status.fps", &[("n", &rate.fps.to_string())]);
        let ms = shared.text("status.ms", &[("n", &format!("{:.1}", rate.ms))]);
        bar = bar.child(label("fps", &format!("{fps} {SEPARATOR} {ms}")));
    }
    bar
}

/// The status bar: project name, scene revision, the save marks (saving, unsaved, the time of
/// the last save), diagnostic count; at the right end the tool, snap, entity count and frame
/// rate ([`status_end`]). Only what exists is shown.
#[must_use]
pub fn status(shared: &Shared, save: &SaveView, theme: &Theme) -> Widget {
    let mut style = LayoutStyle::row();
    style.shrink = 0.0;
    style.height = Len::Px(STATUS_H);
    style.padding = Edges::xy(Len::Px(8.0), Len::Px(2.0));
    if let Container::Stack(s) = &mut style.container {
        s.gap = Len::Px(12.0);
        s.align = Align::Center;
    }
    let mut bar =
        Widget::new(Decl::named(STATUS, NodeKind::Container).component(Component::StatusBar))
            .with_layout(style);
    if let Some(p) = &shared.project {
        bar = bar.child(label("name", p.name()));
        if let Some(scene) = p.scene() {
            let rev = scene.revision().to_string();
            bar = bar.child(label(
                "revision",
                &shared.text("status.revision", &[("rev", &rev)]),
            ));
        }
        if save.saving {
            bar = bar.child(label("saving", &shared.text("status.saving", &[])));
        } else if save.dirty {
            bar = bar.child(label("unsaved", &shared.text("status.unsaved", &[])));
        } else if let Some(time) = &save.saved {
            bar = bar.child(label(
                "saved",
                &shared.text("status.saved", &[("time", time)]),
            ));
        }
        if shared.recovery.is_some() {
            bar = bar.child(label("recovery", &shared.text("status.recovery", &[])));
        }
        if shared.disk_changed.is_some() {
            bar = disk_bar(shared, bar);
        }
        if let Some(percent) = shared.play.copying() {
            bar = bar.child(copy_bar(percent, theme));
        }
    }
    let issues = shared.issues();
    if issues > 0 {
        let tip = format!("cmd.{PROBLEMS_SHOW}");
        let count = crate::look::bar_button(
            "diagnostics",
            None,
            &shared.count_text("status.diagnostics", issues),
            Access::new(Role::Button, &tip),
            Some((PROBLEMS_SHOW, obj(&[]))),
            theme,
            STATUS_H - 4.0,
        );
        bar = bar.child(atlas_ui::widgets::with_tooltip(count, &tip));
    }
    status_end(shared, bar)
}

/// The progress of the copy a starting run waits for: a bar and the percent.
fn copy_bar(percent: u8, theme: &Theme) -> Widget {
    let part = |name: &str, grow: u8, fill: Option<Rgba>| {
        let mut s = LayoutStyle::column();
        s.grow = f32::from(grow);
        s.basis = Len::Px(0.0);
        s.height = Len::Px(COPY_BAR_H);
        let over = atlas_ui::StyleOverrides {
            bg: fill,
            border: fill,
            ..atlas_ui::StyleOverrides::NONE
        };
        let decl = Decl::named(name, NodeKind::Panel).component(Component::ProgressBar);
        Widget::new(decl.overrides(over)).with_layout(s)
    };
    let row = |name: &str, gap: f32| {
        let mut s = LayoutStyle::row();
        s.shrink = 0.0;
        if let Container::Stack(stack) = &mut s.container {
            stack.gap = Len::Px(gap);
            stack.align = Align::Center;
        }
        let decl = Decl::named(name, NodeKind::Container).component(Component::Text);
        (decl.overrides(crate::look::no_fill(theme)), s)
    };
    let (decl, mut style) = row("track", 0.0);
    style.width = Len::Px(COPY_BAR_W);
    let accent = theme.color(ColorRole::Accent);
    let track = Widget::new(decl)
        .with_layout(style)
        .child(part("done", percent.min(100), Some(accent)))
        .child(part("left", 100 - percent.min(100), None));
    let (decl, style) = row("copy", 6.0);
    Widget::new(decl)
        .with_layout(style)
        .child(track)
        .child(label("percent", &format!("{percent}%")))
}

/// The changed-on-disk part of the status bar: the open scene changed on disk under unsaved
/// edits, and two buttons, Reload and Keep mine.
fn disk_bar(shared: &Shared, bar: Widget) -> Widget {
    let m = Metrics::default();
    let it = |name: &str, key: &str, style, command: &str| {
        button(
            name,
            &m,
            style,
            &shared.text(key, &[]),
            None,
            Some((command, obj(&[]))),
        )
    };
    bar.child(label("disk", &shared.text("status.disk_changed", &[])))
        .child(it(
            "disk_reload",
            "cmd.studio.disk.reload",
            ButtonStyle::Primary,
            crate::live::DISK_RELOAD,
        ))
        .child(it(
            "disk_keep",
            "cmd.studio.disk.keep",
            ButtonStyle::Secondary,
            crate::live::DISK_KEEP,
        ))
}

pub(crate) fn field_style(m: &Metrics) -> LayoutStyle {
    let mut s = LayoutStyle::row();
    s.shrink = 0.0;
    s.width = Len::Pct(1.0);
    s.height = Len::Px(m.control);
    s
}

/// The empty state: one path field, and `refused`, why the last project did not open.
#[must_use]
pub fn empty_state(shared: &Shared, refused: Option<&str>, theme: &Theme, m: &Metrics) -> Widget {
    let mut style = LayoutStyle::column();
    style.grow = 1.0;
    style.padding = Edges::all(Len::Px(24.0));
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
    }
    let mut f = text_field(
        PATH,
        m,
        "open.path",
        &shared.text("open.path", &[]),
        FieldKind::Text,
        false,
        false,
    );
    let mut fs = field_style(m);
    fs.width = Len::Px(OPEN_SIZE[0]);
    f = f.with_layout(fs);
    let body = Widget::new(Decl::named(BODY, NodeKind::Container).component(Component::EmptyState))
        .with_layout(style)
        .child(f);
    match refused {
        Some(reason) => body.child(reason_block(reason, OPEN_SIZE[0], theme)),
        None => body,
    }
}

/// The project-open popup: its field and `refused`, why the last project did not open.
#[must_use]
pub fn open_popup(shared: &Shared, refused: Option<&str>, theme: &Theme, m: &Metrics) -> Widget {
    let f = text_field(
        PATH,
        m,
        "open.path",
        &shared.text("open.path", &[]),
        FieldKind::Text,
        false,
        false,
    )
    .with_layout(field_style(m));
    let mut col = LayoutStyle::column();
    col.padding = Edges::all(Len::Px(OPEN_PAD));
    let choose = crate::start::view::choose(shared, "open", m);
    let mut extra = 0.0;
    if choose.is_some() {
        extra = m.control + OPEN_PAD;
        if let Container::Stack(s) = &mut col.container {
            s.gap = Len::Px(OPEN_PAD);
            s.align = Align::End;
        }
    }
    let mut content = Widget::new(Decl::named("box", NodeKind::Container))
        .with_layout(col)
        .child(f);
    let [w, mut h] = OPEN_SIZE;
    content = content.children(choose);
    if let Some(reason) = refused {
        let inner = w - 2.0 * OPEN_PAD;
        content = content.child(reason_block(reason, inner, theme));
        let lines = reason_lines(reason, inner).len();
        let room = LINE_H * f32::from(u8::try_from(lines).unwrap_or(u8::MAX));
        h = m.control + room + 2.0 * OPEN_PAD;
    }
    popup(OPEN_POPUP, content, [w, h + extra])
}

/// The command palette: the query field and the results, the highlighted one selected.
#[must_use]
pub fn palette(
    shared: &Shared,
    catalog: &Catalog,
    table: &BindingTable,
    ctx: &Context,
    results: &[String],
    highlighted: usize,
    m: &Metrics,
) -> Widget {
    let f = text_field(
        QUERY,
        m,
        "palette.query",
        &shared.text("palette.query", &[]),
        FieldKind::Text,
        false,
        false,
    )
    .with_layout(field_style(m));
    let mut list_style = LayoutStyle::column();
    list_style.grow = 1.0;
    list_style.min_height = Len::Px(0.0);
    let mut list = Widget::new(Decl::named(RESULTS, NodeKind::Container)).with_layout(list_style);
    let scene = shared.project.as_ref().and_then(|p| p.scene());
    for (i, id) in results.iter().enumerate() {
        let entity = id
            .strip_prefix(ENTITY_RESULT)
            .and_then(|id| scene?.entity(id));
        let title = match entity {
            Some(e) => e.name.clone().unwrap_or_else(|| e.id.clone()),
            None => catalog
                .info(id)
                .map_or_else(|| id.clone(), |info| shared.text(&info.title_key, &[])),
        };
        let (command, args) = result_call(id);
        let mut row = LayoutStyle::row();
        row.shrink = 0.0;
        row.height = Len::Px(m.row);
        row.padding = Edges::xy(Len::Px(6.0), Len::Px(0.0));
        if let Container::Stack(s) = &mut row.container {
            s.align = Align::Center;
            s.gap = Len::Px(8.0);
        }
        let mut grow = LayoutStyle::for_kind(NodeKind::Label);
        grow.grow = 1.0;
        let mut w = Widget::new(
            Decl::named(&format!("r{i}"), NodeKind::Panel).component(Component::MenuItem),
        )
        .with_layout(row)
        .with_command(&command, args)
        .with_props(NodeProps::new())
        .with_access(Access {
            selected: Some(i == highlighted),
            ..Access::new(Role::MenuItem, &title)
        })
        .child(
            Widget::new(
                Decl::named("title", NodeKind::Label)
                    .component(Component::Text)
                    .text(title.as_str()),
            )
            .with_layout(grow),
        );
        if entity.is_some() {
            w = w.child(label("kind", &shared.text("palette.entity", &[])));
        }
        if let Some(chord) = table.chord_for(id, ctx) {
            w = w.child(Widget::new(
                Decl::named("chord", NodeKind::Label)
                    .component(Component::Keycap)
                    .text(chord.to_string()),
            ));
        }
        list = list.child(w);
    }
    if results.is_empty() {
        list = list.child(label("none", &shared.text("palette.none", &[])));
    }
    let mut col = LayoutStyle::column();
    col.grow = 1.0;
    col.padding = Edges::all(Len::Px(4.0));
    if let Container::Stack(s) = &mut col.container {
        s.gap = Len::Px(4.0);
    }
    let content = Widget::new(Decl::named("box", NodeKind::Container))
        .with_layout(col)
        .child(f)
        .child(list);
    popup(PALETTE_POPUP, content, PALETTE_SIZE)
}

/// The root style: a column the size of the surface, its top left free for the title bar and,
/// when `toolbar` (a project is open), the toolbar row under it.
#[must_use]
pub fn root_style(toolbar: bool) -> LayoutStyle {
    let mut s = LayoutStyle::column();
    s.width = Len::Pct(1.0);
    s.height = Len::Pct(1.0);
    let mut top = crate::look::TITLE_BAR_H;
    if toolbar {
        top += crate::look::TOOLBAR_H;
    }
    s.padding = Edges {
        top: Len::Px(top),
        ..Edges::all(Len::Px(0.0))
    };
    s
}

/// The body's style around the dock: the panel gap around the cards (studio-ux-v2 section 6,
/// row 3).
#[must_use]
pub fn body_style() -> LayoutStyle {
    let mut s = LayoutStyle::column();
    s.grow = 1.0;
    s.basis = Len::Px(0.0);
    s.min_height = Len::Px(0.0);
    s.padding = Edges::all(Len::Px(crate::look::PANEL_GAP));
    s
}
