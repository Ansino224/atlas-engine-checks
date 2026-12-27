//! The `Environment` component: the look of a scene's light as data (package LK-0 of the
//! [stylised graphics research](../../../../docs/design/strategy/research/stylized-and-basic-graphics.md)).
//! The name is not `Look`: `Look` is the appearance of one entity (a coloured primitive).
//!
//! One entity of a scene carries it. Its [`Default`] is the *Default* look, the preset that new
//! projects (`atlas new`) and the Studio's "add environment" command write: a gradient sky,
//! ambient light from the sky, the haze and the ground, a sun with its disc and halo at 60
//! degrees on an azimuth off the axes, the ground below the horizon, the sunlight exposure, the `AgX` curve and a light distance fog. A scene without it draws
//! as the engine API always did (no sky, constant ambient, no curve).
//!
//! In a scene document it is a struct, for example
//! `Environment: { sky_zenith: [0.3, 0.45, 0.75], ..., tone_curve: "agx" }`.

/// The light, sky, exposure and fog of a scene. Colours are linear `r g b`.
#[derive(Clone, Debug, PartialEq)]
pub struct Environment {
    /// The sky straight up; also the ambient light from above.
    pub sky_zenith: Vec<f32>,
    /// The sky at eye level; also the fog colour.
    pub sky_horizon: Vec<f32>,
    /// The ambient light from below that no sun gives (the drawn ground is `ground_color`).
    pub sky_ground: Vec<f32>,
    /// How strong the hemisphere ambient is (0 is none).
    pub ambient: f32,
    /// The sun's height above the horizon, degrees.
    pub sun_altitude: f32,
    /// The sun's compass direction, degrees from `-Z` (ahead of the default view) towards `+X`.
    pub sun_azimuth: f32,
    /// The colour of the sun.
    pub sun_color: Vec<f32>,
    /// The sun's intensity (1 is a clear day at the `sunlight` exposure).
    pub sun_intensity: f32,
    /// The exposure preset: `sunlight`, `overcast`, `blender` or `indoor`.
    pub exposure: String,
    /// Stops added to the exposure preset.
    pub exposure_offset: f32,
    /// The tone curve: `none`, `reinhard`, `aces`, `neutral` or `agx`.
    pub tone_curve: String,
    /// Where the fog starts, metres from the camera.
    pub fog_start: f32,
    /// Where the fog hides everything; at or below `fog_start` there is no fog.
    pub fog_end: f32,
    /// The colour of the ground drawn below the horizon where no floor is, lit by the sun and the
    /// sky as a level floor of that colour is: the average colour of the scene's ground.
    pub ground_color: Vec<f32>,
    /// How much of the sunlight on that ground lights the surfaces that face it (1 is an open,
    /// bright plain; under things the ground is in their shade).
    pub ground_bounce: f32,
    /// The light the haze scatters, as a share of the sun's light on level ground.
    pub sky_haze: f32,
    /// How much brighter the ambient light is on the sun's side, and dimmer on the other
    /// (0 is the same all round), so the shadowed sides of a thing read apart.
    pub ambient_shape: f32,
    /// How far below the horizon the ground goes into the haze, degrees; 0 is a sharp horizon.
    pub horizon_haze: f32,
    /// The width of the sun's disc, degrees (the real one is half a degree); 0 draws none.
    pub sun_size: f32,
    /// How strong the glow round the sun is; 0 draws none.
    pub sun_halo: f32,
    /// How far the `agx` curve lifts bright light towards white (0 is the published curve, 1 the
    /// most it can).
    pub white_lift: f32,
}
atlas_reflect::reflect!(Environment: Persisted {
    sky_zenith: Vec<f32> [default(vec![0.05, 0.20, 0.65])],
    sky_horizon: Vec<f32> [default(vec![0.40, 0.58, 0.85])],
    sky_ground: Vec<f32> [default(vec![0.16, 0.13, 0.10])],
    ambient: f32 [range(0.0, 100.0), default(0.4)],
    sun_altitude: f32 [range(-90.0, 90.0), step(0.5), unit("deg"), default(60.0)],
    sun_azimuth: f32 [range(-360.0, 360.0), step(0.5), unit("deg"), default(150.0)],
    sun_color: Vec<f32> [default(vec![1.0, 0.95, 0.88])],
    sun_intensity: f32 [range(0.0, 1.0e3), default(1.6)],
    exposure: String [default("sunlight".to_owned())],
    exposure_offset: f32 [range(-20.0, 20.0), step(0.1), unit("EV")],
    tone_curve: String [default("agx".to_owned())],
    fog_start: f32 [range(0.0, 1.0e7), step(0.1), unit("m"), default(30.0)],
    fog_end: f32 [range(0.0, 1.0e7), step(0.1), unit("m"), default(400.0)],
    ground_color: Vec<f32> [default(vec![0.22, 0.215, 0.20])],
    ground_bounce: f32 [range(0.0, 1.0), step(0.01), default(0.6)],
    sky_haze: f32 [range(0.0, 2.0), step(0.01), default(0.3)],
    ambient_shape: f32 [range(0.0, 1.0), step(0.01), default(0.35)],
    horizon_haze: f32 [range(0.0, 45.0), step(0.1), unit("deg"), default(2.0)],
    sun_size: f32 [range(0.0, 45.0), step(0.1), unit("deg"), default(1.2)],
    sun_halo: f32 [range(0.0, 10.0), step(0.01), default(0.35)],
    white_lift: f32 [range(0.0, 1.0), step(0.01), default(0.6)]
});

impl Default for Environment {
    /// The *Default* look (realistic default: `AgX`). Our own values, tuned on the reference
    /// picture of `atlas-scene-render`; the shape follows Godot's preview environment (sun at
    /// 60 degrees, an azimuth off the axes, a blue zenith over a warm dark ground).
    fn default() -> Self {
        Self {
            sky_zenith: vec![0.05, 0.20, 0.65],
            sky_horizon: vec![0.40, 0.58, 0.85],
            sky_ground: vec![0.16, 0.13, 0.10],
            ambient: 0.4,
            sun_altitude: 60.0,
            sun_azimuth: 150.0,
            sun_color: vec![1.0, 0.95, 0.88],
            sun_intensity: 1.6,
            exposure: "sunlight".to_owned(),
            exposure_offset: 0.0,
            tone_curve: "agx".to_owned(),
            fog_start: 30.0,
            fog_end: 400.0,
            ground_color: vec![0.22, 0.215, 0.20],
            ground_bounce: 0.6,
            sky_haze: 0.3,
            ambient_shape: 0.35,
            horizon_haze: 2.0,
            sun_size: 1.2,
            sun_halo: 0.35,
            white_lift: 0.6,
        }
    }
}

impl Environment {
    /// The stylised form of the default look: the Neutral curve, which keeps authored colours,
    /// a softer sun and more ambient.
    #[must_use]
    pub fn stylised() -> Self {
        Self {
            ambient: 0.6,
            sun_intensity: 1.0,
            tone_curve: "neutral".to_owned(),
            ..Self::default()
        }
    }
}
