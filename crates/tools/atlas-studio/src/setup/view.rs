//! What the setup window and the uninstall window show: the engine's lockup, the body of the
//! screen and the row of its buttons (visual language, dialogs and brand).

use std::path::Path;

use atlas_install::Group;
use atlas_ui::input::HitMode;
use atlas_ui::layout::{Align, Container, Edges, Justify, LayoutStyle, Len};
use atlas_ui::widgets::{button, checkbox, progress, Access, ButtonStyle, Metrics, Role, Widget};
use atlas_ui::{Decl, NodeKind, NodeProps, StyleOverrides};
use atlas_ui_style::{ColorRole, Component, StudioIcon, Theme};

use super::{Row, Screen, SetupApp, Task};
use crate::look::{bar_fill, icon_in, no_fill, spacer};
use crate::strings::Lang;

/// The root.
pub const ROOT: &str = "setup";
/// The body of the screen.
pub const BODY: &str = "body";
/// The row of buttons.
pub const ACTIONS: &str = "actions";
/// The boxes of the uninstall window.
pub const ROWS: &str = "rows";
/// The box of a row.
pub const BOX: &str = "box";
/// The row of the setup window's box: whether Atlas opens the `.atl` files.
pub const ASSOCIATE: &str = "associate";
/// Starts the work (Install, Uninstall, Use, Retry).
pub const GO: &str = "go";
/// Back from the question to the start.
pub const BACK: &str = "back";
/// Closes the window (Close, Cancel).
pub const CLOSE: &str = "close";
/// Opens the Hub.
pub const OPEN: &str = "open";
/// Chooses another folder.
pub const CHANGE: &str = "change";
/// The other language.
pub const LANG: &str = "lang";

/// The texts of the two windows; both catalogues have all of them.
pub const KEYS: &[&str] = &[
    "lang",
    "setup.title",
    "setup.folder",
    "setup.change",
    "setup.install",
    "setup.working",
    "setup.done",
    "setup.failed",
    "setup.stopped",
    "setup.adopt",
    "setup.associate",
    "setup.use",
    "setup.retry",
    "setup.open_hub",
    "setup.close",
    "setup.cancel",
    "uninstall.title",
    "uninstall.release",
    "uninstall.hub",
    "uninstall.caches",
    "uninstall.keep_settings",
    "uninstall.go",
    "uninstall.working",
    "uninstall.done",
    "uninstall.failed",
    "uninstall.left",
]; // fixed: the texts of the two windows

const WIDTH: u16 = 480; // fixed: studio-visual-language section 12 (dialogs), the small width
const HEIGHT: u16 = 320; // fixed: the lockup, the buttons and a coded reason of six lines between them
const PAD: u16 = 24; // fixed: studio-visual-language, the dialog's padding (`xl`)
const GAP: u16 = 16; // fixed: studio-visual-language, the space between blocks (`lg`)
const NEAR: f32 = 8.0; // fixed: studio-visual-language, the space inside a block (`sm`)
const MARK: u16 = 48; // fixed: studio-visual-language, the installer's mark
const WORDMARK_PX: u8 = 30; // fixed: studio-visual-language, the wordmark is 0.62 of the mark
const WORDMARK_GAP: f32 = 17.0; // fixed: studio-visual-language, 0.36 of the mark
const TITLE_PX: u8 = 16; // fixed: studio-visual-language section 12 (dialogs), the title
const ROW_H: u16 = 28; // fixed: studio-visual-language, a row of a list and a button
const CHECK: f32 = 16.0; // fixed: the Studio's check box
const CHECK_MARK: f32 = 12.0; // fixed: the Studio's mark in a check box
const MOST_ROWS: usize = 12; // fixed: boxes the window is tall enough for on a 768 px high screen; more scroll
const PATH_CHARS: usize = 44; // fixed: what the folder's field holds at the body size
const LINES: usize = 3; // fixed: the paths shown of a list, so they stay in the body

/// The drawable size of the window of `task` at scale 1.
#[must_use]
pub fn window_size(task: Option<&Task>) -> (u32, u32) {
    let rows = match task {
        Some(Task::Uninstall { rows, .. }) => rows.len().min(MOST_ROWS),
        _ => 0,
    };
    // The padding, the lockup, the buttons and the gaps between: all that is not the body.
    let around = 2 * PAD + MARK + ROW_H + 2 * GAP;
    let boxes = u16::try_from(rows).unwrap_or(0) * ROW_H;
    (u32::from(WIDTH), u32::from(HEIGHT.max(around + boxes)))
}

/// The name of the row of box `i`.
#[must_use]
pub fn row_name(i: usize) -> String {
    format!("row{i}")
}

fn stack(mut style: LayoutStyle, gap: f32, align: Align) -> LayoutStyle {
    style.shrink = 0.0;
    if let Container::Stack(s) = &mut style.container {
        s.gap = Len::Px(gap);
        s.align = align;
    }
    style
}

fn group(name: &str, style: LayoutStyle, theme: &Theme) -> Widget {
    Widget::new(Decl::named(name, NodeKind::Container).overrides(no_fill(theme)))
        .with_layout(style)
        .with_props(NodeProps::new().hit(HitMode::Children))
}

/// A line of text in `color`, at `size` pixels when given.
fn line(name: &str, text: &str, color: ColorRole, size: Option<u8>, theme: &Theme) -> Widget {
    let mut style = LayoutStyle::for_kind(NodeKind::Label);
    style.shrink = 0.0;
    Widget::new(
        Decl::named(name, NodeKind::Label)
            .component(Component::Text)
            .text(text)
            .overrides(StyleOverrides {
                fg: Some(theme.color(color)),
                font_size: size,
                ..no_fill(theme)
            }),
    )
    .with_layout(style)
    .with_props(NodeProps::new().hit(HitMode::Pass))
}

/// The title of a screen: what happens or happened.
fn title(text: &str, theme: &Theme) -> Widget {
    line("title", text, ColorRole::Text, Some(TITLE_PX), theme)
}

/// `bytes` for a person: `48 KB`, `142 MB`, `2.4 GB` (decimal units, rounded up, one decimal
/// under ten).
#[must_use]
pub fn size_text(bytes: u64, lang: Lang) -> String {
    let (unit, name) = match bytes {
        0..1_000_000 => (1_000, "KB"),
        1_000_000..1_000_000_000 => (1_000_000, "MB"),
        _ => (1_000_000_000, "GB"),
    };
    let tenths = (bytes / unit) * 10 + (bytes % unit * 10).div_ceil(unit);
    if tenths >= 100 || unit == 1_000 {
        return format!("{} {name}", tenths.div_ceil(10));
    }
    let point = match lang {
        Lang::En => '.',
        Lang::Es => ',',
    };
    format!("{}{point}{} {name}", tenths / 10, tenths % 10)
}

/// `path` with its start cut when it is longer than the field: its end says where it is.
fn shown_path(path: &Path) -> String {
    let text = path.display().to_string();
    let length = text.chars().count();
    if length <= PATH_CHARS {
        return text;
    }
    let end: String = text.chars().skip(length - PATH_CHARS + 1).collect();
    format!("\u{2026}{end}")
}

/// The first lines of `list`, then how many more there are.
fn first_lines(list: &[String]) -> Vec<String> {
    let mut lines: Vec<String> = list.iter().take(LINES).cloned().collect();
    if list.len() > LINES {
        lines.push(format!("+{}", list.len() - LINES));
    }
    lines
}

/// Why an uninstall is not finished: the first files it could not remove.
#[must_use]
pub fn locked(files: &[String]) -> String {
    first_lines(files).join(" ")
}

fn lockup(app: &SetupApp, theme: &Theme) -> Widget {
    let row = stack(LayoutStyle::row(), WORDMARK_GAP, Align::Center);
    let accent = theme.color(ColorRole::Accent);
    let name = atlas_cli::engine_identity::COMPANY;
    let head = group("head", row, theme)
        .child(icon_in("mark", StudioIcon::Logo, f32::from(MARK), accent))
        .child(line(
            "name",
            name,
            ColorRole::Text,
            Some(WORDMARK_PX),
            theme,
        ))
        .child(spacer("space", theme));
    match app.task() {
        Some(Task::Install { version, .. }) => {
            head.child(line("version", version, ColorRole::TextMuted, None, theme))
        }
        _ => head,
    }
}

/// The install folder and the button that changes it.
fn folder(app: &SetupApp, root: &Path, theme: &Theme) -> Widget {
    let mut field = stack(LayoutStyle::row(), 0.0, Align::Center);
    field.grow = 1.0;
    field.shrink = 1.0;
    field.basis = Len::Px(0.0);
    field.min_width = Len::Px(0.0);
    field.height = Len::Px(f32::from(ROW_H));
    field.padding = Edges::xy(Len::Px(NEAR), Len::Px(0.0));
    let path = line("path", &shown_path(root), ColorRole::Text, None, theme);
    let field = Widget::new(Decl::named("field", NodeKind::Panel).component(Component::TextField))
        .with_layout(field)
        .with_props(NodeProps::new().hit(HitMode::Pass))
        .child(path);
    let row = stack(LayoutStyle::row(), NEAR, Align::Center);
    let row = group("place", row, theme).child(field).child(command(
        app,
        CHANGE,
        ButtonStyle::Secondary,
        "setup.change",
    ));
    let label = app.text("setup.folder", &[]);
    let column = stack(LayoutStyle::column(), NEAR, Align::Stretch);
    group("folder", column, theme)
        .child(line("label", &label, ColorRole::TextMuted, None, theme))
        .child(row)
}

/// A button that runs `id`.
fn command(app: &SetupApp, id: &str, style: ButtonStyle, key: &str) -> Widget {
    let m = Metrics::default();
    button(id, &m, style, &app.text(key, &[]), None, None).with_props(NodeProps::new().command(id))
}

/// The square of a box, in the colours of a ticked or a clear one.
fn square(on: bool, theme: &Theme) -> Widget {
    let mut style = stack(LayoutStyle::row(), 0.0, Align::Center);
    style.width = Len::Px(CHECK);
    style.height = Len::Px(CHECK);
    if let Container::Stack(s) = &mut style.container {
        s.justify = Justify::Center;
    }
    let fill = on.then(|| theme.color(ColorRole::Accent));
    let square = Widget::new(
        Decl::named("square", NodeKind::Panel)
            .component(Component::Checkbox)
            .overrides(StyleOverrides {
                bg: fill,
                border: fill,
                ..StyleOverrides::NONE
            }),
    )
    .with_layout(style)
    .with_props(NodeProps::new().hit(HitMode::Pass));
    if !on {
        return square;
    }
    let ink = theme.color(ColorRole::TextOnAccent);
    square.child(icon_in("mark", StudioIcon::Check, CHECK_MARK, ink))
}

/// One box: ticked, its group goes.
fn row(app: &SetupApp, i: usize, row: &Row, theme: &Theme) -> Widget {
    let name = match &row.group {
        Group::Release(version) => app.text("uninstall.release", &[("version", version)]),
        Group::Hub => app.text("uninstall.hub", &[]),
        Group::Caches => app.text("uninstall.caches", &[]),
        Group::Settings => app.text("uninstall.keep_settings", &[]),
    };
    let size = row
        .bytes
        .map_or_else(|| "?".to_owned(), |bytes| size_text(bytes, app.lang()));
    let tick = tick(&name, row.remove, theme)
        .child(spacer("space", theme))
        .child(line("size", &size, ColorRole::TextMuted, None, theme));
    let column = stack(LayoutStyle::column(), 0.0, Align::Stretch);
    group(&row_name(i), column, theme).child(tick)
}

/// A box with its `name`. The whole row ticks it.
fn tick(name: &str, on: bool, theme: &Theme) -> Widget {
    let mut tick = checkbox(BOX, &Metrics::default(), name, on);
    tick.decl.children.clear();
    tick.decl.component = Some(Component::ButtonGhost);
    if on {
        // The tick says it; the fill of a selected row would say it twice.
        tick.decl.overrides = Some(no_fill(theme));
    }
    let mut style = stack(LayoutStyle::row(), NEAR, Align::Center);
    style.height = Len::Px(f32::from(ROW_H));
    style.padding = Edges::xy(Len::Px(NEAR), Len::Px(0.0));
    tick.with_layout(style).child(square(on, theme)).child(line(
        "name",
        name,
        ColorRole::Text,
        None,
        theme,
    ))
}

fn body(app: &SetupApp, theme: &Theme) -> Widget {
    let mut style = stack(LayoutStyle::column(), NEAR, Align::Stretch);
    style.grow = 1.0;
    style.shrink = 1.0;
    style.basis = Len::Px(0.0);
    style.min_height = Len::Px(0.0);
    let body = Widget::new(Decl::named(BODY, NodeKind::Scroll).overrides(no_fill(theme)))
        .with_layout(style)
        .with_props(NodeProps::new().scrollable(true).clip(true));
    let text = |setup, uninstall| {
        let key = if app.is_uninstall() { uninstall } else { setup };
        app.text(key, &[])
    };
    match app.screen() {
        Screen::Ready => match app.task() {
            Some(Task::Install { request, .. }) => {
                let body = body.child(folder(app, &request.places.root, theme));
                let Some(on) = app.associate() else {
                    return body;
                };
                let name = app.text("setup.associate", &[]);
                let column = stack(LayoutStyle::column(), 0.0, Align::Stretch);
                body.child(group(ASSOCIATE, column, theme).child(tick(&name, on, theme)))
            }
            Some(Task::Uninstall { rows, .. }) => {
                let column = stack(LayoutStyle::column(), 0.0, Align::Stretch);
                let rows = rows.iter().enumerate();
                let rows = rows.map(|(i, r)| row(app, i, r, theme));
                body.child(group(ROWS, column, theme).children(rows))
            }
            None => body,
        },
        Screen::Adopt(folders) => {
            let folders = folders.join(", ");
            let text = app.text("setup.adopt", &[("folders", &folders)]);
            body.child(title(&text, theme))
        }
        Screen::Working(at) => {
            let name = text("setup.working", "uninstall.working");
            let part = at.done as f64 / at.total.max(1) as f64;
            let bar = progress("bar", &Metrics::default(), &name, part);
            body.child(title(&name, theme)).child(bar)
        }
        Screen::Done => {
            let left = first_lines(app.left());
            let left = left.iter().enumerate().map(|(i, path)| {
                let text = app.text("uninstall.left", &[("path", path)]);
                line(&format!("l{i}"), &text, ColorRole::TextMuted, None, theme)
            });
            let name = text("setup.done", "uninstall.done");
            body.child(title(&name, theme)).children(left)
        }
        Screen::Failed(reason) => {
            let name = text("setup.failed", "uninstall.failed");
            let width = f32::from(WIDTH - 2 * PAD);
            body.child(title(&name, theme))
                .child(crate::shell::leaving::reason_block(reason, width, theme))
        }
    }
}

/// The buttons, the main one last.
fn actions(app: &SetupApp, theme: &Theme) -> Widget {
    use ButtonStyle::{Danger, Ghost, Primary, Secondary};
    let row = stack(LayoutStyle::row(), NEAR, Align::Center);
    let row = group(ACTIONS, row, theme)
        .child(command(app, LANG, Ghost, "lang"))
        .child(spacer("space", theme));
    let close = |style, key| command(app, CLOSE, style, key);
    match app.screen() {
        Screen::Ready if app.is_uninstall() => {
            let mut go = command(app, GO, Danger, "uninstall.go");
            if !app.task().is_some_and(Task::ready) {
                let mut access = Access::new(Role::Button, &app.text("uninstall.go", &[]));
                access.disabled = true;
                go = go.with_access(access);
            }
            row.child(close(Secondary, "setup.cancel")).child(go)
        }
        Screen::Ready => row.child(close(Secondary, "setup.cancel")).child(command(
            app,
            GO,
            Primary,
            "setup.install",
        )),
        Screen::Adopt(_) => row
            .child(command(app, BACK, Secondary, "setup.cancel"))
            .child(command(app, GO, Primary, "setup.use")),
        Screen::Working(_) => row,
        Screen::Done if app.is_uninstall() => row.child(close(Primary, "setup.close")),
        Screen::Done => row.child(close(Secondary, "setup.close")).child(command(
            app,
            OPEN,
            Primary,
            "setup.open_hub",
        )),
        Screen::Failed(_) if app.task().is_some() => row
            .child(close(Secondary, "setup.close"))
            .child(command(app, GO, Primary, "setup.retry")),
        Screen::Failed(_) => row.child(close(Primary, "setup.close")),
    }
}

/// The whole window.
pub(super) fn window(app: &SetupApp, theme: &Theme) -> Widget {
    let mut style = stack(LayoutStyle::column(), f32::from(GAP), Align::Stretch);
    style.width = Len::Pct(1.0);
    style.height = Len::Pct(1.0);
    style.padding = Edges::all(Len::Px(f32::from(PAD)));
    Widget::new(Decl::named(ROOT, NodeKind::Panel).overrides(bar_fill(theme)))
        .with_layout(style)
        .child(lockup(app, theme))
        .child(body(app, theme))
        .child(actions(app, theme))
}
