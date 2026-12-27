//! The type rules of the L1 subset: primitive names, number literals, implicit and explicit
//! conversions and the common type of two operands.
//!
//! Atlas is stricter than the original here (atlas-script-as section 7): a conversion that can
//! lose a value (a narrowing, signed to unsigned, a float to an integer, `double` to `float`) is
//! written explicitly, `int(x)`; an integer literal converts to any integer type it fits.

use atlas_lang::{Type, Value};
use atlas_script::ValueType;

use crate::token::TokenKind as T;

/// The type of a variable: one slot, or a value of several numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ty {
    One(Type),
    Whole(&'static ValueType),
}

impl Ty {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::One(ty) => type_name(Some(ty)),
            Self::Whole(of) => of.name,
        }
    }

    /// Its type when it is one number.
    pub(super) fn number(self) -> Option<Type> {
        match self {
            Self::One(ty) => Some(ty).filter(|ty| ty.is_numeric()),
            Self::Whole(_) => None,
        }
    }

    /// The type of each of its slots.
    pub(super) fn part(self) -> Type {
        match self {
            Self::One(ty) => ty,
            Self::Whole(of) => of.part,
        }
    }

    /// The names of the slots of a variable called `name`: itself, or `name.x`, `name.y`, ...
    pub(super) fn slot_names(self, name: &str) -> Vec<String> {
        match self {
            Self::One(_) => vec![name.to_owned()],
            Self::Whole(of) => of.parts.iter().map(|p| format!("{name}.{p}")).collect(),
        }
    }
}

/// The script name of a type (`void` for `None`).
pub(super) fn type_name(ty: Option<Type>) -> &'static str {
    match ty {
        None => "void",
        Some(Type::Bool) => "bool",
        Some(Type::I32) => "int",
        Some(Type::I64) => "int64",
        Some(Type::U32) => "uint",
        Some(Type::U64) => "uint64",
        Some(Type::F32) => "float",
        Some(Type::F64) => "double",
        Some(Type::Str) => "string",
    }
}

/// The value type a primitive keyword names; `None` for `void` and for a keyword outside the
/// L1 subset (the 8- and 16-bit integers).
pub(super) fn primitive(kind: T) -> Option<Type> {
    Some(match kind {
        T::Bool => Type::Bool,
        T::Int | T::Int32 => Type::I32,
        T::Int64 => Type::I64,
        T::Uint | T::Uint32 => Type::U32,
        T::Uint64 => Type::U64,
        T::Float => Type::F32,
        T::Double => Type::F64,
        _ => return None,
    })
}

/// Whether the integer `value` is a value of `ty` (always true for floats).
pub(super) fn fits(value: i128, ty: Type) -> bool {
    let (min, max) = match ty {
        Type::Bool | Type::Str => return false,
        Type::I32 => (i128::from(i32::MIN), i128::from(i32::MAX)),
        Type::I64 => (i128::from(i64::MIN), i128::from(i64::MAX)),
        Type::U32 => (0, i128::from(u32::MAX)),
        Type::U64 => (0, i128::from(u64::MAX)),
        Type::F32 | Type::F64 => return true,
    };
    (min..=max).contains(&value)
}

/// Whether a value of `from` (an integer constant when `constant` is set) converts to `to`
/// without a written conversion.
pub(super) fn implicit(from: Type, to: Type, constant: Option<i128>) -> bool {
    if from == to {
        return true;
    }
    if to.is_float() {
        return from.is_integer() || (from == Type::F32 && to == Type::F64);
    }
    if !(from.is_integer() && to.is_integer()) {
        return false;
    }
    constant.is_some_and(|c| fits(c, to))
        || matches!(
            (from, to),
            (Type::I32, Type::I64) | (Type::U32, Type::U64 | Type::I64)
        )
}

/// Whether `T(x)` converts `from` to `to`: any number to any number, any type to itself.
pub(super) fn explicit(from: Type, to: Type) -> bool {
    from == to || (from.is_numeric() && to.is_numeric())
}

/// An operand of a binary operator: its type and, for an integer literal, its value.
#[derive(Clone, Copy)]
pub(super) struct Operand {
    pub(super) ty: Type,
    pub(super) constant: Option<i128>,
}

/// The type both operands of an arithmetic or comparison operator convert to, if any.
pub(super) fn common(a: Operand, b: Operand) -> Option<Type> {
    if a.ty == b.ty {
        return Some(a.ty);
    }
    if !(a.ty.is_numeric() && b.ty.is_numeric()) {
        return None;
    }
    if a.ty == Type::F64 || b.ty == Type::F64 {
        return Some(Type::F64);
    }
    if a.ty == Type::F32 || b.ty == Type::F32 {
        return Some(Type::F32);
    }
    if a.ty.is_signed() == b.ty.is_signed() {
        let wide = a.ty == Type::I64 || a.ty == Type::U64;
        return Some(if wide { a.ty } else { b.ty });
    }
    if a.constant.is_some_and(|c| fits(c, b.ty)) {
        return Some(b.ty);
    }
    if b.constant.is_some_and(|c| fits(c, a.ty)) {
        return Some(a.ty);
    }
    [a.ty, b.ty]
        .contains(&Type::U32)
        .then_some(Type::I64)
        .filter(|_| [a.ty, b.ty].contains(&Type::I64))
}

/// A number literal: its value and, for an integer, the exact value (for the fitting rule).
pub(super) struct Number {
    pub(super) value: Value,
    pub(super) constant: Option<i128>,
}

/// Reads a number token (grammar section 2). `None` when an integer does not fit 64 bits.
pub(super) fn number(text: &str) -> Option<Number> {
    let lower = text.to_ascii_lowercase();
    let radix = match lower.get(..2) {
        Some("0x") => Some(16),
        Some("0b") => Some(2),
        Some("0o") => Some(8),
        Some("0d") => Some(10),
        _ => None,
    };
    let integer = match radix {
        Some(radix) => u64::from_str_radix(lower.get(2..)?, radix).ok()?,
        None if lower.contains(['.', 'e']) || lower.ends_with('f') => return Some(real(&lower)),
        None => lower.parse::<u64>().ok()?,
    };
    let constant = i128::from(integer);
    let value = if let Ok(v) = i32::try_from(integer) {
        Value::I32(v)
    } else if let Ok(v) = i64::try_from(integer) {
        Value::I64(v)
    } else {
        Value::U64(integer)
    };
    Some(Number {
        value,
        constant: Some(constant),
    })
}

/// A real literal: `f32` with an `f` suffix (parsed as `f32` directly, so it is rounded once).
fn real(lower: &str) -> Number {
    let value = match lower.strip_suffix('f') {
        Some(digits) => Value::F32(digits.parse().unwrap_or(0.0)),
        None => Value::F64(lower.parse().unwrap_or(0.0)),
    };
    Number {
        value,
        constant: None,
    }
}
