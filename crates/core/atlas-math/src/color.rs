//! A colour as numbers.

/// A linear colour with its opacity. The parts are `f32` in both precisions, as the GPU takes
/// them, and are not limited to 0 to 1: a light may be brighter than white.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Color {
    /// Red.
    pub r: f32,
    /// Green.
    pub g: f32,
    /// Blue.
    pub b: f32,
    /// Opacity: 0 is clear, 1 is solid.
    pub a: f32,
}

impl Color {
    /// A colour of these linear parts.
    #[must_use]
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }
}

#[cfg(test)]
mod tests {
    use super::Color;

    #[test]
    fn a_colour_keeps_each_part_in_its_place() {
        let c = Color::new(0.25, 0.5, 2.0, 1.0);
        let expected = Color {
            r: 0.25,
            g: 0.5,
            b: 2.0,
            a: 1.0,
        };
        assert_eq!(c, expected);
        assert_eq!(Color::default(), Color::new(0.0, 0.0, 0.0, 0.0));
    }
}
