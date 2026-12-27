//! Snapping of gizmo drags as data: whether it is on, the three steps (move, rotate, scale), the
//! presets a click on a step walks through, the labels the tool strip shows, and the person's
//! setting the state is saved as (`studio.snap.*`, read and written by `history::settings`).
//! `Ctrl` held during a drag inverts the state.

use atlas_config::{Apply, Config, Configurable, Scope, Spec};

use super::gizmo::{SNAP_MOVE, SNAP_SCALE};

/// The command that turns snapping on or off (`Y`, as in Godot).
pub const SNAP_TOGGLE: &str = "viewport.snap.toggle"; // fixed: a command id
/// The command that sets a step: `{ kind, value }`, or the next preset without `value`.
pub const SNAP_STEP: &str = "viewport.snap.step"; // fixed: a command id

/// The move presets, metres (studio-ux-v2 section 4 item 3).
const MOVE_PRESETS: [f64; 5] = [0.01, 0.1, 0.25, 0.5, 1.0]; // fixed: the design's list
/// The rotate presets, degrees.
const ROTATE_PRESETS: [f64; 5] = [1.0, 5.0, 15.0, 45.0, 90.0]; // fixed: the design's list
/// The scale presets.
const SCALE_PRESETS: [f64; 4] = [0.01, 0.1, 0.25, 0.5]; // fixed: a tenth and its neighbours
/// The default rotate step, degrees.
const ROTATE_DEFAULT: f64 = 15.0; // fixed: the usual angle step (gizmo::SNAP_ROTATE)

/// One of the three steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
    /// The move step, metres.
    Move,
    /// The rotate step, degrees.
    Rotate,
    /// The scale step, a factor.
    Scale,
}

impl StepKind {
    /// The three, in strip order.
    pub const ALL: [Self; 3] = [Self::Move, Self::Rotate, Self::Scale];

    /// The name in commands and settings.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Move => "move",
            Self::Rotate => "rotate",
            Self::Scale => "scale",
        }
    }

    /// The kind named `key`.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == key)
    }

    /// The tooltip key of this step's button in the strip (a click runs [`SNAP_STEP`] with
    /// `{ kind }`: the next preset).
    #[must_use]
    pub fn tooltip(self) -> &'static str {
        match self {
            Self::Move => "viewport.snap.next.move",
            Self::Rotate => "viewport.snap.next.rotate",
            Self::Scale => "viewport.snap.next.scale",
        }
    }

    fn presets(self) -> &'static [f64] {
        match self {
            Self::Move => &MOVE_PRESETS,
            Self::Rotate => &ROTATE_PRESETS,
            Self::Scale => &SCALE_PRESETS,
        }
    }

    fn setting(self) -> &'static str {
        match self {
            Self::Move => "studio.snap.move",
            Self::Rotate => "studio.snap.rotate",
            Self::Scale => "studio.snap.scale",
        }
    }
}

/// The snap state of the viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snap {
    /// Whether a drag snaps without `Ctrl`.
    pub on: bool,
    /// The move step, metres.
    pub step_move: f64,
    /// The rotate step, degrees.
    pub step_rotate: f64,
    /// The scale step.
    pub step_scale: f64,
    /// Whether a surface snap also turns the selection to the surface's normal (TT-5).
    pub align: bool,
}

impl Default for Snap {
    fn default() -> Self {
        Self {
            on: false,
            step_move: SNAP_MOVE,
            step_rotate: ROTATE_DEFAULT,
            step_scale: SNAP_SCALE,
            align: false,
        }
    }
}

/// `v` with at most three decimals and no trailing zeros (`0.1`, `22.5`, `15`).
fn trimmed(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

impl Snap {
    /// Whether a drag snaps: the state, inverted while `Ctrl` is held.
    #[must_use]
    pub fn active(&self, invert: bool) -> bool {
        self.on != invert
    }

    /// The step of `kind`.
    #[must_use]
    pub fn step(&self, kind: StepKind) -> f64 {
        match kind {
            StepKind::Move => self.step_move,
            StepKind::Rotate => self.step_rotate,
            StepKind::Scale => self.step_scale,
        }
    }

    /// The rotate step in radians.
    #[must_use]
    pub fn rotate_radians(&self) -> f64 {
        self.step_rotate.to_radians()
    }

    /// These settings with the step of `kind` set to `value` (checked when saved).
    #[must_use]
    pub fn with_step(mut self, kind: StepKind, value: f64) -> Self {
        match kind {
            StepKind::Move => self.step_move = value,
            StepKind::Rotate => self.step_rotate = value,
            StepKind::Scale => self.step_scale = value,
        }
        self
    }

    /// The preset after the step of `kind`: the first one above it, the first of all after the
    /// last.
    #[must_use]
    pub fn next_step(&self, kind: StepKind) -> f64 {
        let now = self.step(kind);
        let presets = kind.presets();
        presets
            .iter()
            .copied()
            .find(|p| *p > now)
            .unwrap_or(presets[0])
    }

    /// The text of the step of `kind` on the strip: `0.50 m`, `15°`, `0.1`.
    #[must_use]
    pub fn label(&self, kind: StepKind) -> String {
        match kind {
            StepKind::Move => format!("{:.2} m", self.step_move),
            StepKind::Rotate => format!("{}\u{b0}", trimmed(self.step_rotate)),
            StepKind::Scale => trimmed(self.step_scale),
        }
    }

    /// The settings and their values, as they are saved.
    #[must_use]
    pub fn entries(&self) -> [(&'static str, atlas_config::Value); 5] {
        [
            ("studio.snap.on", self.on.into()),
            ("studio.snap.align", self.align.into()),
            (StepKind::Move.setting(), self.step_move.into()),
            (StepKind::Rotate.setting(), self.step_rotate.into()),
            (StepKind::Scale.setting(), self.step_scale.into()),
        ]
    }
}

impl Configurable for Snap {
    const PREFIX: &'static str = "studio.snap";

    fn specs() -> Vec<Spec> {
        let d = Self::default();
        vec![
            Spec::new("studio.snap.on", d.on)
                .scope(Scope::Presentation)
                .apply(Apply::Live)
                .doc("Whether a gizmo drag snaps to the steps without Ctrl (Ctrl inverts it)"),
            Spec::new("studio.snap.align", d.align)
                .scope(Scope::Presentation)
                .apply(Apply::Live)
                .doc("Whether a surface snap also turns the selection to the surface normal"),
            Spec::new(StepKind::Move.setting(), d.step_move)
                .range(0.001, 1000.0)
                .unit("m")
                .scope(Scope::Presentation)
                .apply(Apply::Live)
                .doc("The step a snapped move goes by"),
            Spec::new(StepKind::Rotate.setting(), d.step_rotate)
                .range(0.1, 180.0)
                .unit("deg")
                .scope(Scope::Presentation)
                .apply(Apply::Live)
                .doc("The step a snapped rotation goes by"),
            Spec::new(StepKind::Scale.setting(), d.step_scale)
                .range(0.001, 10.0)
                .scope(Scope::Presentation)
                .apply(Apply::Live)
                .doc("The step a snapped scale factor goes by"),
        ]
    }

    fn read(config: &Config) -> Self {
        let d = Self::default();
        let step = |kind: StepKind| config.get_float(kind.setting()).unwrap_or(d.step(kind));
        Self {
            on: config.get_bool("studio.snap.on").unwrap_or(d.on),
            step_move: step(StepKind::Move),
            step_rotate: step(StepKind::Rotate),
            step_scale: step(StepKind::Scale),
            align: config.get_bool("studio.snap.align").unwrap_or(d.align),
        }
    }
}
