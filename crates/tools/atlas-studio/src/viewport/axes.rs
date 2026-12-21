//! The axis gizmo at the top right of the picture (studio-ux-v2 CG-4): a round plate with a ball
//! per axis. The balls are nodes, so each has its click, its tooltip and its name for a screen
//! reader; they turn with the camera before the layout of a frame ([`turn_axes`]) and no turn is
//! declared (UIA-7).

use atlas_reflect::Value;
use atlas_ui::input::HitMode;
use atlas_ui::layout::{Align, Container, Edges, Justify, LayoutStyle, Len, Position};
use atlas_ui::widgets::{button, with_tooltip, Access, ButtonStyle, Metrics, Role, Widget};
use atlas_ui::{Decl, NodeKind, NodeProps, StyleOverrides, UiNode, UiTree};
use atlas_ui_style::{Component, Rgba, Theme};

use super::camera::ViewportCamera;
use super::gizmo::Axis;
use super::labels::MARK;
use super::overlay::{plate, AXES, EDGE, VIEW_ALIGN};
use crate::panel::path_from;

/// The side of the axis gizmo's round plate, logical pixels (the canvas's).
pub const AXES_SIZE: f32 = 76.0; // fixed: the canvas
/// The side of an axis ball, logical pixels.
pub const BALL_SIZE: f32 = 16.0; // fixed: the canvas's radius 8
/// From the plate's centre to a ball's centre for an axis across the view, logical pixels.
const BALL_REACH: f64 = 26.0; // fixed: the canvas, inside the plate
/// The axis colours of studio-visual-language 5.5 (`viewport.axis_x`, `axis_y`, `axis_z`).
const AXIS_COLOR: [Rgba; 3] = [
    Rgba::rgb(0xe5, 0x53, 0x4b),
    Rgba::rgb(0x5c, 0xc4, 0x6b),
    Rgba::rgb(0x4f, 0x8f, 0xe0),
]; // fixed: the axis tokens (L-studio-47 moves them into the theme)
/// The letter on a ball (the canvas's `#0f1115`).
const BALL_TEXT: Rgba = Rgba::rgb(0x0f, 0x11, 0x15); // fixed: the canvas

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

/// The name of an axis, and of its ball after `axis_`.
fn axis_letter(axis: Axis) -> &'static str {
    ["x", "y", "z"][axis.index()]
}

/// Where a ball sits in the plate.
fn ball_at(at: [f32; 2]) -> Position {
    Position::Absolute(Edges {
        start: Len::Px(at[0]),
        end: Len::Auto,
        top: Len::Px(at[1]),
        bottom: Len::Auto,
    })
}

/// Puts the balls of the axis gizmo under `view` where the axes of `camera` point and the nearest
/// one over the others ([`axis_balls`]): the nodes turn with the camera, nothing is declared.
pub(super) fn turn_axes(tree: &mut UiTree, view: UiNode, camera: &ViewportCamera) {
    let Some(gizmo) = path_from(tree, view, &[AXES.to_owned()]) else {
        return;
    };
    let mut order = Vec::with_capacity(Axis::ALL.len());
    for (axis, at) in axis_balls(camera) {
        let name = format!("axis_{}", axis_letter(axis));
        let Some(ball) = path_from(tree, gizmo, &[name]) else {
            continue;
        };
        order.push(ball);
        let position = ball_at(at);
        let turned = tree
            .layout_style(ball)
            .filter(|s| s.position != position)
            .cloned();
        if let Some(style) = turned {
            // A refused place (no number) keeps the last one.
            let _ = tree.set_layout_style(ball, LayoutStyle { position, ..style });
        }
    }
    // The nodes are live: they were just found.
    let _ = tree.raise_children(gizmo, &order);
}

/// The axis gizmo at the top right of the picture: a round plate with a ball per axis, which
/// [`turn_axes`] puts where the axis points; a click on a ball looks down that axis
/// ([`VIEW_ALIGN`]).
pub(super) fn axis_gizmo(theme: &Theme) -> Widget {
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
    for axis in Axis::ALL {
        let letter = axis_letter(axis);
        let mut ball_style = LayoutStyle::column();
        ball_style.position = ball_at([0.0; 2]);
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
