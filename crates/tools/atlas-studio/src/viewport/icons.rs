//! The icons of the view (audit SA-10): an entity that stands somewhere and has nothing to draw
//! (a camera, a light, a sound, a body, an empty) is a small icon of its kind over the picture, as
//! large at any distance, so it is seen and picked; a game draws nothing for it. The icons are
//! marks of the view's layer, under every popup and menu, and are away while a run is live. A
//! selected light also shows its reach and a selected camera its view, as lines.

use atlas_math::{Mat4, Vec3};
use atlas_project::EntityRow;
use atlas_reflect::Reflect;
use atlas_render::LightKind;
use atlas_ui::input::HitMode;
use atlas_ui::layout::{Align, Container, Edges, Justify, LayoutStyle, Len, Position};
use atlas_ui::widgets::Widget;
use atlas_ui::{Decl, NodeProps, StyleOverrides};
use atlas_ui_style::{ColorRole, Component, Rgba, StudioIcon, Theme};

use super::bridge::{field, SceneDraw};
use super::camera::ViewportCamera;
use super::gizmo::project;
use super::labels::MARK;
use super::overlay::{plate, LineKind, OverlayLine, OUTLINE};
use super::state::ViewState;
use crate::panel::Shared;

/// The side of an icon's round plate, logical pixels.
pub const ICON_SIZE: f32 = 24.0; // fixed: the smallest pointer target of studio-ux-v2
/// What part of its opacity an icon behind something keeps: one over this.
const BEHIND: u8 = 4; // fixed: still found, out of the way of what is in front
/// The side of the icon on it, logical pixels.
const GLYPH: f32 = 16.0; // fixed: the canvas's small icons

/// The name of the icon's node under the view node.
#[must_use]
pub fn icon_name(entity: &str) -> String {
    format!("icon_{entity}")
}

pub use crate::panels::hierarchy::role_icon as icon_of;

/// An icon where it is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// The entity.
    pub entity: String,
    /// Its icon.
    pub icon: StudioIcon,
    /// The centre of the plate in a view of the size asked for, logical pixels.
    pub at: [f64; 2],
    /// How far ahead of the eye it stands.
    pub depth: f64,
    /// Where it stands.
    pub place: Vec3,
}

/// The icons of `draw` a view of `w` by `h` shows, the farthest first (the nearest is drawn last,
/// over the others; equal depths: by id, the smaller last).
#[must_use]
pub fn shown(draw: &SceneDraw, camera: &ViewportCamera, (w, h): (f64, f64)) -> Vec<Shown> {
    let (_, _, forward) = camera.axes();
    let mut out: Vec<Shown> = draw
        .icons()
        .filter_map(|(entity, icon, p)| {
            let at = project(camera, p, w, h)?;
            let inside = at[0] >= 0.0 && at[0] <= w && at[1] >= 0.0 && at[1] <= h;
            inside.then(|| Shown {
                entity: entity.to_owned(),
                icon,
                at,
                depth: (p - camera.eye()).dot(forward),
                place: p,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.depth
            .total_cmp(&a.depth)
            .then_with(|| b.entity.cmp(&a.entity))
    });
    out
}

/// The icons of the view now: none while a run is live.
fn current(shared: &Shared, size: (f64, f64)) -> Vec<Shown> {
    if shared.play.state().is_live() {
        return Vec::new();
    }
    shown(&shared.view.draw, &shared.view.shown_camera(), size)
}

/// How many icons, the nearest ones, are checked for what stands in front of them.
const MOST_CHECKED: usize = 64; // fixed: more than a view shows apart; the others are drawn whole

/// The outline colour of `entity`: selected or hovered, itself or with a group it is a part of.
fn marked(view: &ViewState, entity: &str) -> Option<Rgba> {
    let groups = view.draw.groups();
    let hovered = view.hovered().map(str::to_owned);
    if groups.belongs(entity, view.selected()) {
        return Some(SELECTED);
    }
    groups
        .belongs(entity, hovered.as_slice())
        .then_some(HOVERED)
}

/// Whether something drawn stands in front of the icon; a selected or hovered one is always whole.
fn is_behind(view: &ViewState, icon: &Shown, size: (f64, f64)) -> bool {
    marked(view, &icon.entity).is_none()
        && super::pick::is_behind(
            &view.shown_camera(),
            icon.place,
            size,
            view.draw.items(),
            &view.meshes,
            &icon.entity,
        )
}

/// The entities whose icon is under `point`, the nearest first; empty when none is, and then the
/// click is on the picture. An icon behind something is not clicked: what is in front is (it is
/// picked in the hierarchy, or by a box), and a locked one is not either.
#[must_use]
pub(super) fn level_at(shared: &Shared, point: [f64; 2], size: (f64, f64)) -> Vec<String> {
    let reach = f64::from(ICON_SIZE) / 2.0;
    let mut out: Vec<String> = current(shared, size)
        .into_iter()
        .filter(|i| {
            let (dx, dy) = (i.at[0] - point[0], i.at[1] - point[1]);
            let near = dx * dx + dy * dy <= reach * reach;
            near && !shared.view.draw.is_held(&i.entity) && !is_behind(&shared.view, i, size)
        })
        .map(|i| i.entity)
        .collect();
    out.reverse();
    out
}

/// The entities whose icon a pick can meet; none while a run is live, as they are away.
pub(super) fn pickable(shared: &Shared) -> impl Iterator<Item = &str> {
    let draw = &shared.view.draw;
    let icons = draw.icons().filter(|_| !shared.play.state().is_live());
    icons.map(|(id, _, _)| id).filter(|id| !draw.is_held(id))
}

/// The entities whose icon's middle lies in the rectangle of a box selection, by id.
#[must_use]
pub(super) fn covered(
    shared: &Shared,
    (a, b): ([f64; 2], [f64; 2]),
    size: (f64, f64),
) -> Vec<String> {
    let within = |p: f64, a: f64, b: f64| p >= a.min(b) && p <= a.max(b);
    let mut out: Vec<String> = current(shared, size)
        .into_iter()
        .filter(|i| within(i.at[0], a[0], b[0]) && within(i.at[1], a[1], b[1]))
        .map(|i| i.entity)
        .collect();
    out.sort();
    out
}

/// Where the plates of the icons are in a view of `size`.
pub(super) fn plates(shared: &Shared, size: (f64, f64)) -> Vec<super::labels::Box4> {
    let half = ICON_SIZE / 2.0;
    current(shared, size)
        .into_iter()
        .map(|i| {
            let [x, y] = i.at;
            (x as f32 - half, y as f32 - half, ICON_SIZE, ICON_SIZE)
        })
        .collect()
}

/// The `viewport.selection` token (`#ff9a3c`, studio-visual-language 5.5).
const SELECTED: Rgba = Rgba::rgb(0xff, 0x9a, 0x3c); // fixed: the token
/// The `viewport.hover` token (`#ffd84a`).
const HOVERED: Rgba = Rgba::rgb(0xff, 0xd8, 0x4a); // fixed: the token

/// The icons as marks of the view node, each on a round plate; the selected and the hovered ones
/// in the colours of the outlines, one behind something faint.
pub(super) fn widgets(shared: &Shared, size: (f64, f64), theme: &Theme) -> Vec<Widget> {
    let view = &shared.view;
    let icons = current(shared, size);
    let unchecked = icons.len().saturating_sub(MOST_CHECKED);
    icons
        .into_iter()
        .enumerate()
        .map(|(n, i)| {
            let behind = n >= unchecked && is_behind(view, &i, size);
            let shade = |c: Rgba| Rgba {
                a: if behind { c.a / BEHIND } else { c.a },
                ..c
            };
            let marked = marked(view, &i.entity);
            let mut style = LayoutStyle::row();
            style.position = Position::Absolute(Edges {
                start: Len::Px(i.at[0] as f32 - ICON_SIZE / 2.0),
                end: Len::Auto,
                top: Len::Px(i.at[1] as f32 - ICON_SIZE / 2.0),
                bottom: Len::Auto,
            });
            style.width = Len::Px(ICON_SIZE);
            style.height = Len::Px(ICON_SIZE);
            style.padding = Edges::all(Len::Px(0.0));
            if let Container::Stack(s) = &mut style.container {
                s.align = Align::Center;
                s.justify = Justify::Center;
            }
            let color = shade(marked.unwrap_or_else(|| theme.color(ColorRole::Text)));
            Widget::new(
                Decl::named(&icon_name(&i.entity), MARK)
                    .component(Component::Badge)
                    .overrides(StyleOverrides {
                        bg: Some(shade(plate(theme))),
                        border: Some(shade(marked.unwrap_or_else(|| plate(theme)))),
                        ..StyleOverrides::NONE
                    }),
            )
            .with_layout(style)
            .with_props(NodeProps::new().hit(HitMode::Pass))
            .child(crate::look::icon_in("glyph", i.icon, GLYPH, color))
        })
        .collect()
}

/// Straight pieces of a circle.
const PIECES: u32 = 48; // fixed: round at editor sizes
/// How far a camera's outline reaches, metres.
const CAMERA_REACH: f64 = 1.5; // fixed: a shape beside the icon, not the whole view

fn circle(out: &mut Vec<OverlayLine>, centre: Vec3, u: Vec3, v: Vec3) {
    let at = |i: u32| {
        let (s, c) = (std::f64::consts::TAU * f64::from(i) / f64::from(PIECES)).sin_cos();
        centre + u * c + v * s
    };
    out.extend((0..PIECES).map(|i| shape(at(i), at(i + 1))));
}

fn shape(from: Vec3, to: Vec3) -> OverlayLine {
    OverlayLine {
        kind: LineKind::Shape,
        from,
        to,
        color: OUTLINE,
    }
}

/// The lines of the shape of the entity `row` at `world`: the reach of a light (three circles, or
/// the cone of a spot) and the view of a camera; none for another entity or a value that does
/// not fit.
#[must_use]
pub fn shape_lines(row: &EntityRow, world: &Mat4) -> Vec<OverlayLine> {
    let mut out = Vec::new();
    if let Some(Ok(light)) = atlas_scene_render::entity_light(&row.id, &row.fields, world) {
        let (at, range) = (light.position, f64::from(light.range));
        match light.kind {
            LightKind::Point => {
                for (u, v) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X)] {
                    circle(&mut out, at, u * range, v * range);
                }
            }
            LightKind::Spot { outer, .. } => {
                let axis = light.direction.normalize_or(Vec3::NEG_Y);
                let u = axis.any_orthonormal_vector();
                let v = axis.cross(u);
                let (sin, cos) = f64::from(outer).sin_cos();
                let (end, radius) = (at + axis * (range * cos), range * sin);
                circle(&mut out, end, u * radius, v * radius);
                for side in [u, v, -u, -v] {
                    out.push(shape(at, end + side * radius));
                }
            }
        }
    }
    if let Some(value) = field(&row.fields, "Camera") {
        let mut camera = atlas_scene::Camera::default();
        if camera.apply(value).is_ok() {
            out.extend(camera_lines(&camera, world));
        }
    }
    out
}

/// The outline of a camera's view: a pyramid (a box when its lens is orthographic) of 16:9.
fn camera_lines(camera: &atlas_scene::Camera, world: &Mat4) -> Vec<OverlayLine> {
    const ASPECT: f64 = 16.0 / 9.0; // fixed: the shape of a common screen
    let parallel = camera.ortho_height > 0.0;
    let y = if parallel {
        0.5 * camera.ortho_height
    } else {
        CAMERA_REACH * (camera.fov_y.to_radians() / 2.0).tan()
    };
    // The frame without the entity's scale, as a camera has none.
    let place = |p: Vec3| {
        let (_, turn, at) = world.to_scale_rotation_translation();
        at + turn * p
    };
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(sx, sy)| Vec3::new(sx * y * ASPECT, sy * y, -CAMERA_REACH));
    let mut out = Vec::new();
    for (i, c) in corners.iter().enumerate() {
        out.push(shape(place(*c), place(corners[(i + 1) % 4])));
        let from = if parallel {
            Vec3::new(c.x, c.y, 0.0)
        } else {
            Vec3::ZERO
        };
        out.push(shape(place(from), place(*c)));
    }
    out
}

/// The shapes of the selected entities of `view`.
#[must_use]
pub fn selected_shapes(view: &ViewState) -> Vec<OverlayLine> {
    view.selected()
        .iter()
        .filter(|id| view.draw.is_shown(id))
        .filter_map(|id| view.draw.shape(id))
        .flatten()
        .copied()
        .collect()
}
