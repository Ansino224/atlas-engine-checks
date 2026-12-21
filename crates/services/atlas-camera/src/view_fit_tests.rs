//! Tests of the field of view fit, the aspect bars and the two ways between the world and the
//! picture.

#![expect(clippy::float_cmp, reason = "an untouched lens is the same numbers")]

use atlas_math::{Quat, Real, Vec3};
use proptest::prelude::*;

use crate::{CameraState, FovFit, Lens, Picture, ViewFit};

/// 16 by 9.
const WIDE: Real = 16.0 / 9.0;
/// 9:16, 16:9, 21:9 and 32:9.
const WINDOWS: [(u32, u32); 4] = [(1080, 1920), (1920, 1080), (2520, 1080), (3840, 1080)];

fn camera(lens: Lens) -> CameraState {
    CameraState::looking_at(
        Vec3::new(3.0, 2.0, 7.0),
        Vec3::new(-1.0, 0.5, 0.0),
        Vec3::Y,
        lens,
    )
}

fn flat() -> Lens {
    Lens::Orthographic {
        height: 10.0,
        near: 0.0,
        far: 100.0,
    }
}

fn fit(fov: FovFit) -> ViewFit {
    ViewFit {
        fov,
        ..ViewFit::default()
    }
}

/// The corners of what `state` shows at 16 by 9, five units in front of it.
fn reference_corners(state: &CameraState) -> [Vec3; 4] {
    let up = match state.lens {
        Lens::Perspective { fov_y, .. } => 5.0 * (fov_y / 2.0).tan(),
        Lens::Orthographic { height, .. } => height / 2.0,
    };
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y): (Real, Real)| {
        state.position + state.rotation * Vec3::new(x * up * WIDE, y * up, -5.0)
    })
}

/// Whether the picture of `window` shows `point` (its edge included).
fn shows(fit: &ViewFit, state: &CameraState, window: (u32, u32), point: Vec3) -> bool {
    let picture = fit.picture(window);
    let Some((x, y)) = fit.world_to_screen(state, window, point) else {
        return false;
    };
    let within = |v: f64, side: u32| (-1e-2..=f64::from(side) + 1e-2).contains(&v);
    within(x, picture.width) && within(y, picture.height)
}

#[test]
fn fov_fit_keeps_the_reference_view_inside_any_aspect() {
    for lens in [Lens::default(), flat()] {
        let state = camera(lens);
        for window in WINDOWS {
            for corner in reference_corners(&state) {
                assert!(
                    shows(&fit(FovFit::Fit), &state, window, corner),
                    "{window:?}"
                );
            }
        }
        // Nothing is wasted either: one side of the picture is the side of the reference view.
        for (window, axis) in [((1080, 1920), 0), ((3840, 1080), 1)] {
            let corner = reference_corners(&state)[0];
            let (x, y) = fit(FovFit::Fit)
                .world_to_screen(&state, window, corner)
                .unwrap();
            let off = if axis == 0 {
                x
            } else {
                y - f64::from(window.1)
            };
            assert!(off.abs() < 1e-2, "{window:?}: {x} {y}");
        }
    }
}

#[test]
fn the_default_keeps_the_vertical_angle_and_cuts_the_sides_of_a_tall_window() {
    let state = camera(Lens::default());
    assert_eq!(ViewFit::default().fov, FovFit::Vertical);
    for (w, h) in WINDOWS {
        let aspect = f64::from(w) / f64::from(h);
        assert_eq!(ViewFit::default().lens(state.lens, aspect), state.lens);
        assert_eq!(ViewFit::default().picture((w, h)), Picture::whole((w, h)));
    }
    let corner = reference_corners(&state)[0];
    assert!(!shows(&ViewFit::default(), &state, (1080, 1920), corner));
    // Fit leaves a window at the reference aspect or wider alone too.
    assert_eq!(fit(FovFit::Fit).lens(state.lens, 2.5), state.lens);
}

#[test]
fn horizontal_shows_the_same_width_in_every_window() {
    for lens in [Lens::default(), flat()] {
        let state = camera(lens);
        for window in WINDOWS {
            let [left, right, ..] = reference_corners(&state);
            let x = |p| {
                fit(FovFit::Horizontal)
                    .world_to_screen(&state, window, p)
                    .unwrap()
                    .0
            };
            assert!(x(left).abs() < 1e-1, "{window:?}: {}", x(left));
            assert!((x(right) - f64::from(window.0)).abs() < 1e-1, "{window:?}");
        }
    }
}

#[test]
fn aspect_max_adds_side_bars() {
    let fit = ViewFit {
        aspect_max: 2.0,
        ..ViewFit::default()
    };
    let wide = fit.picture((3840, 1080));
    let expected = Picture {
        x: 840,
        y: 0,
        width: 2160,
        height: 1080,
    };
    assert_eq!(wide, expected);
    // Inside the range and at its end there are none.
    for window in [(1920, 1080), (2160, 1080), (1080, 1920)] {
        assert_eq!(fit.picture(window), Picture::whole(window));
    }
}

#[test]
fn aspect_min_adds_bars_above_and_below() {
    let fit = ViewFit {
        aspect_min: 1.0,
        ..ViewFit::default()
    };
    let expected = Picture {
        x: 0,
        y: 420,
        width: 1080,
        height: 1080,
    };
    assert_eq!(fit.picture((1080, 1920)), expected);
    assert_eq!(fit.picture((1920, 1080)), Picture::whole((1920, 1080)));
}

#[test]
fn a_window_of_any_size_has_a_picture_inside_it() {
    let fit = ViewFit {
        aspect_min: 1.0,
        aspect_max: 1.0,
        ..ViewFit::default()
    };
    for window in [(0, 0), (0, 5), (1, 1), (1, 4000), (4000, 1), (u32::MAX, 3)] {
        let p = fit.picture(window);
        assert!(
            p.x + p.width <= window.0 && p.y + p.height <= window.1,
            "{window:?}"
        );
        if window.0 > 0 && window.1 > 0 {
            assert!(p.width > 0 && p.height > 0, "{window:?}");
        }
    }
}

#[test]
fn a_point_behind_the_camera_is_nowhere_on_the_picture() {
    let state = CameraState {
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        lens: Lens::default(),
    };
    let fit = ViewFit::default();
    let at = |z| fit.world_to_screen(&state, (200, 100), Vec3::new(0.0, 0.0, z));
    assert_eq!(at(1.0), None);
    assert_eq!(at(0.0), None);
    assert_eq!(at(-1.0), Some((100.0, 50.0)));
    assert_eq!(fit.world_to_screen(&state, (0, 0), Vec3::NEG_Z), None);
    assert_eq!(fit.ray(&state, (0, 0), (0.0, 0.0)), None);
}

#[test]
fn names_read_back() {
    for fov in FovFit::ALL {
        assert_eq!(FovFit::from_name(fov.name()), Some(fov));
    }
    assert_eq!(FovFit::from_name("wide"), None);
}

proptest! {
    /// The ray of the pixel a point is drawn at goes through the point, whatever the fit, the
    /// bars and the window: picking and drawing agree.
    #[test]
    fn the_ray_of_the_pixel_of_a_point_goes_through_it(
        fov in prop::sample::select(FovFit::ALL.to_vec()),
        flat_lens in any::<bool>(),
        window in (16u32..4000, 16u32..4000),
        (aspect_min, aspect_max) in prop::sample::select(vec![(0.0, 0.0), (1.0, 2.0), (0.0, 1.5)]),
        local in (-20.0..20.0f64, -20.0..20.0f64, 0.5..50.0f64),
    ) {
        let state = camera(if flat_lens { flat() } else { Lens::default() });
        let fit = ViewFit { fov, aspect_min, aspect_max, ..ViewFit::default() };
        let local = Vec3::new(local.0 as Real, local.1 as Real, -local.2 as Real);
        let point = state.position + state.rotation * local;
        let at = fit.world_to_screen(&state, window, point).unwrap();
        let (from, along) = fit.ray(&state, window, at).unwrap();
        let off = (point - from) - along * (point - from).dot(along);
        prop_assert!(off.length() < 1e-2, "{off:?}");
        prop_assert!((along.length() - 1.0).abs() < 1e-4);
    }
}
