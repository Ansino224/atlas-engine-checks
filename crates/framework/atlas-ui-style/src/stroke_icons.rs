//! The Studio's icon set: one-stroke icons on a 24 by 24 grid (the owner's approved canvas,
//! 2026-11-29), and the reader that turns their SVG path data into polylines a painter strokes.
//!
//! Every icon is stroked, never filled, 1.75 px wide at 24 units, round caps and joins. Colour
//! is only for a type or a state ([`StudioIcon::tint`]); every other icon takes the text tone of
//! its row. The reader knows the commands the set uses (`M L H V C S A Z`, absolute and
//! relative, with implicit repeats) and flattens curves and arcs without trigonometry (arcs are
//! walked by a fixed rotation), so it is the same on every machine. It allocates; a painter
//! keeps what it read.

/// The drawing grid of a Studio icon, units per side.
pub const ICON_GRID: f32 = 24.0; // fixed: the 24-unit viewBox of the approved canvas
/// The stroke width in grid units.
pub const ICON_STROKE: f32 = 1.75; // fixed: the stroke of the approved canvas

/// Segments of a flattened cubic curve.
const CURVE_STEPS: u16 = 8; // fixed: smooth at 32 px, the largest icon size
/// Cosine and sine of the step of an arc walk (a thirty-second of a turn).
const ARC_STEP: (f32, f32) = (0.980_785_3, 0.195_090_32); // fixed: cos and sin of 2 pi / 32
/// Most steps of one arc (a whole turn and one more, against a bad path).
const ARC_MAX: u16 = 33; // fixed: 32 steps make a turn

macro_rules! studio_icons {
    ($($variant:ident = $name:literal, $path:literal, $tint:expr;)+) => {
        /// An icon of the Studio set.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum StudioIcon {
            $(#[doc = concat!("`", $name, "`")] $variant,)+
        }

        impl StudioIcon {
            /// Every icon in catalogue order.
            pub const ALL: [Self; studio_icons!(@count $($variant)+)] = [$(Self::$variant,)+];

            /// The stable name (what an image node's text names).
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $name,)+ }
            }

            /// The icon with this name.
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)+ _ => None }
            }

            /// The SVG path data on the 24 unit grid (stroke only).
            #[must_use]
            pub const fn path(self) -> &'static str {
                match self { $(Self::$variant => $path,)+ }
            }

            /// The colour role of a type or state icon; `None` takes the text tone of its row.
            #[must_use]
            pub const fn tint(self) -> Option<crate::theme::ColorRole> {
                match self { $(Self::$variant => $tint,)+ }
            }
        }
    };
    (@count) => { 0 };
    (@count $head:ident $($tail:ident)*) => { 1 + studio_icons!(@count $($tail)*) };
}

use crate::theme::ColorRole as R;

studio_icons! {
    Select = "select", "M5 3l14 8-6 2-3 6z", None;
    Move = "move", "M12 3v18M3 12h18M12 3l-3 3M12 3l3 3M12 21l-3-3M12 21l3-3M3 12l3-3M3 12l3 3M21 12l-3-3M21 12l-3 3", None;
    Rotate = "rotate", "M20 12a8 8 0 1 1-2.3-5.7M20 4v5h-5", None;
    Scale = "scale", "M4 20h7v-7H4zM14 4h6v6M20 4l-8 8", None;
    Snap = "snap", "M6 4v8a6 6 0 0 0 12 0V4h-4v8a2 2 0 0 1-4 0V4zM6 8h4M14 8h4", None;
    Grid = "grid", "M4 4h16v16H4zM4 12h16M12 4v16", None;
    Search = "search", "M11 4a7 7 0 1 0 0 14a7 7 0 1 0 0-14M21 21l-5-5", None;
    Visible = "visible", "M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12zM12 9a3 3 0 1 0 0 6a3 3 0 1 0 0-6", None;
    Lock = "lock", "M6 11h12v9H6zM8 11V8a4 4 0 0 1 8 0v3", None;
    Copy = "copy", "M8 8h12v12H8zM16 8V4H4v12h4", None;
    Delete = "delete", "M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3", None;
    Layout = "layout", "M3 4h18v16H3zM9 4v16M9 12h12", None;
    Entity = "entity", "M12 3l8 4.5v9L12 21l-8-4.5v-9zM12 12l8-4.5M12 12v9M12 12L4 7.5", None;
    Environment = "environment", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18", Some(R::FocusRing);
    Light = "light", "M9 18h6M10 21h4M12 3a6 6 0 0 0-3.5 10.9V16h7v-2.1A6 6 0 0 0 12 3", Some(R::Warning);
    Camera = "camera", "M3 7h4l2-2h6l2 2h4v12H3zM12 10a3 3 0 1 0 0 6a3 3 0 1 0 0-6", None;
    RigidBody = "rigid_body", "M12 4a5 5 0 1 0 0 10a5 5 0 1 0 0-10M12 14v6M9 17l3 3 3-3", None;
    Collider = "collider", "M4 8V4h4M16 4h4v4M20 16v4h-4M8 20H4v-4M9 9h6v6H9z", None;
    Character = "character", "M12 3a3.5 3.5 0 1 0 0 7a3.5 3.5 0 1 0 0-7M5 21a7 7 0 0 1 14 0", None;
    Script = "script", "M8 6l-6 6 6 6M16 6l6 6-6 6", Some(R::Success);
    Interface = "interface", "M3 5h18v14H3zM7 9h6M7 13h10", None;
    Animation = "animation", "M4 4h16v16H4zM8 4v16M16 4v16M4 9h4M16 9h4M4 15h4M16 15h4", None;
    Audio = "audio", "M3 12h2l2-6 3 12 3-9 2 6 2-3h4", None;
    Folder = "folder", "M3 6h6l2 2h10v11H3z", None;
    Warning = "warning", "M12 3l10 18H2zM12 10v5M12 18h.01", Some(R::Warning);
    Error = "error", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M9 9l6 6M15 9l-6 6", Some(R::Danger);
    Play = "play", "M7 5l12 7-12 7z", None;
    Pause = "pause", "M9 5v14M15 5v14", None;
    Stop = "stop", "M6 6h12v12H6z", None;
    Plus = "plus", "M12 5v14M5 12h14", None;
    ChevronDown = "chevron_down", "M6 9l6 6 6-6", None;
    ChevronUp = "chevron_up", "M6 15l6-6 6 6", None;
    ChevronRight = "chevron_right", "M9 6l6 6-6 6", None;
    More = "more", "M5 12h.01M12 12h.01M19 12h.01", None;
    Info = "info", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M12 11v6M12 7h.01", Some(R::FocusRing);
    Minus = "minus", "M5 12h14", None;
    Check = "check", "M5 12.5l4.5 4.5L19 7.5", None;
    File = "file", "M6 3h8l4 4v14H6zM14 3v4h4", None;
    Grip = "grip", "M9 6h.01M15 6h.01M9 12h.01M15 12h.01M9 18h.01M15 18h.01", None;
}

impl StudioIcon {
    /// The icon's strokes as polylines in grid units (see [`strokes`]).
    #[must_use]
    pub fn strokes(self) -> Vec<Vec<[f32; 2]>> {
        strokes(self.path()).unwrap_or_default()
    }
}

/// Reads numbers and command letters of path data.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn skip(&mut self) {
        while self
            .bytes
            .get(self.at)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b',')
        {
            self.at += 1;
        }
    }

    /// The next command letter, if the next thing is one.
    fn command(&mut self) -> Option<u8> {
        self.skip();
        let b = *self.bytes.get(self.at)?;
        b.is_ascii_alphabetic().then(|| {
            self.at += 1;
            b
        })
    }

    /// Whether a number comes next.
    fn has_number(&mut self) -> bool {
        self.skip();
        self.bytes
            .get(self.at)
            .is_some_and(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.'))
    }

    fn number(&mut self) -> Option<f32> {
        self.skip();
        let start = self.at;
        if matches!(self.bytes.get(self.at), Some(b'-' | b'+')) {
            self.at += 1;
        }
        let mut dot = false;
        while let Some(b) = self.bytes.get(self.at) {
            if b.is_ascii_digit() {
                self.at += 1;
            } else if *b == b'.' && !dot {
                dot = true;
                self.at += 1;
            } else {
                break;
            }
        }
        std::str::from_utf8(self.bytes.get(start..self.at)?)
            .ok()?
            .parse()
            .ok()
    }

    fn numbers<const N: usize>(&mut self) -> Option<[f32; N]> {
        let mut out = [0.0; N];
        for slot in &mut out {
            *slot = self.number()?;
        }
        Some(out)
    }
}

/// The polylines being built.
#[derive(Default)]
struct Pen {
    lines: Vec<Vec<[f32; 2]>>,
    current: Vec<[f32; 2]>,
    at: [f32; 2],
    start: [f32; 2],
    control: Option<[f32; 2]>,
}

impl Pen {
    fn move_to(&mut self, p: [f32; 2]) {
        self.finish();
        self.current.push(p);
        self.at = p;
        self.start = p;
    }

    fn line_to(&mut self, p: [f32; 2]) {
        if self.current.is_empty() {
            self.current.push(self.at);
        }
        self.current.push(p);
        self.at = p;
    }

    fn finish(&mut self) {
        if self.current.len() > 1 {
            self.lines.push(std::mem::take(&mut self.current));
        }
        self.current.clear();
    }

    fn cubic(&mut self, c1: [f32; 2], c2: [f32; 2], end: [f32; 2]) {
        let p0 = self.at;
        for step in 1..=CURVE_STEPS {
            let t = f32::from(step) / f32::from(CURVE_STEPS);
            let rest = 1.0 - t;
            let weights = [
                rest * rest * rest,
                3.0 * rest * rest * t,
                3.0 * rest * t * t,
                t * t * t,
            ];
            let at = |axis: usize| {
                weights[0] * p0[axis]
                    + weights[1] * c1[axis]
                    + weights[2] * c2[axis]
                    + weights[3] * end[axis]
            };
            self.line_to([at(0), at(1)]);
        }
        self.control = Some(c2);
    }

    /// An elliptical arc with no axis rotation (every arc of the set), walked from the start
    /// direction by a fixed rotation until the end direction, then to the exact end point.
    fn arc(&mut self, radii: [f32; 2], large: bool, sweep: bool, end: [f32; 2]) {
        let start = self.at;
        let (mut rx, mut ry) = (radii[0].abs(), radii[1].abs());
        let same =
            (start[0] - end[0]).abs() < f32::EPSILON && (start[1] - end[1]).abs() < f32::EPSILON;
        if rx < f32::EPSILON || ry < f32::EPSILON || same {
            self.line_to(end);
            return;
        }
        let (hx, hy) = ((start[0] - end[0]) / 2.0, (start[1] - end[1]) / 2.0);
        let lambda = hx * hx / (rx * rx) + hy * hy / (ry * ry);
        if lambda > 1.0 {
            let k = lambda.sqrt();
            rx *= k;
            ry *= k;
        }
        let num = rx * rx * ry * ry - rx * rx * hy * hy - ry * ry * hx * hx;
        let den = rx * rx * hy * hy + ry * ry * hx * hx;
        let mut coef = if den > 0.0 {
            (num / den).max(0.0).sqrt()
        } else {
            0.0
        };
        if large == sweep {
            coef = -coef;
        }
        let (cxp, cyp) = (coef * rx * hy / ry, -coef * ry * hx / rx);
        let center = [
            cxp + f32::midpoint(start[0], end[0]),
            cyp + f32::midpoint(start[1], end[1]),
        ];
        let from = [(hx - cxp) / rx, (hy - cyp) / ry];
        let to = [(-hx - cxp) / rx, (-hy - cyp) / ry];
        let turn = if sweep { 1.0 } else { -1.0 };
        // The angle of a direction from `from` in the sweep direction, as a pseudo-angle.
        let along = |dir: [f32; 2]| {
            let cos_part = dir[0] * from[0] + dir[1] * from[1];
            let sin_part = turn * (from[0] * dir[1] - from[1] * dir[0]);
            diamond(cos_part, sin_part)
        };
        let mut goal = along(to);
        if goal <= 0.0 {
            goal = 4.0;
        }
        let (cos, sin) = (ARC_STEP.0, ARC_STEP.1 * turn);
        let mut dir = from;
        let mut last = 0.0;
        for _ in 0..ARC_MAX {
            dir = [dir[0] * cos - dir[1] * sin, dir[0] * sin + dir[1] * cos];
            let angle = along(dir);
            if angle >= goal || angle < last {
                break;
            }
            last = angle;
            self.line_to([center[0] + dir[0] * rx, center[1] + dir[1] * ry]);
        }
        self.line_to(end);
    }
}

/// A pseudo-angle of `(x, y)` in `0..4`, growing with the angle (no trigonometry).
fn diamond(x: f32, y: f32) -> f32 {
    let sum = x.abs() + y.abs();
    if sum == 0.0 {
        return 0.0;
    }
    match (y >= 0.0, x >= 0.0) {
        (true, true) => y / sum,
        (true, false) => 1.0 - x / sum,
        (false, false) => 2.0 - y / sum,
        (false, true) => 3.0 + x / sum,
    }
}

/// The strokes of SVG path data as polylines in its own units; `None` when the data uses a
/// command this reader does not know or ends inside a command.
#[must_use]
pub fn strokes(data: &str) -> Option<Vec<Vec<[f32; 2]>>> {
    let mut r = Reader {
        bytes: data.as_bytes(),
        at: 0,
    };
    let mut pen = Pen::default();
    let mut cmd = r.command()?;
    loop {
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { pen.at } else { [0.0, 0.0] };
        let pt = |p: [f32; 2]| [base[0] + p[0], base[1] + p[1]];
        let smooth = pen.control.take();
        match cmd.to_ascii_uppercase() {
            b'M' => {
                pen.move_to(pt(r.numbers::<2>()?));
                // Pairs after a move are lines.
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' => pen.line_to(pt(r.numbers::<2>()?)),
            b'H' => {
                let x = r.number()?;
                pen.line_to([if rel { pen.at[0] + x } else { x }, pen.at[1]]);
            }
            b'V' => {
                let y = r.number()?;
                pen.line_to([pen.at[0], if rel { pen.at[1] + y } else { y }]);
            }
            b'C' => {
                let n = r.numbers::<6>()?;
                pen.cubic(pt([n[0], n[1]]), pt([n[2], n[3]]), pt([n[4], n[5]]));
            }
            b'S' => {
                let n = r.numbers::<4>()?;
                let at = pen.at;
                let first = smooth.map_or(at, |k| [2.0 * at[0] - k[0], 2.0 * at[1] - k[1]]);
                pen.cubic(first, pt([n[0], n[1]]), pt([n[2], n[3]]));
            }
            b'A' => {
                let n = r.numbers::<7>()?;
                pen.arc([n[0], n[1]], n[3] > 0.5, n[4] > 0.5, pt([n[5], n[6]]));
            }
            b'Z' => {
                let start = pen.start;
                pen.line_to(start);
                pen.finish();
                pen.at = start;
            }
            _ => return None,
        }
        if cmd.eq_ignore_ascii_case(&b'Z') || !r.has_number() {
            match r.command() {
                Some(next) => cmd = next,
                None if r.at >= r.bytes.len() => break,
                None => return None,
            }
        }
    }
    pen.finish();
    Some(pen.lines)
}
