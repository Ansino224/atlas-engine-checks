//! The start screen's widgets: one column centred in the window (`studio-visual-language.md`
//! section 12.5) with only what acts or names a project (the interface rule): the actions row,
//! the template list, the New project form when a template is chosen, and the recent list.
//! Each control runs a Studio command, so the palette and a test press the same thing.

use std::path::Path;

use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len};
use atlas_ui::widgets::{
    button, text_field, toggle_button, ButtonStyle, FieldKind, Metrics, Widget,
};
use atlas_ui::{Decl, NodeKind};
use atlas_ui_style::{Component, Theme};

use super::Start;
use crate::chrome::{civil_time, BODY};
use crate::commands::{
    FOLDER_CHOOSE, OPEN as OPEN_CMD, PROJECT_CREATE, PROJECT_NEW, RECENT_LOCATE, RECENT_OPEN,
    RECENT_PIN, RECENT_REMOVE, SHOW_IN_FOLDER, START_SCENE,
};
use crate::panel::Shared;
use crate::project::{obj, text};
use crate::shell::dialogs::FOR_NEW;
use crate::shell::leaving::reason_block;

/// The row of actions (New project, Open, open without the last scene).
pub const ACTIONS: &str = "actions"; // fixed: a node name
/// The New project button.
pub const NEW: &str = "new"; // fixed: a node name
/// The Open button.
pub const OPEN: &str = "open"; // fixed: a node name
/// The open-without-the-last-scene check box.
pub const NO_SCENE: &str = "no_scene"; // fixed: a node name
/// The list of project templates (each opens the New project form with it chosen).
pub const TEMPLATES: &str = "templates"; // fixed: a node name
/// The New project form (template choices, folder field, Create).
pub const FORM: &str = "form"; // fixed: a node name
/// The folder field of the New project form.
pub const NEW_PATH: &str = "new_path"; // fixed: a node name
/// The Create button.
pub const CREATE: &str = "create"; // fixed: a node name
/// The Choose button, beside a field for a folder.
pub const CHOOSE: &str = "choose"; // fixed: a node name
/// The list of recent projects.
pub const LIST: &str = "recent"; // fixed: a node name
/// The thumbnail of a recent project.
pub const THUMB: &str = "thumb"; // fixed: a node name
/// The name of a recent project (it opens the project).
pub const NAME: &str = "name"; // fixed: a node name
/// The pin button of a recent project.
pub const PIN: &str = "pin"; // fixed: a node name
/// The remove button of a recent project.
pub const REMOVE: &str = "remove"; // fixed: a node name
/// The locate button of a recent project whose folder is gone.
pub const LOCATE: &str = "locate"; // fixed: a node name

/// The Show folder button of a recent project.
pub const SHOW: &str = "show"; // fixed: a node name

/// The width of the start screen's column in logical pixels.
pub const WIDTH: f32 = 760.0; // fixed: studio-visual-language section 12.5, the hub's list width
/// The space around the column (`3xl`), which is centred in the window.
const PAD: f32 = 48.0; // fixed: studio-visual-language section 12.5 (start screen)
/// The height of a recent row: the thumbnail and 4 px above and below.
pub const ROW_H: f32 = 44.0; // fixed: studio-visual-language section 12.5 (start screen row)
/// The width of a row's trailing action (Pin, Locate, Remove) in logical pixels.
pub const ACTION_W: f32 = 72.0; // fixed: the longest action word of en and es at body size
/// The width of a row's Show folder in logical pixels.
pub const SHOW_W: f32 = 104.0; // fixed: its words of en and es at body size
/// The size of a row's thumbnail in logical pixels (16:9).
pub const THUMB_PX: [f32; 2] = [64.0, 36.0]; // fixed: studio-visual-language section 12.5

fn row_style(height: f32, gap: f32) -> LayoutStyle {
    let mut s = LayoutStyle::row();
    s.shrink = 0.0;
    s.width = Len::Px(WIDTH);
    s.height = Len::Px(height);
    if let Container::Stack(st) = &mut s.container {
        st.gap = Len::Px(gap);
        st.align = Align::Center;
    }
    s
}

fn label(name: &str, t: &str, component: Component, grow: f32) -> Widget {
    let mut s = LayoutStyle::for_kind(NodeKind::Label);
    s.shrink = if grow > 0.0 { 1.0 } else { 0.0 };
    s.grow = grow;
    s.min_width = Len::Px(0.0);
    Widget::new(
        Decl::named(name, NodeKind::Label)
            .component(component)
            .text(t),
    )
    .with_layout(s)
}

fn path_arg(path: &str) -> atlas_reflect::Value {
    obj(&[("path", text(path))])
}

/// The title of template `id`: its string when the catalogue has one, else the id itself, so a
/// template added to the list shows without a code change.
fn template_title(shared: &Shared, id: &str) -> String {
    let key = format!("template.{id}");
    if shared.has_text(&key) {
        shared.text(&key, &[])
    } else {
        id.to_owned()
    }
}

fn actions(shared: &Shared, start: &Start, m: &Metrics) -> Widget {
    let new = button(
        NEW,
        m,
        ButtonStyle::Primary,
        &shared.text("start.new", &[]),
        None,
        Some((PROJECT_NEW, obj(&[]))),
    );
    let open = button(
        OPEN,
        m,
        ButtonStyle::Secondary,
        &shared.text("cmd.studio.open", &[]),
        None,
        Some((OPEN_CMD, obj(&[]))),
    );
    let no_scene = toggle(
        NO_SCENE,
        &shared.text("start.no_scene", &[]),
        start.without_scene,
        m,
    )
    .with_command(START_SCENE, obj(&[]));
    Widget::new(Decl::named(ACTIONS, NodeKind::Container).component(Component::EmptyState))
        .with_layout(row_style(m.control, 8.0))
        .child(new)
        .child(open)
        .child(no_scene)
}

/// A button that stays pressed while its option is on, as wide as its text.
fn toggle(name: &str, label: &str, on: bool, m: &Metrics) -> Widget {
    let mut ts = LayoutStyle::row();
    ts.shrink = 0.0;
    ts.measured = true;
    ts.min_height = Len::Px(m.control);
    ts.min_width = Len::Px(m.control);
    toggle_button(name, m, label, on).with_layout(ts)
}

/// The templates of a new project, always listed: each opens the New project form with it
/// chosen, and the chosen one stays pressed while the form is open.
fn templates(shared: &Shared, start: &Start, m: &Metrics) -> Widget {
    let mut row =
        Widget::new(Decl::named(TEMPLATES, NodeKind::Container).component(Component::EmptyState))
            .with_layout(row_style(m.control, 8.0));
    for (i, id) in atlas_cli::TEMPLATES.iter().enumerate() {
        let chosen = start.form && i == start.template;
        row = row.child(
            toggle(&format!("t_{id}"), &template_title(shared, id), chosen, m)
                .with_command(PROJECT_NEW, obj(&[("template", text(id))])),
        );
    }
    row
}

/// The Choose button of the field for a folder (`new`, the New project form's; else the open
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

fn form(shared: &Shared, m: &Metrics) -> Widget {
    let row = Widget::new(Decl::named(FORM, NodeKind::Container).component(Component::EmptyState))
        .with_layout(row_style(m.control, 8.0));
    let mut fs = LayoutStyle::row();
    fs.grow = 1.0;
    fs.min_width = Len::Px(0.0);
    fs.height = Len::Px(m.control);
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
    row.child(field)
        .children(choose(shared, FOR_NEW, m))
        .child(button(
            CREATE,
            m,
            ButtonStyle::Primary,
            &shared.text("start.create", &[]),
            None,
            Some((PROJECT_CREATE, obj(&[]))),
        ))
}

fn recent_row(
    shared: &Shared,
    start: &Start,
    i: usize,
    thumb: Option<u32>,
    m: &Metrics,
) -> Option<Widget> {
    let e = start.recent.entries().get(i)?;
    let present = (start.exists)(Path::new(&e.path));
    let mut style = row_style(ROW_H, 12.0);
    style.padding = Edges::xy(Len::Px(12.0), Len::Px(4.0));
    let mut row =
        Widget::new(Decl::named(&format!("r{i}"), NodeKind::Panel).component(Component::ListRow))
            .with_layout(style);
    let mut ts = LayoutStyle::for_kind(NodeKind::Image);
    ts.shrink = 0.0;
    ts.width = Len::Px(THUMB_PX[0]);
    ts.height = Len::Px(THUMB_PX[1]);
    // The slot keeps the names aligned; it draws only when the project has a picture.
    let kind = if thumb.is_some() {
        NodeKind::Image
    } else {
        NodeKind::Container
    };
    row = row.child(Widget::new(Decl::named(THUMB, kind)).with_layout(ts));
    // The trailing actions have one width, so the times line up whatever the words.
    let mut bs = LayoutStyle::row();
    bs.shrink = 0.0;
    bs.width = Len::Px(ACTION_W);
    bs.height = Len::Px(m.control);
    if let Container::Stack(st) = &mut bs.container {
        st.align = Align::Center;
        st.justify = atlas_ui::layout::Justify::Center;
    }
    let it = |name: &str, key: &str, command: &str| {
        button(
            name,
            m,
            ButtonStyle::Ghost,
            &shared.text(key, &[]),
            None,
            Some((command, path_arg(&e.path))),
        )
        .with_layout(bs.clone())
    };
    let name = button(
        NAME,
        m,
        ButtonStyle::Ghost,
        &e.name,
        None,
        Some((RECENT_OPEN, path_arg(&e.path))),
    );
    row = row
        .child(name)
        .child(label("path", &e.path, Component::SectionLabel, 1.0))
        .child(label(
            "time",
            &civil_time(e.opened),
            Component::SectionLabel,
            0.0,
        ));
    row = if present {
        let key = if e.pinned { "start.unpin" } else { "start.pin" };
        if shared.dialogs {
            let mut wide = bs.clone();
            wide.width = Len::Px(SHOW_W);
            let show = it(SHOW, "start.show", SHOW_IN_FOLDER);

            row = row.child(show.with_layout(wide));
        }
        row.child(it(PIN, key, RECENT_PIN))
    } else {
        row.child(it(LOCATE, "start.locate", RECENT_LOCATE))
    };
    Some(row.child(it(REMOVE, "start.remove", RECENT_REMOVE)))
}

/// The start screen in the body: `thumbs` gives the image handle of each recent row that has a
/// picture, `refused` the reason of the last project that did not open, with the theme it shows in.
#[must_use]
pub fn start_screen(
    shared: &Shared,
    start: &Start,
    thumbs: &[Option<u32>],
    refused: Option<(&str, &Theme)>,
    m: &Metrics,
) -> Widget {
    let mut style = LayoutStyle::column();
    style.grow = 1.0;
    style.padding = Edges::all(Len::Px(PAD));
    if let Container::Stack(s) = &mut style.container {
        s.gap = Len::Px(12.0);
        s.align = Align::Center;
    }
    let mut body =
        Widget::new(Decl::named(BODY, NodeKind::Container).component(Component::EmptyState))
            .with_layout(style)
            .child(actions(shared, start, m))
            .child(templates(shared, start, m));
    if start.form {
        body = body.child(form(shared, m));
    }
    if let Some((reason, theme)) = refused {
        body = body.child(reason_block(reason, WIDTH, theme));
    }
    let mut ls = LayoutStyle::column();
    ls.shrink = 0.0;
    ls.width = Len::Px(WIDTH);
    ls.min_height = Len::Px(0.0);
    let mut list = Widget::new(Decl::named(LIST, NodeKind::Container)).with_layout(ls);
    for i in 0..start.recent.entries().len() {
        let thumb = thumbs.get(i).copied().flatten();
        if let Some(row) = recent_row(shared, start, i, thumb, m) {
            list = list.child(row);
        }
    }
    body.child(list)
}
