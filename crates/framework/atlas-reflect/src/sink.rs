//! Streaming view of a value: a visitor that receives the contents of a reflected value
//! without building a [`Value`] tree.
//!
//! Hashing, wire encoding and diffing only need to see the primitives in order. Building a
//! `Value` first costs an allocation per field name and per container; a [`ValueSink`] sees the
//! same sequence with none. The sequence is defined by [`Value::visit`]: a type that overrides
//! [`crate::Reflect::visit`] must emit exactly what `self.to_value().visit(sink)` would.

use crate::Value;

/// Receives the contents of a value, depth first, in declaration order.
pub trait ValueSink {
    /// An absent value (`Option::None`).
    fn null(&mut self);
    /// A boolean.
    fn bool(&mut self, value: bool);
    /// A signed integer.
    fn int(&mut self, value: i64);
    /// An unsigned integer.
    fn uint(&mut self, value: u64);
    /// A float.
    fn float(&mut self, value: f64);
    /// Text.
    fn str(&mut self, value: &str);
    /// The start of a list of `len` elements, which follow.
    fn begin_list(&mut self, len: usize);
    /// The start of a struct of `len` fields; each is a `field_name` followed by its value.
    fn begin_struct(&mut self, len: usize);
    /// The name of the next field of the struct being visited.
    fn field_name(&mut self, name: &str);
}

impl Value {
    /// Feeds this value to `sink`.
    pub fn visit(&self, sink: &mut dyn ValueSink) {
        match self {
            Self::Null => sink.null(),
            Self::Bool(b) => sink.bool(*b),
            Self::Int(i) => sink.int(*i),
            Self::UInt(u) => sink.uint(*u),
            Self::Float(f) => sink.float(*f),
            Self::Str(s) => sink.str(s),
            Self::List(items) => {
                sink.begin_list(items.len());
                for item in items {
                    item.visit(sink);
                }
            }
            Self::Struct(fields) => {
                sink.begin_struct(fields.len());
                for (name, field) in fields {
                    sink.field_name(name);
                    field.visit(sink);
                }
            }
        }
    }
}
