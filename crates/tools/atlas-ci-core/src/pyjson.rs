//! JSON text in the exact format Python's `json.dump(value, indent=1, sort_keys=True)` and
//! `json.dumps(value)` produce, so the baseline files (`scripts/bench-baseline.json`,
//! `scripts/build-budget.json`) written by the Rust commands are byte-identical to the ones the
//! scripts wrote, and a rewrite shows no spurious diff.
//!
//! Differences that matter and are handled: floats print as Python's `repr` (`1049.0`, `1e-05`,
//! `1e+16`), non-ASCII text is escaped as `\uXXXX` (`ensure_ascii`), an empty object or list is
//! `{}` or `[]`, and the pretty form has no trailing newline.

use std::fmt::Write;

use atlas_mcp::Json;

/// Python's `repr` of a float.
pub fn float_repr(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0.0"
        } else {
            "0.0"
        }
        .to_string();
    }
    let magnitude = value.abs();
    if !(1e-4..1e16).contains(&magnitude) {
        // Rust gives `1.5e16` or `1e-5`; Python wants a sign and at least two exponent digits.
        let text = format!("{value:e}");
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        let exponent: i32 = exponent.parse().unwrap_or(0);
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{:02}", exponent.abs());
    }
    let text = format!("{value}");
    if text.contains('.') {
        text
    } else {
        format!("{text}.0")
    }
}

fn escape(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (' '..='~').contains(&c) => out.push(c),
            c => {
                let mut units = [0_u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
        }
    }
    out.push('"');
}

fn sorted_fields(fields: &[(String, Json)]) -> Vec<&(String, Json)> {
    let mut sorted: Vec<&(String, Json)> = fields.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    sorted
}

fn pretty(value: &Json, depth: usize, out: &mut String) {
    match value {
        Json::Object(fields) if !fields.is_empty() => {
            out.push_str("{\n");
            let sorted = sorted_fields(fields);
            for (i, (key, item)) in sorted.iter().map(|f| (&f.0, &f.1)).enumerate() {
                out.push_str(&" ".repeat(depth + 1));
                escape(key, out);
                out.push_str(": ");
                pretty(item, depth + 1, out);
                out.push_str(if i + 1 < sorted.len() { ",\n" } else { "\n" });
            }
            out.push_str(&" ".repeat(depth));
            out.push('}');
        }
        Json::Array(items) if !items.is_empty() => {
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                out.push_str(&" ".repeat(depth + 1));
                pretty(item, depth + 1, out);
                out.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
            }
            out.push_str(&" ".repeat(depth));
            out.push(']');
        }
        other => scalar_or_empty(other, out),
    }
}

fn scalar_or_empty(value: &Json, out: &mut String) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Int(n) => out.push_str(&n.to_string()),
        Json::Float(f) => out.push_str(&float_repr(*f)),
        Json::Str(s) => escape(s, out),
        Json::Array(_) => out.push_str("[]"),
        Json::Object(_) => out.push_str("{}"),
    }
}

/// `json.dump(value, indent=1, sort_keys=True)`: keys sorted, one space of indentation per level,
/// no trailing newline.
pub fn dump_pretty(value: &Json) -> String {
    let mut out = String::new();
    pretty(value, 0, &mut out);
    out
}

/// `json.dumps(value)`: keys in the order given, `, ` and `: ` separators, one line.
pub fn dumps(value: &Json) -> String {
    let mut out = String::new();
    compact(value, &mut out);
    out
}

fn compact(value: &Json, out: &mut String) {
    match value {
        Json::Object(fields) => {
            out.push('{');
            for (i, (key, item)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                escape(key, out);
                out.push_str(": ");
                compact(item, out);
            }
            out.push('}');
        }
        Json::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                compact(item, out);
            }
            out.push(']');
        }
        other => scalar_or_empty(other, out),
    }
}

/// A number for a value that may be missing (`None` is `null`).
pub fn optional(value: Option<f64>) -> Json {
    value.map_or(Json::Null, Json::Float)
}

/// Rounds like Python's `round(value, digits)`: correctly rounded from the exact binary value,
/// ties to even.
pub fn round_to(value: f64, digits: usize) -> f64 {
    format!("{value:.digits$}").parse().unwrap_or(value)
}
