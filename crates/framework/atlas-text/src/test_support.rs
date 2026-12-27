//! Helpers of the tests: a font system with the default test font and a seeded generator.

use crate::engine::{ParleyEngine, TextLayoutEngine};
use crate::layout::TextLayout;
use crate::style::TextStyle;
use crate::system::FontSystem;
use crate::test_font::TestFontSpec;

/// A font system holding the default test font.
pub fn system() -> FontSystem {
    let mut fs = FontSystem::new();
    fs.add_font_bytes(TestFontSpec::default().build(), "CC0-1.0")
        .unwrap();
    fs
}

/// The style the tests use: the test family at 10 px (one em is 10 px, so 600 units are 6 px).
pub fn style() -> TextStyle {
    TextStyle::new(&["Atlas Test"], 10.0)
}

/// Lays `text` out with the default test font.
pub fn lay(text: &str, width: Option<f32>) -> TextLayout {
    ParleyEngine::new()
        .layout(&mut system(), text, &style(), width)
        .unwrap()
}

/// A small deterministic generator (xorshift64*), so property tests need no dependency.
pub struct Rng(pub u64);

impl Rng {
    /// The next value.
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A value below `n`.
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}
