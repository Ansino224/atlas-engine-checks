//! The pseudo-locale: a text rendered with accented look-alike letters, lengthened and wrapped
//! in brackets, so a UI can be checked for truncation before any translation exists.
//!
//! The transform works on the source text of a message, not on the parsed segments, so its
//! output is again a valid message: `{name}` placeholders and `{{`, `}}` escaped braces are copied
//! as they are, every other character is mapped, and the padding is added once at the end.

use crate::pattern::is_name;

/// The growth of the visible text, in percent: the lower bound of the design band of 30 to 40
/// percent (section 11).
const GROWTH_PERCENT: usize = 30; // fixed: the expansion of the pseudo-locale

/// The character that pads the text to its length. ASCII, so every font shows it.
const PAD: char = '~'; // fixed: the padding of the pseudo-locale

/// Accented look-alikes of `a` to `z`, in order. Written as escapes to keep the source ASCII.
const LOWER: [char; 26] = [
    '\u{e0}', '\u{180}', '\u{e7}', '\u{f0}', '\u{e9}', '\u{192}', '\u{11d}', '\u{125}', '\u{ee}',
    '\u{135}', '\u{137}', '\u{13c}', '\u{271}', '\u{f1}', '\u{f6}', '\u{fe}', '\u{1eb}', '\u{155}',
    '\u{161}', '\u{163}', '\u{fb}', '\u{1e7d}', '\u{175}', '\u{1e8b}', '\u{fd}', '\u{17e}',
]; // fixed: the look-alike table of the pseudo-locale

/// Accented look-alikes of `A` to `Z`, in order.
const UPPER: [char; 26] = [
    '\u{c5}', '\u{181}', '\u{c7}', '\u{d0}', '\u{c9}', '\u{191}', '\u{11c}', '\u{124}', '\u{ce}',
    '\u{134}', '\u{136}', '\u{13b}', '\u{1e40}', '\u{d1}', '\u{d6}', '\u{de}', '\u{1ea}',
    '\u{154}', '\u{160}', '\u{162}', '\u{db}', '\u{1e7c}', '\u{174}', '\u{1e8a}', '\u{dd}',
    '\u{17d}',
]; // fixed: the look-alike table of the pseudo-locale

/// The pseudo-locale form of a message source. Placeholders and escaped braces are copied; the
/// visible characters are mapped and padded by [`GROWTH_PERCENT`], then wrapped in brackets.
/// Any text is accepted: a malformed brace is copied as it is and never panics.
pub(crate) fn pseudo_source(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut body = String::with_capacity(source.len() * 2);
    let mut visible = 0usize;
    let mut at = 0usize;
    while let Some(&c) = chars.get(at) {
        if (c == '{' || c == '}') && chars.get(at + 1) == Some(&c) {
            body.push(c);
            body.push(c);
            visible += 1;
            at += 2;
        } else if let Some(close) = placeholder_end(&chars, at) {
            for &copied in chars.iter().skip(at).take(close - at + 1) {
                body.push(copied);
            }
            at = close + 1;
        } else {
            body.push(accent(c));
            visible += 1;
            at += 1;
        }
    }
    let padding = (visible * GROWTH_PERCENT).div_ceil(100);
    let mut out = String::with_capacity(body.len() + padding + 2);
    out.push('[');
    out.push_str(&body);
    out.extend(std::iter::repeat_n(PAD, padding));
    out.push(']');
    out
}

/// The index of the closing brace of a valid `{name}` placeholder that opens at `open`.
fn placeholder_end(chars: &[char], open: usize) -> Option<usize> {
    if chars.get(open) != Some(&'{') {
        return None;
    }
    let close = open + 1 + chars.get(open + 1..)?.iter().position(|&c| c == '}')?;
    let name: String = chars.get(open + 1..close)?.iter().collect();
    is_name(&name).then_some(close)
}

/// The look-alike of a letter; every other character is itself.
fn accent(c: char) -> char {
    let (table, base) = match c {
        'a'..='z' => (&LOWER, 'a'),
        'A'..='Z' => (&UPPER, 'A'),
        _ => return c,
    };
    usize::try_from(u32::from(c) - u32::from(base))
        .ok()
        .and_then(|index| table.get(index))
        .copied()
        .unwrap_or(c)
}
