//! The commands of one node: what its resolved style and kind draw, in paint order.
//!
//! Order: opacity group begin, shadow, fill, border, divider, focus ring, image, text, custom
//! commands of a hook, the clip of the children. The matching clip and group ends are the
//! "post" commands the walk emits after the children. Drawing commands whose pixels all lie
//! outside the clip are dropped (culling).

use atlas_ui_style::component::StyleValues;
use atlas_ui_style::stroke_icons::{StudioIcon, ICON_GRID, ICON_STROKE};
use atlas_ui_style::tokens::Elevation;
use atlas_ui_style::Rgba;

use crate::layout::PhysRect;
use crate::paint::geom::{
    clamp_radii, grow, intersect, is_empty, snap_border, snap_len, union_opt,
};
use crate::paint::list::{DrawCmd, DrawList, Fill};
use crate::paint::pass::PaintHooks;
use crate::paint::shift::NodeCmds;
use crate::{NodeKind, UiNode};

/// Everything the commands of a node depend on.
pub(crate) struct NodeIn<'a> {
    pub node: UiNode,
    pub kind: NodeKind,
    pub text: &'a str,
    pub style: Option<&'a StyleValues>,
    pub rect: PhysRect,
    pub clip: Option<PhysRect>,
    pub scale: f32,
    pub clips_children: bool,
    /// The node is a window onto the host's picture ([`crate::Decl::see_through`]).
    pub see_through: bool,
}

/// The commands built for a node.
#[derive(Debug, Default)]
pub(crate) struct NodeOut {
    pub cmds: Vec<DrawCmd>,
    pub points: Vec<[i32; 2]>,
    /// How many commands come before the children (the rest are the post commands).
    pub pre: usize,
    /// The pixels the drawing commands can change, inside the clip.
    pub own: Option<PhysRect>,
    /// The node wraps its children in a group or a clip.
    pub group: bool,
    custom: DrawList,
}

/// Shadow of an elevation level in logical pixels: blur, vertical offset and alpha.
fn shadow_of(level: Elevation) -> Option<(f32, f32, u8)> {
    match level {
        Elevation::Flat | Elevation::Raised => None,
        Elevation::Menu => Some((12.0, 4.0, 64)), // fixed: the soft shadow of menus and popovers
        Elevation::Dialog => Some((24.0, 8.0, 80)), // fixed: the wide shadow of dialogs
        Elevation::Toast => Some((16.0, 6.0, 72)), // fixed: the shadow of toasts
    }
}

impl NodeOut {
    /// What was built, as it is compared.
    pub(crate) fn cmds(&self) -> NodeCmds<'_> {
        NodeCmds {
            cmds: &self.cmds,
            points: &self.points,
            pre: self.pre,
        }
    }

    fn push(&mut self, cmd: DrawCmd, clip: Option<PhysRect>) {
        let Some(bounds) = cmd.bounds(&self.points) else {
            return;
        };
        let seen = match clip {
            Some(c) => intersect(bounds, c),
            None => Some(bounds),
        };
        let Some(seen) = seen else {
            return;
        };
        self.own = union_opt(self.own, Some(seen));
        self.cmds.push(cmd);
    }
}

fn px(v: u8, scale: f32) -> i32 {
    snap_len(f32::from(v), scale)
}

/// Builds the commands of a node into `out`, replacing what it held.
pub(crate) fn emit(inp: &NodeIn<'_>, hooks: &mut dyn PaintHooks, out: &mut NodeOut) {
    out.cmds.clear();
    out.points.clear();
    out.own = None;
    out.group = false;
    if inp.see_through {
        see_through(inp, out);
        return;
    }
    let clip = inp.clip;
    let rect = inp.rect;
    let mut radii = [0u16; 4];
    if let Some(s) = inp.style {
        if s.opacity_pct < 100 {
            let alpha = (u32::from(s.opacity_pct) * 255 + 50) / 100;
            out.cmds.push(DrawCmd::PushOpacity {
                alpha: u8::try_from(alpha).unwrap_or(255),
            });
            out.group = true;
        }
        if !is_empty(rect) {
            let r = if s.radius == u8::MAX {
                u16::MAX
            } else {
                u16::try_from(px(s.radius, inp.scale)).unwrap_or(0)
            };
            radii = clamp_radii([r; 4], rect);
            solid_parts(s, inp, radii, out);
        }
    }
    // An image node that names an icon of the Studio set draws its strokes, not its text.
    let icon = (inp.kind == NodeKind::Image)
        .then(|| StudioIcon::from_name(inp.text))
        .flatten();
    if !is_empty(rect) {
        if let (Some(icon), Some(s)) = (icon, inp.style) {
            icon_strokes(icon, s.fg, inp, out);
        }
        if inp.kind == NodeKind::Image && icon.is_none() {
            if let Some(i) = hooks.image(inp.node) {
                out.push(
                    DrawCmd::Image {
                        rect,
                        image: i.image,
                        uv: i.uv,
                        tint: i.tint,
                        fit: i.fit,
                        filter: i.filter,
                    },
                    clip,
                );
            }
        }
        if let (Some(s), false, None) = (inp.style, inp.text.is_empty(), icon) {
            if let Some(t) = hooks.glyph_run(inp.node, inp.text, s) {
                let origin = [
                    rect.x.saturating_add(snap_len(t.offset[0], inp.scale)),
                    rect.y.saturating_add(snap_len(t.offset[1], inp.scale)),
                ];
                out.push(
                    DrawCmd::GlyphRun {
                        origin,
                        color: s.fg,
                        run: t.run,
                        clip: rect,
                    },
                    clip,
                );
            }
        }
        if matches!(inp.kind, NodeKind::Canvas | NodeKind::GraphCanvas) {
            out.custom.clear();
            hooks.custom(inp.node, rect, &mut out.custom);
            let base = u32::try_from(out.points.len()).unwrap_or(u32::MAX);
            let custom = std::mem::take(&mut out.custom);
            out.points.extend_from_slice(&custom.points);
            // Its groups and clips too, when each has its end: those of other nodes stay theirs.
            let balanced = custom.is_balanced();
            for cmd in &custom.cmds {
                if cmd.draws() {
                    out.push(cmd.moved_points(base), clip);
                } else if balanced {
                    out.cmds.push(*cmd);
                }
            }
            out.custom = custom;
        }
    }
    if inp.clips_children {
        out.cmds.push(DrawCmd::PushClip { rect, radii });
        out.group = true;
    }
    out.pre = out.cmds.len();
    if inp.clips_children {
        out.cmds.push(DrawCmd::PopClip);
    }
    if inp.style.is_some_and(|s| s.opacity_pct < 100) {
        out.cmds.push(DrawCmd::PopOpacity);
    }
}

/// A see-through node: its box cleared to transparent and its children clipped to it. Nothing
/// of its own style is drawn: the host's picture below the interface is its content.
fn see_through(inp: &NodeIn<'_>, out: &mut NodeOut) {
    let rect = inp.rect;
    out.push(DrawCmd::Clear { rect }, inp.clip);
    out.cmds.push(DrawCmd::PushClip {
        rect,
        radii: [0; 4],
    });
    out.group = true;
    out.pre = out.cmds.len();
    out.cmds.push(DrawCmd::PopClip);
}

/// The strokes of `icon`, centred in the node's square, in `color`: one polyline per stroke,
/// 1.75 grid units wide rounded to whole physical pixels, at least one. An odd width puts the
/// points on pixel centres and an even one on pixel corners, so a straight stroke covers whole
/// pixels either way (a one-pixel line on corners would be two half-lit rows, L-studio-31).
fn icon_strokes(icon: StudioIcon, color: Rgba, inp: &NodeIn<'_>, out: &mut NodeOut) {
    let rect = inp.rect;
    let side = rect.w.min(rect.h);
    let (x0, y0) = (rect.x + (rect.w - side) / 2, rect.y + (rect.h - side) / 2);
    #[expect(
        clippy::cast_precision_loss,
        reason = "an icon side is a few hundred pixels"
    )]
    let k = side as f32 / ICON_GRID;
    let px = snap_len(ICON_STROKE * k, 1.0).max(1);
    let width = u16::try_from(px).unwrap_or(1);
    let centred = px % 2 == 1;
    // A centre is half a pixel past the corner of the same index.
    let shift = if centred { 0.5 } else { 0.0 };
    let at = |v: f32| snap_len(v * k - shift, 1.0);
    for line in icon.strokes() {
        let first = u32::try_from(out.points.len()).unwrap_or(u32::MAX);
        out.points
            .extend(line.iter().map(|p| [x0 + at(p[0]), y0 + at(p[1])]));
        let len = u32::try_from(line.len()).unwrap_or(0);
        out.push(
            DrawCmd::Polyline {
                first,
                len,
                width,
                color,
                centred,
            },
            inp.clip,
        );
    }
}

/// Shadow, fill, border, divider and focus ring.
fn solid_parts(s: &StyleValues, inp: &NodeIn<'_>, radii: [u16; 4], out: &mut NodeOut) {
    let (rect, clip, scale) = (inp.rect, inp.clip, inp.scale);
    if let Some((blur, dy, alpha)) = shadow_of(s.elevation) {
        out.push(
            DrawCmd::Shadow {
                rect,
                radii,
                blur: u16::try_from(snap_len(blur, scale)).unwrap_or(0),
                spread: 0,
                offset: [0, i16::try_from(snap_len(dy, scale)).unwrap_or(0)],
                color: Rgba {
                    r: 0,
                    g: 0,
                    b: 0,
                    a: alpha,
                },
            },
            clip,
        );
    }
    let text_only = matches!(inp.kind, NodeKind::Label | NodeKind::RichText);
    if s.bg.a > 0 && !text_only {
        out.push(
            DrawCmd::Rect {
                rect,
                radii,
                fill: Fill::Solid(s.bg),
            },
            clip,
        );
    }
    if s.border_width > 0 && s.border.a > 0 {
        let w = snap_border(f32::from(s.border_width), scale);
        out.push(
            DrawCmd::Border {
                rect,
                widths: [w; 4],
                radii,
                color: s.border,
            },
            clip,
        );
    }
    if s.divider_width > 0 && s.divider.a > 0 {
        let t = i32::from(snap_border(f32::from(s.divider_width), scale)).min(rect.h);
        out.push(
            DrawCmd::Rect {
                rect: PhysRect {
                    x: rect.x,
                    y: rect.y + rect.h - t,
                    w: rect.w,
                    h: t,
                },
                radii: [0; 4],
                fill: Fill::Solid(s.divider),
            },
            clip,
        );
    }
    if s.focus_ring_width > 0 && s.focus_ring.a > 0 {
        let w = snap_border(f32::from(s.focus_ring_width), scale);
        let gap = px(s.focus_ring_offset, scale);
        let grown = u16::try_from(gap + i32::from(w)).unwrap_or(0);
        out.push(
            DrawCmd::Border {
                rect: grow(rect, gap + i32::from(w)),
                widths: [w; 4],
                radii: radii.map(|r| r.saturating_add(grown)),
                color: s.focus_ring,
            },
            clip,
        );
    }
}
