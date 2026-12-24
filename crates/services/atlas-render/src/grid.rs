//! The ground grid pass: what it draws and how its levels follow the camera distance. The lines
//! are shaded on a quad (see `grid.wgsl`), so they stay one pixel wide at any distance and fade
//! out instead of flickering.

use atlas_math::{Real, Vec3};

use crate::Camera;

/// The default colour of the grid lines (linear): dark, for light floors.
const LINE: [f32; 3] = [0.012, 0.013, 0.016]; // fixed: nearly black, a little cool
/// The default alpha of the grid lines.
const LINE_ALPHA: f32 = 0.28; // fixed: a hint on a lit floor, never a competitor of the scene
/// The default colour of the light edge of a line (linear), for dark floors.
const EDGE: [f32; 3] = [0.75, 0.78, 0.84]; // fixed: nearly white, a little cool
/// The default alpha of the light edge.
const EDGE_ALPHA: f32 = 0.07; // fixed: reads on a black floor, hardly shows on a lit one
/// What is left of the lines far from the focus (four of its radii away, `AWAY_AT` of grid.wgsl).
const AWAY: f32 = 0.45; // fixed: still a grid, under half of the focus's
/// The default alpha of the axis lines (70 percent).
const AXIS_ALPHA: f32 = 0.7; // fixed: the axes read first
/// Linear form of `#e5534b`, the x axis.
const X_AXIS: [f32; 3] = [0.783, 0.087, 0.071]; // fixed: viewport token
/// Linear form of `#4f8fe0`, the z axis.
const Z_AXIS: [f32; 3] = [0.078, 0.275, 0.745]; // fixed: viewport token
/// The default fade distance as a multiple of the view distance.
const FADE_PER_DISTANCE: Real = 8.0; // fixed: the grid reaches well past the target
/// Floats of the uniform block of the grid shader.
pub(crate) const PARAM_FLOATS: usize = 32; // fixed: eight vec4

/// The decades the grid draws for a view distance: a finest cell size and the weights of the
/// finest and the coarsest of three levels (the middle one is always full).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridLevels {
    /// The cell size of the finest level, metres; the others are ten and a hundred times it.
    pub step: Real,
    /// How strongly the finest level shows, `0..=1`.
    pub fine: f32,
    /// How strongly the coarsest level shows, `0..=1`.
    pub coarse: f32,
}

/// The levels for a view `distance` metres away. Within a decade the finest level fades out and
/// the coarsest fades in linearly, so the picture is continuous where the decade changes.
#[must_use]
pub fn grid_levels(distance: Real) -> GridLevels {
    let distance = if distance.is_finite() && distance > 1.0e-9 {
        distance
    } else {
        1.0
    };
    let mut decade = 1.0;
    while distance >= decade * 10.0 {
        decade *= 10.0;
    }
    while distance < decade {
        decade /= 10.0;
    }
    let across = ((distance - decade) / (9.0 * decade)).clamp(0.0, 1.0);
    GridLevels {
        step: decade / 10.0,
        fine: (1.0 - across) as f32,
        coarse: across as f32,
    }
}

/// The grid for one frame (see [`crate::Renderer::set_grid`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    /// The cell size of the finest level, metres.
    pub step: Real,
    /// How strongly the finest level shows, `0..=1`.
    pub fine: f32,
    /// How strongly the coarsest level shows, `0..=1`.
    pub coarse: f32,
    /// The distance from the camera, metres, where the grid has faded out.
    pub fade_distance: Real,
    /// Linear colour of the lines.
    pub line: [f32; 3],
    /// Alpha of the lines.
    pub line_alpha: f32,
    /// Linear colour of the light edge along each line, which reads where the line does not.
    pub edge: [f32; 3],
    /// Alpha of that edge.
    pub edge_alpha: f32,
    /// Linear colour of the x axis (the line along x at z = 0).
    pub x_axis: [f32; 3],
    /// Linear colour of the z axis (the line along z at x = 0).
    pub z_axis: [f32; 3],
    /// Alpha of both axis lines.
    pub axis_alpha: f32,
    /// Where the lines are strongest (what is worked on) and how far round it, metres; `None`: the
    /// same everywhere.
    pub focus: Option<(Vec3, Real)>,
}

impl Grid {
    /// The grid for a camera `distance` metres from what it looks at, with the default colours.
    #[must_use]
    pub fn new(distance: Real) -> Self {
        let levels = grid_levels(distance);
        Self {
            step: levels.step,
            fine: levels.fine,
            coarse: levels.coarse,
            fade_distance: distance.max(1.0e-3) * FADE_PER_DISTANCE,
            line: LINE,
            line_alpha: LINE_ALPHA,
            edge: EDGE,
            edge_alpha: EDGE_ALPHA,
            x_axis: X_AXIS,
            z_axis: Z_AXIS,
            axis_alpha: AXIS_ALPHA,
            focus: None,
        }
    }

    /// The uniform block for `camera`: the camera-relative height of the plane, the
    /// phase of the cells and the camera-relative axes, all reduced in the engine precision first.
    pub(crate) fn params(&self, camera: &Camera, half_side: Real) -> [f32; PARAM_FLOATS] {
        let eye = camera.position;
        let steep = (camera.rotation * Vec3::NEG_Z).y.abs() as f32;
        let cell = self.step * 100.0;
        let phase = |v: Real| v.rem_euclid(cell);
        // Camera-relative, with the width of the falloff; a radius of 0 has none.
        let (near, reach, least) = self.focus.map_or((eye, 0.0, 1.0), |(at, radius)| {
            (at, radius.max(1.0e-3), AWAY)
        });
        let rgba = |c: [f32; 3]| [c[0], c[1], c[2], 1.0];
        let mut out = [0.0_f32; PARAM_FLOATS];
        let blocks = [
            [(-eye.y) as f32, self.step as f32, self.fine, self.coarse],
            [
                self.fade_distance as f32,
                half_side as f32,
                self.axis_alpha,
                self.line_alpha,
            ],
            [
                phase(eye.x) as f32,
                phase(eye.z) as f32,
                (-eye.x) as f32,
                (-eye.z) as f32,
            ],
            rgba(self.line),
            [self.x_axis[0], self.x_axis[1], self.x_axis[2], steep],
            rgba(self.z_axis),
            [self.edge[0], self.edge[1], self.edge[2], self.edge_alpha],
            [
                (near.x - eye.x) as f32,
                (near.z - eye.z) as f32,
                reach as f32,
                least,
            ],
        ];
        for (i, block) in blocks.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(block);
        }
        out
    }
}
