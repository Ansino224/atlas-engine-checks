//! The draw list: plain data in physical pixels, the only thing a painter reads.
//!
//! Every number is an integer on the physical pixel grid of the surface (the snapping rules are
//! in [`super::geom`]). Commands are `Copy`; the only indirection is the point table of
//! polylines. A list is a flat sequence with stack-structured clip and opacity groups.

use atlas_ui_style::Rgba;

use crate::layout::PhysRect;

/// Corner radii in physical pixels: top-left, top-right, bottom-right, bottom-left.
pub type Radii = [u16; 4];

/// The value of a gradient stop position or a uv coordinate that stands for 1.0.
pub const STOP_ONE: u16 = u16::MAX; // fixed: a stop position is a fraction in 16 bits, 65535 is the end

/// One colour of a gradient at a position (`0..=STOP_ONE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GradientStop {
    /// Where the colour sits along the gradient line.
    pub at: u16,
    /// The colour (straight alpha, sRGB).
    pub color: Rgba,
}

/// A linear gradient: a line from `from` to `to` (physical pixels relative to the top-left of
/// the rectangle it fills) and two to four stops in increasing position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gradient {
    /// Start of the gradient line.
    pub from: [i32; 2],
    /// End of the gradient line.
    pub to: [i32; 2],
    /// The stops; only the first `count` count.
    pub stops: [GradientStop; 4],
    /// How many stops are used (2 to 4).
    pub count: u8,
}

impl Gradient {
    /// A gradient with these stops, or `None` unless there are two to four.
    #[must_use]
    pub fn new(from: [i32; 2], to: [i32; 2], stops: &[GradientStop]) -> Option<Self> {
        if !(2..=4).contains(&stops.len()) {
            return None;
        }
        let blank = stops[0];
        let mut all = [blank; 4];
        all[..stops.len()].copy_from_slice(stops);
        Some(Self {
            from,
            to,
            stops: all,
            count: u8::try_from(stops.len()).ok()?,
        })
    }

    /// Top to bottom over a height, evenly spaced colours.
    #[must_use]
    pub fn vertical(height: i32, colors: &[Rgba]) -> Option<Self> {
        let n = colors.len();
        if !(2..=4).contains(&n) {
            return None;
        }
        let mut stops = [GradientStop {
            at: 0,
            color: colors[0],
        }; 4];
        for (i, c) in colors.iter().enumerate() {
            let at = (i * usize::from(STOP_ONE)) / (n - 1);
            stops[i] = GradientStop {
                at: u16::try_from(at).unwrap_or(STOP_ONE),
                color: *c,
            };
        }
        Some(Self {
            from: [0, 0],
            to: [0, height],
            stops,
            count: u8::try_from(n).ok()?,
        })
    }
}

/// What fills a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// One colour.
    Solid(Rgba),
    /// A linear gradient.
    Linear(Gradient),
}

/// An opaque handle to an image the painter's [`super::ImageSource`] knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImageHandle(pub u32);

/// An opaque handle to a shaped text run the painter's [`super::GlyphSource`] knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlyphRunId(pub u64);

/// How an image fills its rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Stretched to the rectangle.
    Stretch,
    /// Whole image visible, aspect kept, centred.
    Contain,
    /// Rectangle fully covered, aspect kept, centred, the overflow cropped.
    Cover,
    /// Natural size, centred, cropped by the rectangle.
    Natural,
}

/// How an image is sampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// The nearest texel.
    Nearest,
    /// Linear in both axes.
    Bilinear,
}

/// One drawing or state command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawCmd {
    /// A filled rectangle; zero radii make a plain rectangle.
    Rect {
        /// The rectangle.
        rect: PhysRect,
        /// Corner radii.
        radii: Radii,
        /// The fill.
        fill: Fill,
    },
    /// A border inside `rect`: widths are left, top, right, bottom.
    Border {
        /// The outer rectangle.
        rect: PhysRect,
        /// Edge widths (left, top, right, bottom).
        widths: [u16; 4],
        /// Outer corner radii.
        radii: Radii,
        /// The colour.
        color: Rgba,
    },
    /// The shadow of a rounded rectangle: never drawn under the rectangle itself.
    Shadow {
        /// The rectangle that casts it.
        rect: PhysRect,
        /// Its corner radii.
        radii: Radii,
        /// The width of the soft edge.
        blur: u16,
        /// Growth of the shadow shape on every side.
        spread: i16,
        /// Shift of the shadow.
        offset: [i16; 2],
        /// The colour.
        color: Rgba,
    },
    /// An image; `uv` is `[u0, v0, u1, v1]` in 16.16 fixed point (`1 << 16` is the far edge).
    Image {
        /// The rectangle.
        rect: PhysRect,
        /// Which image.
        image: ImageHandle,
        /// The part of the image shown.
        uv: [u32; 4],
        /// Multiplied into every texel.
        tint: Rgba,
        /// How the image fills the rectangle.
        fit: Fit,
        /// The sampling.
        filter: Filter,
    },
    /// A shaped text run, clipped to `clip`.
    GlyphRun {
        /// Where the run's origin is.
        origin: [i32; 2],
        /// The colour.
        color: Rgba,
        /// Which run.
        run: GlyphRunId,
        /// Nothing outside this rectangle is drawn.
        clip: PhysRect,
    },
    /// A line of this width centred on the segment; points name pixel corners.
    Line {
        /// One end.
        a: [i32; 2],
        /// The other end.
        b: [i32; 2],
        /// The width.
        width: u16,
        /// The colour.
        color: Rgba,
    },
    /// Connected segments through `len` points of the list's point table starting at `first`.
    Polyline {
        /// Index of the first point.
        first: u32,
        /// How many points.
        len: u32,
        /// The width.
        width: u16,
        /// The colour.
        color: Rgba,
        /// The points name pixel centres (half a pixel right and down of the corners they
        /// name otherwise): a line of odd width then covers whole pixels (L-studio-31).
        centred: bool,
    },
    /// Makes every pixel of `rect` transparent (all four bytes 0): the box of a see-through node,
    /// where the host's picture below the interface shows. What is drawn after it blends over
    /// the transparent pixels.
    Clear {
        /// The rectangle.
        rect: PhysRect,
    },
    /// Starts clipping everything until the matching [`DrawCmd::PopClip`].
    PushClip {
        /// The clip rectangle.
        rect: PhysRect,
        /// Its corner radii.
        radii: Radii,
    },
    /// Ends the innermost clip.
    PopClip,
    /// Starts a group drawn on its own and composited with this opacity (0 to 255).
    PushOpacity {
        /// The opacity of the group.
        alpha: u8,
    },
    /// Ends the innermost group.
    PopOpacity,
}

/// A frame's commands and the point table the polylines index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawList {
    /// The commands in paint order (first is furthest back).
    pub cmds: Vec<DrawCmd>,
    /// The points of the polylines.
    pub points: Vec<[i32; 2]>,
}

impl DrawList {
    /// An empty list.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The glyph runs drawn, in order (one drawn twice is there twice).
    pub fn runs(&self) -> impl Iterator<Item = GlyphRunId> + '_ {
        self.cmds.iter().filter_map(|c| match c {
            DrawCmd::GlyphRun { run, .. } => Some(*run),
            _ => None,
        })
    }

    /// Appends a command.
    pub fn push(&mut self, cmd: DrawCmd) {
        self.cmds.push(cmd);
    }

    /// Appends a polyline through these points (pixel corners).
    pub fn polyline(&mut self, points: &[[i32; 2]], width: u16, color: Rgba) {
        let first = u32::try_from(self.points.len()).unwrap_or(u32::MAX);
        self.points.extend_from_slice(points);
        let len = u32::try_from(points.len()).unwrap_or(u32::MAX);
        self.cmds.push(DrawCmd::Polyline {
            first,
            len,
            width,
            color,
            centred: false,
        });
    }

    /// Empties the list and keeps its capacity.
    pub fn clear(&mut self) {
        self.cmds.clear();
        self.points.clear();
    }

    /// True when every push has its pop and no pop comes first.
    #[must_use]
    pub fn is_balanced(&self) -> bool {
        let (mut clips, mut layers) = (0usize, 0usize);
        for cmd in &self.cmds {
            match cmd {
                DrawCmd::PushClip { .. } => clips += 1,
                DrawCmd::PopClip => {
                    if clips == 0 {
                        return false;
                    }
                    clips -= 1;
                }
                DrawCmd::PushOpacity { .. } => layers += 1,
                DrawCmd::PopOpacity => {
                    if layers == 0 {
                        return false;
                    }
                    layers -= 1;
                }
                _ => {}
            }
        }
        clips == 0 && layers == 0
    }
}

impl DrawCmd {
    /// True for the commands that draw (not the clip and opacity stack).
    #[must_use]
    pub fn draws(&self) -> bool {
        !matches!(
            self,
            Self::PushClip { .. } | Self::PopClip | Self::PushOpacity { .. } | Self::PopOpacity
        )
    }

    /// The pixels the command can change (before clipping), `None` when it changes none.
    #[must_use]
    pub fn bounds(&self, points: &[[i32; 2]]) -> Option<PhysRect> {
        use crate::paint::geom::{grow, is_empty};
        let some = |r: PhysRect| (!is_empty(r)).then_some(r);
        match *self {
            Self::Rect { rect, .. }
            | Self::Border { rect, .. }
            | Self::Image { rect, .. }
            | Self::Clear { rect } => some(rect),
            Self::Shadow {
                rect,
                blur,
                spread,
                offset,
                ..
            } => {
                let mut r = grow(rect, i32::from(spread) + i32::from(blur) / 2 + 1);
                r.x = r.x.saturating_add(i32::from(offset[0]));
                r.y = r.y.saturating_add(i32::from(offset[1]));
                some(r)
            }
            Self::GlyphRun { clip, .. } => some(clip),
            Self::Line { a, b, width, .. } => line_bounds(&[a, b], width),
            Self::Polyline {
                first, len, width, ..
            } => {
                let start = first as usize;
                let end = start.saturating_add(len as usize).min(points.len());
                points.get(start..end).and_then(|p| line_bounds(p, width))
            }
            _ => None,
        }
    }
}

fn line_bounds(points: &[[i32; 2]], width: u16) -> Option<PhysRect> {
    let first = points.first()?;
    let (mut x0, mut y0, mut x1, mut y1) = (first[0], first[1], first[0], first[1]);
    for p in points {
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
    }
    let pad = i32::from(width) / 2 + 1;
    let r = PhysRect {
        x: x0.saturating_sub(pad),
        y: y0.saturating_sub(pad),
        w: x1.saturating_sub(x0).saturating_add(pad * 2),
        h: y1.saturating_sub(y0).saturating_add(pad * 2),
    };
    (width > 0).then_some(r)
}
