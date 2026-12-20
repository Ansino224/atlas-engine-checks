//! The assertion of a check step, shared with Rust tests: a value against the expected one,
//! numbers within a tolerance.

use atlas_reflect::Value;

/// A number of a value (a whole number counts).
pub(crate) fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Float(x) => Some(*x),
        Value::Int(n) => Some(*n as f64),
        Value::UInt(n) => Some(*n as f64),
        _ => None,
    }
}

/// A value as a scenario writes it: floats with a point, lists in brackets, text in quotes.
pub(crate) fn shown(value: &Value) -> String {
    match value {
        Value::Null => "nothing".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::Int(n) => n.to_string(),
        Value::UInt(n) => n.to_string(),
        Value::Float(x) => format!("{x:?}"),
        Value::Str(s) => format!("{s:?}"),
        Value::List(items) => {
            let items: Vec<String> = items.iter().map(shown).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Struct(fields) => {
            let fields: Vec<String> = fields
                .iter()
                .map(|(k, v)| format!("{k}: {}", shown(v)))
                .collect();
            format!("{{ {} }}", fields.join(", "))
        }
    }
}

/// Compares `actual` with `expected`: numbers when they differ by at most `within` (a NaN never
/// matches), lists element by element, structs field by field, everything else exactly.
///
/// # Errors
/// A sentence saying where they differ and by how much (`off by 0.5`, `element 2: ...`).
pub fn check_value(actual: &Value, expected: &Value, within: f64) -> Result<(), String> {
    if let (Some(a), Some(e)) = (number(actual), number(expected)) {
        let off = (a - e).abs();
        return if off <= within {
            Ok(())
        } else {
            Err(format!("off by {off:?}"))
        };
    }
    match (actual, expected) {
        (Value::List(a), Value::List(e)) => {
            if a.len() != e.len() {
                return Err(format!("{} elements instead of {}", a.len(), e.len()));
            }
            for (i, (a, e)) in a.iter().zip(e).enumerate() {
                check_value(a, e, within).map_err(|why| format!("element {}: {why}", i + 1))?;
            }
            Ok(())
        }
        (Value::Struct(a), Value::Struct(e)) => {
            for (key, e) in e {
                let Some((_, a)) = a.iter().find(|(k, _)| k == key) else {
                    return Err(format!("no field `{key}`"));
                };
                check_value(a, e, within).map_err(|why| format!("`{key}`: {why}"))?;
            }
            Ok(())
        }
        (a, e) if a == e => Ok(()),
        _ => Err("a different value".to_owned()),
    }
}
