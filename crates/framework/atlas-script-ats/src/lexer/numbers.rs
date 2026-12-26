//! Numbers, times and angles (grammar section 2).

use atlas_core::Applicability;

use super::Lexer;
use crate::errors::BAD_NUMBER;
use crate::letters::continues_name;
use crate::token::TokenKind as T;

impl Lexer<'_> {
    /// A number with its unit: every digit and letter that touch, a point between digits and the
    /// sign of an exponent.
    pub(super) fn number(&mut self) {
        let start = self.at;
        let digit = |c: char| c.is_ascii_digit() || c == '_';
        if self.rest().starts_with("0x") || self.rest().starts_with("0b") {
            self.skip_while(continues_name);
        } else {
            self.skip_while(digit);
            let after_point = self.rest().strip_prefix('.').and_then(|r| r.chars().next());
            if after_point.is_some_and(digit) {
                self.at += 1;
                self.skip_while(digit);
            } else if after_point.map_or(self.rest() == ".", |c| !continues_name(c)) {
                self.at += 1; // `1.` is no number
            }
            if let Some(after) = self.rest().strip_prefix(['e', 'E']) {
                let sign = usize::from(after.starts_with(['+', '-']));
                if after[sign..].starts_with(|c: char| c.is_ascii_digit()) {
                    self.at += 1 + sign;
                    self.skip_while(digit);
                }
            }
            self.skip_while(continues_name);
        }
        let text = &self.text[start..self.at];
        let kind = kind_of(text);
        self.push(kind.unwrap_or(T::Int), start);
        if kind.is_some() {
            return;
        }
        let mut d = self.diagnostic(
            &BAD_NUMBER,
            &[("text", format!("`{text}`"))],
            start,
            self.at,
        );
        let whole = match (text.strip_prefix('.'), text.strip_suffix('.')) {
            (Some(_), _) => format!("0{text}"),
            (_, Some(_)) => format!("{text}0"),
            _ => String::new(),
        };
        let alone =
            !self.text[..start].ends_with(|c: char| continues_name(c) || c == ')' || c == ']');
        if alone && kind_of(&whole).is_some() {
            let title = format!("Write `{whole}`");
            d = d.with_fix(self.fix(&title, Applicability::Safe, start, self.at, &whole));
        }
        self.report(d);
    }
}

/// The kind of a number, or `None` when it has none of the forms.
fn kind_of(text: &str) -> Option<T> {
    for (prefix, base) in [("0x", 16), ("0b", 2)] {
        if let Some(digits) = text.strip_prefix(prefix) {
            return groups(digits, base).then_some(T::Int);
        }
    }
    let unit = text.trim_start_matches(|c: char| !c.is_ascii_lowercase());
    let (number, unit) = match unit.strip_prefix('e') {
        // The exponent is of the number.
        Some(rest) => {
            let digits = rest.trim_start_matches(|c: char| !c.is_alphabetic());
            text.split_at(text.len() - digits.len())
        }
        None => text.split_at(text.len() - unit.len()),
    };
    let (mantissa, exponent) = number
        .split_once('e')
        .map_or((number, None), |(m, e)| (m, Some(e)));
    let (whole, part) = mantissa
        .split_once('.')
        .map_or((mantissa, None), |(w, p)| (w, Some(p)));
    let power = exponent.map(|e| e.strip_prefix(['+', '-']).unwrap_or(e));
    if !groups(whole, 10)
        || ![part, power]
            .into_iter()
            .flatten()
            .all(|digits| groups(digits, 10))
    {
        return None;
    }
    match unit {
        "" if part.is_none() && exponent.is_none() => Some(T::Int),
        "" => Some(T::Float),
        "ms" | "s" | "min" | "h" if exponent.is_none() => Some(T::Duration),
        "deg" | "rad" => Some(T::Angle),
        _ => None,
    }
}

/// Digits of a base with `_` only between two of them.
fn groups(text: &str, base: u32) -> bool {
    text.split('_')
        .all(|group| !group.is_empty() && group.chars().all(|c| c.is_digit(base)))
}
