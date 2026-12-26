//! The number field on top of the text field: parse, clamp to the range, step and format.

/// The range and step of a number field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumberSpec {
    /// The smallest value.
    pub min: f64,
    /// The largest value.
    pub max: f64,
    /// What the arrow keys add or take away (0 for no stepping).
    pub step: f64,
}

impl NumberSpec {
    /// The value of a text: `None` when it is not a finite number. Spaces around it are
    /// ignored.
    #[must_use]
    pub fn parse(text: &str) -> Option<f64> {
        text.trim().parse::<f64>().ok().filter(|v| v.is_finite())
    }

    /// The value inside the range (the ends in either order).
    #[must_use]
    pub fn clamp(&self, v: f64) -> f64 {
        let (lo, hi) = if self.min <= self.max {
            (self.min, self.max)
        } else {
            (self.max, self.min)
        };
        v.clamp(lo, hi)
    }

    /// The text of a value, with as many decimals as the step has.
    #[must_use]
    pub fn format(&self, v: f64) -> String {
        let step = format!("{}", self.step.abs());
        let decimals = step.split_once('.').map_or(0, |(_, d)| d.len());
        let s = format!("{v:.decimals$}");
        // Never show minus zero.
        if s.trim_start_matches('-')
            .chars()
            .all(|c| c == '0' || c == '.')
        {
            s.trim_start_matches('-').to_owned()
        } else {
            s
        }
    }

    /// The text after `steps` steps from `text` (from the low end when it does not parse),
    /// clamped.
    #[must_use]
    pub fn stepped(&self, text: &str, steps: f64) -> String {
        let from = Self::parse(text).unwrap_or(self.min.min(self.max));
        self.format(self.clamp(from + steps * self.step))
    }

    /// The committed text: the value clamped and formatted, or `None` when it does not parse.
    #[must_use]
    pub fn commit(&self, text: &str) -> Option<String> {
        Self::parse(text).map(|v| self.format(self.clamp(v)))
    }
}
