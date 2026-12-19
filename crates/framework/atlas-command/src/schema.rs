//! Argument and result schemas, and the validation of untrusted values against them.

use std::collections::BTreeSet;
use std::fmt;

use atlas_reflect::Value;

/// The deepest nesting accepted in a schema or a value.
pub const MAX_DEPTH: usize = 32; // fixed: bounds the recursion on untrusted input

/// One field of an object schema.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// Field name.
    pub name: String,
    /// What the field holds.
    pub schema: Schema,
    /// Whether the field must be present.
    pub required: bool,
}

impl Field {
    /// A field that must be present.
    #[must_use]
    pub fn required(name: &str, schema: Schema) -> Self {
        Self {
            name: name.to_owned(),
            schema,
            required: true,
        }
    }

    /// A field that may be left out (or sent as null).
    #[must_use]
    pub fn optional(name: &str, schema: Schema) -> Self {
        Self {
            name: name.to_owned(),
            schema,
            required: false,
        }
    }
}

/// The shape of a value.
#[derive(Clone, Debug, PartialEq)]
pub enum Schema {
    /// Anything (still limited in depth).
    Any,
    /// A boolean.
    Bool,
    /// An integer that fits `i64`.
    Int,
    /// A finite number (integers are accepted).
    Float,
    /// Text.
    Str,
    /// A list whose items all match.
    List(Box<Schema>),
    /// A struct with exactly these fields; unknown and repeated fields are refused.
    Object(Vec<Field>),
}

impl Schema {
    /// How deeply the schema nests (a scalar is 1).
    #[must_use]
    pub fn depth(&self) -> usize {
        match self {
            Self::List(item) => 1 + item.depth(),
            Self::Object(fields) => 1 + fields.iter().map(|f| f.schema.depth()).max().unwrap_or(0),
            _ => 1,
        }
    }

    /// Checks the schema itself: nesting within the limit, field names non-empty and unique.
    ///
    /// # Errors
    /// A text naming the first problem.
    pub fn check(&self) -> Result<(), String> {
        if self.depth() > MAX_DEPTH {
            return Err("the schema nests too deeply".to_owned());
        }
        self.check_names()
    }

    fn check_names(&self) -> Result<(), String> {
        match self {
            Self::List(item) => item.check_names(),
            Self::Object(fields) => {
                let mut seen = BTreeSet::new();
                for field in fields {
                    if field.name.is_empty() {
                        return Err("a field has an empty name".to_owned());
                    }
                    if !seen.insert(field.name.as_str()) {
                        return Err(format!("the field `{}` is declared twice", field.name));
                    }
                    field.schema.check_names()?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Checks that `value` has this shape.
    ///
    /// # Errors
    /// A text with the path of the first mismatch, such as `pos[1]: expected a number, found text`.
    pub fn validate(&self, value: &Value) -> Result<(), String> {
        self.walk(value, 1, &mut String::new())
    }

    fn walk(&self, value: &Value, depth: usize, path: &mut String) -> Result<(), String> {
        if depth > MAX_DEPTH {
            return Err(fail(path, "the value nests too deeply"));
        }
        match (self, value) {
            (Self::Any, Value::List(items)) => items
                .iter()
                .try_for_each(|item| Self::Any.walk(item, depth + 1, path)),
            (Self::Any, Value::Struct(fields)) => fields
                .iter()
                .try_for_each(|(_, item)| Self::Any.walk(item, depth + 1, path)),
            (Self::Any, _)
            | (Self::Bool, Value::Bool(_))
            | (Self::Str, Value::Str(_))
            | (Self::Int, Value::Int(_))
            | (Self::Float, Value::Int(_) | Value::UInt(_)) => Ok(()),
            (Self::Int, Value::UInt(n)) => match i64::try_from(*n) {
                Ok(_) => Ok(()),
                Err(_) => Err(fail(path, "expected an integer that fits 64 bits")),
            },
            (Self::Float, Value::Float(x)) => {
                if x.is_finite() {
                    Ok(())
                } else {
                    Err(fail(
                        path,
                        "expected a finite number, found NaN or infinity",
                    ))
                }
            }
            (Self::List(item), Value::List(items)) => {
                let base = path.len();
                for (i, element) in items.iter().enumerate() {
                    path.push('[');
                    path.push_str(&i.to_string());
                    path.push(']');
                    item.walk(element, depth + 1, path)?;
                    path.truncate(base);
                }
                Ok(())
            }
            (Self::Object(fields), Value::Struct(given)) => walk_object(fields, given, depth, path),
            (expected, found) => Err(fail(
                path,
                &format!("expected {}, found {}", expected.noun(), found_noun(found)),
            )),
        }
    }

    fn noun(&self) -> &'static str {
        match self {
            Self::Any => "anything",
            Self::Bool => "a boolean",
            Self::Int => "an integer",
            Self::Float => "a number",
            Self::Str => "text",
            Self::List(_) => "a list",
            Self::Object(_) => "an object",
        }
    }
}

fn walk_object(
    fields: &[Field],
    given: &[(String, Value)],
    depth: usize,
    path: &mut String,
) -> Result<(), String> {
    let base = path.len();
    let mut seen = BTreeSet::new();
    for (name, value) in given {
        if !seen.insert(name.as_str()) {
            return Err(fail(path, &format!("the field `{name}` is given twice")));
        }
        let Some(field) = fields.iter().find(|f| &f.name == name) else {
            return Err(fail(path, &format!("unknown field `{name}`")));
        };
        if field.required || !matches!(value, Value::Null) {
            if !path.is_empty() {
                path.push('.');
            }
            path.push_str(name);
            field.schema.walk(value, depth + 1, path)?;
            path.truncate(base);
        }
    }
    match fields
        .iter()
        .find(|f| f.required && !seen.contains(f.name.as_str()))
    {
        Some(missing) => Err(fail(
            path,
            &format!("the field `{}` is missing", missing.name),
        )),
        None => Ok(()),
    }
}

fn fail(path: &str, message: &str) -> String {
    if path.is_empty() {
        message.to_owned()
    } else {
        format!("{path}: {message}")
    }
}

fn found_noun(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Int(_) | Value::UInt(_) => "an integer",
        Value::Float(_) => "a number",
        Value::Str(_) => "text",
        Value::List(_) => "a list",
        Value::Struct(_) => "an object",
    }
}

impl fmt::Display for Schema {
    /// A compact form such as `{name: text, size?: number}`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Any => f.write_str("any"),
            Self::Bool => f.write_str("bool"),
            Self::Int => f.write_str("int"),
            Self::Float => f.write_str("number"),
            Self::Str => f.write_str("text"),
            Self::List(item) => write!(f, "[{item}]"),
            Self::Object(fields) => {
                f.write_str("{")?;
                for (i, field) in fields.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    let mark = if field.required { "" } else { "?" };
                    write!(f, "{}{mark}: {}", field.name, field.schema)?;
                }
                f.write_str("}")
            }
        }
    }
}
