//! The viewport camera as pure data: a target, a distance and two angles (an orbit camera),
//! with the field of view and the clip planes. Orbit, pan, dolly, fly, frame and reset are
//! plain functions of the state, so a script and a test drive it exactly.

use atlas_math::{Aabb, Ray, Vec3};
use atlas_render::Camera;

use super::gizmo::Axis;

/// Radians of orbit per logical pixel of drag.
pub const ORBIT_PER_PX: f64 = 0.01; // fixed: a 300 px drag turns about 170 degrees
/// Radians a look turns per logical pixel of drag.
pub const LOOK_PER_PX: f64 = 0.005; // fixed: half the orbit: the whole view turns, not one thing
/// The highest and lowest pitch, radians (just short of straight up or down).
pub const PITCH_LIMIT: f64 = 1.55; // fixed: about 88.8 degrees keeps the view's up axis defined
/// The distance factor of one wheel line toward the target.
pub const DOLLY_PER_LINE: f64 = 0.9; // fixed: ten percent closer per line
/// The closest the camera comes to its target, metres.
pub const MIN_DISTANCE: f64 = 0.05; // fixed: a few centimetres
/// The farthest the camera goes from its target, metres.
pub const MAX_DISTANCE: f64 = 1.0e6; // fixed: a thousand kilometres
/// Extra room around framed bounds.
pub const FRAME_MARGIN: f64 = 1.1; // fixed: ten percent around the selection
/// The yaw of a reset view, radians.
pub const HOME_YAW: f64 = std::f64::consts::FRAC_PI_4; // fixed: 45 degrees, looking across x and z
/// The pitch of a reset view, radians.
pub const HOME_PITCH: f64 = 0.5; // fixed: about 29 degrees above the horizon
/// The vertical field of view, radians.
pub const FOV_Y: f64 = std::f64::consts::FRAC_PI_3; // fixed: 60 degrees
/// The distance of a reset view with nothing to frame, metres.
pub const HOME_DISTANCE: f64 = 10.0; // fixed: a room-sized view
/// A saved lens narrower than this is the far eye an orthographic view had before 2026-12-03.
const OLD_ORTHO_LENS: f64 = 0.02; // fixed: about a degree; that lens was half a degree

/// How the view projects the scene (the view menu over the picture, studio-ux-v2 CG-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Projection {
    /// Nearer is larger.
    Perspective,
    /// Parallel lines stay parallel: no size changes with depth. What it shows at the target is
    /// what the perspective view with the same eye and lens shows there.
    Orthographic,
}

/// How the view lights the scene (the shading menu over the picture).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadingMode {
    /// The scene's look: its sun, sky, lights, fog and grade.
    Lit,
    /// The base colours only, with no light, shadow, fog or grade.
    Unlit,
}

/// The viewport camera, with the view options saved with it (projection, shading, grid, sky).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportCamera {
    /// The point it looks at and orbits.
    pub target: Vec3,
    /// From the target to the eye, metres.
    pub distance: f64,
    /// Turn about the vertical axis, radians (0 looks along `-z`).
    pub yaw: f64,
    /// Height angle, radians (positive is above the target, looking down).
    pub pitch: f64,
    /// Vertical field of view, radians.
    pub fov_y: f64,
    /// The radius of the scene bounds, for the far plane.
    pub scene_radius: f64,
    /// Perspective or orthographic; the rest of the camera is the same in both.
    pub projection: Projection,
    /// Lit or unlit.
    pub shading: ShadingMode,
    /// Whether the ground grid and the origin axes are drawn.
    pub grid: bool,
    /// Whether the lit view draws the sky and the ground behind the scene, as the game does; without
    /// them it is the plain dark of the unlit view.
    pub sky: bool,
}

impl Default for ViewportCamera {
    fn default() -> Self {
        Self {
            target: Vec3::ZERO,
            distance: HOME_DISTANCE,
            yaw: HOME_YAW,
            pitch: HOME_PITCH,
            fov_y: FOV_Y,
            scene_radius: 0.0,
            projection: Projection::Perspective,
            shading: ShadingMode::Lit,
            grid: true,
            sky: true,
        }
    }
}

/// The near plane as a share of the distance to the target.
const NEAR_SHARE: f64 = 0.001; // fixed: keeps the depth range useful at every distance
/// The closest near plane, metres.
const NEAR_MIN: f64 = 0.001; // fixed: a millimetre
/// Room behind the scene, metres.
const FAR_EXTRA: f64 = 100.0; // fixed: a horizon beyond small scenes
/// The cosine above which the view counts as looking down an axis (a few degrees).
const ALIGNED: f64 = 0.999; // fixed: inside the 1.2 degrees the pitch limit leaves from straight down

impl ViewportCamera {
    /// From the target toward the eye (unit).
    #[must_use]
    pub fn back(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(cp * sy, sp, cp * cy)
    }

    /// The eye position.
    #[must_use]
    pub fn eye(&self) -> Vec3 {
        self.target + self.back() * self.distance
    }

    /// The view axes: right, up and forward (unit, right-handed).
    #[must_use]
    pub fn axes(&self) -> (Vec3, Vec3, Vec3) {
        let forward = -self.back();
        let (sy, cy) = self.yaw.sin_cos();
        let right = Vec3::new(cy, 0.0, -sy);
        (right, right.cross(forward), forward)
    }

    /// Applies `change` and keeps it only if the camera is still valid.
    fn apply(&mut self, change: impl FnOnce(&mut Self)) {
        let mut next = *self;
        change(&mut next);
        if next.is_valid() {
            *self = next;
        }
    }

    /// Looks around from the eye by a drag of `dx`, `dy` logical pixels: right turns right, down
    /// looks down. The eye stays.
    pub fn look(&mut self, dx: f64, dy: f64) {
        let eye = self.eye();
        self.apply(|c| {
            c.turn(dx, dy, LOOK_PER_PX);
            c.target = eye - c.back() * c.distance;
        });
    }

    fn turn(&mut self, dx: f64, dy: f64, per_px: f64) {
        self.yaw -= dx * per_px;
        self.pitch = (self.pitch + dy * per_px).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }

    /// Turns about `pivot` by a drag as [`ViewportCamera::orbit`] about the target: the pivot
    /// stays where it is in the picture.
    pub fn orbit_about(&mut self, pivot: Vec3, dx: f64, dy: f64) {
        let (right, up, forward) = self.axes();
        let from = self.eye() - pivot;
        let (aside, above, ahead) = (from.dot(right), from.dot(up), from.dot(forward));
        self.apply(|c| {
            c.turn(dx, dy, ORBIT_PER_PX);
            let (right, up, forward) = c.axes();
            let eye = pivot + right * aside + up * above + forward * ahead;
            c.target = eye + forward * c.distance;
        });
    }

    /// Turns about the target by a drag of `dx`, `dy` logical pixels: right turns the eye to
    /// the left (the scene follows the pointer), down raises the eye.
    pub fn orbit(&mut self, dx: f64, dy: f64) {
        self.apply(|c| c.turn(dx, dy, ORBIT_PER_PX));
    }

    /// Moves the target with the pointer by a drag of `dx`, `dy` logical pixels in a view of
    /// `height` logical pixels: the point under the target follows the pointer.
    pub fn pan(&mut self, dx: f64, dy: f64, height: f64) {
        self.pan_at(dx, dy, height, self.distance);
    }

    /// As [`ViewportCamera::pan`] for the point `depth` metres ahead of the eye.
    pub fn pan_at(&mut self, dx: f64, dy: f64, height: f64, depth: f64) {
        if height <= 0.0 {
            return;
        }
        let per_px = 2.0 * self.half_height(depth) / height;
        let (right, up, _) = self.axes();
        self.apply(|c| c.target += (up * dy - right * dx) * per_px);
    }

    /// Moves toward the target by `lines` wheel lines (negative moves away).
    pub fn dolly(&mut self, lines: f64) {
        self.apply(|c| {
            c.distance =
                (c.distance * DOLLY_PER_LINE.powf(lines)).clamp(MIN_DISTANCE, MAX_DISTANCE);
        });
    }

    /// Moves toward `point` by `lines` wheel lines (negative moves away): the point stays where it
    /// is in the picture.
    pub fn dolly_at(&mut self, point: Vec3, lines: f64) {
        let before = *self;
        self.apply(|c| {
            c.dolly(lines);
            c.target = point + (before.target - point) * (c.distance / before.distance);
        });
    }

    /// Moves the eye and the target together.
    pub fn shift(&mut self, by: Vec3) {
        self.apply(|c| c.target += by);
    }

    /// How far ahead of the eye `point` is, metres (negative behind it).
    #[must_use]
    pub fn depth(&self, point: Vec3) -> f64 {
        (point - self.eye()).dot(-self.back())
    }

    /// Looks at the centre of `bounds` from the current direction, close enough that the
    /// bounds fill a view of this aspect (width over height) with a margin.
    pub fn frame(&mut self, bounds: &Aabb, aspect: f64) {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            1.0
        };
        let half_y = self.fov_y / 2.0;
        let half_x = (half_y.tan() * aspect).atan();
        let half = half_y.min(half_x);
        let radius = bounds.half_extents().length();
        self.apply(|c| {
            c.target = bounds.center();
            c.distance = (radius / half.sin() * FRAME_MARGIN).clamp(MIN_DISTANCE, MAX_DISTANCE);
        });
    }

    /// The default direction, framing `bounds` when given; the view options stay.
    pub fn reset(&mut self, bounds: Option<&Aabb>, aspect: f64) {
        let kept = *self;
        *self = Self {
            scene_radius: kept.scene_radius,
            projection: kept.projection,
            shading: kept.shading,
            grid: kept.grid,
            sky: kept.sky,
            ..Self::default()
        };
        if let Some(b) = bounds {
            self.frame(b, aspect);
        }
    }

    /// Switches the projection and keeps the frame: the picture shows as much around the target
    /// as before.
    pub fn set_projection(&mut self, projection: Projection) {
        self.projection = projection;
    }

    /// Whether the view is orthographic.
    #[must_use]
    pub fn is_parallel(&self) -> bool {
        self.projection == Projection::Orthographic
    }

    /// Half the height of what the view shows `depth` metres ahead of the eye, metres (the same
    /// at every depth in an orthographic view).
    #[must_use]
    pub fn half_height(&self, depth: f64) -> f64 {
        let depth = if self.is_parallel() {
            self.distance
        } else {
            depth
        };
        depth * (self.fov_y / 2.0).tan()
    }

    /// From `p` toward the eye (unit; zero at the eye): one direction everywhere in an
    /// orthographic view.
    #[must_use]
    pub fn toward_eye(&self, p: Vec3) -> Vec3 {
        if self.is_parallel() {
            self.back()
        } else {
            (self.eye() - p).normalize_or_zero()
        }
    }

    /// The distance a perspective view showing the same frame would have, metres: what the
    /// grid's levels follow.
    #[must_use]
    pub fn view_distance(&self) -> f64 {
        self.distance * (self.fov_y / 2.0).tan() / (FOV_Y / 2.0).tan()
    }

    /// Looks at the target from the positive side of `axis` (the axis gizmo's ball), or from the
    /// negative side when the view already looks from the positive one. From above or below,
    /// x is to the right; the pitch stops at [`PITCH_LIMIT`].
    pub fn align(&mut self, axis: Axis) {
        let from = if self.back().dot(axis.dir()) > ALIGNED {
            -1.0
        } else {
            1.0
        };
        let half_turn = std::f64::consts::FRAC_PI_2;
        let (yaw, pitch) = match axis {
            Axis::X => (from * half_turn, 0.0),
            Axis::Y => (0.0, from * PITCH_LIMIT),
            Axis::Z => (if from > 0.0 { 0.0 } else { 2.0 * half_turn }, 0.0),
        };
        self.apply(|c| {
            c.yaw = yaw;
            c.pitch = pitch;
        });
    }

    /// The near and far planes for the current distance and scene; an orthographic view reaches
    /// as far behind the eye as ahead of it.
    #[must_use]
    pub fn clip(&self) -> (f64, f64) {
        let near = (self.distance * NEAR_SHARE).max(NEAR_MIN);
        let far = (self.distance + 2.0 * self.scene_radius) * 2.0 + FAR_EXTRA;
        (if self.is_parallel() { -far } else { near }, far)
    }

    /// The renderer's camera.
    #[must_use]
    pub fn to_camera(&self) -> Camera {
        let (near, far) = self.clip();
        Camera {
            fov_y: self.fov_y,
            near,
            far,
            ortho_height: self.is_parallel().then(|| 2.0 * self.half_height(0.0)),
            ..Camera::looking_at(self.eye(), self.target, Vec3::Y)
        }
    }

    /// The ray under the point `x`, `y` of a view of `width` by `height` (logical pixels, origin
    /// top left).
    #[must_use]
    pub fn ray(&self, x: f64, y: f64, width: f64, height: f64) -> Ray {
        let (right, up, forward) = self.axes();
        if width <= 0.0 || height <= 0.0 {
            return Ray::new(self.eye(), forward);
        }
        let ndc_x = 2.0 * x / width - 1.0;
        let ndc_y = 1.0 - 2.0 * y / height;
        if self.is_parallel() {
            let half = self.half_height(0.0);
            let across = right * (ndc_x * half * width / height) + up * (ndc_y * half);
            // From the near plane, so what stands behind the eye is met too.
            return Ray::new(self.eye() + across + forward * self.clip().0, forward);
        }
        let t = (self.fov_y / 2.0).tan();
        let dir = forward + right * (ndc_x * t * width / height) + up * (ndc_y * t);
        Ray::new(self.eye(), dir)
    }

    /// Whether every value is a finite number and the pitch is inside its limits.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.target.is_finite()
            && self.yaw.is_finite()
            && self.pitch.abs() <= PITCH_LIMIT
            && (MIN_DISTANCE..=MAX_DISTANCE).contains(&self.distance)
            && self.fov_y > 0.0
            && self.fov_y < std::f64::consts::PI
            && self.scene_radius.is_finite()
            && self.scene_radius >= 0.0
    }
}

/// The first line of the camera text.
const CAMERA_HEADER: &str = "atlas-camera 1"; // fixed: the version of the camera text

impl ViewportCamera {
    /// The camera as text (the person's view of a project, kept in its `.atlas` folder); the view
    /// options are the last lines (the sky's only when it is off).
    #[must_use]
    pub fn to_text(&self) -> String {
        let t = self.target;
        let projection = match self.projection {
            Projection::Perspective => "perspective",
            Projection::Orthographic => "orthographic",
        };
        let shading = match self.shading {
            ShadingMode::Lit => "lit",
            ShadingMode::Unlit => "unlit",
        };
        let grid = if self.grid { "on" } else { "off" };
        let sky = if self.sky { "" } else { "sky off\n" };
        format!(
            "{CAMERA_HEADER}\ntarget {} {} {}\ndistance {}\nyaw {}\npitch {}\nfov {}\n\
             projection {projection}\nshading {shading}\ngrid {grid}\n{sky}",
            t.x, t.y, t.z, self.distance, self.yaw, self.pitch, self.fov_y
        )
    }

    /// The camera of a text written by [`ViewportCamera::to_text`]; `None` for another version,
    /// a damaged text or values that make no valid camera. A text without the view options (as
    /// written before 2026-12-02) takes the defaults; an older Studio ignores them.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next()? != CAMERA_HEADER {
            return None;
        }
        let mut field = |name: &str, count: usize| -> Option<Vec<f64>> {
            let line = lines.next()?;
            let mut words = line.split_whitespace();
            if words.next()? != name {
                return None;
            }
            let values: Vec<f64> = words.map(str::parse).collect::<Result<_, _>>().ok()?;
            (values.len() == count).then_some(values)
        };
        let target = field("target", 3)?;
        let mut camera = Self {
            target: Vec3::new(target[0], target[1], target[2]),
            distance: field("distance", 1)?[0],
            yaw: field("yaw", 1)?[0],
            pitch: field("pitch", 1)?[0],
            fov_y: field("fov", 1)?[0],
            ..Self::default()
        };
        for line in lines {
            match line.split_once(' ')? {
                ("projection", "perspective") => camera.projection = Projection::Perspective,
                ("projection", "orthographic") => camera.projection = Projection::Orthographic,
                ("shading", "lit") => camera.shading = ShadingMode::Lit,
                ("shading", "unlit") => camera.shading = ShadingMode::Unlit,
                ("grid", "on") => camera.grid = true,
                ("grid", "off") => camera.grid = false,
                ("sky", "on") => camera.sky = true,
                ("sky", "off") => camera.sky = false,
                _ => return None,
            }
        }
        if camera.is_parallel() && camera.fov_y < OLD_ORTHO_LENS {
            // Written by an older Studio: the same frame with the view's own lens.
            let half = camera.half_height(0.0);
            camera.fov_y = FOV_Y;
            camera.distance = (half / (FOV_Y / 2.0).tan()).clamp(MIN_DISTANCE, MAX_DISTANCE);
        }
        camera.is_valid().then_some(camera)
    }
}
