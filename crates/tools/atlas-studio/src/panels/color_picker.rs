//! The colour picker of a colour field, opened and closed by the row's swatch: a saturation and
//! value square, a hue strip and, for a colour with four channels, an alpha strip. A press, a
//! drag or a click in it shows the colour in the swatch and in the viewport with nothing
//! written; the release writes one `scene.entity.set` (one undo step). The picker and the hex text
//! of the row work on the colour as a screen has it (sRGB) and the swatch shows it; the file keeps
//! its linear channels. The hex text of the row stays the typed entry.

use atlas_reflect::Value;
use atlas_ui::input::{Button, Dispatch, EventKind, HitMode, PointerKind};
use atlas_ui::layout::{Edges, LayoutStyle, Len, Position};
use atlas_ui::widgets::Widget;
use atlas_ui::{Decl, LocalKey, NodeKind, NodeProps, StyleOverrides, UiNode};
use atlas_ui_style::{Component, Rgba};

use super::inspector::Inspector;
use super::inspector_parts::srgb_color;
use super::inspector_rows::{Row, RowKind};
use super::number::{to_linear, to_srgb};
use crate::panel::PanelCx;

/// The name of the picker.
pub const PICKER: &str = "picker";
/// The name of its saturation and value square.
pub const PICKER_SV: &str = "sv";
/// The name of its hue strip.
pub const PICKER_HUE: &str = "hue";
/// The name of its alpha strip.
pub const PICKER_ALPHA: &str = "alpha";

/// The width of the square and the strips, logical pixels (studio-visual-language 11).
const WIDTH: f32 = 200.0; // fixed: studio-visual-language, colour picker
/// The padding of the picker and the gap between its parts.
const PAD: f32 = 8.0; // fixed: studio-visual-language, colour picker
/// The height of the saturation and value square.
const SV_H: f32 = 120.0; // fixed: studio-visual-language, colour picker
/// The height of a strip.
const STRIP_H: f32 = 12.0; // fixed: studio-visual-language, colour picker
/// The cells of the square across and down, of the hue strip and of the alpha strip.
const SV_COLS: usize = 20; // fixed: 10 px cells across the square
const SV_ROWS: usize = 12; // fixed: 10 px cells down the square
const HUE_CELLS: usize = 30; // fixed: a hue every 12 degrees
const ALPHA_CELLS: usize = 10; // fixed: an alpha every tenth
/// The size of the square's knob and the width of a strip's mark.
const KNOB: f32 = 6.0; // fixed: studio-visual-language, colour picker
const MARK: f32 = 2.0; // fixed: studio-visual-language, colour picker

/// The `r g b` of a hue (0 to 1, a turn), a saturation and a value.
#[must_use]
pub fn hsv_to_rgb([hue, sat, val]: [f64; 3]) -> [f64; 3] {
    let sixth = (hue - hue.floor()) * 6.0;
    let frac = sixth - sixth.floor();
    let low = val * (1.0 - sat);
    let fall = val * (1.0 - sat * frac);
    let rise = val * (1.0 - sat * (1.0 - frac));
    // The sector is 0 to 5: the whole turns were taken off.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the sector is in 0..6"
    )]
    match sixth.floor() as u8 {
        0 => [val, rise, low],
        1 => [fall, val, low],
        2 => [low, val, rise],
        3 => [low, fall, val],
        4 => [rise, low, val],
        _ => [val, low, fall],
    }
}

/// The hue (0 to 1), saturation and value of `r g b` (each clamped to 0 to 1); a grey has hue 0.
#[must_use]
pub fn rgb_to_hsv(rgb: [f64; 3]) -> [f64; 3] {
    let [red, green, blue] = rgb.map(|c| c.clamp(0.0, 1.0));
    let max = red.max(green).max(blue);
    let min = red.min(green).min(blue);
    let span = max - min;
    let sat = if max > 0.0 { span / max } else { 0.0 };
    // The largest channel picks the sector; ties go red, then green.
    let hue = if span <= 0.0 {
        0.0
    } else if red >= green && red >= blue {
        ((green - blue) / span).rem_euclid(6.0) / 6.0
    } else if green >= blue {
        ((blue - red) / span + 2.0) / 6.0
    } else {
        ((red - green) / span + 4.0) / 6.0
    };
    [hue, sat, max]
}

/// A part of the picker a press holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Strip {
    Sv,
    Hue,
    Alpha,
}

/// An open picker.
#[derive(Clone, Debug)]
pub(super) struct Picking {
    /// The row of the colour.
    pub row: String,
    pub hsv: [f64; 3],
    /// The fourth channel, when the colour has one.
    pub alpha: Option<f64>,
    /// Its top left corner inside the panel content.
    pub at: [f32; 2],
    /// The part a press holds.
    pub held: Option<Strip>,
}

impl Picking {
    /// A picker of the channels `channels` (none: white), placed at `at`.
    pub fn open(row: &str, channels: &[f64], at: [f32; 2]) -> Self {
        let c = |i: usize| channels.get(i).copied().unwrap_or(1.0);
        Self {
            row: row.to_owned(),
            hsv: {
                let shown = to_srgb(&[c(0), c(1), c(2)]);
                rgb_to_hsv([0, 1, 2].map(|i| shown.get(i).copied().unwrap_or(1.0)))
            },
            alpha: channels.get(3).copied(),
            at,
            held: None,
        }
    }

    /// The channels of the colour it shows, linear as the file has them.
    #[must_use]
    pub fn channels(&self) -> Vec<f64> {
        let mut out = to_linear(&hsv_to_rgb(self.hsv));
        out.extend(self.alpha);
        out
    }

    /// Takes the pointer at the fractions `fx`, `fy` (0 to 1) of the part `strip`.
    fn take(&mut self, strip: Strip, fx: f64, fy: f64) {
        match strip {
            Strip::Sv => {
                self.hsv[1] = fx;
                self.hsv[2] = 1.0 - fy;
            }
            Strip::Hue => self.hsv[0] = fx.min(1.0 - 1e-9),
            Strip::Alpha => self.alpha = self.alpha.map(|_| fx),
        }
    }
}

fn sized(w: f32, h: f32) -> LayoutStyle {
    sized_in(LayoutStyle::row(), w, h)
}

fn sized_in(mut s: LayoutStyle, w: f32, h: f32) -> LayoutStyle {
    s.width = Len::Px(w);
    s.height = Len::Px(h);
    s.shrink = 0.0;
    s
}

/// A painted cell that lets the pointer through to its part.
fn cell(name: &str, w: f32, h: f32, color: Rgba, opacity: Option<u8>) -> Widget {
    Widget::new(
        Decl::named(name, NodeKind::Panel).overrides(StyleOverrides {
            bg: Some(color),
            border: Some(color),
            opacity_pct: opacity,
            ..StyleOverrides::NONE
        }),
    )
    .with_layout(sized(w, h))
    .with_props(NodeProps::new().hit(HitMode::Pass))
}

/// A mark at `x`, `y` inside its part.
fn mark(x: f32, y: f32, w: f32, h: f32, color: Rgba) -> Widget {
    let mut style = sized(w, h);
    style.position = Position::Absolute(Edges {
        start: Len::Px(x),
        end: Len::Auto,
        top: Len::Px(y),
        bottom: Len::Auto,
    });
    cell("mark", w, h, color, None).with_layout(style)
}

/// A part the pointer presses and drags; its cells in a row, or in rows of a column.
fn part(name: &str, h: f32, column: bool) -> Widget {
    let style = if column {
        sized_in(LayoutStyle::column(), WIDTH, h)
    } else {
        sized(WIDTH, h)
    };
    Widget::new(Decl::named(name, NodeKind::Panel))
        .with_layout(style)
        .with_props(NodeProps::new().hit(HitMode::Solid).capture_on_press())
}

fn rgb(c: [f64; 3]) -> Rgba {
    srgb_color(&c)
}

/// The picker of `p`, its marks in `marks`.
pub(super) fn widget(picking: &Picking, marks: Rgba) -> Widget {
    let [hue_now, sat_now, val_now] = picking.hsv;
    let (cw, ch) = (WIDTH / SV_COLS as f32, SV_H / SV_ROWS as f32);
    let mut sv = part(PICKER_SV, SV_H, true);
    for j in 0..SV_ROWS {
        let value = 1.0 - j as f64 / (SV_ROWS - 1) as f64;
        let mut line = Widget::new(Decl::named(&format!("r{j}"), NodeKind::Container))
            .with_layout(sized(WIDTH, ch))
            .with_props(NodeProps::new().hit(HitMode::Pass));
        for i in 0..SV_COLS {
            let sat = i as f64 / (SV_COLS - 1) as f64;
            let shown = rgb(hsv_to_rgb([hue_now, sat, value]));
            line = line.child(cell(&format!("c{i}"), cw, ch, shown, None));
        }
        sv = sv.child(line);
    }
    #[expect(clippy::cast_possible_truncation, reason = "a fraction of the width")]
    let (kx, ky) = (sat_now as f32 * WIDTH, (1.0 - val_now as f32) * SV_H);
    sv = sv.child(mark(kx - KNOB / 2.0, ky - KNOB / 2.0, KNOB, KNOB, marks));

    let hw = WIDTH / HUE_CELLS as f32;
    let mut hue = part(PICKER_HUE, STRIP_H, false);
    for i in 0..HUE_CELLS {
        let shown = rgb(hsv_to_rgb([i as f64 / HUE_CELLS as f64, 1.0, 1.0]));
        hue = hue.child(cell(&format!("c{i}"), hw, STRIP_H, shown, None));
    }
    #[expect(clippy::cast_possible_truncation, reason = "a fraction of the width")]
    let hx = hue_now as f32 * WIDTH;
    hue = hue.child(mark(hx - MARK / 2.0, 0.0, MARK, STRIP_H, marks));

    let mut style = LayoutStyle::column();
    style.width = Len::Px(WIDTH + 2.0 * PAD);
    style.padding = Edges::all(Len::Px(PAD));
    style.position = Position::Absolute(Edges {
        start: Len::Px(picking.at[0]),
        end: Len::Auto,
        top: Len::Px(picking.at[1]),
        bottom: Len::Auto,
    });
    if let atlas_ui::layout::Container::Stack(st) = &mut style.container {
        st.gap = Len::Px(PAD);
    }
    let mut frame =
        Widget::new(Decl::named(PICKER, NodeKind::Panel).component(Component::ColorPicker))
            .with_layout(style)
            .with_props(NodeProps::new().hit(HitMode::Solid))
            .child(sv)
            .child(hue);
    if let Some(alpha) = picking.alpha {
        let aw = WIDTH / ALPHA_CELLS as f32;
        let shown = rgb(hsv_to_rgb(picking.hsv));
        let mut strip = part(PICKER_ALPHA, STRIP_H, false);
        for i in 0..ALPHA_CELLS {
            #[expect(clippy::cast_possible_truncation, reason = "0 to 100")]
            let pct = ((i + 1) * 100 / ALPHA_CELLS) as u8;
            strip = strip.child(cell(&format!("c{i}"), aw, STRIP_H, shown, Some(pct)));
        }
        #[expect(clippy::cast_possible_truncation, reason = "a fraction of the width")]
        let ax = alpha as f32 * WIDTH;
        frame = frame.child(strip.child(mark(ax - MARK / 2.0, 0.0, MARK, STRIP_H, marks)));
    }
    frame
}

impl Inspector {
    /// Opens the picker of a colour row under its swatch `swatch`, or closes it when it is open.
    pub(super) fn toggle_picker(&mut self, cx: &PanelCx<'_>, row: &Row, swatch: Option<UiNode>) {
        if self.picking.take().is_some() {
            self.rebuild = true;
            return;
        }
        let RowKind::Color(channels) = &row.kind else {
            return;
        };
        let content = cx.node.and_then(|n| cx.tree.layout_abs_rect(n));
        let tall = 3.0 * PAD
            + SV_H
            + STRIP_H
            + if channels.len() > 3 {
                PAD + STRIP_H
            } else {
                0.0
            };
        let at = match (content, swatch.and_then(|n| cx.tree.layout_abs_rect(n))) {
            (Some(c), Some(s)) => {
                let x = (s.x - c.x).min(c.w - WIDTH - 2.0 * PAD).max(0.0);
                let below = s.y + s.h - c.y + 2.0;
                // Above the swatch when it does not fit below.
                let y = if below + tall > c.h {
                    (s.y - c.y - 2.0 - tall).max(0.0)
                } else {
                    below
                };
                [x, y]
            }
            _ => [0.0, 0.0],
        };
        self.picking = Some(Picking::open(&row.key, channels, at));
        self.rebuild = true;
    }

    /// The part of the picker `node` is in.
    fn strip_of(cx: &PanelCx<'_>, node: Option<UiNode>) -> Option<(Strip, UiNode)> {
        let mut n = node?;
        let mut found = None;
        loop {
            let key = cx.tree.local_key(n)?;
            if key == LocalKey::named(PICKER) {
                return found;
            }
            if found.is_none() {
                for (name, strip) in [
                    (PICKER_SV, Strip::Sv),
                    (PICKER_HUE, Strip::Hue),
                    (PICKER_ALPHA, Strip::Alpha),
                ] {
                    if key == LocalKey::named(name) {
                        found = Some((strip, n));
                    }
                }
            }
            n = cx.tree.parent(n)?;
        }
    }

    /// The picker's part of the events: a press, a drag and a release in it. True when the
    /// event was the picker's.
    pub(super) fn picker_event(&mut self, cx: &mut PanelCx<'_>, d: &Dispatch) -> bool {
        let EventKind::Pointer(p) = &d.event else {
            return false;
        };
        if self.picking.is_none() {
            return false;
        }
        let node = cx.tree.find(d.target);
        let hit = Self::strip_of(cx, node);
        let held = self.picking.as_ref().and_then(|pk| pk.held);
        let strip = match (p.kind, hit, held) {
            (PointerKind::Down, Some((strip, _)), _) if p.button == Some(Button::Left) => strip,
            (PointerKind::Move | PointerKind::Up, _, Some(strip)) => strip,
            (PointerKind::Cancel, _, Some(_)) => {
                if let Some(pk) = self.picking.as_mut() {
                    pk.held = None;
                }
                Self::end_preview(cx);
                self.rebuild = true;
                return true;
            }
            _ => return hit.is_some(),
        };
        let rect = hit
            .map(|(_, n)| n)
            .or(node)
            .and_then(|n| cx.tree.layout_abs_rect(n));
        let (Some(rect), Some(row)) =
            (rect, self.picking.as_ref().and_then(|pk| self.row(&pk.row)))
        else {
            return true;
        };
        let fx = f64::from(((p.position[0] - rect.x) / rect.w.max(1.0)).clamp(0.0, 1.0));
        let fy = f64::from(((p.position[1] - rect.y) / rect.h.max(1.0)).clamp(0.0, 1.0));
        let Some(pk) = self.picking.as_mut() else {
            return true;
        };
        pk.take(strip, fx, fy);
        pk.held = (p.kind != PointerKind::Up).then_some(strip);
        let channels = pk.channels();
        let value = Value::List(channels.iter().copied().map(Value::Float).collect());
        if p.kind == PointerKind::Up {
            Self::end_preview(cx);
            let same = matches!(&row.kind, RowKind::Color(old) if *old == channels);
            if !same {
                self.set(cx, &row.key, &row, value);
            }
        } else {
            self.preview_view(cx, &row, &value);
        }
        self.rebuild = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_round_trips_the_primaries_and_greys() {
        for (rgb, hsv) in [
            ([1.0, 0.0, 0.0], [0.0, 1.0, 1.0]),
            ([0.0, 1.0, 0.0], [1.0 / 3.0, 1.0, 1.0]),
            ([0.0, 0.0, 1.0], [2.0 / 3.0, 1.0, 1.0]),
            ([0.5, 0.5, 0.5], [0.0, 0.0, 0.5]),
            ([1.0, 1.0, 0.0], [1.0 / 6.0, 1.0, 1.0]),
        ] {
            let got = rgb_to_hsv(rgb);
            for (g, w) in got.iter().zip(hsv) {
                assert!((g - w).abs() < 1e-12, "{rgb:?}: {got:?}");
            }
            let back = hsv_to_rgb(got);
            for (b, w) in back.iter().zip(rgb) {
                assert!((b - w).abs() < 1e-12, "{rgb:?}: {back:?}");
            }
        }
    }

    #[test]
    fn a_pick_keeps_the_alpha_of_a_four_channel_colour() {
        let mut p = Picking::open("f:x", &[1.0, 1.0, 1.0, 0.5], [0.0, 0.0]);
        p.take(Strip::Sv, 1.0, 0.0);
        assert_eq!(p.channels(), vec![1.0, 0.0, 0.0, 0.5]);
        p.take(Strip::Alpha, 0.25, 0.0);
        assert!((p.channels()[3] - 0.25).abs() < 1e-12);
        let mut three = Picking::open("f:y", &[], [0.0, 0.0]);
        three.take(Strip::Alpha, 0.25, 0.0);
        assert_eq!(three.channels(), vec![1.0, 1.0, 1.0], "no alpha, none made");
    }
}
