//! The picture of a window outside the range of aspects of a project, and the field of view fit
//! (RR-13), without a graphics device: the cameras a target is drawn through, the padding of
//! read-back pixels, the mouse position the game reads. The drawn frames are compared in
//! `view_parity_tests`.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::time::Duration;

use atlas_camera::{FovFit, Picture, ViewFit};
use atlas_core::Result;
use atlas_math::{Real, Vec3};
use atlas_platform::{FrameDriver, InputState, PlatformEvent};
use atlas_render::{Camera, CameraClear, Light, StackCamera};

use crate::bars::{cameras, padded};
use crate::{LoopOptions, Presenter, Snapshot, View, ViewSource, WindowLoop};

fn snapshot(fit: ViewFit) -> Snapshot {
    let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::NEG_Y,
        ambient: 0.2,
    };
    let mut s = Snapshot::new(1, camera, light, [0.0; 4]);
    s.fit = fit;
    let flat = Camera {
        ortho_height: Some(2.0),
        ..camera
    };
    s.stack.cameras.push(StackCamera {
        camera: flat,
        layers: 1,
        clear: CameraClear::Depth,
    });
    s
}

/// A fit that keeps the reference view, with bars over 2 to 1.
fn fitted() -> ViewFit {
    ViewFit {
        fov: FovFit::Fit,
        reference_aspect: 1.5,
        aspect_max: 2.0,
        ..ViewFit::default()
    }
}

#[test]
fn every_camera_of_the_picture_takes_the_fit_of_its_aspect() {
    let s = snapshot(fitted());
    // Half the reference aspect: twice as much to the top and bottom.
    let (main, over) = cameras(&s, (75, 100));
    let expected = 2.0 * (2.0 * (s.camera.fov_y / 2.0).tan()).atan();
    assert!((main.fov_y - expected).abs() < 1e-6, "{}", main.fov_y);
    let height = over[0].camera.ortho_height.unwrap();
    assert!((height - 4.0).abs() < 1e-6, "{height}");
    // At the reference aspect and wider, and without a fit, they are the ones of the scene.
    let same = |s: &Snapshot, size| cameras(s, size) == (s.camera, s.stack.cameras.clone());
    assert!(same(&s, (150, 100)) && same(&s, (300, 100)));
    assert!(same(&snapshot(ViewFit::default()), (75, 100)));
}

#[test]
fn padded_pixels_stand_in_the_middle_of_black() {
    let pixels: Vec<u8> = (1..=8).collect();
    let picture = Picture {
        x: 1,
        y: 1,
        width: 2,
        height: 1,
    };
    let out = padded(pixels.clone(), picture, (4, 3));
    let black = [0, 0, 0, 255];
    let mut expected: Vec<[u8; 4]> = vec![black; 12];
    expected[5] = [1, 2, 3, 4];
    expected[6] = [5, 6, 7, 8];
    assert_eq!(out, expected.concat());
    // A whole picture and a frame skipped (no pixels) are given back as they are.
    assert_eq!(
        padded(pixels.clone(), Picture::whole((2, 1)), (2, 1)),
        pixels
    );
    assert!(padded(Vec::new(), picture, (4, 3)).is_empty());
}

/// A source that remembers where its input says the mouse is.
struct Pointed(ViewFit, Vec<(f64, f64)>);

impl ViewSource for Pointed {
    fn next_view(&mut self, _dt: Duration, input: &InputState) -> Result<Option<View>> {
        self.1.push(input.mouse_position());
        Ok(Some(View {
            snapshot: snapshot(self.0),
            ticks: 1,
            alpha: 1.0,
        }))
    }

    fn quit_at(&self) -> Option<u64> {
        None
    }
}

struct Nowhere;

impl Presenter for Nowhere {
    fn present(&mut self, _view: &View, _size: (u32, u32)) -> Result<bool> {
        Ok(true)
    }
}

/// The mouse positions the game reads with the pointer at (500, 60), one frame after the first.
fn read(fit: ViewFit, sizes: &[(u32, u32)]) -> Vec<(f64, f64)> {
    let source = Pointed(fit, Vec::new());
    let mut window_loop = WindowLoop::new(source, Nowhere, LoopOptions::default());
    let mut driver = FrameDriver::new(sizes[0], 1.0);
    driver.step(&mut window_loop, Duration::ZERO);
    driver.push(PlatformEvent::MouseMove { x: 500.0, y: 60.0 });
    for &(width, height) in sizes {
        driver.push(PlatformEvent::Resized { width, height });
        driver.step(&mut window_loop, Duration::ZERO);
    }
    window_loop.source().1[1..].to_vec()
}

#[test]
fn the_mouse_of_the_game_is_in_pixels_of_the_picture() {
    // 400 wide between bars of 100 (600 by 200), none at 400 by 200.
    let seen = read(fitted(), &[(600, 200), (400, 200)]);
    assert_eq!(seen, [(400.0, 60.0), (500.0, 60.0)]);
    let plain = read(ViewFit::default(), &[(600, 200)]);
    assert_eq!(plain, [(500.0, 60.0)]);
}

#[test]
fn the_pixel_the_game_reads_is_the_point_it_drew() {
    // Picking agrees with the picture: the ray under the mouse hits what is drawn there.
    let state = atlas_camera::CameraState::looking_at(
        Vec3::new(0.0, 0.0, 5.0),
        Vec3::ZERO,
        Vec3::Y,
        atlas_camera::Lens::default(),
    );
    let window = (600, 200);
    let [at] = read(fitted(), &[window])[..] else {
        return;
    };
    let (from, along) = fitted().ray(&state, window, at).unwrap();
    let on_plane = from + along * (-from.z / along.z);
    let shown = fitted().world_to_screen(&state, window, on_plane).unwrap();
    assert!((shown.0 - at.0).abs() < 1e-3 && (shown.1 - at.1).abs() < 1e-3);
    let right: Real = 1.0;
    assert!(on_plane.x > right, "right of the middle: {on_plane:?}");
}
