//! Numbers as text and back: `core` alone, the same letters on every machine.

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_lang::Value;

use crate::errors::NOT_A_TEXT_OF_A_NUMBER;
use crate::run::wrong;

/// The shortest text that [`to_float`] reads back as the very same number. It says that it is no
/// whole number type: `2.0`, `-0.0`, `1e21`, `inf`.
pub(crate) fn of_float(x: f64) -> String {
    format!("{x:?}")
}

/// `text.to_float`: the number a text is, whatever its length, to the nearest `f64`.
pub(crate) fn to_float(values: &[Value]) -> Result<Value> {
    let [Value::Str(text)] = values else {
        return Err(wrong("float_of_text"));
    };
    let number = text.parse::<f64>().ok().filter(|x| !x.is_nan());
    number.map(Value::F64).ok_or_else(|| {
        // The message holds no more than a line of it.
        let shown: String = text.chars().take(SHOWN).collect();
        AtlasError::coded(Diagnostic::new(&NOT_A_TEXT_OF_A_NUMBER, &[("text", shown)]))
    })
}

/// How many letters of a text a refusal shows.
const SHOWN: usize = 40; // fixed: a number is shorter, and a message is one line
