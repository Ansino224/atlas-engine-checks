//! Texts: the value a `str` slot stands for, and the operations on them that every language
//! lowers to. A place in a text is a byte; what each operation computes is defined by the VM.

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use crate::Type;

/// An immutable UTF-8 text. A copy shares the bytes, and the empty text holds none.
///
/// Two pointers deep, so a [`Value`](crate::Value) stays as small as its numbers need (16 bytes).
#[derive(Clone, Default)]
pub struct Text(Option<Arc<Box<str>>>);

impl Text {
    /// The text without a character.
    pub const EMPTY: Self = Self(None); // fixed: the zero of the type

    /// Its characters.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_deref().map_or("", |t| t)
    }
}

impl Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl From<String> for Text {
    fn from(text: String) -> Self {
        Self((!text.is_empty()).then(|| Arc::new(text.into_boxed_str())))
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        Self::from(text.to_owned())
    }
}

impl PartialEq for Text {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for Text {}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.as_str(), f)
    }
}

/// An operation on texts. Every place and length is in bytes, and a text that would cut a
/// character is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextOp {
    /// `(a, b)`: `a`, then `b`.
    Join,
    /// `(a, b)`: -1, 0 or 1 when `a` is before, the same as or after `b`, by bytes.
    Compare,
    /// `(a)`: the bytes of `a`.
    Length,
    /// `(a, start, count)`: `count` bytes of `a` from `start`, or what is left when `count` is
    /// negative or more than that. A start past the end is refused.
    Sub,
    /// `(a, b, start)`: the first place of `b` in `a` from `start` on, -1 when there is none.
    Find,
    /// `(number, style, width)`: a whole number as text.
    Int,
    /// `(number, style, width, precision)`: a real number as text.
    Float,
}

/// Every operation, in code order.
const TEXT_OPS: [TextOp; 7] = [
    TextOp::Join,
    TextOp::Compare,
    TextOp::Length,
    TextOp::Sub,
    TextOp::Find,
    TextOp::Int,
    TextOp::Float,
]; // fixed: the variants of `TextOp`, indexed by their code

impl TextOp {
    /// The name used in the IR text and in a refusal.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Join => "join",
            Self::Compare => "compare",
            Self::Length => "length",
            Self::Sub => "substr",
            Self::Find => "find",
            Self::Int => "int_text",
            Self::Float => "float_text",
        }
    }

    /// The stable one-byte code (bytecode).
    #[must_use]
    pub fn code(self) -> u8 {
        TEXT_OPS.iter().position(|&op| op == self).unwrap_or(0) as u8
    }

    /// The operation of a code, if it is one.
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        TEXT_OPS.get(usize::from(code)).copied()
    }

    /// The types of its operands.
    #[must_use]
    pub fn params(self) -> &'static [Type] {
        use Type::{Str, F64, I32, I64, U32};
        match self {
            Self::Join | Self::Compare => &[Str, Str],
            Self::Length => &[Str],
            Self::Sub => &[Str, U32, I32],
            Self::Find => &[Str, Str, U32],
            Self::Int => &[I64, Str, U32],
            Self::Float => &[F64, Str, U32, U32],
        }
    }

    /// The type of its result.
    #[must_use]
    pub fn ret(self) -> Type {
        match self {
            Self::Join | Self::Sub | Self::Int | Self::Float => Type::Str,
            Self::Compare | Self::Find => Type::I32,
            Self::Length => Type::U32,
        }
    }
}
