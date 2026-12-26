//! How the view's camera moves over time, as pure data driven by the keys held and the time that
//! passes (studio-ux section 8): the fly of the right button (speed, acceleration, the keys) and
//! the short move of framing. No input is read and nothing is drawn here.

use std::time::Duration;

use atlas_math::{Aabb, Vec3};
use atlas_platform::Key;

use super::camera::ViewportCamera;

/// The fly speed factor of `Shift`.
pub const FAST: f64 = 4.0; // fixed: a run beside a walk
/// The fly speed change of one wheel line.
pub const WHEEL: f64 = 1.25; // fixed: a quarter faster per line
/// The slowest and fastest the wheel sets, as a factor of the scene's speed.
pub const SPEED_RANGE: (f64, f64) = (0.01, 100.0); // fixed: from a hand to a landscape
/// The fly speed as a share of the radius of the scene's content, each second.
pub const RADIUS_SHARE: f64 = 0.5; // fixed: across the content in a few seconds
/// The slowest and fastest start of a fly, metres a second.
pub const BASE_RANGE: (f64, f64) = (3.0, 500.0); // fixed: a quick walk, a city
/// The time a fly takes to reach (or lose) about two thirds of its speed, seconds.
pub const RAMP: f64 = 0.1; // fixed: starts and stops at once to the eye, without a jolt
/// The longest step of one frame: a hitch does not throw the camera.
pub const LONGEST: Duration = Duration::from_millis(100); // fixed: ten frames a second still fly true
/// How long framing takes.
pub const EASE: Duration = Duration::from_millis(200); // fixed: seen as a move, never waited for
/// A velocity below this share of the speed is rest.
const REST: f64 = 1e-3; // fixed: far below a pixel each frame

/// The keys that fly: forward, back, left, right, up, down.
const KEYS: [char; 6] = ['W', 'S', 'A', 'D', 'E', 'Q']; // fixed: studio-ux section 8

/// Framing on its way: the camera is at its goal already, the picture moves there from here.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ease {
    from: (Vec3, f64),
    passed: Duration,
}

/// The look with the right button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    /// None, or the last one was given up.
    Off,
    Held,
    /// The last one ended with the release of its button.
    Released,
}

/// The movement of the view's camera.
#[derive(Clone, Debug, PartialEq)]
pub struct Navigator {
    held: [bool; 6],
    /// Pressed since the last step: a tap shorter than a frame still moves.
    tapped: [bool; 6],
    fast: bool,
    look: Look,
    /// The platform holds the pointer while looking: its raw motion turns the view.
    pointer_held: bool,
    /// What the wheel made of the scene's speed.
    factor: f64,
    /// The scene's speed, metres a second.
    base: f64,
    velocity: Vec3,
    ease: Option<Ease>,
}

impl Default for Navigator {
    fn default() -> Self {
        Self {
            held: [false; 6],
            tapped: [false; 6],
            fast: false,
            look: Look::Off,
            pointer_held: false,
            factor: 1.0,
            base: BASE_RANGE.0,
            velocity: Vec3::ZERO,
            ease: None,
        }
    }
}

impl Navigator {
    /// Whether `key` is one of the keys that fly.
    #[must_use]
    pub fn is_fly_key(key: Key) -> bool {
        matches!(key, Key::Char(c) if KEYS.contains(&c))
    }

    /// A key went down or up (followed always: a key held before the look starts flies too).
    pub fn key(&mut self, key: Key, down: bool) {
        if key == Key::Shift {
            self.fast = down;
        }
        let Key::Char(c) = key else { return };
        if let Some(i) = KEYS.iter().position(|k| *k == c) {
            self.held[i] = down;
            self.tapped[i] |= down && self.looking();
        }
    }

    /// Looking starts, in a scene whose content has this box.
    pub fn look(&mut self, content: Option<&Aabb>) {
        let radius = content.map_or(0.0, |b| b.half_extents().length());
        self.base = (radius * RADIUS_SHARE).clamp(BASE_RANGE.0, BASE_RANGE.1);
        self.look = Look::Held;
    }

    /// Looking ends, and with it the fly, at once.
    pub fn stop(&mut self) {
        self.look = Look::Off;
        self.pointer_held = false;
        self.velocity = Vec3::ZERO;
        self.tapped = [false; 6];
    }

    /// The button of the look was released: looking ends.
    pub fn release(&mut self) {
        let was = self.look;
        self.stop();
        if was != Look::Off {
            self.look = Look::Released;
        }
    }

    /// Whether the last look ended with its release: a give-up (`Escape`, the focus, a menu) is
    /// no click.
    #[must_use]
    pub fn released(&self) -> bool {
        self.look == Look::Released
    }

    /// The window lost the keys: none is held.
    pub fn lose_keys(&mut self) {
        self.stop();
        self.held = [false; 6];
        self.fast = false;
    }

    /// Whether the right button holds the look.
    #[must_use]
    pub fn looking(&self) -> bool {
        self.look == Look::Held
    }

    /// Whether the platform holds the pointer, so its raw motion turns the view.
    #[must_use]
    pub fn pointer_held(&self) -> bool {
        self.looking() && self.pointer_held
    }

    /// The platform holds the pointer, or could not.
    pub fn set_pointer_held(&mut self, held: bool) {
        self.pointer_held = held;
    }

    /// Changes the fly speed by `lines` wheel lines (up is faster).
    pub fn wheel(&mut self, lines: f64) {
        let next = self.factor * WHEEL.powf(lines);
        if next.is_finite() {
            self.factor = next.clamp(SPEED_RANGE.0, SPEED_RANGE.1);
        }
    }

    /// The speed of a fly now, metres a second.
    #[must_use]
    pub fn speed(&self) -> f64 {
        self.base * self.factor * if self.fast { FAST } else { 1.0 }
    }

    /// The picture moves from `from` to where the camera is now, over [`EASE`].
    pub fn ease_from(&mut self, from: &ViewportCamera) {
        self.ease = Some(Ease {
            from: (from.target, from.distance),
            passed: Duration::ZERO,
        });
    }

    /// The picture is where the camera is.
    pub fn end_ease(&mut self) {
        self.ease = None;
    }

    /// `camera` as the picture shows it: on its way while it is being framed.
    #[must_use]
    pub fn shown(&self, camera: &ViewportCamera) -> ViewportCamera {
        let Some(ease) = self.ease else {
            return *camera;
        };
        let t = ease.passed.as_secs_f64() / EASE.as_secs_f64();
        let s = t * t * (3.0 - 2.0 * t);
        ViewportCamera {
            target: ease.from.0 + (camera.target - ease.from.0) * s,
            distance: ease.from.1 * (camera.distance / ease.from.1).powf(s),
            ..*camera
        }
    }

    /// One step of `dt`: moves `camera` by the keys held; `true` when the picture moved toward it.
    pub fn advance(&mut self, camera: &mut ViewportCamera, dt: Duration) -> bool {
        self.fly_step(camera, dt.min(LONGEST).as_secs_f64());
        let Some(ease) = self.ease.as_mut() else {
            return false;
        };
        ease.passed += dt;
        if ease.passed >= EASE {
            self.ease = None;
        }
        true
    }

    fn fly_step(&mut self, camera: &mut ViewportCamera, dt: f64) {
        if !self.looking() || dt <= 0.0 {
            return;
        }
        let tapped = std::mem::take(&mut self.tapped);
        let on = |i: usize| f64::from(u8::from(self.held[i] || tapped[i]));
        let (right, _, forward) = camera.axes();
        let way = forward * (on(0) - on(1)) + right * (on(3) - on(2)) + Vec3::Y * (on(4) - on(5));
        let speed = self.speed();
        let want = way.normalize_or_zero() * speed;
        // The velocity nears the wanted one exponentially: the step is the integral of that, so
        // the path is the same at every frame rate.
        let left = (-dt / RAMP).exp();
        let step = want * dt + (self.velocity - want) * (RAMP * (1.0 - left));
        self.velocity = want + (self.velocity - want) * left;
        if want == Vec3::ZERO && self.velocity.length() < speed * REST {
            self.velocity = Vec3::ZERO;
        }
        camera.shift(step);
    }
}
