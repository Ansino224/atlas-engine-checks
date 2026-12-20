//! Dynamic value: what travels between the inspector, scripts and files.

/// Dynamic value of a property.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Absence of a value (`Option::None`).
    Null,
    /// Boolean.
    Bool(bool),
    /// Signed integer.
    Int(i64),
    /// Unsigned integer.
    UInt(u64),
    /// Double-precision float.
    Float(f64),
    /// Text.
    Str(String),
    /// Ordered list.
    List(Vec<Value>),
    /// Struct: named fields in declaration order.
    Struct(Vec<(String, Value)>),
}

impl Value {
    /// Field of a struct by name.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&Value> {
        match self {
            Self::Struct(fields) => fields.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Value;

    #[test]
    fn field_finds_struct_members_only() {
        let v = Value::Struct(vec![
            ("a".into(), Value::Int(1)),
            ("b".into(), Value::Bool(true)),
        ]);
        assert_eq!(v.field("b"), Some(&Value::Bool(true)));
        assert_eq!(v.field("c"), None);
        assert_eq!(Value::Int(3).field("a"), None);
    }
}
