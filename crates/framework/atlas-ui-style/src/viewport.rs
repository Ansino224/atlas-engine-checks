//! The colours of the 3D view that are no colour of the interface: the `viewport.*` tokens of the
//! visual language (`docs/design/studio/studio-visual-language.md`, section 5.5), the same in
//! every theme. Today the three axes; a place that draws one reads it here.

use crate::color::Rgba;
use crate::theme::{ColorRole, Theme};

/// `viewport.axis_x`, `viewport.axis_y` and `viewport.axis_z`, in that order.
pub const AXIS_COLORS: [Rgba; 3] = [
    Rgba::rgb(0xe5, 0x53, 0x4b),
    Rgba::rgb(0x5c, 0xc4, 0x6b),
    Rgba::rgb(0x4f, 0x8f, 0xe0),
]; // fixed: the axis tokens of the visual language

/// The colour of an axis letter (`axis` 0 to 2) on a panel or a plate of `theme`: the token, and a
/// darker step of it on a light surface, where the token is too pale to read; `None` for a number
/// that belongs to no axis.
#[must_use]
pub fn axis_text(axis: usize, theme: &Theme) -> Option<Rgba> {
    const DARKER: u16 = 56; // fixed: percent; the palest token at 4.5 to 1 on the light panel
    let token = *AXIS_COLORS.get(axis)?;
    if theme.color(ColorRole::BgPanel).g < 0x80 {
        return Some(token);
    }
    let part = |v: u8| u8::try_from(u16::from(v) * DARKER / 100).unwrap_or(v);
    Some(Rgba::rgb(part(token.r), part(token.g), part(token.b)))
}
