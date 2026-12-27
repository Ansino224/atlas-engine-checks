//! The value of a text typed into a number field: a number or a sum of them with `+ - * /` and
//! parentheses. The decimal mark is `.` or `,` as in the gizmo's typed values. Two stacks and no
//! recursion, so a text of any nesting takes bounded memory (the text is bounded too).

use crate::viewport::gizmo_typed::typed_number;

/// The longest text read, in bytes.
const LONGEST: usize = 256; // fixed: far more than anyone types into a number field
/// How tightly a sign before a number binds (above `*` and `/`).
const SIGN: u8 = 3; // fixed: the order of the operators
/// How tightly `*` and `/` bind (above `+` and `-`).
const PRODUCT: u8 = 2; // fixed: the order of the operators
/// How tightly `+` and `-` bind.
const SUM: u8 = 1; // fixed: the order of the operators

/// Why a text is not a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExpressionError {
    /// A number is missing (`2*`, `()`).
    Unfinished,
    /// A `(` with no `)`.
    Unclosed,
    /// A `)` with no `(`.
    Unopened,
    /// Something that cannot stand where it is.
    Character(char),
    /// A division by zero.
    Zero,
    /// A text too long or a value out of range.
    TooBig,
}

impl ExpressionError {
    /// The localisation key of the reason (its `{n}` is the character).
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Unfinished => "inspector.expression.unfinished",
            Self::Unclosed => "inspector.expression.unclosed",
            Self::Unopened => "inspector.expression.unopened",
            Self::Character(_) => "inspector.expression.character",
            Self::Zero => "inspector.expression.zero",
            Self::TooBig => "inspector.expression.too_big",
        }
    }

    /// The character at fault, if one is.
    #[must_use]
    pub fn character(self) -> String {
        match self {
            Self::Character(c) => c.to_string(),
            _ => String::new(),
        }
    }
}

/// An operator waiting for its right side.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Neg,
    Open,
}

impl Op {
    fn binds(self) -> u8 {
        match self {
            Self::Open => 0,
            Self::Add | Self::Sub => SUM,
            Self::Mul | Self::Div => PRODUCT,
            Self::Neg => SIGN,
        }
    }
}

/// Runs `op` on the values it takes.
fn apply(op: Op, values: &mut Vec<f64>) -> Result<(), ExpressionError> {
    let mut take = || values.pop().ok_or(ExpressionError::Unfinished);
    let right = take()?;
    let result = match op {
        Op::Neg => -right,
        Op::Add => take()? + right,
        Op::Sub => take()? - right,
        Op::Mul => take()? * right,
        Op::Div if right == 0.0 => return Err(ExpressionError::Zero),
        Op::Div => take()? / right,
        Op::Open => return Err(ExpressionError::Unclosed),
    };
    if !result.is_finite() {
        return Err(ExpressionError::TooBig);
    }
    values.push(result);
    Ok(())
}

/// How many bytes of `text` are a number: digits and marks, then an exponent.
fn number_len(text: &str) -> usize {
    let digits = |from: usize| {
        text[from..]
            .find(|c: char| !c.is_ascii_digit())
            .map_or(text.len(), |n| from + n)
    };
    let mantissa = text
        .find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',')
        .unwrap_or(text.len());
    let mut rest = text[mantissa..].chars();
    if !matches!(rest.next(), Some('e' | 'E')) {
        return mantissa;
    }
    let sign = usize::from(matches!(rest.next(), Some('+' | '-')));
    let from = mantissa + 1 + sign;
    let end = digits(from);
    if end > from {
        end
    } else {
        mantissa
    }
}

/// The value of `text`.
///
/// # Errors
/// Why it has none.
pub fn evaluate(text: &str) -> Result<f64, ExpressionError> {
    if text.len() > LONGEST {
        return Err(ExpressionError::TooBig);
    }
    let mut values: Vec<f64> = Vec::new();
    let mut ops: Vec<Op> = Vec::new();
    // Whether a number (or what opens one) stands next, not an operator.
    let mut wants_value = true;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let mut taken = c.len_utf8();
        match c {
            _ if c.is_whitespace() => {}
            '0'..='9' | '.' | ',' if wants_value => {
                taken = number_len(rest);
                let digits = &rest[..taken];
                let value = typed_number(digits).ok_or(
                    if digits.chars().filter(char::is_ascii_digit).count() > 1
                        && digits.contains(['e', 'E'])
                    {
                        ExpressionError::TooBig
                    } else {
                        ExpressionError::Character(c)
                    },
                )?;
                values.push(value);
                wants_value = false;
            }
            '+' if wants_value => {}
            '-' if wants_value => ops.push(Op::Neg),
            '(' if wants_value => ops.push(Op::Open),
            ')' if !wants_value => loop {
                match ops.pop() {
                    Some(Op::Open) => break,
                    Some(op) => apply(op, &mut values)?,
                    None => return Err(ExpressionError::Unopened),
                }
            },
            '+' | '-' | '*' | '/' if !wants_value => {
                let op = match c {
                    '+' => Op::Add,
                    '-' => Op::Sub,
                    '*' => Op::Mul,
                    _ => Op::Div,
                };
                while let Some(top) = ops.last().copied().filter(|t| t.binds() >= op.binds()) {
                    ops.pop();
                    apply(top, &mut values)?;
                }
                ops.push(op);
                wants_value = true;
            }
            '*' | '/' | ')' => return Err(ExpressionError::Unfinished),
            _ => return Err(ExpressionError::Character(c)),
        }
        rest = &rest[taken..];
    }
    if wants_value {
        return Err(ExpressionError::Unfinished);
    }
    while let Some(op) = ops.pop() {
        apply(op, &mut values)?;
    }
    values.pop().ok_or(ExpressionError::Unfinished)
}

#[cfg(test)]
mod tests {
    use super::{evaluate, ExpressionError as E, LONGEST};

    #[test]
    fn values() {
        for (text, want) in [
            ("2*3", 6.0),
            (" 1 + 2 * 3 ", 7.0),
            ("(1+2)*3", 9.0),
            ("8/2/2", 2.0),
            ("5-2-1", 2.0),
            ("-2*-3", 6.0),
            ("2--3", 5.0),
            ("+4", 4.0),
            ("-(1+1)", -2.0),
            ("--2", 2.0),
            ("10-2*3", 4.0),
            ("1,5", 1.5),
            (".5", 0.5),
            ("5.", 5.0),
            ("2e3", 2000.0),
            ("2e-1*10", 2.0),
            ("((((1))))", 1.0),
        ] {
            assert_eq!(evaluate(text), Ok(want), "{text}");
        }
    }

    #[test]
    fn errors() {
        for (text, want) in [
            ("", E::Unfinished),
            ("2*", E::Unfinished),
            ("()", E::Unfinished),
            ("*2", E::Unfinished),
            ("-", E::Unfinished),
            ("(2", E::Unclosed),
            ("2)", E::Unopened),
            ("2x", E::Character('x')),
            ("2 3", E::Character('3')),
            ("1..2", E::Character('1')),
            ("2(3)", E::Character('(')),
            ("2e", E::Character('e')),
            ("1/0", E::Zero),
            ("1/(2-2)", E::Zero),
            ("1e400", E::TooBig),
            ("1e300*1e300", E::TooBig),
            ("2\u{fc}", E::Character('\u{fc}')),
        ] {
            assert_eq!(evaluate(text), Err(want), "{text}");
        }
        assert_eq!(evaluate(&"1".repeat(LONGEST + 1)), Err(E::TooBig));
    }

    /// Any text gives an answer: no panic, no recursion, and a value is always finite.
    #[test]
    fn any_text_is_read() {
        const SOUP: &[u8] = b"0123456789.,+-*/() e\xc3\xb1";
        let mut seed: u64 = 7;
        for _ in 0..20_000 {
            let mut bytes = Vec::new();
            for _ in 0..24 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                bytes.push(SOUP[usize::try_from(seed >> 33).unwrap() % SOUP.len()]);
            }
            let text = String::from_utf8_lossy(&bytes);
            if let Ok(v) = evaluate(&text) {
                assert!(v.is_finite(), "{text}");
            }
        }
        assert_eq!(evaluate(&"(".repeat(LONGEST)), Err(E::Unfinished));
    }
}
