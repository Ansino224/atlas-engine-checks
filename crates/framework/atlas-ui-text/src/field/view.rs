//! The view half of the field system: the text a field draws (masking dots for a password, the
//! composition inline), the caret and selection parts placed from the layout of that text,
//! the horizontal scroll that keeps the caret visible, the accessibility state and the run the
//! paint pass asks for.

use atlas_text::{Affinity, Hit, Rect};
use atlas_ui::layout::Rect as UiRect;
use atlas_ui::paint::TextPlacement;
use atlas_ui::widgets::{rect_style, Widgets, FIELD_CARET, FIELD_SELECTION, FIELD_TEXT};
use atlas_ui::{LocalKey, WidgetKey};
use atlas_ui::{UiNode, UiTree};
use atlas_ui_style::StateFlags;

use super::{Field, FieldMode, TextFields};
use crate::{NodeText, TextBridge};

/// What a password field draws for each grapheme cluster.
const MASK: char = '\u{2022}'; // fixed: the usual masking glyph
/// The bytes of one masking dot in UTF-8.
const MASK_LEN: usize = 3; // fixed: U+2022 takes three bytes

impl Field {
    fn password(&self) -> bool {
        self.spec.mode == FieldMode::Password
    }

    /// The composition and the caret index where it shows, unless this is a password field.
    fn composing(&self) -> Option<(&str, usize, Option<[usize; 2]>)> {
        let (text, cursor) = self.edit.preedit()?;
        (!self.password()).then_some((text, self.edit.caret().index, cursor))
    }

    /// The text drawn and measured.
    pub(super) fn display(&self) -> String {
        let text = self.edit.text();
        if self.password() {
            return std::iter::repeat_n(MASK, self.edit.segments().count()).collect();
        }
        match self.composing() {
            Some((pre, at, _)) => {
                let (a, b) = text.split_at(at.min(text.len()));
                format!("{a}{pre}{b}")
            }
            None => text.to_owned(),
        }
    }

    /// A byte index of the text as an index of the display text.
    fn to_display(&self, i: usize) -> usize {
        if self.password() {
            return self.edit.segments().ordinal(i) * MASK_LEN;
        }
        match self.composing() {
            Some((pre, at, _)) if i > at => i + pre.len(),
            _ => i,
        }
    }

    /// A byte index of the display text as an index of the text.
    fn text_index(&self, j: usize) -> usize {
        let s = self.edit.segments();
        if self.password() {
            return s.boundaries().get(j / MASK_LEN).copied().unwrap_or(s.len());
        }
        match self.composing() {
            Some((pre, at, _)) if j > at => j.saturating_sub(pre.len()).max(at),
            _ => j,
        }
    }

    /// The caret in the display text.
    fn display_caret(&self) -> (usize, Affinity) {
        let c = self.edit.caret();
        match self.composing() {
            Some((pre, at, cursor)) => (
                at + cursor.map_or(pre.len(), |c| c[1].min(pre.len())),
                Affinity::Downstream,
            ),
            None => (self.to_display(c.index), c.affinity),
        }
    }
}

fn part(tree: &UiTree, field: UiNode, name: &str) -> Option<UiNode> {
    let local = LocalKey::named(name);
    tree.children(field)
        .find(|c| tree.local_key(*c) == Some(local))
}

/// Shows a part at `r` (relative to the field) or hides it; `true` when its layout changed: one
/// that was hidden may have been laid out empty meanwhile, so it needs a pass at the same place.
fn place(tree: &mut UiTree, field: UiNode, name: &str, r: Option<[f32; 4]>) -> bool {
    let Some(n) = part(tree, field, name) else {
        return false;
    };
    let Some(r) = r else {
        if tree.is_visible(n) == Some(true) {
            let _ = tree.set_visible(n, false);
        }
        return false;
    };
    let style = rect_style(r);
    let moved = tree.layout_style(n) != Some(&style);
    if moved {
        let _ = tree.set_layout_style(n, style);
    }
    let hidden = tree.is_visible(n) != Some(true);
    if hidden {
        let _ = tree.set_visible(n, true);
    }
    moved || hidden
}

/// Draws a selection part as a selected row (`bg_selected` under the text, whose contrast with
/// every text tone the theme audit proves).
fn selected(tree: &mut UiTree, field: UiNode, name: &str) {
    if let Some(n) = part(tree, field, name) {
        let _ = tree.set_flags(n, StateFlags::SELECTED);
    }
}

/// The new scroll of a line of `line_w` in a box of `box_w` so the caret at `caret_x` (of
/// width `caret_w`) is inside the box, moving as little as possible from `scroll`.
#[must_use]
pub fn keep_visible(scroll: f32, caret_x: f32, caret_w: f32, line_w: f32, box_w: f32) -> f32 {
    let mut s = scroll.min((line_w + caret_w - box_w).max(0.0));
    if caret_x - s > box_w - caret_w {
        s = caret_x - box_w + caret_w;
    }
    if caret_x < s {
        s = caret_x;
    }
    s.max(0.0)
}

impl TextFields {
    /// The text node of a field and its rectangle relative to the field, with the field's
    /// absolute rectangle.
    fn boxes(tree: &UiTree, key: WidgetKey) -> Option<(UiNode, UiNode, UiRect, UiRect)> {
        let field = tree.find(key)?;
        let text = part(tree, field, FIELD_TEXT)?;
        Some((
            field,
            text,
            tree.layout_abs_rect(field)?,
            tree.layout_rect(text)?,
        ))
    }

    /// The caret position under a point of the surface, in a field's text.
    pub(super) fn hit(
        &self,
        bridge: &TextBridge,
        tree: &UiTree,
        key: WidgetKey,
        at: [f32; 2],
    ) -> Hit {
        let Some(f) = self.fields.get(&key) else {
            return Hit {
                index: 0,
                affinity: Affinity::Downstream,
            };
        };
        let fallback = Hit {
            index: f.edit.caret().index,
            affinity: f.edit.caret().affinity,
        };
        let Some((_, _, abs, text)) = Self::boxes(tree, key) else {
            return fallback;
        };
        let disp = f.display();
        let line = bridge.caret_rect(&disp, f.style, 0, Affinity::Downstream);
        let x = at[0] - abs.x - text.x + f.scroll;
        let h = bridge.hit_index(&disp, f.style, x, line.y + line.h / 2.0);
        Hit {
            index: f.text_index(h.index),
            affinity: h.affinity,
        }
    }

    /// Places the caret and selection parts of every field, scrolls each so its caret is
    /// visible, writes the accessibility state and marks text that must be drawn again. Call it
    /// after [`TextFields::handle`], after each layout pass and on each tick (the caret blinks);
    /// `true` when a part moved, so another layout pass is due.
    pub fn sync(
        &mut self,
        bridge: &TextBridge,
        tree: &mut UiTree,
        widgets: &mut Widgets,
        now_ms: u64,
    ) -> bool {
        let keys: Vec<WidgetKey> = self.fields.keys().copied().collect();
        let mut moved = false;
        for key in keys {
            let caret_on = self.caret_on(key, now_ms);
            let Some((field, text_node, _, text)) = Self::boxes(tree, key) else {
                continue;
            };
            let Some(f) = self.fields.get_mut(&key) else {
                continue;
            };
            if let Some(s) = tree.style(text_node) {
                f.style = NodeText::of(s);
            }
            let disp = f.display();
            let (ci, ca) = f.display_caret();
            let cr = bridge.caret_rect(&disp, f.style, ci, ca);
            let caret_w = cr.w.max(1.0);
            let line_w = bridge.line_width(&disp, f.style);
            f.scroll = keep_visible(f.scroll, cr.x, caret_w, line_w, text.w);
            let voff = (text.h - cr.h) / 2.0;
            let (x0, y0) = (text.x - f.scroll, text.y + voff);
            let caret = [x0 + cr.x, y0 + cr.y, caret_w, cr.h];
            moved |= place(tree, field, FIELD_CARET, caret_on.then_some(caret));
            let sel = f.edit.selection();
            let focused = f.at_focus.is_some();
            let rects: Vec<Rect> = if sel.is_empty() || !focused {
                Vec::new()
            } else {
                bridge.selection_rects(
                    &disp,
                    f.style,
                    f.to_display(sel.start)..f.to_display(sel.end),
                )
            };
            let mut pieces: Vec<[f32; 4]> = Vec::new();
            for r in rects {
                let a = (x0 + r.x).max(text.x);
                let b = (x0 + r.x + r.w).min(text.x + text.w);
                if b <= a {
                    continue;
                }
                let piece = [a, y0 + r.y, b - a, r.h];
                let full = pieces.len() == FIELD_SELECTION.len();
                match pieces.last_mut() {
                    Some(last) if full => {
                        let right = (last[0] + last[2]).max(b);
                        last[0] = last[0].min(a);
                        last[2] = right - last[0];
                    }
                    _ => pieces.push(piece),
                }
            }
            for (i, name) in FIELD_SELECTION.iter().enumerate() {
                let piece = pieces.get(i).copied();
                if piece.is_some() {
                    selected(tree, field, name);
                }
                moved |= place(tree, field, name, piece);
            }
            // An empty field shows its placeholder, where its text will start.
            // The hint reads in its own tone (`text_tertiary`), the value in the field's.
            let hinted = disp.is_empty() && tree.text(text_node).is_some();
            if let Some(flags) = tree.flags(text_node) {
                let want = if hinted {
                    flags.with(StateFlags::PLACEHOLDER)
                } else {
                    flags.without(StateFlags::PLACEHOLDER)
                };
                let _ = tree.set_flags(text_node, want);
            }
            let hint = tree.text(text_node).filter(|_| disp.is_empty());
            let shown = hint.unwrap_or(&disp);
            f.placed = Some((
                text_node,
                (!shown.is_empty()).then(|| TextPlacement {
                    run: bridge.run_node(shown, f.style),
                    offset: [-f.scroll, voff],
                }),
            ));
            let painted = (disp, f.scroll.to_bits());
            if f.painted.as_ref() != Some(&painted) {
                let _ = tree.mark_paint(text_node);
                f.painted = Some(painted);
            }
            let (text_now, invalid) = (f.edit.text().to_owned(), f.invalid);
            widgets.set_text_state(tree, key, &text_now, [sel.start, sel.end], invalid);
        }
        moved
    }

    /// The run of a field's text node for the paint hooks (placed by the last
    /// [`TextFields::sync`]): the display text, or of an empty field its placeholder, scrolled and
    /// centred on its line. `None` for a node that is not the text of a field.
    #[must_use]
    pub fn glyph_run(&self, node: UiNode) -> Option<TextPlacement> {
        self.fields
            .values()
            .find_map(|f| f.placed.filter(|(n, _)| *n == node))
            .and_then(|(_, p)| p)
    }
}
