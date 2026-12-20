//! What is drawn around the scene: the horizon, the drop line of an entity above the ground, the
//! grid of the ground pass and the marks of the outline pass (the selection and the hover,
//! studio-ux-v2 5.1), as data with no GPU that the 3D pass feeds to the renderer; and the view
//! overlays of the approved canvas (studio-ux-v2 CG-4): the bar at the top left (projection,
//! shading, grid) and the axis gizmo at the top right, marks of the view node with the commands
//! they run.

use atlas_command::CommandSpec;
use atlas_math::Vec3;
use atlas_reflect::Value;
use atlas_render::Grid;
use atlas_ui::input::HitMode;
use atlas_ui::layout::{Align, Container, Edges, Justify, LayoutStyle, Len, Position};
use atlas_ui::widgets::{
    button, menu, with_tooltip, Access, ButtonStyle, MenuEntry, MenuItemSpec, Metrics, Role, Widget,
};
use atlas_ui::{
    Decl, LocalKey, NodeKind, NodeProps, StyleContext, StyleOverrides, UiTree, WidgetKey,
};
use atlas_ui_style::{resolve, ColorRole, Component, Rgba, State, StudioIcon, Theme};

use super::camera::{Projection, ShadingMode, ViewportCamera};
use super::gizmo::Axis;
use super::labels::MARK;
use super::state::ViewState;
use crate::commands::spec;
use crate::look::bar_button;
use crate::panel::{arg_text, Shared};

/// The viewport token `viewport.selection` (`#ff9a3c`, studio-visual-language 5.5), linear.
pub const SELECTION: [f32; 3] = [1.0, 0.323, 0.045]; // fixed: the token, sRGB to linear
/// The viewport token `viewport.hover` (`#ffd84a`), linear.
pub const HOVER: [f32; 3] = [1.0, 0.787, 0.068]; // fixed: the token, sRGB to linear
/// The colour of the drop line and its ring (linear RGBA): the selection's.
pub const OUTLINE: [f32; 4] = [SELECTION[0], SELECTION[1], SELECTION[2], 1.0]; // fixed: the selection token

/// How an entity is outlined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// The selected entity the inspector shows: the full accent.
    Primary,
    /// Another selected entity: a thinner outline.
    Secondary,
    /// The entity under the pointer, in the hierarchy or the view.
    Hover,
}

impl Mark {
    /// The linear colour of the outline.
    #[must_use]
    pub fn color(self) -> [f32; 3] {
        match self {
            Self::Primary | Self::Secondary => SELECTION,
            Self::Hover => HOVER,
        }
    }

    /// The width of the outline in pixels of the picture.
    #[must_use]
    pub fn width(self) -> f32 {
        match self {
            Self::Primary => 3.0,
            Self::Secondary => 1.5,
            Self::Hover => 2.0,
        }
    }
}

/// One outlined entity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marked {
    /// The entity id.
    pub entity: String,
    /// How it is outlined.
    pub mark: Mark,
}

/// The outlines of the view in drawing order, the most important last (it is drawn over the
/// others where they meet): the hovered entity when it is not selected, the other selected
/// entities, then the primary one. A folder has none.
#[must_use]
pub fn marks(view: &ViewState) -> Vec<Marked> {
    let mark = |entity: &str, mark| Marked {
        entity: entity.to_owned(),
        mark,
    };
    let primary = view.primary();
    let mut out = Vec::new();
    if let Some(h) = view
        .hovered()
        .filter(|h| !view.selected().iter().any(|s| s == h))
    {
        out.push(mark(h, Mark::Hover));
    }
    for id in view
        .selected()
        .iter()
        .filter(|s| Some(s.as_str()) != primary)
    {
        out.push(mark(id, Mark::Secondary));
    }
    if let Some(p) = primary {
        out.push(mark(p, Mark::Primary));
    }
    out.retain(|m| !view.draw.groups().is_folder(&m.entity));
    out
}

/// Linear colour of the horizon line.
const HORIZON: [f32; 4] = [0.1, 0.14, 0.2, 1.0]; // fixed: the one cool tone of the view
/// The part of the far plane the horizon line sits at.
const HORIZON_REACH: f64 = 0.5; // fixed: inside the far plane, beyond the grid
/// The radius of the ring on the ground under an entity above it, metres.
const RING_RADIUS: f64 = 0.25; // fixed: a quarter of a metre, a footprint
/// Straight pieces of that ring.
const RING_PIECES: usize = 32; // fixed: round at editor sizes
/// Dashes on a drop line at most.
const MAX_DASHES: f64 = 60.0; // fixed: a dashed line, however high the entity is
/// The shortest dash of a drop line, metres.
const MIN_DASH: f64 = 0.1; // fixed: still dashes for a low entity
/// Heights under which an entity counts as on the ground, metres.
const ON_GROUND: f64 = 0.005; // fixed: a few millimetres

/// What a line is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// The horizon at the height of the eye.
    Horizon,
    /// The dashed vertical and the ring that show where an entity above the ground stands.
    Drop,
    /// The shape of a selected light or camera.
    Shape,
    /// The box of the entered group.
    Entered,
}

/// One line in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayLine {
    /// What it is for.
    pub kind: LineKind,
    /// One end.
    pub from: Vec3,
    /// The other end.
    pub to: Vec3,
    /// Linear RGBA colour.
    pub color: [f32; 4],
}

/// The horizon for this camera where no sky shows one: an unlit perspective view (a lit view draws
/// the sky, and a parallel one looks in one direction only).
#[must_use]
pub fn ground_lines(camera: &ViewportCamera) -> Vec<OverlayLine> {
    let mut out = Vec::new();
    if camera.is_parallel() || camera.shading == ShadingMode::Lit {
        return out;
    }
    let eye = camera.eye();
    let (right, _, forward) = camera.axes();
    let ahead = Vec3::new(forward.x, 0.0, forward.z);
    let length = ahead.length();
    if length > 1.0e-6 {
        let far = camera.clip().1 * HORIZON_REACH;
        let middle = eye + ahead * (far / length);
        out.push(OverlayLine {
            kind: LineKind::Horizon,
            from: Vec3::new(middle.x - right.x * far, eye.y, middle.z - right.z * far),
            to: Vec3::new(middle.x + right.x * far, eye.y, middle.z + right.z * far),
            color: HORIZON,
        });
    }
    out
}

/// How far round the focus the grid is whole, as a share of the view distance.
const GRID_FOCUS: f64 = 0.4; // fixed: what is worked on, not the whole view

/// The grid of the ground pass for this camera: its levels follow what the view shows, it fades
/// out past the target, its axes are the viewport's red and blue, and it is strongest round the
/// `pivot` of the selection, or round what the camera looks at.
#[must_use]
pub fn grid_for(camera: &ViewportCamera, pivot: Option<Vec3>) -> Grid {
    let distance = camera.view_distance();
    Grid {
        focus: Some((pivot.unwrap_or(camera.target), distance * GRID_FOCUS)),
        ..Grid::new(distance)
    }
}

/// The dashed vertical from the pivot of the selection to the ground and a ring of 0.25 m on the
/// ground under it; nothing with no pivot or one on the ground.
#[must_use]
pub fn drop_lines(view: &ViewState) -> Vec<OverlayLine> {
    let Some(pivot) = view.gizmo().pivot.filter(|p| p.y.abs() > ON_GROUND) else {
        return Vec::new();
    };
    let line = |from: Vec3, to: Vec3| OverlayLine {
        kind: LineKind::Drop,
        from,
        to,
        color: OUTLINE,
    };
    let mut out = Vec::new();
    // An odd number of equal pieces, every other one drawn: dashes at both ends.
    let height = pivot.y.abs();
    let dash = MIN_DASH.max(height / MAX_DASHES);
    let pairs = (height / (2.0 * dash)).ceil().max(1.0) as usize;
    let pieces = 2 * pairs + 1;
    let length = height / pieces as f64;
    let direction = -pivot.y.signum();
    for i in (0..pieces).step_by(2) {
        let at = |k: usize| pivot.y + direction * length * k as f64;
        out.push(line(
            Vec3::new(pivot.x, at(i), pivot.z),
            Vec3::new(pivot.x, at(i + 1), pivot.z),
        ));
    }
    let point = |i: usize| {
        let (s, c) = (std::f64::consts::TAU * i as f64 / RING_PIECES as f64).sin_cos();
        Vec3::new(pivot.x + c * RING_RADIUS, 0.0, pivot.z + s * RING_RADIUS)
    };
    for i in 0..RING_PIECES {
        out.push(line(point(i), point(i + 1)));
    }
    out
}

/// The command that switches the projection: `{ mode }` is `perspective` or `orthographic`;
/// none switches to the other.
pub const VIEW_PROJECTION: &str = "viewport.view.projection"; // fixed: a command id
/// The command that switches the shading: `{ mode }` is `lit` or `unlit`; none switches.
pub const VIEW_SHADING: &str = "viewport.view.shading"; // fixed: a command id
/// The command that shows or hides the ground grid and the origin axes.
pub const VIEW_GRID: &str = "viewport.view.grid"; // fixed: a command id
/// The command that shows or hides the sky and the ground behind the scene.
pub const VIEW_SKY: &str = "viewport.view.sky"; // fixed: a command id
/// The command that looks down an axis: `{ axis }` is `x`, `y` or `z` (again: the other side).
pub const VIEW_ALIGN: &str = "viewport.view.align"; // fixed: a command id
/// The command that shows or hides the stats plate of the focused viewport (`F3`).
pub const VIEW_STATS: &str = "view.stats"; // fixed: the command id of profiling-and-debug-tools 4

/// The bar of view buttons at the top left of the picture (a mark of the view node).
pub const BAR: &str = "view_bar";
/// The projection button of the bar.
pub const PROJECTION: &str = "projection";
/// The shading button of the bar.
pub const SHADING: &str = "shading";
/// The grid button of the bar.
pub const GRID: &str = "grid";
/// The axis gizmo at the top right of the picture; its balls are `axis_x`, `axis_y`, `axis_z`.
pub const AXES: &str = "axes";
/// The stats plate at the top right of the picture, under the axis gizmo; its cells are `fps`,
/// `ms`, `draws`, `instances` and `triangles`.
pub const STATS: &str = "stats";

/// The side of the axis gizmo's round plate, logical pixels (the canvas's).
pub const AXES_SIZE: f32 = 76.0; // fixed: the canvas
/// The side of an axis ball, logical pixels.
pub const BALL_SIZE: f32 = 16.0; // fixed: the canvas's radius 8
/// From the plate's centre to a ball's centre for an axis across the view, logical pixels.
const BALL_REACH: f64 = 26.0; // fixed: the canvas, inside the plate
/// The gap between the picture's edge and the overlays, logical pixels.
const EDGE: f32 = 10.0; // fixed: the canvas
/// The height of a view button, logical pixels.
const BUTTON_H: f32 = 30.0; // fixed: the canvas's `.ov`
/// The gap between view buttons, logical pixels.
const BUTTON_GAP: f32 = 6.0; // fixed: the canvas
/// The side of a view button's icon, logical pixels.
const BUTTON_ICON: f32 = 16.0; // fixed: the canvas's small icons
/// The opacity of the plates over the picture (the canvas's `rgba(18, 20, 25, .78)`).
const PLATE_ALPHA: u8 = 0xc7; // fixed: 78 percent, the picture shows through
/// The axis colours of studio-visual-language 5.5 (`viewport.axis_x`, `axis_y`, `axis_z`).
const AXIS_COLOR: [atlas_ui_style::Rgba; 3] = [
    atlas_ui_style::Rgba::rgb(0xe5, 0x53, 0x4b),
    atlas_ui_style::Rgba::rgb(0x5c, 0xc4, 0x6b),
    atlas_ui_style::Rgba::rgb(0x4f, 0x8f, 0xe0),
]; // fixed: the axis tokens (L-studio-47 moves them into the theme)
/// The letter on a ball (the canvas's `#0f1115`).
const BALL_TEXT: atlas_ui_style::Rgba = atlas_ui_style::Rgba::rgb(0x0f, 0x11, 0x15); // fixed: the canvas

/// The three axis balls of the gizmo for this camera, back to front (the one nearest the eye is
/// drawn last, over the others): each axis with the top left of its ball in the plate, logical
/// pixels. A ball sits where its axis points on screen, as far from the centre as the axis lies
/// across the view.
#[must_use]
pub fn axis_balls(camera: &ViewportCamera) -> Vec<(Axis, [f32; 2])> {
    let (right, up, forward) = camera.axes();
    let middle = f64::from(AXES_SIZE - BALL_SIZE) / 2.0;
    let mut balls: Vec<(Axis, [f32; 2], f64)> = Axis::ALL
        .into_iter()
        .map(|axis| {
            let d = axis.dir();
            let x = middle + d.dot(right) * BALL_REACH;
            let y = middle - d.dot(up) * BALL_REACH;
            (axis, [x as f32, y as f32], d.dot(forward))
        })
        .collect();
    balls.sort_by(|a, b| b.2.total_cmp(&a.2));
    balls.into_iter().map(|(axis, at, _)| (axis, at)).collect()
}

/// The commands of the view overlays (the bar and the axis gizmo).
pub(super) fn specs() -> Vec<CommandSpec> {
    let command = |id: &str, help: &str| {
        spec(id, help)
            .title(&format!("cmd.{id}"))
            .category("view")
            .when("project.open")
    };
    vec![
        command(
            VIEW_PROJECTION,
            "Switch the view: mode is perspective or orthographic (none switches)",
        ),
        command(
            VIEW_SHADING,
            "Switch the shading: mode is lit or unlit (none switches)",
        ),
        command(VIEW_GRID, "Show or hide the ground grid"),
        command(
            VIEW_SKY,
            "Show or hide the sky and the ground behind the scene",
        ),
        command(
            VIEW_ALIGN,
            "Look down an axis: axis is x, y or z; again looks from the other side",
        ),
        command(
            VIEW_STATS,
            "Show or hide the frame stats: frames a second, frame time, draws, instances, triangles",
        )
        .shortcut("F3"),
    ]
}

/// Runs a command of the view overlays; `false` for another command.
pub(super) fn on_command(shared: &mut Shared, id: &str, args: &Value) -> bool {
    let mode = arg_text(args, "mode");
    let view = &mut shared.view;
    match id {
        VIEW_PROJECTION => {
            let next = match (mode.as_deref(), view.camera().projection) {
                (Some("perspective"), _) | (None, Projection::Orthographic) => {
                    Projection::Perspective
                }
                (Some("orthographic"), _) | (None, Projection::Perspective) => {
                    Projection::Orthographic
                }
                _ => return true,
            };
            view.camera_op(|c| c.set_projection(next));
        }
        VIEW_SHADING => {
            let next = match (mode.as_deref(), view.camera().shading) {
                (Some("lit"), _) | (None, ShadingMode::Unlit) => ShadingMode::Lit,
                (Some("unlit"), _) | (None, ShadingMode::Lit) => ShadingMode::Unlit,
                _ => return true,
            };
            view.camera_op(|c| c.shading = next);
        }
        VIEW_GRID => view.camera_op(|c| c.grid = !c.grid),
        VIEW_SKY => view.camera_op(|c| c.sky = !c.sky),
        VIEW_ALIGN => {
            let axis = match arg_text(args, "axis").as_deref() {
                Some("x") => Axis::X,
                Some("y") => Axis::Y,
                Some("z") => Axis::Z,
                _ => return true,
            };
            view.camera_op(|c| c.align(axis));
        }
        _ => return false,
    }
    true
}

/// Whether `target` is in the bar, the axis gizmo or a menu of the view (they take the press, so
/// a press there is not a click on the scene).
pub(super) fn in_overlay(tree: &UiTree, target: WidgetKey) -> bool {
    let mut node = tree.find(target);
    while let Some(n) = node {
        let key = tree.local_key(n);
        let own = [BAR, AXES, VIEW_MENU, super::panel::CONTEXT];
        if own.iter().any(|name| key == Some(LocalKey::named(name))) {
            return true;
        }
        node = tree.parent(n);
    }
    false
}

/// Whether `target` is the button of the view's menu, or in it.
pub(super) fn opens_menu(tree: &UiTree, target: WidgetKey) -> bool {
    let mut node = tree.find(target);
    while let Some(n) = node {
        if tree.local_key(n) == Some(LocalKey::named(VIEW_MORE)) {
            return true;
        }
        node = tree.parent(n);
    }
    false
}

/// Nothing of the scene is hovered: the pointer is over the view's buttons or off the picture.
pub(super) fn unhover(shared: &mut Shared) {
    shared.view.set_hovered(None);
    shared.view.set_hover(None);
}

/// A plate over the picture: the overlay surface at [`PLATE_ALPHA`].
pub(super) fn plate(theme: &Theme) -> Rgba {
    Rgba {
        a: PLATE_ALPHA,
        ..theme.color(ColorRole::BgOverlay)
    }
}

/// The button of the menu of what does not fit the picture.
pub const VIEW_MORE: &str = "view_more";
/// That menu (a part of the panel's content, outside the picture).
pub const VIEW_MENU: &str = "view_menu";

/// What of the view's bar and of the axis gizmo the picture has room for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ViewFit {
    /// The bar's buttons, and their words; without them its menu's button.
    pub buttons: bool,
    /// The words.
    pub words: bool,
    /// The axis gizmo.
    pub axes: bool,
}

/// About how wide a text is, never under what it is.
fn words(text: &str) -> f32 {
    const CHAR: f32 = 7.0; // fixed: over the mean advance of the 13 px label face
    text.chars().count() as f32 * CHAR
}

/// What fits a picture of `size`: the bar and the gizmo side by side, the bar without its words,
/// then its menu's button alone, at last without the gizmo.
pub(super) fn view_fit(shared: &Shared, size: [f32; 2], style: &StyleContext) -> ViewFit {
    // The host gives a button and its label the padding of their styles.
    let pad = |c: Component| {
        let s = resolve(c, State::Rest, style.theme(), style.density());
        2.0 * f32::from(s.pad_x)
    };
    let icon = BUTTON_ICON + pad(Component::ButtonGhost);
    let label = pad(Component::SectionLabel) + crate::look::BAR_BUTTON_GAP;
    let title = |key: &str| words(&shared.text(key, &[])) + label;
    let camera = shared.view.camera();
    let icons = 3.0 * icon + 2.0 * BUTTON_GAP;
    let labels =
        title(projection_look(camera.projection).0) + title(shading_look(camera.shading).0);
    let [w, h] = size;
    let axes = AXES_SIZE + BUTTON_GAP;
    let fits = |bar: f32, axes: f32| w >= bar + axes + 2.0 * EDGE;
    let gizmo = h >= AXES_SIZE + 2.0 * EDGE && fits(icon, axes);
    let axes_w = if gizmo { axes } else { 0.0 };
    ViewFit {
        buttons: fits(icons, axes_w) && gizmo,
        words: fits(icons + labels, axes_w) && gizmo,
        axes: gizmo,
    }
}

/// The title key and the icon of a projection.
fn projection_look(projection: Projection) -> (&'static str, StudioIcon) {
    match projection {
        Projection::Perspective => ("viewport.view.perspective", StudioIcon::Camera),
        Projection::Orthographic => ("viewport.view.orthographic", StudioIcon::Entity),
    }
}

/// The title key and the icon of a shading.
fn shading_look(shading: ShadingMode) -> (&'static str, StudioIcon) {
    match shading {
        ShadingMode::Lit => ("viewport.view.lit", StudioIcon::Light),
        ShadingMode::Unlit => ("viewport.view.unlit", StudioIcon::Environment),
    }
}

/// The menu of what the picture has no room for: the bar's buttons and the axes to look down.
pub(super) fn view_menu(shared: &Shared, m: &Metrics) -> Widget {
    let camera = shared.view.camera();
    let item = |name: &str, title: &str, command: &str, args: Value, checked: Option<bool>| {
        let mut spec = MenuItemSpec::new(&format!("{name}_item"), title);
        spec.command = Some((command.to_owned(), args));
        spec.checked = checked;
        MenuEntry::Item(spec)
    };
    let none = || Value::Struct(Vec::new());
    let titled = |key: &str| shared.text(key, &[]);
    let mut entries = vec![
        item(
            PROJECTION,
            &titled(projection_look(camera.projection).0),
            VIEW_PROJECTION,
            none(),
            None,
        ),
        item(
            SHADING,
            &titled(shading_look(camera.shading).0),
            VIEW_SHADING,
            none(),
            None,
        ),
        item(
            GRID,
            &titled("cmd.viewport.view.grid"),
            VIEW_GRID,
            none(),
            Some(camera.grid),
        ),
        MenuEntry::Separator,
    ];
    let align = titled("cmd.viewport.view.align");
    entries.extend(["x", "y", "z"].map(|letter| {
        let args = Value::Struct(vec![("axis".into(), Value::Str(letter.into()))]);
        let title = format!("{align}: {}", letter.to_uppercase());
        item(&format!("axis_{letter}"), &title, VIEW_ALIGN, args, None)
    }));
    menu(VIEW_MENU, m, &entries)
}

/// The bar at the top left of the picture: the projection, the shading (each switches on a
/// click and names the shown mode) and the grid toggle, as many as `fit` says.
pub(super) fn view_bar(shared: &Shared, fit: ViewFit, theme: &Theme) -> Widget {
    let camera = shared.view.camera();
    let mut style = LayoutStyle::row();
    style.position = Position::Absolute(Edges {
        start: Len::Px(EDGE),
        end: Len::Auto,
        top: Len::Px(EDGE),
        bottom: Len::Auto,
    });
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(BUTTON_GAP);
    }
    let on_plate = |mut w: Widget| {
        w.decl = w.decl.overrides(StyleOverrides {
            bg: Some(plate(theme)),
            ..StyleOverrides::NONE
        });
        w
    };
    let none = || Value::Struct(Vec::new());
    let bar = Widget::new(Decl::named(BAR, MARK))
        .with_layout(style)
        .with_props(NodeProps::new().hit(HitMode::Children));
    if !fit.buttons {
        let more = bar_button(
            VIEW_MORE,
            Some((StudioIcon::More, BUTTON_ICON)),
            "",
            Access::new(Role::Button, "bar.more"),
            None,
            theme,
            BUTTON_H,
        );
        return bar.child(with_tooltip(on_plate(more), "bar.more"));
    }
    let (projection, eye) = projection_look(camera.projection);
    let (shading, light) = shading_look(camera.shading);
    let named = |key: &str| {
        if fit.words {
            shared.text(key, &[])
        } else {
            String::new()
        }
    };
    let grid_title = "cmd.viewport.view.grid";
    let projection_title = "cmd.viewport.view.projection";
    let shading_title = "cmd.viewport.view.shading";
    let grid = bar_button(
        GRID,
        Some((StudioIcon::Grid, BUTTON_ICON)),
        "",
        Access {
            selected: Some(camera.grid),
            ..Access::new(Role::ToggleButton, grid_title)
        },
        Some((VIEW_GRID, none())),
        theme,
        BUTTON_H,
    );
    bar.child(with_tooltip(
        on_plate(bar_button(
            PROJECTION,
            (!fit.words).then_some((eye, BUTTON_ICON)),
            &named(projection),
            Access::new(Role::Button, projection_title),
            Some((VIEW_PROJECTION, none())),
            theme,
            BUTTON_H,
        )),
        projection_title,
    ))
    .child(with_tooltip(
        on_plate(bar_button(
            SHADING,
            Some((light, BUTTON_ICON)),
            &named(shading),
            Access::new(Role::Button, shading_title),
            Some((VIEW_SHADING, none())),
            theme,
            BUTTON_H,
        )),
        shading_title,
    ))
    .child(with_tooltip(on_plate(grid), grid_title))
}

/// The axis gizmo at the top right of the picture: a round plate with a ball per axis where the
/// axis points ([`axis_balls`]); a click on a ball looks down that axis ([`VIEW_ALIGN`]).
pub(super) fn axis_gizmo(camera: &ViewportCamera, theme: &Theme) -> Widget {
    let mut style = LayoutStyle::column();
    style.position = Position::Absolute(Edges {
        start: Len::Auto,
        end: Len::Px(EDGE),
        top: Len::Px(EDGE),
        bottom: Len::Auto,
    });
    style.width = Len::Px(AXES_SIZE);
    style.height = Len::Px(AXES_SIZE);
    style.padding = Edges::all(Len::Px(0.0));
    let decl = Decl::named(AXES, MARK)
        .component(Component::Badge)
        .overrides(StyleOverrides {
            bg: Some(plate(theme)),
            ..StyleOverrides::NONE
        });
    let mut gizmo = Widget::new(decl)
        .with_layout(style)
        .with_props(NodeProps::new().hit(HitMode::Children));
    for (axis, at) in axis_balls(camera) {
        let letter = ["x", "y", "z"][axis.index()];
        let mut ball_style = LayoutStyle::column();
        ball_style.position = Position::Absolute(Edges {
            start: Len::Px(at[0]),
            end: Len::Auto,
            top: Len::Px(at[1]),
            bottom: Len::Auto,
        });
        ball_style.width = Len::Px(BALL_SIZE);
        ball_style.height = Len::Px(BALL_SIZE);
        ball_style.padding = Edges::all(Len::Px(0.0));
        if let Container::Stack(s) = &mut ball_style.container {
            s.align = Align::Center;
            s.justify = Justify::Center;
        }
        let args = Value::Struct(vec![("axis".into(), Value::Str(letter.into()))]);
        let mut ball = button(
            &format!("axis_{letter}"),
            &Metrics::default(),
            ButtonStyle::Ghost,
            "",
            None,
            Some((VIEW_ALIGN, args)),
        )
        .with_layout(ball_style)
        .with_access(Access::new(Role::Button, "cmd.viewport.view.align"));
        let colours = StyleOverrides {
            fg: Some(BALL_TEXT),
            bg: Some(AXIS_COLOR[axis.index()]),
            border: Some(AXIS_COLOR[axis.index()]),
            ..StyleOverrides::NONE
        };
        ball.decl = ball.decl.component(Component::Badge).overrides(colours);
        let text = Widget::new(
            Decl::named("letter", NodeKind::Label)
                .text(letter.to_uppercase())
                .overrides(colours),
        )
        .with_layout(LayoutStyle::for_kind(NodeKind::Label))
        .with_props(NodeProps::new().hit(HitMode::Pass));
        gizmo = gizmo.child(with_tooltip(ball.child(text), "cmd.viewport.view.align"));
    }
    gizmo
}

/// The padding of the stats plate, logical pixels (profiling-and-debug-tools section 4).
const STATS_PAD: f32 = 8.0; // fixed: the design's plate padding
/// The height of a row of the stats plate, logical pixels.
const STATS_ROW: f32 = 18.0; // fixed: the design's rows
/// The gap between the two cells of a row, logical pixels.
const STATS_GAP: f32 = 12.0; // fixed: two columns read apart

/// A count in at most four figures and a unit: `950`, `12.3k`, `1.2M`, `4.0G`.
pub(super) fn compact(n: u64) -> String {
    let mut value = n as f64;
    let mut unit = 0;
    // Under 999.95 the one decimal does not round up to the next unit.
    while value >= 999.95 && unit < 3 {
        value /= 1000.0;
        unit += 1;
    }
    match unit {
        0 => n.to_string(),
        _ => format!("{value:.1}{}", ["", "k", "M", "G"][unit]),
    }
}

/// The stats plate at the top right of the picture, under the axis gizmo when it shows: frames a
/// second and frame time from the window, draws, instances and triangles from the renderer's
/// last pass; a dash where there is no number (no window). Numbers and short units only.
pub(super) fn stats_plate(shared: &Shared, under_axes: bool, theme: &Theme) -> Widget {
    let mut style = LayoutStyle::column();
    let top = if under_axes {
        EDGE + AXES_SIZE + BUTTON_GAP
    } else {
        EDGE
    };
    style.position = Position::Absolute(Edges {
        start: Len::Auto,
        end: Len::Px(EDGE),
        top: Len::Px(top),
        bottom: Len::Auto,
    });
    style.padding = Edges::xy(Len::Px(STATS_PAD), Len::Px(STATS_PAD / 2.0));
    let decl = Decl::named(STATS, MARK)
        .component(Component::Tooltip)
        .overrides(StyleOverrides {
            bg: Some(plate(theme)),
            ..StyleOverrides::NONE
        });
    let mut out = Widget::new(decl)
        .with_layout(style)
        .with_props(NodeProps::new().hit(HitMode::Pass));
    // Each number right-aligned in the figures of its widest usual value (the face is mono, so
    // figures are a width): a changing number moves nothing (owner bug 2026-12-05).
    let text = |key: &str, room: usize, n: Option<String>| {
        let n = n.unwrap_or_else(|| "-".to_owned());
        shared.text(key, &[("n", &format!("{n:>room$}"))])
    };
    let (frame, scene) = (*shared.frame, *shared.scene_stats);
    let rows = [
        vec![
            (
                "fps",
                text("stats.fps", 3, frame.map(|f| f.fps.to_string())),
            ),
            (
                "ms",
                text("stats.ms", 5, frame.map(|f| format!("{:.1}", f.ms))),
            ),
        ],
        vec![
            (
                "draws",
                text("stats.draws", 5, scene.map(|s| s.draw_calls.to_string())),
            ),
            (
                "instances",
                text("stats.instances", 6, scene.map(|s| s.instances.to_string())),
            ),
        ],
        vec![(
            "triangles",
            text("stats.triangles", 6, scene.map(|s| compact(s.triangles))),
        )],
    ];
    for (i, cells) in rows.into_iter().enumerate() {
        let mut row_style = LayoutStyle::row();
        row_style.height = Len::Px(STATS_ROW);
        if let Container::Stack(s) = &mut row_style.container {
            s.align = Align::Center;
            s.justify = Justify::SpaceBetween;
            s.gap = Len::Px(STATS_GAP);
        }
        let mut row = Widget::new(Decl::named(&format!("row{i}"), NodeKind::Container))
            .with_layout(row_style)
            .with_props(NodeProps::new().hit(HitMode::Pass));
        for (name, value) in cells {
            row = row.child(
                Widget::new(
                    Decl::named(name, NodeKind::Label)
                        .text(value)
                        .component(Component::MonoText),
                )
                .with_layout(LayoutStyle::for_kind(NodeKind::Label))
                .with_props(NodeProps::new().hit(HitMode::Pass)),
            );
        }
        out = out.child(row);
    }
    out
}
