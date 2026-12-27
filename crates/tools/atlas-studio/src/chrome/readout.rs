//! Live numbers of the status bar that keep their place: each readout is as wide as its widest
//! value and right-aligned in that room, so a number that changes moves neither itself nor its
//! neighbours (owner bug 2026-12-05: the frame rate shifted the bar with every update).

use atlas_ui::layout::{Align, Container, Justify, LayoutStyle, Len};
use atlas_ui::widgets::Widget;
use atlas_ui::{Decl, NodeKind};
use atlas_ui_style::Theme;

use super::fold::Ruler;

/// The digit that is widest in the interface face (the face's digits need not be tabular).
#[must_use]
pub fn widest_digit(ruler: &Ruler<'_>) -> char {
    let face = NodeKind::Label.default_component();
    let wide = |d: char| ruler.label(face, d.encode_utf8(&mut [0; 4]));
    ('0'..='9')
        .max_by(|a, b| wide(*a).total_cmp(&wide(*b)))
        .unwrap_or('0')
}

/// `n` with every digit made the widest one: the room any number of as many digits needs.
#[must_use]
pub fn widest_like(n: &str, digit: char) -> String {
    n.chars()
        .map(|c| if c.is_ascii_digit() { digit } else { c })
        .collect()
}

/// The readout `name` that shows `shown` right-aligned in the room `widest` needs; its text is
/// the label `value`.
#[must_use]
pub fn steady(ruler: &Ruler<'_>, name: &str, shown: &str, widest: &str) -> Widget {
    let face = NodeKind::Label.default_component();
    let mut style = LayoutStyle::row();
    style.shrink = 0.0;
    style.min_width = Len::Px(ruler.label(face, widest));
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.justify = Justify::End;
    }
    let mut text = LayoutStyle::for_kind(NodeKind::Label);
    text.shrink = 0.0;
    // Only for a transparent fill, which is the same in every theme.
    let theme = Theme::dark();
    Widget::new(Decl::named(name, NodeKind::Container).overrides(crate::look::no_fill(&theme)))
        .with_layout(style)
        .child(Widget::new(Decl::named("value", NodeKind::Label).text(shown)).with_layout(text))
}
