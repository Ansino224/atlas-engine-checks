//! What a bar of the window does when it is too narrow (SA-7): each of its parts has forms, the
//! widest first, and a bar takes the first step of its list whose widths fit: labels go before
//! icons, a part with no form left is in the bar's menu (`more`). The widths are measured, so a
//! translation, a font or a scale moves the steps by itself.

use atlas_ui::layout::{Avail, Constraint, Container, LayoutStyle, Len, MeasureCall, Position};
use atlas_ui::widgets::{menu_button, MenuEntry, Metrics, Widget};
use atlas_ui::{Decl, LocalKey, NodeKind};
use atlas_ui_host::Seen;
use atlas_ui_style::{resolve, Component, State, StudioIcon, StyleValues, Theme};
use atlas_ui_text::{NodeText, TextBridge};

use crate::look::{icon_in, ICON_BUTTON, ICON_LIST};
use crate::panel::Shared;

/// The name of the menu of what does not fit a bar.
pub const MORE: &str = "more";

/// The room a text keeps over its measure, for the rounding of a layout to pixels.
const SLACK: f32 = 1.0; // fixed: a pixel

/// Measures widgets before they are declared.
#[derive(Clone, Copy, Debug)]
pub struct Ruler<'a> {
    /// The text of the interface.
    pub text: &'a TextBridge,
    /// The tree of the frame before (its theme and density).
    pub tree: &'a Seen<'a>,
    /// The width of the window, logical pixels.
    pub width: f32,
}

impl Ruler<'_> {
    /// The style of a node at rest.
    fn style(&self, decl: &Decl) -> StyleValues {
        let component = decl.component.unwrap_or(decl.kind.default_component());
        let ctx = self.tree.style_context();
        resolve(component, State::Rest, ctx.theme(), ctx.density())
    }

    /// The width of the text a node shows, in its style.
    fn text_width(&self, decl: &Decl) -> f32 {
        self.measure(decl.kind, &decl.text, &self.style(decl)) + SLACK
    }

    /// The width of a label of `component` that shows `text`, its padding included.
    #[must_use]
    pub fn label(&self, component: Component, text: &str) -> f32 {
        let decl = Decl::named("", NodeKind::Label).component(component);
        let style = self.style(&decl);
        self.measure(NodeKind::Label, text, &style) + SLACK + 2.0 * f32::from(style.pad_x)
    }

    /// `text` with the line breaks that make it fit a label of `component` `width` wide: after a
    /// space, else inside a word that has no room. Nothing of the text is dropped.
    #[must_use]
    pub fn wrap(&self, component: Component, text: &str, width: f32) -> String {
        let decl = Decl::named("", NodeKind::Label).component(component);
        let style = self.style(&decl);
        let room = width - SLACK - 2.0 * f32::from(style.pad_x);
        let wide = |t: &str| self.measure(NodeKind::Label, t, &style);
        let space = wide("x x") - wide("xx");
        let mut out = String::with_capacity(text.len() + 8);
        let mut used = 0.0;
        for piece in text.split_inclusive(' ') {
            let word = piece.trim_end_matches(' ');
            let w = wide(word);
            if used > 0.0 && used + w > room {
                out.push('\n');
                used = 0.0;
            }
            if w > room {
                for c in word.chars() {
                    let mut buffer = [0; 4];
                    let cw = wide(c.encode_utf8(&mut buffer));
                    if used > 0.0 && used + cw > room {
                        out.push('\n');
                        used = 0.0;
                    }
                    out.push(c);
                    used += cw;
                }
            } else {
                out.push_str(word);
                used += w;
            }
            let spaces = piece.len() - word.len();
            out.push_str(&piece[word.len()..]);
            used += space * spaces as f32;
        }
        out
    }

    fn measure(&self, kind: NodeKind, text: &str, style: &StyleValues) -> f32 {
        let Some(node) = self.tree.root().filter(|_| !text.is_empty()) else {
            return 0.0;
        };
        let call = MeasureCall {
            node,
            kind,
            text,
            constraint: Constraint {
                known_w: None,
                known_h: None,
                avail_w: Avail::MaxContent,
                avail_h: Avail::MaxContent,
            },
        };
        self.text.clone().measure_node(&call, NodeText::of(style)).w
    }

    /// The least width of `widget` with nothing of it cut: what shrinks counts what it holds.
    #[must_use]
    pub fn least(&self, widget: &Widget) -> f32 {
        self.node(widget, &widget.decl, &mut Vec::new())
    }

    fn node(&self, widget: &Widget, decl: &Decl, path: &mut Vec<LocalKey>) -> f32 {
        let own = LayoutStyle::for_kind(decl.kind);
        let style = widget.layout_at(path).unwrap_or(&own);
        let px = |len: Len| match len {
            Len::Px(v) => Some(v),
            _ => None,
        };
        let mut inner = 0.0;
        if style.measured {
            inner = self.text_width(decl);
        }
        if let Container::Stack(stack) = &style.container {
            let mut sum = 0.0;
            let mut widest = 0.0_f32;
            let mut parts = 0.0;
            for child in &decl.children {
                path.push(child.local);
                let flows = widget
                    .layout_at(path)
                    .is_none_or(|s| matches!(s.position, Position::Flow));
                // A menu is a closed popup: it takes no room.
                if flows && child.kind != NodeKind::Popup {
                    let w = self.node(widget, child, path);
                    sum += w;
                    widest = widest.max(w);
                    parts += 1.0_f32;
                }
                path.pop();
            }
            let row = stack.axis == atlas_ui::layout::Axis::Row;
            let gaps = px(stack.gap).unwrap_or(0.0) * (parts - 1.0).max(0.0);
            inner = inner.max(if row { sum + gaps } else { widest });
        }
        let pad =
            |e: &atlas_ui::layout::Edges| px(e.start).unwrap_or(0.0) + px(e.end).unwrap_or(0.0);
        let least = px(style.min_width);
        // The host gives a node of text the padding of its style.
        let padding = match decl.kind {
            NodeKind::Label | NodeKind::Button | NodeKind::TextInput => {
                2.0 * f32::from(self.style(decl).pad_x)
            }
            _ => pad(&style.padding),
        };
        let wide = match (px(style.width), least) {
            (Some(w), Some(min)) if style.shrink > 0.0 => w.min((inner + padding).max(min)),
            (Some(w), _) => w,
            _ => (inner + padding).max(least.unwrap_or(0.0)),
        };
        wide + pad(&style.margin)
    }
}

/// A part of a bar: its forms, the widest first, and what its menu has when a form does not.
#[derive(Debug)]
pub(super) struct Part {
    /// The forms.
    pub forms: Vec<Widget>,
    /// The first form the bar's menu has the entries with (one past the last: no form).
    pub fold_at: usize,
    /// What the bar's menu has then.
    pub folded: Vec<MenuEntry>,
}

/// A bar's parts in the forms that fit, and the menu of what does not.
#[derive(Debug)]
pub(super) struct Folded {
    /// The parts in order, `None` for one with no form left.
    pub parts: Vec<Option<Widget>>,
    /// The menu's button.
    pub more: Option<Widget>,
}

/// The bar's step: part `.0` takes form `.1` (its number of forms: none).
pub(super) type Step = (usize, usize);

/// The form of each part that fits `room`: the widest of each, then the steps in order until
/// the widths, the gaps between the parts and, when a part has entries in it, the menu
/// (`more` wide) fit; `widths` are the parts' widths by form, `fold_at` the form from which a part
/// has entries in the menu.
fn choose(
    widths: &[Vec<f32>],
    fold_at: &[usize],
    steps: &[Step],
    gap: f32,
    more: f32,
    room: f32,
) -> Vec<usize> {
    let mut forms = vec![0; widths.len()];
    let fits = |forms: &[usize]| {
        let shown = widths.iter().zip(forms).filter_map(|(w, f)| w.get(*f));
        let (mut sum, mut count) = shown.fold((0.0, 0_u16), |(s, n), w| (s + w, n + 1));
        if forms.iter().zip(fold_at).any(|(f, at)| f >= at) {
            sum += more;
            count += 1;
        }
        sum + gap * f32::from(count.saturating_sub(1)) <= room
    };
    for (part, form) in steps {
        if fits(&forms) {
            break;
        }
        if let Some(f) = forms.get_mut(*part) {
            *f = (*f).max(*form);
        }
    }
    forms
}

/// The parts of a bar in the forms that fit `room`, and the menu of what does not.
pub(super) fn fold(
    parts: Vec<Part>,
    steps: &[Step],
    (gap, room): (f32, f32),
    ruler: &Ruler<'_>,
    shared: &Shared,
    theme: &Theme,
) -> Folded {
    let widths: Vec<Vec<f32>> = parts
        .iter()
        .map(|p| p.forms.iter().map(|w| ruler.least(w)).collect())
        .collect();
    let fold_at: Vec<usize> = parts.iter().map(|p| p.fold_at).collect();
    let forms = choose(&widths, &fold_at, steps, gap, ICON_BUTTON, room);
    let mut menu = Vec::new();
    let mut shown = Vec::new();
    for (part, form) in parts.into_iter().zip(forms) {
        let Part {
            mut forms,
            fold_at,
            folded,
        } = part;
        if form >= fold_at {
            if !menu.is_empty() {
                menu.push(MenuEntry::Separator);
            }
            menu.extend(folded);
        }
        shown.push((form < forms.len()).then(|| forms.swap_remove(form)));
    }
    let more = (!menu.is_empty()).then(|| {
        let icon = icon_in(
            "icon",
            StudioIcon::More,
            ICON_LIST,
            theme.color(atlas_ui_style::ColorRole::TextMuted),
        );
        let title = shared.text("bar.more", &[]);
        menu_button(
            MORE,
            &Metrics::default(),
            icon,
            [ICON_BUTTON, ICON_BUTTON],
            &title,
            "bar.more",
            &menu,
        )
    });
    Folded { parts: shown, more }
}

#[cfg(test)]
mod tests {
    use super::choose;

    #[test]
    fn the_first_step_that_fits_is_taken() {
        // Two parts: 100 or 40 wide, then in the menu; 50 wide, always.
        let widths = vec![vec![100.0, 40.0], vec![50.0]];
        let steps = [(0, 1), (0, 2)];
        let at = |room| choose(&widths, &[2, usize::MAX], &steps, 10.0, 28.0, room);
        assert_eq!(at(160.0), [0, 0], "just fits");
        assert_eq!(at(159.9), [1, 0], "the next form");
        assert_eq!(at(100.0), [1, 0]);
        assert_eq!(at(99.0), [2, 0], "in the menu, which fits in 88");
        // A part with nothing in the menu leaves no menu behind.
        let gone = choose(&widths, &[usize::MAX; 2], &steps, 10.0, 28.0, 50.0);
        assert_eq!(gone, [2, 0]);
        // A later step never widens a part.
        let steps = [(0, 2), (0, 1)];
        let kept = choose(&widths, &[2, usize::MAX], &steps, 10.0, 28.0, 1.0);
        assert_eq!(kept, [2, 0]);
    }
}
