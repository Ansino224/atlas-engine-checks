//! The operations on texts. Places are bytes; a text is always whole characters, so what would
//! cut one is refused. A number becomes the same text on every machine: nothing here asks the
//! platform's library.

use atlas_core::AtlasError;
use atlas_lang::{Text, TextOp};

use crate::errors::{ARGUMENT_RANGE, CUT_CHARACTER, HEAP_LIMIT, TEXT_LIMIT};
use crate::heap::Heap;
use crate::machine::{internal, Limits};
use crate::program::{refuse, Reg};

/// The bytes an operation reads or writes for one step.
const BYTES_PER_STEP: usize = 64; // fixed: cost table of the module page (long texts are paid)
/// The digits after the point that can differ from zero in an `f64`.
const FRACTION: usize = 1074; // fixed: the smallest f64 is 2^-1074

/// Why an operation on texts has no result.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TextTrap {
    /// A text of these bytes is over the limit of one text.
    Long(u64),
    /// The heap has no room for it.
    Full,
    /// A cut inside a character.
    Cut { at: usize },
    /// A start past the end of a text.
    Range { start: u32, length: usize },
    /// Verified code cannot get here.
    Broken,
}

impl TextTrap {
    /// The refusal of `call` in `function`.
    #[cold]
    pub(crate) fn refusal(self, call: &str, function: &str, limits: &Limits) -> AtlasError {
        let function = ("function", function.to_owned());
        let call = ("call", call.to_owned());
        match self {
            Self::Long(length) => {
                let limit = limits.text_limit().to_string();
                let length = length.to_string();
                refuse(
                    &TEXT_LIMIT,
                    &[function, ("length", length), ("limit", limit)],
                )
            }
            Self::Full => refuse(&HEAP_LIMIT, &[function, ("limit", limits.heap.to_string())]),
            Self::Cut { at } => refuse(&CUT_CHARACTER, &[call, function, ("at", at.to_string())]),
            Self::Range { start, length } => refuse(
                &ARGUMENT_RANGE,
                &[
                    call,
                    ("value", start.to_string()),
                    ("what", "the start".to_owned()),
                    ("range", format!("0 to {length}")),
                ],
            ),
            Self::Broken => internal("a text"),
        }
    }
}

/// Runs `op` on the registers `args` of `window`: the bits of the result and the steps its bytes
/// cost.
pub(crate) fn run(
    op: TextOp,
    args: &[Reg],
    window: &[u64],
    heap: &mut Heap,
    program: &[Text],
    limits: &Limits,
) -> Result<(u64, u64), TextTrap> {
    let bits = |i: usize| {
        let slot = args.get(i).and_then(|&r| window.get(usize::from(r)));
        slot.copied().ok_or(TextTrap::Broken)
    };
    let small = |i: usize| bits(i).map(|b| b as u32);
    let text = |i: usize| heap.get(program, bits(i)?).ok_or(TextTrap::Broken);
    let (made, read) = match op {
        TextOp::Join => {
            let (a, b) = (text(0)?, text(1)?);
            // Nothing to join: the other text is the result.
            if a.is_empty() || b.is_empty() {
                return Ok((bits(usize::from(a.is_empty()))?, 0));
            }
            heap.room(a.len() + b.len(), limits)?;
            (format!("{a}{b}"), 0)
        }
        TextOp::Compare => {
            let (a, b) = (text(0)?, text(1)?);
            let order = a.as_bytes().cmp(b.as_bytes()) as i32;
            return Ok((slot(order), steps(a.len().min(b.len()))));
        }
        TextOp::Length => return Ok((text(0)?.len() as u64, 0)),
        TextOp::Sub => {
            let part = part(text(0)?, small(1)?, small(2)?.cast_signed())?;
            (part.to_owned(), 0)
        }
        TextOp::Find => {
            let (a, b) = (text(0)?, text(1)?);
            let found = find(a, b, small(2)?);
            return Ok((slot(found), steps(a.len() + b.len())));
        }
        TextOp::Int => {
            let width = small(2)? as usize;
            heap.room(width, limits)?;
            let style = text(1)?;
            (int_text(bits(0)?.cast_signed(), style, width), style.len())
        }
        TextOp::Float => {
            let (width, precision) = (small(2)? as usize, small(3)? as usize);
            heap.room(width.max(precision), limits)?;
            let (value, style) = (f64::from_bits(bits(0)?), text(1)?);
            (float_text(value, style, width, precision), style.len())
        }
    };
    let steps = steps(read + made.len());
    Ok((heap.add(Text::from(made), limits)?, steps))
}

/// The slot form of an `i32`.
fn slot(value: i32) -> u64 {
    u64::from(value.cast_unsigned())
}

fn steps(bytes: usize) -> u64 {
    (bytes / BYTES_PER_STEP) as u64
}

/// `count` bytes of `text` from `start`; what is left when `count` is negative or more than that.
pub(crate) fn part(text: &str, start: u32, count: i32) -> Result<&str, TextTrap> {
    let from = start as usize;
    let length = text.len();
    let left = length
        .checked_sub(from)
        .ok_or(TextTrap::Range { start, length })?;
    let to = from + usize::try_from(count).map_or(left, |c| c.min(left));
    text.get(from..to).ok_or_else(|| TextTrap::Cut {
        at: if text.is_char_boundary(from) {
            to
        } else {
            from
        },
    })
}

/// The first place of `what` in `text` from `start` on, -1 when there is none.
pub(crate) fn find(text: &str, what: &str, start: u32) -> i32 {
    let mut from = start as usize;
    // No text starts inside a character.
    while from < text.len() && !text.is_char_boundary(from) {
        from += 1;
    }
    let found = text.get(from..).and_then(|rest| rest.find(what));
    found
        .and_then(|at| i32::try_from(from + at).ok())
        .unwrap_or(-1)
}

/// How a number is written: the letters of the options of the original library's `formatInt` and
/// `formatFloat`. A letter that is none of them says nothing.
struct Style<'a>(&'a str);

impl Style<'_> {
    fn has(&self, letter: char) -> bool {
        self.0.contains(letter)
    }

    /// `digits` after their sign, filled up to `width`.
    fn fill(&self, sign: &str, digits: &str, width: usize, zeros: bool) -> String {
        let missing = width.saturating_sub(sign.len() + digits.len());
        if self.has('l') {
            format!("{sign}{digits}{}", " ".repeat(missing))
        } else if zeros && self.has('0') {
            format!("{sign}{}{digits}", "0".repeat(missing))
        } else {
            format!("{}{sign}{digits}", " ".repeat(missing))
        }
    }

    fn sign(&self, negative: bool) -> &'static str {
        if negative {
            "-"
        } else if self.has('+') {
            "+"
        } else if self.has(' ') {
            " "
        } else {
            ""
        }
    }
}

/// `value` with the options `l` (to the left), `0` (zeros in front), `+` and space (a sign), `h`
/// and `H` (hexadecimal, of the 64 bits).
pub(crate) fn int_text(value: i64, options: &str, width: usize) -> String {
    let style = Style(options);
    if style.has('h') {
        return style.fill("", &format!("{value:x}"), width, true);
    }
    if style.has('H') {
        return style.fill("", &format!("{value:X}"), width, true);
    }
    let digits = value.unsigned_abs().to_string();
    style.fill(style.sign(value < 0), &digits, width, true)
}

/// `value` with `precision` digits after the point (the nearest number, a tie to the even digit)
/// and the options of [`int_text`], with `e` and `E` (a power of ten) for `h` and `H`.
pub(crate) fn float_text(value: f64, options: &str, width: usize, precision: usize) -> String {
    let style = Style(options);
    if value.is_nan() {
        return style.fill("", "nan", width, false);
    }
    let (sign, size) = (style.sign(value.is_sign_negative()), value.abs());
    if size.is_infinite() {
        return style.fill(sign, "inf", width, false);
    }
    // The standard library writes no more digits than a `u16` counts; past these all are zeros.
    let written = precision.min(FRACTION);
    let zeros = "0".repeat(precision - written);
    let power = if style.has('e') {
        Some('e')
    } else {
        style.has('E').then_some('E')
    };
    let digits = match power {
        None => format!("{size:.written$}{zeros}"),
        Some(letter) => {
            let text = format!("{size:.written$e}");
            let (number, power) = text.split_once('e').unwrap_or((&text, "0"));
            let (sign, power) = match power.strip_prefix('-') {
                Some(power) => ('-', power),
                None => ('+', power),
            };
            format!("{number}{zeros}{letter}{sign}{power:0>2}")
        }
    };
    style.fill(sign, &digits, width, true)
}
