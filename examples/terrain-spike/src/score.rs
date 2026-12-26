//! What a picture is worth: how far its ground is from the true ground, in pixels, and where it
//! shows what is not there.

use atlas_jobs::JobSystem;
use atlas_math::Vec3;

use crate::field::Field;
use crate::reference::cast;
use crate::view::{View, NEAR};

/// The score of one picture.
#[derive(Clone, Copy, Debug, Default)]
pub struct Score {
    /// Pixels between the drawn ground and the true ground: 99.9 of 100 pixels are under it.
    pub error: f64,
    /// The largest of them.
    pub worst: f64,
    /// Pixels that show sky where the reference has ground.
    pub missing: usize,
    /// Pixels that show ground where the reference has sky.
    pub covered: usize,
    /// Error in distance, percent: 99 of 100 pixels are under it.
    pub distance: f64,
    /// Pixels that look through the ground.
    pub cracks: usize,
}

/// Metres to the ground in each pixel of a picture of `fs_distance`; infinite for the sky.
pub fn distances(picture: &[u8]) -> Vec<f32> {
    let pixels = picture.chunks_exact(4);
    pixels
        .map(|p| match u32::from_be_bytes([p[0], p[1], p[2], p[3]]) {
            0 => f32::INFINITY,
            far => (f64::from(far) / 524_288.0) as f32,
        })
        .collect()
}

/// For each pixel of ground, how many pixels it lies over (or, negative, under) the true ground
/// at the same place; not a number for the sky.
pub fn errors(field: &Field, view: &View, far: &[f32], jobs: &JobSystem) -> Vec<f32> {
    let width = view.size.0 as usize;
    let rows: Vec<&[f32]> = far.chunks_exact(width).collect();
    let rows = jobs.parallel_map(&rows, 8, |y, row| {
        let row = row.iter().enumerate().map(|(x, t)| {
            if t.is_infinite() {
                return f32::NAN;
            }
            let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
            let ray = view.direction(px, py) * f64::from(*t);
            let at = view.eye + ray;
            let off = at.y - field.height(at.x, at.z);
            let truth = ray - Vec3::Y * off;
            let scale = view.focal() / truth.dot(view.forward).max(NEAR);
            let dx = truth.dot(view.right) * scale + f64::from(view.size.0) * 0.5 - px;
            let dy = f64::from(view.size.1) * 0.5 - truth.dot(view.up) * scale - py;
            (dx.hypot(dy) * off.signum()) as f32
        });
        row.collect::<Vec<f32>>()
    });
    rows.concat()
}

/// The value that `part` of the values are not above; 0 without values.
pub fn quantile(mut values: Vec<f32>, part: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let at = ((values.len() - 1) as f64 * part) as usize;
    f64::from(*values.select_nth_unstable_by(at, f32::total_cmp).1)
}

/// Scores a picture; without a reference only `error`, `worst` and `cracks` are filled.
pub fn score(
    field: &Field,
    view: &View,
    far: &[f32],
    reference: Option<&[f32]>,
    jobs: &JobSystem,
) -> Score {
    let errors = errors(field, view, far, jobs);
    let sizes: Vec<f32> = errors
        .iter()
        .filter(|e| !e.is_nan())
        .map(|e| e.abs())
        .collect();
    let mut score = Score {
        worst: sizes.iter().copied().fold(0.0, f32::max).into(),
        error: quantile(sizes, 0.999),
        cracks: cracks(field, view, far, jobs),
        ..Score::default()
    };
    if let Some(reference) = reference {
        let mut off = Vec::new();
        for (drawn, truth) in far.iter().zip(reference) {
            match (drawn.is_finite(), truth.is_finite()) {
                (false, true) => score.missing += 1,
                (true, false) => score.covered += 1,
                (true, true) => off.push((drawn - truth).abs() / truth * 100.0),
                (false, false) => {}
            }
        }
        score.distance = quantile(off, 0.99);
    }
    score
}

/// Counts the pixels that look through the ground: nearer ground lies on two opposite sides
/// within four pixels, and the pixel is farther than the true ground there and two pixels around.
fn cracks(field: &Field, view: &View, far: &[f32], jobs: &JobSystem) -> usize {
    let (width, height) = (view.size.0 as usize, view.size.1 as usize);
    let rows: Vec<usize> = (4..height - 4).collect();
    let counts = jobs.parallel_map(&rows, 8, |_, y| {
        let through = |x: &usize| {
            let at = y * width + x;
            let limit = far[at].min(1.0e6) * 0.99;
            let nearer = |step: usize| {
                (1..=4).any(|k| far[at - k * step] < limit)
                    && (1..=4).any(|k| far[at + k * step] < limit)
            };
            let around = [[0.0, 0.0], [2.0, 0.0], [-2.0, 0.0], [0.0, 2.0], [0.0, -2.0]];
            (nearer(1) || nearer(width))
                && around.iter().all(|[i, j]| {
                    let dir = view.direction(*x as f64 + 0.5 + i, *y as f64 + 0.5 + j);
                    cast(field, view.eye, dir).is_some_and(|t| t < f64::from(limit))
                })
        };
        (4..width - 4).filter(through).count()
    });
    counts.iter().sum()
}
