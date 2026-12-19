//! Value types, constants and the typed operations of the IR.

use std::fmt;

/// The type of a value slot: every value of the IR is one of these, held in one 64-bit slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Type {
    /// `true` or `false`.
    Bool,
    /// Signed 32-bit integer, wrapping.
    I32,
    /// Signed 64-bit integer, wrapping.
    I64,
    /// Unsigned 32-bit integer, wrapping.
    U32,
    /// Unsigned 64-bit integer, wrapping.
    U64,
    /// IEEE 754 binary32.
    F32,
    /// IEEE 754 binary64.
    F64,
}

/// Every type, in code order.
const TYPES: [Type; 7] = [
    Type::Bool,
    Type::I32,
    Type::I64,
    Type::U32,
    Type::U64,
    Type::F32,
    Type::F64,
]; // fixed: the variants of `Type`, indexed by their code

impl Type {
    /// The name used in the IR text (`bool`, `i32`, `i64`, `u32`, `u64`, `f32`, `f64`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::F32 => "f32",
            Self::F64 => "f64",
        }
    }

    /// The stable one-byte code of the type (bytecode).
    #[must_use]
    pub fn code(self) -> u8 {
        match self {
            Self::Bool => 0,
            Self::I32 => 1,
            Self::I64 => 2,
            Self::U32 => 3,
            Self::U64 => 4,
            Self::F32 => 5,
            Self::F64 => 6,
        }
    }

    /// The type of a code, if it is one.
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        TYPES.get(usize::from(code)).copied()
    }

    /// An integer type (signed or unsigned).
    #[must_use]
    pub fn is_integer(self) -> bool {
        matches!(self, Self::I32 | Self::I64 | Self::U32 | Self::U64)
    }

    /// A floating-point type.
    #[must_use]
    pub fn is_float(self) -> bool {
        matches!(self, Self::F32 | Self::F64)
    }

    /// A number: an integer or a float.
    #[must_use]
    pub fn is_numeric(self) -> bool {
        self != Self::Bool
    }

    /// A signed integer type.
    #[must_use]
    pub fn is_signed(self) -> bool {
        matches!(self, Self::I32 | Self::I64)
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A constant of one of the IR types.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    /// A `bool`.
    Bool(bool),
    /// An `i32`.
    I32(i32),
    /// An `i64`.
    I64(i64),
    /// A `u32`.
    U32(u32),
    /// A `u64`.
    U64(u64),
    /// An `f32`.
    F32(f32),
    /// An `f64`.
    F64(f64),
}

impl Value {
    /// Its type.
    #[must_use]
    pub fn ty(self) -> Type {
        match self {
            Self::Bool(_) => Type::Bool,
            Self::I32(_) => Type::I32,
            Self::I64(_) => Type::I64,
            Self::U32(_) => Type::U32,
            Self::U64(_) => Type::U64,
            Self::F32(_) => Type::F32,
            Self::F64(_) => Type::F64,
        }
    }

    /// The slot form: 32-bit values are zero-extended (an `i32` as its two's-complement bits), a
    /// float as its IEEE bits, a `bool` as 0 or 1. Every slot the VM writes is in this form.
    #[must_use]
    pub fn to_bits(self) -> u64 {
        match self {
            Self::Bool(v) => u64::from(v),
            Self::I32(v) => u64::from(v.cast_unsigned()),
            Self::I64(v) => v.cast_unsigned(),
            Self::U32(v) => u64::from(v),
            Self::U64(v) => v,
            Self::F32(v) => u64::from(v.to_bits()),
            Self::F64(v) => v.to_bits(),
        }
    }

    /// The value a slot holds for a type: the low bits are read and the rest ignored (a `bool`
    /// is true when the slot is not zero).
    #[must_use]
    pub fn from_bits(ty: Type, bits: u64) -> Self {
        match ty {
            Type::Bool => Self::Bool(bits != 0),
            Type::I32 => Self::I32((bits as u32).cast_signed()),
            Type::I64 => Self::I64(bits.cast_signed()),
            Type::U32 => Self::U32(bits as u32),
            Type::U64 => Self::U64(bits),
            Type::F32 => Self::F32(f32::from_bits(bits as u32)),
            Type::F64 => Self::F64(f64::from_bits(bits)),
        }
    }

    /// Whether `bits` is the slot form of some value of `ty` (what [`Value::to_bits`] writes).
    #[must_use]
    pub fn is_canonical(ty: Type, bits: u64) -> bool {
        Self::from_bits(ty, bits).to_bits() == bits
    }

    /// The zero of a type (`false` for `bool`, positive zero for floats).
    #[must_use]
    pub fn zero(ty: Type) -> Self {
        Self::from_bits(ty, 0)
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool(v) => write!(f, "bool {v}"),
            Self::I32(v) => write!(f, "i32 {v}"),
            Self::I64(v) => write!(f, "i64 {v}"),
            Self::U32(v) => write!(f, "u32 {v}"),
            Self::U64(v) => write!(f, "u64 {v}"),
            Self::F32(v) => write!(f, "f32 {v:?}"),
            Self::F64(v) => write!(f, "f64 {v:?}"),
        }
    }
}

/// A binary arithmetic or bit operation; both operands and the result have the operation's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BinOp {
    /// `+`, wrapping on integers.
    Add,
    /// `-`, wrapping on integers.
    Sub,
    /// `*`, wrapping on integers.
    Mul,
    /// `/`: integers truncate toward zero; zero and `MIN / -1` are arithmetic errors.
    Div,
    /// `%`: the sign of the dividend; integer zero is an arithmetic error.
    Rem,
    /// `**` on integers, wrapping; a negative exponent is an arithmetic error.
    Pow,
    /// `&` on integers.
    BitAnd,
    /// `|` on integers.
    BitOr,
    /// `^` on integers.
    BitXor,
    /// `<<`, the count masked to the width.
    Shl,
    /// `>>`, logical (zeros shifted in), the count masked to the width.
    Shr,
    /// `>>>`, arithmetic (the sign bit shifted in), the count masked to the width.
    Sar,
}

/// Every binary operation, in code order.
const BIN_OPS: [BinOp; 12] = [
    BinOp::Add,
    BinOp::Sub,
    BinOp::Mul,
    BinOp::Div,
    BinOp::Rem,
    BinOp::Pow,
    BinOp::BitAnd,
    BinOp::BitOr,
    BinOp::BitXor,
    BinOp::Shl,
    BinOp::Shr,
    BinOp::Sar,
]; // fixed: the variants of `BinOp`, indexed by their code

impl BinOp {
    /// The name used in the IR text.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Sub => "sub",
            Self::Mul => "mul",
            Self::Div => "div",
            Self::Rem => "rem",
            Self::Pow => "pow",
            Self::BitAnd => "and",
            Self::BitOr => "or",
            Self::BitXor => "xor",
            Self::Shl => "shl",
            Self::Shr => "shr",
            Self::Sar => "sar",
        }
    }

    /// The stable one-byte code (bytecode).
    #[must_use]
    pub fn code(self) -> u8 {
        BIN_OPS.iter().position(|&op| op == self).unwrap_or(0) as u8
    }

    /// The operation of a code, if it is one.
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        BIN_OPS.get(usize::from(code)).copied()
    }

    /// Whether the operation is defined on `ty`: `+ - * / %` on numbers, `**`, the bit
    /// operations and the shifts on integers only (`**` on floats needs the `det` maths of S2b).
    #[must_use]
    pub fn accepts(self, ty: Type) -> bool {
        match self {
            Self::Add | Self::Sub | Self::Mul | Self::Div | Self::Rem => ty.is_numeric(),
            _ => ty.is_integer(),
        }
    }
}

/// A comparison; both operands have the operation's type and the result is a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CmpOp {
    /// `==`.
    Eq,
    /// `!=`.
    Ne,
    /// `<`.
    Lt,
    /// `<=`.
    Le,
    /// `>`.
    Gt,
    /// `>=`.
    Ge,
}

/// Every comparison, in code order.
const CMP_OPS: [CmpOp; 6] = [
    CmpOp::Eq,
    CmpOp::Ne,
    CmpOp::Lt,
    CmpOp::Le,
    CmpOp::Gt,
    CmpOp::Ge,
]; // fixed: the variants of `CmpOp`, indexed by their code

impl CmpOp {
    /// The name used in the IR text.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Eq => "eq",
            Self::Ne => "ne",
            Self::Lt => "lt",
            Self::Le => "le",
            Self::Gt => "gt",
            Self::Ge => "ge",
        }
    }

    /// The stable one-byte code (bytecode).
    #[must_use]
    pub fn code(self) -> u8 {
        CMP_OPS.iter().position(|&op| op == self).unwrap_or(0) as u8
    }

    /// The comparison of a code, if it is one.
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        CMP_OPS.get(usize::from(code)).copied()
    }

    /// Whether the comparison is defined on `ty`: equality on every type, order on numbers.
    #[must_use]
    pub fn accepts(self, ty: Type) -> bool {
        matches!(self, Self::Eq | Self::Ne) || ty.is_numeric()
    }
}

/// A unary operation; the operand and the result have the operation's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UnOp {
    /// `-`, wrapping on integers.
    Neg,
    /// `~` on integers, `!` on `bool`.
    Not,
}

impl UnOp {
    /// The name used in the IR text.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Neg => "neg",
            Self::Not => "not",
        }
    }

    /// The stable one-byte code (bytecode).
    #[must_use]
    pub fn code(self) -> u8 {
        match self {
            Self::Neg => 0,
            Self::Not => 1,
        }
    }

    /// The operation of a code, if it is one.
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Neg),
            1 => Some(Self::Not),
            _ => None,
        }
    }

    /// Whether the operation is defined on `ty`: `neg` on numbers, `not` on integers and `bool`.
    #[must_use]
    pub fn accepts(self, ty: Type) -> bool {
        match self {
            Self::Neg => ty.is_numeric(),
            Self::Not => !ty.is_float(),
        }
    }
}
