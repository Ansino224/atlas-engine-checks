//! The three axis colours (`viewport.axis_x`, `axis_y` and `axis_z` of studio-visual-language
//! 5.5) are the same in every place that draws an axis: the handles in the view, the axis gizmo,
//! the readout of a drag, the letters of the inspector and the lines of the ground grid.

use atlas_math::Vec3;
use atlas_ui_style::Rgba;

use super::bridge_tests::SCENE;
use super::camera::ViewportCamera;
use super::gizmo::{Axis, GizmoState, Handle, Hud, Tool};
use super::gizmo_solid::solids;
use super::labels::hud_label;
use super::overlay::{grid_for, AXES};
use super::panel::{view_node, ID};
use crate::look::linear;
use crate::panels::inspector;
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::Rig;

/// The values of the page (studio-visual-language 5.6): X, Y, Z.
const PAGE: [Rgba; 3] = [
    Rgba::rgb(0xe5, 0x53, 0x4b),
    Rgba::rgb(0x5c, 0xc4, 0x6b),
    Rgba::rgb(0x4f, 0x8f, 0xe0),
];

fn near(a: &[f32], b: &[f32]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.002)
}

#[test]
fn every_axis_colour_is_the_token() {
    let (size, dark) = ((1280, 720), ThemeChoice::Dark);
    let mut r = Rig::with("axis-token", SCENE, size, Lang::En, dark);
    r.click_row("ent_sphere", &[]);
    let theme = *r.tree().style_context().theme();
    let rows = r.panel(inspector::ID).unwrap();
    let view = view_node(r.tree(), r.panel(ID).unwrap()).unwrap();
    let camera = ViewportCamera::default();
    for axis in Axis::ALL {
        let i = axis.index();
        let token = PAGE[i];
        let part = format!("axis{i}");
        let letter = r
            .under(rows, &[inspector::GRID, "f:transform.position", &part])
            .expect("a letter");
        assert_eq!(r.tree().style(letter).unwrap().fg, token, "letter {axis:?}");

        let ball = format!("axis_{}", ["x", "y", "z"][i]);
        let ball = r.under(view, &[AXES, &ball]).expect("a ball");
        assert_eq!(r.tree().style(ball).unwrap().bg, token, "ball {axis:?}");

        let hud = Hud {
            axis: Some(axis),
            text: "1".to_owned(),
            snapped: false,
            place: None,
            at: [0.0; 2],
        };
        let readout = hud_label(&hud, &theme, None).decl.children[0].overrides;
        assert_eq!(readout.unwrap().fg, Some(token), "readout {axis:?}");

        for tool in [Tool::Move, Tool::Rotate, Tool::Scale] {
            let state = GizmoState {
                tool,
                pivot: Some(Vec3::ZERO),
                ..GizmoState::default()
            };
            let handle = solids(&camera, &state, 600.0)
                .into_iter()
                .find(|t| t.handle == Handle::Axis(axis))
                .expect("a handle");
            assert!(
                near(&handle.color[..3], &linear(token)[..3]),
                "{tool:?} {axis:?}: {:?}",
                handle.color
            );
        }
    }
    // The grid has a line for the two axes of the ground.
    let grid = grid_for(&camera, None);
    assert!(near(&grid.x_axis, &linear(PAGE[0])[..3]));
    assert!(near(&grid.z_axis, &linear(PAGE[2])[..3]));
}

/// The letter of the readout can be read on the plate of the light theme too.
#[test]
fn the_readout_of_a_drag_can_be_read_on_a_light_plate() {
    use atlas_ui_style::{contrast_ratio, ColorRole, Theme};
    let theme = Theme::light();
    for axis in Axis::ALL {
        let hud = Hud {
            axis: Some(axis),
            text: "1".to_owned(),
            snapped: false,
            place: None,
            at: [0.0; 2],
        };
        let readout = hud_label(&hud, &theme, None).decl.children[0].overrides;
        let ratio = contrast_ratio(
            readout.unwrap().fg.unwrap(),
            theme.color(ColorRole::BgOverlay),
        );
        assert!(
            ratio >= theme.kind.minimums().text,
            "{axis:?} at {ratio:.2}"
        );
    }
}
