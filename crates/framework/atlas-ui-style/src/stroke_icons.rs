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
    // GR-3: a cube inside four corner brackets.
    Group = "group", "M3 7V3h4M17 3h4v4M21 17v4h-4M7 21H3v-4M12 7l4.5 2.5v5L12 17l-4.5-2.5v-5zM7.5 9.5L12 12l4.5-2.5M12 12v5", None;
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
    ChevronLeft = "chevron_left", "M15 6l-6 6 6 6", None;
    Pin = "pin", "M9 4h6l-1 5 3 3v1.5H7V12l3-3zM12 13.5V20", None;
    Settings = "settings", "M9.4 5.9L10.0 3.0L14.0 3.0L14.6 5.9L16.0 6.7L18.8 5.8L20.8 9.2L18.5 11.2L18.5 12.8L20.8 14.8L18.8 18.2L16.0 17.3L14.6 18.1L14.0 21.0L10.0 21.0L9.4 18.1L8.0 17.3L5.2 18.2L3.2 14.8L5.5 12.8L5.5 11.2L3.2 9.2L5.2 5.8L8.0 6.7zM12 9a3 3 0 1 0 0 6a3 3 0 1 0 0-6", None;
    // LOGO-1: the Meridian A (icons-and-logo section 5, visual language 9.6): open legs, an arc.
    Logo = "logo", "M4 21L12 3l8 18M6.2 16A9.9 9.9 0 0 1 17.8 16", None;
    // ICN-1: actions and window (icons-and-logo section 4, 2026-12-05).
    Hidden = "hidden", "M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12zM4 20L20 4", None;
    Unlock = "unlock", "M6 11h12v9H6zM8 11V8a4 4 0 0 1 7.7-1.5", None;
    Close = "close", "M6 6l12 12M18 6L6 18", None;
    Undo = "undo", "M9 14l-5-5 5-5M4 9h10a6 6 0 0 1 0 12h-3", None;
    Redo = "redo", "M15 14l5-5-5-5M20 9H10a6 6 0 0 0 0 12h3", None;
    Save = "save", "M4 4h13l3 3v13H4zM8 4v5h7V4M8 20v-6h8v6", None;
    Filter = "filter", "M3 5h18l-7 8v6l-4 2v-8z", None;
    Edit = "edit", "M4 20h4L19 9l-4-4L4 16zM13 7l4 4", None;
    Reset = "reset", "M4 12a8 8 0 1 0 2.3-5.7M4 4v5h5", None;
    Link = "link", "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1", None;
    Export = "export", "M4 14v6h16v-6M12 15V3M7 8l5-5 5 5", None;
    Import = "import", "M4 14v6h16v-6M12 3v12M7 10l5 5 5-5", None;
    External = "external", "M14 4h6v6M20 4l-9 9M18 14v6H4V6h6", None;
    Help = "help", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M9.5 9.5a2.5 2.5 0 1 1 3.5 2.3c-.6.3-1 .9-1 1.6v.6M12 17h.01", None;
    Terminal = "terminal", "M3 4h18v16H3zM7 9l3 3-3 3M12 15h5", None;
    WindowMax = "window_max", "M5 5h14v14H5z", None;
    WindowRestore = "window_restore", "M8 8h11v11H8zM5 16V5h11", None;
    // ICN-2: kinds, files and states.
    Sun = "sun", "M12 8a4 4 0 1 0 0 8a4 4 0 1 0 0-8M12 2v2M12 20v2M2 12h2M20 12h2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4", Some(R::Warning);
    Spot = "spot", "M12 3L5 18M12 3l7 15M5 18a7 2.5 0 0 0 14 0a7 2.5 0 0 0-14 0", Some(R::Warning);
    Particles = "particles", "M12 4v4M12 16v4M4 12h4M16 12h4M6.5 6.5h.01M17.5 6.5h.01M6.5 17.5h.01M17.5 17.5h.01", None;
    Sprite = "sprite", "M4 4h16v16H4zM9 10h.01M15 10h.01M9 15c2 1.5 4 1.5 6 0", None;
    Tilemap = "tilemap", "M3 4h18v16H3zM3 9.3h18M3 14.7h18M9 4v5.3M15 9.3v5.4M9 14.7V20", None;
    Scene = "scene", "M12 3l6 3.5v7L12 17l-6-3.5v-7zM6 6.5l6 3.5 6-3.5M12 10v7M3 20h18", None;
    Image = "image", "M3 5h18v14H3zM3 16l5-5 4 4 3-3 6 6M15.5 8.5h.01", None;
    Mesh = "mesh", "M4 4h16v16H4zM4 20L20 4M4 12l8-8M12 20l8-8", None;
    Material = "material", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M7.5 10a5 5 0 0 1 4-4", None;
    Shader = "shader", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M12 3v18M15.5 4v16M18.5 6.5v11", None;
    Font = "font", "M5 5h14M12 5v15M9 20h6", None;
    Reimport = "reimport", "M20 11a8 8 0 0 0-14.7-3.5M4 4v4h4M4 13a8 8 0 0 0 14.7 3.5M20 20v-4h-4", None;
    ScriptAs = "script_as", "M6 3h8l4 4v14H6zM14 3v4h4M10.5 11l-2 2.5 2 2.5M13.5 11l2 2.5-2 2.5", Some(R::Success);
    ScriptLua = "script_lua", "M6 3h8l4 4v14H6zM14 3v4h4M14 11a3.5 3.5 0 1 0 2 4.5A3 3 0 0 1 14 11z", Some(R::Success);
    ScriptRust = "script_rust", "M6 3h8l4 4v14H6zM14 3v4h4M8.5 14.5l1.75-3h3.5l1.75 3-1.75 3h-3.5z", Some(R::Success);
    Success = "success", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M8 12.5l2.7 2.7L16 9.5", Some(R::Success);
    Spinner = "spinner", "M12 3a9 9 0 1 1-9 9", None;
    // ICN-3: run and transport, Hub, animation, profiling and debug, level building.
    Restart = "restart", "M4 12a8 8 0 1 0 2.3-5.7M4 4v5h5M10.5 9.5l4 2.5-4 2.5z", None;
    StepForward = "step_forward", "M5 5v14M9 5l9 7-9 7z", None;
    StepBack = "step_back", "M15 5l-9 7 9 7zM19 5v14", None;
    SkipStart = "skip_start", "M5 5v14M19 6l-6 6 6 6M13 6l-6 6 6 6", None;
    SkipEnd = "skip_end", "M19 5v14M5 6l6 6-6 6M11 6l6 6-6 6", None;
    Loop = "loop", "M17 2l3 3-3 3M4 11V9a4 4 0 0 1 4-4h12M7 22l-3-3 3-3M20 13v2a4 4 0 0 1-4 4H4", None;
    Record = "record", "M12 5a7 7 0 1 0 0 14a7 7 0 1 0 0-14M12 9a3 3 0 1 0 0 6a3 3 0 1 0 0-6", Some(R::Danger);
    List = "list", "M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01", None;
    Cards = "cards", "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z", None;
    Download = "download", "M12 3v12M7 10l5 5 5-5M5 20h14", None;
    Upgrade = "upgrade", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M12 16V8M8 12l4-4 4 4", None;
    Book = "book", "M3 5h6a3 3 0 0 1 3 3v12a2 2 0 0 0-2-2H3zM21 5h-6a3 3 0 0 0-3 3v12a2 2 0 0 1 2-2h7z", None;
    Clock = "clock", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M12 7v5l3 2", None;
    Keyframe = "keyframe", "M12 4l8 8-8 8-8-8z", None;
    Curve = "curve", "M3 3v18h18M7 17c6 0 6-10 12-10", None;
    Bone = "bone", "M5 19l3-8 10-6-6 10zM8 11l4 4", None;
    OnionSkin = "onion_skin", "M16 6a6 6 0 1 1 0 12a6 6 0 1 1 0-12M12 6a6 6 0 0 0 0 12M8 6a6 6 0 0 0 0 12", None;
    Gauge = "gauge", "M3.5 17a9 9 0 1 1 17 0M12 14l4-5", None;
    Chart = "chart", "M4 20h16M7 16v-4M12 16V7M17 16v-6", None;
    Layers = "layers", "M12 3l9 5-9 5-9-5zM3 12l9 5 9-5M3 16l9 5 9-5", None;
    Audit = "audit", "M9 4h6v3H9zM9 5.5H6v15h12v-15h-3M9 14l2 2 4-4", None;
    Brush = "brush", "M6 6h12v12H6zM3 3h3v3H3zM18 3h3v3h-3zM3 18h3v3H3zM18 18h3v3h-3z", None;
    Spline = "spline", "M3 17h2v2H3zM19 5h2v2h-2zM4 17C4 10 20 14 20 7", None;
    GridKit = "grid_kit", "M5 5h.01M12 5h.01M19 5h.01M5 12h.01M5 19h.01M12 12h7v7h-7z", None;
    Scatter = "scatter", "M3 20h18M7 8l3 6H4zM16 6l3 6h-6zM12 13l2.5 4.5h-5z", None;
    Vertex = "vertex", "M5 19L12 6l7 13zM10.5 3h3v3h-3z", None;
    Edge = "edge", "M5 19L12 6l7 13zM5 22h14", None;
    Face = "face", "M5 19L12 6l7 13zM9 16.5l3-5.5 3 5.5z", None;
    Union = "union", "M3 3h12v6h6v12H9v-6H3z", None;
    Subtract = "subtract", "M3 3h12v6H9v6H3zM12 12h9v9h-9z", None;
    Intersect = "intersect", "M9 9h6v6H9zM3 3h6M3 3v6M21 21h-6M21 21v-6", None;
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
