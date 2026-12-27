//! How a camera's view follows the shape of the window: which angle of the lens stays
//! ([`FovFit`]), the bars outside the range of aspects a game supports ([`Picture`]), and the two
//! ways between the world and a pixel ([`ViewFit::world_to_screen`], [`ViewFit::ray`]), which
//! use the same view and the same bars, so what is picked is what is drawn.

use atlas_math::{det, Real, Vec3};

use crate::{CameraState, Lens};

/// Which angle of a lens stays when the window is not at the reference aspect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FovFit {
    /// The vertical one: a wider window shows more to the sides, a narrower one cuts them.
    #[default]
    Vertical,
    /// The view at the reference aspect stays whole: a wider window shows more to the sides, a
    /// narrower one more above and below.
    Fit,
    /// The horizontal one at the reference aspect: a wider window cuts above and below.
    Horizontal,
}

impl FovFit {
    /// Every fit.
    pub const ALL: [Self; 3] = [Self::Vertical, Self::Fit, Self::Horizontal]; // fixed: every variant

    /// The name the settings write (`vertical`, `fit`, `horizontal`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Vertical => "vertical",
            Self::Fit => "fit",
            Self::Horizontal => "horizontal",
        }
    }

    /// The fit with this [`FovFit::name`].
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|fit| fit.name() == name)
    }
}

/// The part of a window the game is drawn into, in pixels; the rest is black bars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

impl Picture {
    /// The whole of a window, with no bars.
    #[must_use]
    pub const fn whole(window: (u32, u32)) -> Self {
        Self {
            x: 0,
            y: 0,
            width: window.0,
            height: window.1,
        }
    }

    /// Width and height.
    #[must_use]
    pub const fn size(self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Width over height (1 for an empty picture).
    #[must_use]
    pub fn aspect(self) -> f64 {
        if self.width == 0 || self.height == 0 {
            return 1.0;
        }
        f64::from(self.width) / f64::from(self.height)
    }
}

/// How the view of a run follows the shape of its window. The default keeps the vertical angle
/// and has no bars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewFit {
    /// Which angle of the lens stays.
    pub fov: FovFit,
    /// The width over height the lens was chosen at (above 0).
    pub reference_aspect: f64,
    /// The narrowest picture, width over height: a narrower window has bars above and below.
    /// 0 is no limit.
    pub aspect_min: f64,
    /// The widest picture: a wider window has bars at the sides. 0 is no limit.
    pub aspect_max: f64,
}

impl Default for ViewFit {
    fn default() -> Self {
        Self {
            fov: FovFit::Vertical,
            reference_aspect: 16.0 / 9.0,
            aspect_min: 0.0,
            aspect_max: 0.0,
        }
    }
}

/// `long` shortened so that it is `ratio` times `short`, at least one pixel.
fn shortened(short: u32, ratio: f64, long: u32) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a cast to an integer saturates, and the clamp keeps it inside the window"
    )]
    let side = (f64::from(short) * ratio).round() as u32;
    side.clamp(1, long)
}

/// `Real` in either precision as `f64`, for the `det` functions.
fn wide(x: impl Into<f64>) -> f64 {
    x.into()
}

impl ViewFit {
    /// Where the game is drawn in a window of this size: all of it inside the range of aspects,
    /// else the largest centred part at the end of the range.
    #[must_use]
    pub fn picture(&self, window: (u32, u32)) -> Picture {
        let (w, h) = window;
        let whole = Picture::whole(window);
        if w == 0 || h == 0 {
            return whole;
        }
        if self.aspect_max > 0.0 && whole.aspect() > self.aspect_max {
            let width = shortened(h, self.aspect_max, w);
            return Picture {
                x: (w - width) / 2,
                width,
                ..whole
            };
        }
        if self.aspect_min > 0.0 && whole.aspect() < self.aspect_min {
            let height = shortened(w, 1.0 / self.aspect_min, h);
            return Picture {
                y: (h - height) / 2,
                height,
                ..whole
            };
        }
        whole
    }

    /// How many times taller than its lens says the view is at `aspect`.
    fn taller(&self, aspect: f64) -> f64 {
        let across = self.reference_aspect / aspect;
        match self.fov {
            FovFit::Vertical => 1.0,
            FovFit::Fit => across.max(1.0),
            FovFit::Horizontal => across,
        }
    }

    /// The vertical angle a view of `fov_y` radians has at `aspect` (width over height).
    #[must_use]
    #[expect(
        clippy::float_cmp,
        reason = "a view that is no taller is left as it is"
    )]
    pub fn fov_y(&self, fov_y: Real, aspect: f64) -> Real {
        let taller = self.taller(aspect);
        if taller == 1.0 {
            return fov_y;
        }
        (2.0 * det::atan(det::tan(wide(fov_y) / 2.0) * taller)) as Real
    }

    /// The height a flat view of `height` units has at `aspect` (width over height).
    #[must_use]
    pub fn ortho_height(&self, height: Real, aspect: f64) -> Real {
        height * self.taller(aspect) as Real
    }

    /// `lens` as it is drawn at `aspect` (width over height).
    #[must_use]
    pub fn lens(&self, lens: Lens, aspect: f64) -> Lens {
        match lens {
            Lens::Perspective { fov_y, near, far } => Lens::Perspective {
                fov_y: self.fov_y(fov_y, aspect),
                near,
                far,
            },
            Lens::Orthographic { height, near, far } => Lens::Orthographic {
                height: self.ortho_height(height, aspect),
                near,
                far,
            },
        }
    }

    /// Half the height of the view of `camera` in a picture of `aspect`: at one unit in front of
    /// it for a perspective lens (`true`), at any distance for a flat one.
    fn half_height(&self, camera: &CameraState, aspect: f64) -> (Real, bool) {
        match self.lens(camera.lens, aspect) {
            Lens::Perspective { fov_y, .. } => (det::tan(wide(fov_y) / 2.0) as Real, true),
            Lens::Orthographic { height, .. } => (height / 2.0, false),
        }
    }

    /// Where `camera` draws the world point `point` in a window of this size, in pixels from the
    /// top left corner of the [`ViewFit::picture`]: the numbers of the mouse position a game
    /// reads and of its interface. A point beside the view is outside the picture's size; `None`
    /// for one behind the camera and for a window with no pixels.
    #[must_use]
    pub fn world_to_screen(
        &self,
        camera: &CameraState,
        window: (u32, u32),
        point: Vec3,
    ) -> Option<(f64, f64)> {
        let picture = self.picture(window);
        if picture.width == 0 || picture.height == 0 {
            return None;
        }
        let aspect = picture.aspect();
        let local = camera.rotation.inverse() * (point - camera.position);
        if local.z >= 0.0 {
            return None;
        }
        let (half, narrows) = self.half_height(camera, aspect);
        let half = wide(if narrows { half * -local.z } else { half });
        let across = wide(local.x) / (half * aspect);
        let up = wide(local.y) / half;
        Some((
            f64::midpoint(1.0, across) * f64::from(picture.width),
            (1.0 - up) / 2.0 * f64::from(picture.height),
        ))
    }

    /// The ray under the pixel `at` of the picture of a window of this size (the mouse position
    /// a game reads): where it starts and its direction, one unit long. The inverse of
    /// [`ViewFit::world_to_screen`]; `None` for a window with no pixels.
    #[must_use]
    pub fn ray(
        &self,
        camera: &CameraState,
        window: (u32, u32),
        at: (f64, f64),
    ) -> Option<(Vec3, Vec3)> {
        let picture = self.picture(window);
        if picture.width == 0 || picture.height == 0 {
            return None;
        }
        let aspect = picture.aspect();
        let (half, narrows) = self.half_height(camera, aspect);
        let across = at.0 / f64::from(picture.width) * 2.0 - 1.0;
        let up = 1.0 - at.1 / f64::from(picture.height) * 2.0;
        let on_plane = Vec3::new((across * aspect) as Real * half, up as Real * half, 0.0);
        let (from, along) = if narrows {
            (Vec3::ZERO, on_plane + Vec3::NEG_Z)
        } else {
            (on_plane, Vec3::NEG_Z)
        };
        Some((
            camera.position + camera.rotation * from,
            (camera.rotation * along).normalize(),
        ))
    }
}
