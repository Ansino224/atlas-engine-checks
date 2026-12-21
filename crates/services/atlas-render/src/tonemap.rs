//! Exposure and tone mapping: from scene brightness to display brightness.
//!
//! Lighting produces *scene-referred* values: a white wall in sunlight is far above 1.0 while a
//! white wall in a shadow is far below it. A display can only show 0 to 1, and clamping loses
//! everything above 1 (the bright parts become flat white and the colours of highlights wash
//! out). The two steps here are applied at the end of the fragment shader:
//!
//! 1. **Exposure**: multiply by `2^ev`, as a camera does; each stop doubles or halves the light.
//! 2. **Tone mapping**: a curve that squeezes `0..infinity` into `0..1`, keeping dark values
//!    nearly linear and compressing bright ones smoothly instead of cutting them off.
//!
//! The functions here are the CPU reference of the shader's code, written in the same order of
//! operations, so the tests can compare what the GPU drew with what the formula says. Reinhard
//! and the ACES fit map each colour channel on its own (which slightly desaturates bright
//! colours); Neutral and `AgX` treat the colour as a whole.

/// The curve that maps scene brightness into `0..1`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToneMap {
    /// No curve: values above 1 are clamped by the target (the behaviour before tone mapping).
    #[default]
    None,
    /// `x / (1 + x)`: simple, never reaches 1, compresses highlights early.
    Reinhard,
    /// Narkowicz's fit of the ACES filmic curve: an S-shaped curve with a soft toe and shoulder,
    /// the common look of "cinematic" renders. A fit, not the full ACES pipeline; it shifts hues.
    Aces,
    /// Khronos PBR Neutral: colours up to about 0.8 stay as authored (minus a 0.04 offset),
    /// only the highlights are compressed and desaturated. The curve of the stylised looks.
    Neutral,
    /// `AgX` (Troy Sobotka), in the polynomial fit of Benjamin Wrensch: a log encoding and a
    /// sigmoid in an inset colour space, so bright saturated colours go to white without hue
    /// shifts. The base curve alone is flat and pale on purpose: a look goes over it.
    Agx,
    /// [`ToneMap::Agx`] with the *Punchy* look of the same publication (power 1.35, saturation
    /// 1.4, on the encoded value before the outset), which gives lit surfaces the contrast and
    /// the colour that were chosen for them. The curve of the realistic default look.
    AgxPunchy,
}

impl ToneMap {
    /// The number the shader switches on.
    pub(crate) fn shader_id(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Reinhard => 1.0,
            Self::Aces => 2.0,
            Self::Neutral => 3.0,
            Self::Agx => 4.0,
            Self::AgxPunchy => 5.0,
        }
    }
}

/// Exposure and tone curve applied at the end of shading.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Grade {
    /// The curve.
    pub tone_map: ToneMap,
    /// Exposure compensation in stops (EV): +1 doubles the brightness, -1 halves it.
    pub exposure_ev: f32,
    /// How far [`ToneMap::AgxPunchy`] lifts bright light towards white ([`agx_lifted`]): 0, the
    /// default, is the published curve; 1 the most it can. Read by no other curve.
    pub white_lift: f32,
}

impl Grade {
    /// The number the shader switches on: the curve, and the lift of the white in its fraction.
    pub(crate) fn shader_curve(&self) -> f32 {
        let lift = match self.tone_map {
            ToneMap::AgxPunchy => self.white_lift.clamp(0.0, 1.0) * MAX_LIFT,
            _ => 0.0,
        };
        self.tone_map.shader_id() + lift
    }
}

/// The part of its distance to white the brightest light keeps at the most: at a lift of 1 the
/// curve still rises to the end, so nothing clips.
const MAX_LIFT: f32 = 0.95; // fixed: below 1, so the fraction of the curve's number is the lift
/// Where the lift starts and where it is whole, on the encoded value of the curve.
const LIFT_RANGE: (f32, f32) = (0.55, 0.85); // fixed: over a lit mid grey (0.64), whole at twice a lit white; same constants in shader.wgsl

/// Named exposures in EV100, the scale of a light meter (the starting set of Bevy's
/// `Exposure` constants). Light intensities in Atlas are calibrated so that a sun of intensity
/// 1 is right at [`Exposure::Sunlight`]: the compensation of a preset is `15 - ev100` stops, so
/// a dimmer scene takes a lower EV100 and is drawn brighter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Exposure {
    /// Direct sunlight, EV100 15 (compensation 0).
    #[default]
    Sunlight,
    /// An overcast day, EV100 12.
    Overcast,
    /// Blender's default camera, EV100 9.7.
    Blender,
    /// A lit interior, EV100 7.
    Indoor,
}

impl Exposure {
    /// The preset in EV100.
    #[must_use]
    pub fn ev100(self) -> f32 {
        match self {
            Self::Sunlight => 15.0,
            Self::Overcast => 12.0,
            Self::Blender => 9.7,
            Self::Indoor => 7.0,
        }
    }

    /// The exposure compensation of the preset, in stops, for [`Grade::exposure_ev`].
    #[must_use]
    pub fn compensation(self) -> f32 {
        Self::Sunlight.ev100() - self.ev100()
    }
}

/// The factor exposure `ev` multiplies the light by: `2^ev`.
#[must_use]
pub fn exposure_scale(ev: f32) -> f32 {
    ev.exp2()
}

/// The lift of the white on the encoded value of the curve: the distance of the largest channel to
/// 1 shrinks by `lift` over the bright part of the range, smoothly, and the others keep their share
/// of it, so a lit white reads near white, a mid grey, a shadow and a colour's saturation stay,
/// and 1 is still 1.
fn lift_white(v: [f32; 3], lift: f32) -> [f32; 3] {
    let m = v[0].max(v[1]).max(v[2]);
    let t = ((m - LIFT_RANGE.0) / (LIFT_RANGE.1 - LIFT_RANGE.0)).clamp(0.0, 1.0);
    let raised = m + (1.0 - m) * (lift * (t * t * (3.0 - 2.0 * t)));
    let scale = raised / m.max(1.0e-6);
    v.map(|c| c * scale)
}

/// [`agx_punchy`] with the white lifted by `lift` ([`Grade::white_lift`]).
#[must_use]
pub fn agx_lifted(color: [f32; 3], lift: f32) -> [f32; 3] {
    let lift = lift.clamp(0.0, 1.0) * MAX_LIFT;
    agx_display(lift_white(agx_look(color), lift))
}

/// Applies a tone curve to a linear colour (after exposure). The result is in `0..=1` for the
/// filmic curves; [`ToneMap::None`] returns the colour unchanged.
#[must_use]
pub fn tone_map(color: [f32; 3], curve: ToneMap) -> [f32; 3] {
    let map = |c: f32| match curve {
        ToneMap::Reinhard => c / (1.0 + c),
        ToneMap::Aces => {
            let numerator = c * (2.51 * c + 0.03);
            let denominator = c * (2.43 * c + 0.59) + 0.14;
            (numerator / denominator).clamp(0.0, 1.0)
        }
        ToneMap::None | ToneMap::Neutral | ToneMap::Agx | ToneMap::AgxPunchy => c,
    };
    match curve {
        ToneMap::Neutral => neutral(color),
        ToneMap::Agx => agx(color),
        ToneMap::AgxPunchy => agx_punchy(color),
        _ => color.map(map),
    }
}

/// Khronos PBR Neutral, from the definition in the Khronos `ToneMapping` repository
/// (`PBR_Neutral/README.md`): `F90 = 0.04`, `Ks = 0.8 - F90`, `Kd = 0.15`; an offset `f` from the
/// smallest channel, then above `Ks` the peak is compressed and the colour mixed towards it.
#[must_use]
pub fn neutral(color: [f32; 3]) -> [f32; 3] {
    const F90: f32 = 0.04; // fixed: F90 of the published definition
    const START: f32 = 0.8 - F90; // fixed: Ks of the published definition
    const DESATURATION: f32 = 0.15; // fixed: Kd of the published definition
    let x = color[0].min(color[1]).min(color[2]);
    let offset = if x < 2.0 * F90 {
        x - x * x / (4.0 * F90)
    } else {
        F90
    };
    let c = color.map(|v| v - offset);
    let peak = c[0].max(c[1]).max(c[2]);
    if peak < START {
        return c;
    }
    let d = 1.0 - START;
    let new_peak = 1.0 - d * d / (peak + d - START);
    let g = 1.0 - 1.0 / (DESATURATION * (peak - new_peak) + 1.0);
    c.map(|v| {
        let scaled = v * new_peak / peak;
        scaled + (new_peak - scaled) * g
    })
}

/// The `AgX` inset matrix, by columns.
const AGX_INSET: [[f32; 3]; 3] = [
    [0.842_479_06, 0.042_328_242, 0.042_375_655],
    [0.078_433_6, 0.878_468_6, 0.078_433_6],
    [0.079_223_745, 0.079_166_13, 0.879_143],
]; // fixed: the constants of the published fit
/// The `AgX` outset matrix (the inverse of the inset), by columns.
const AGX_OUTSET: [[f32; 3]; 3] = [
    [1.196_879, -0.052_896_852, -0.052_971_635],
    [-0.098_020_88, 1.151_903_1, -0.098_043_45],
    [-0.099_029_74, -0.098_961_18, 1.151_073_7],
]; // fixed: the constants of the published fit
/// The bottom of the log encoding, stops: `log2(0.18) - 10`.
const AGX_MIN_EV: f32 = -12.473_93; // fixed: the published fit
/// The top of the log encoding, stops: `log2(0.18) + 6.5`.
const AGX_MAX_EV: f32 = 4.026_069; // fixed: the published fit

fn by_columns(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|row| m[0][row] * v[0] + m[1][row] * v[1] + m[2][row] * v[2])
}

/// The sixth-order polynomial fit of the `AgX` default contrast sigmoid.
fn agx_contrast(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x
        - 0.002_32
}

/// `AgX`: the inset matrix, a log2 encoding of the range `log2(0.18) - 10` to `+ 6.5`, the
/// contrast sigmoid, the outset matrix and the display power 2.2 undone (the target encodes the
/// result as sRGB). The result is clamped to `0..=1`.
#[must_use]
pub fn agx(color: [f32; 3]) -> [f32; 3] {
    agx_display(agx_encoded(color))
}

/// The inset, the log encoding and the sigmoid of [`agx`]: where a look is applied.
fn agx_encoded(color: [f32; 3]) -> [f32; 3] {
    by_columns(&AGX_INSET, color).map(|v| {
        let ev = v.max(1.0e-10).log2().clamp(AGX_MIN_EV, AGX_MAX_EV);
        agx_contrast((ev - AGX_MIN_EV) / (AGX_MAX_EV - AGX_MIN_EV))
    })
}

/// The outset and the display power of [`agx`].
fn agx_display(encoded: [f32; 3]) -> [f32; 3] {
    by_columns(&AGX_OUTSET, encoded).map(|v| v.max(0.0).powf(2.2).min(1.0))
}

/// The power of the *Punchy* look.
const PUNCHY_POWER: f32 = 1.35; // fixed: the published look
/// The saturation of the *Punchy* look.
const PUNCHY_SATURATION: f32 = 1.4; // fixed: the published look

/// [`agx`] with the *Punchy* look: the encoded value to a power, then its distance from the
/// Rec. 709 luma times a saturation.
#[must_use]
pub fn agx_punchy(color: [f32; 3]) -> [f32; 3] {
    agx_display(agx_look(color))
}

/// The encoded value of [`agx_punchy`], where the lift of the white is applied.
fn agx_look(color: [f32; 3]) -> [f32; 3] {
    let v = agx_encoded(color).map(|v| v.max(0.0).powf(PUNCHY_POWER));
    let luma = 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
    v.map(|c| luma + PUNCHY_SATURATION * (c - luma))
}
