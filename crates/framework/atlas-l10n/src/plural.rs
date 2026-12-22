//! Cardinal plural categories (CLDR rules for `en` and `es`).

use crate::Locale;

/// A CLDR cardinal plural category. Version 0 uses `one` and `other` only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PluralCategory {
    /// The singular form.
    One,
    /// Every other count.
    Other,
}

/// The cardinal category of a whole-number count. For `en` and `es` (CLDR), `one` is the absolute
/// value 1 and `other` is everything else, so -1 is `one` and 0 is `other`. The million form of
/// `es` is not modelled in version 0.
#[must_use]
pub fn cardinal(locale: &Locale, count: i64) -> PluralCategory {
    match locale.language() {
        "en" | "es" => {
            if count.unsigned_abs() == 1 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
        // Locale::parse accepts no other language, so this arm is not reached by a parsed locale.
        _ => PluralCategory::Other,
    }
}
