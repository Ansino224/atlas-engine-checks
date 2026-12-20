//! The director: of the cameras that want to be seen, the one with the highest priority is
//! live; when the live camera changes, the output blends from where the camera is to the new
//! one, so a switch never pops, even in the middle of another blend.

use atlas_math::Real;

use crate::lens::CameraState;

/// A camera that wants to be seen this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    /// Its identity, the same every tick (on equal priorities the lower key wins).
    pub key: u64,
    /// Higher is seen first.
    pub priority: i64,
    /// Where it is this tick.
    pub state: CameraState,
}

/// The part of a step under which the rest of a blend counts as over.
const END_SLIVER: Real = 1e-6; // fixed: far above the rounding of a sum of steps, far below a step

#[derive(Clone, Copy, Debug, PartialEq)]
struct Blend {
    from: CameraState,
    elapsed: Real,
}

/// Picks the live camera and blends between them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CameraDirector {
    blend_seconds: Real,
    live: Option<u64>,
    output: Option<CameraState>,
    blend: Option<Blend>,
}

impl CameraDirector {
    /// A director whose switches blend over `blend_seconds` (0 or less: a cut).
    #[must_use]
    pub fn new(blend_seconds: Real) -> Self {
        Self {
            blend_seconds,
            ..Self::default()
        }
    }

    /// The ease of a blend: smoothstep, `3t^2 - 2t^3`, with `t` limited to `0..=1`.
    #[must_use]
    pub fn ease(t: Real) -> Real {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// One tick of `dt` seconds: the live camera is the candidate with the highest priority (the
    /// lower key on a tie). When it is not the one of the previous tick, a blend starts from the
    /// previous output; the output is the blend, or the live camera once the blend is over.
    /// `None` when there is no candidate (the last output is kept for the next switch).
    pub fn update(&mut self, candidates: &[Candidate], dt: Real) -> Option<CameraState> {
        let best = candidates
            .iter()
            .max_by(|a, b| a.priority.cmp(&b.priority).then_with(|| b.key.cmp(&a.key)))?;
        if self.live != Some(best.key) {
            self.blend = match (self.live, self.output) {
                (Some(_), Some(from)) if self.blend_seconds > 0.0 => {
                    Some(Blend { from, elapsed: 0.0 })
                }
                _ => None,
            };
            self.live = Some(best.key);
        }
        let output = match self.blend.as_mut() {
            Some(blend) => {
                blend.elapsed += dt;
                // A sum of steps falls a rounding short of the blend time: a blend whose rest is
                // below a sliver of one step is over.
                let done = blend.elapsed >= self.blend_seconds - dt * END_SLIVER;
                let t = if done {
                    1.0
                } else {
                    blend.elapsed / self.blend_seconds
                };
                let state = blend.from.blend(&best.state, Self::ease(t));
                if done {
                    self.blend = None;
                }
                state
            }
            None => best.state,
        };
        self.output = Some(output);
        Some(output)
    }

    /// The key of the live camera.
    #[must_use]
    pub fn live(&self) -> Option<u64> {
        self.live
    }

    /// Whether a blend is in progress.
    #[must_use]
    pub fn blending(&self) -> bool {
        self.blend.is_some()
    }
}
