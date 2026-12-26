//! Cameras: the twelve measured views and the walk.

use atlas_math::Vec3;

use crate::field::Field;

/// Distance of the near plane in metres.
// fixed: closer than the ground is to a standing eye
pub const NEAR: f64 = 0.1;

/// A camera and its picture.
#[derive(Clone, Copy)]
pub struct View {
    /// Where the camera is, in metres.
    pub eye: Vec3,
    /// To the right of the picture.
    pub right: Vec3,
    /// To the top of the picture.
    pub up: Vec3,
    /// Into the picture.
    pub forward: Vec3,
    /// Width and height in pixels.
    pub size: (u32, u32),
}

/// A box with sides along the axes: its lowest and highest corner.
#[derive(Clone, Copy)]
pub struct Bounds {
    /// Lowest corner.
    pub low: Vec3,
    /// Highest corner.
    pub high: Vec3,
}

impl Bounds {
    /// The box of block (`bx`, `bz`) of a level of the field.
    pub fn of_block(field: &Field, level: usize, bx: usize, bz: usize) -> Self {
        let size = (crate::field::BLOCK << level) as f64;
        let [low, high] = field.span(level, bx, bz);
        let (x, z) = (bx as f64 * size, bz as f64 * size);
        Self {
            low: Vec3::new(x, low, z),
            high: Vec3::new(x + size, high, z + size),
        }
    }

    /// Metres from a point to the nearest point of the box.
    pub fn distance(&self, point: Vec3) -> f64 {
        (point.clamp(self.low, self.high) - point).length()
    }
}

impl View {
    /// A camera that looks along `yaw` (0 is +z) and `pitch` degrees (negative is down).
    pub fn new(eye: Vec3, yaw: f64, pitch: f64, size: (u32, u32)) -> Self {
        let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
        let flat = Vec3::new(yaw.sin(), 0.0, yaw.cos());
        let forward = flat * pitch.cos() + Vec3::Y * pitch.sin();
        let right = forward.cross(Vec3::Y).normalize();
        Self {
            eye,
            right,
            up: right.cross(forward),
            forward,
            size,
        }
    }

    /// Pixels a thing of one metre covers at one metre: 60 degrees from bottom to top.
    pub fn focal(&self) -> f64 {
        f64::from(self.size.1) * 0.5 * 3.0_f64.sqrt()
    }

    /// The direction (length 1) through a point of the picture, in pixels from its top left.
    pub fn direction(&self, x: f64, y: f64) -> Vec3 {
        let (w, h) = (f64::from(self.size.0), f64::from(self.size.1));
        let f = self.focal();
        (self.forward + self.right * ((x - w * 0.5) / f) - self.up * ((y - h * 0.5) / f))
            .normalize()
    }

    /// Whether any of the box may be in the picture.
    pub fn sees(&self, bounds: &Bounds) -> bool {
        let half = (f64::from(self.size.0) * 0.5, f64::from(self.size.1) * 0.5);
        let f = self.focal();
        [
            self.forward * half.0 + self.right * f,
            self.forward * half.0 - self.right * f,
            self.forward * half.1 + self.up * f,
            self.forward * half.1 - self.up * f,
        ]
        .iter()
        .all(|n| {
            let far = Vec3::new(
                if n.x > 0.0 {
                    bounds.high.x
                } else {
                    bounds.low.x
                },
                if n.y > 0.0 {
                    bounds.high.y
                } else {
                    bounds.low.y
                },
                if n.z > 0.0 {
                    bounds.high.z
                } else {
                    bounds.low.z
                },
            );
            n.dot(far - self.eye) >= 0.0
        })
    }
}

/// The twelve measured views: four from a standing eye, four from a low flight and four from a
/// high one.
pub fn views(field: &Field, size: (u32, u32)) -> Vec<(String, View)> {
    let side = field.cells() as f64;
    let spots = [
        (0.12, 0.17, 45.0),
        (0.81, 0.23, 300.0),
        (0.67, 0.78, 200.0),
        (0.31, 0.62, 120.0),
    ];
    let kinds = [
        ("stand", 1.7, -4.0),
        ("low", 60.0, -10.0),
        ("high", 400.0, -28.0),
    ];
    let mut views = Vec::new();
    for (kind, above, pitch) in kinds {
        for (i, (x, z, yaw)) in spots.iter().enumerate() {
            let (x, z) = (x * side, z * side);
            let eye = Vec3::new(x, field.height(x, z) + above, z);
            views.push((
                format!("{kind} {}", i + 1),
                View::new(eye, *yaw, pitch, size),
            ));
        }
    }
    views
}

/// Step `step` of a walk at eye height: a quarter of a metre a step (15 m/s at 60 pictures a
/// second).
pub fn walk(field: &Field, step: usize, size: (u32, u32)) -> View {
    let side = field.cells() as f64;
    let (dx, dz) = (0.6, 0.8);
    let far = step as f64 * 0.25;
    let (x, z) = (side * 0.37 + dx * far, side * 0.41 + dz * far);
    let eye = Vec3::new(x, field.height(x, z) + 1.7, z);
    View::new(eye, 36.87, -4.0, size)
}
