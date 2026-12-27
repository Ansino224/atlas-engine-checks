//! What each typed operation computes, on slot bits (script-vm-and-runtime section 9).
//!
//! Integers wrap; division truncates toward zero, and division or remainder by zero and
//! `MIN / -1` are arithmetic errors (`MIN % -1` is 0); shift counts are masked to the width;
//! `>>` shifts in zeros and `>>>` the sign bit; `**` on integers wraps and refuses a negative
//! exponent. `**` on `f64` is `powf` or, by a whole exponent, `powi` of `atlas_math::det`, with
//! one `NaN` ([`one_nan`]). Floats are IEEE 754 with round to nearest even and no fused operations (Rust never
//! contracts `a * b + c`); `%` on floats is the exact remainder of truncated division (its result
//! is always representable, so every correct implementation gives the same bits).
//! Beside them, the checked operations ([`checked`]) give the exact whole number or an arithmetic
//! error, and their division and its rest go down.
//! Conversions: integers wrap, float to integer saturates and NaN gives 0, the rest rounds to
//! nearest even. No platform maths function is called.

use atlas_lang::ir::CheckedOp;
use atlas_lang::{BinOp, CmpOp, Type, UnOp, Value};
use atlas_math::{det, one_nan_bits, one_nan_bits_f32};

/// `x`, and for any `NaN` the one with the same bits on every machine and in every build: the sign
/// and the payload the processor gives differ between machines.
#[must_use]
pub fn one_nan(x: f64) -> f64 {
    f64::from_bits(one_nan_bits(x))
}

/// `value` as it leaves a machine, with the one `NaN` of its type.
#[inline]
pub(crate) fn settled(value: Value) -> Value {
    match value {
        Value::F64(x) => Value::F64(one_nan(x)),
        Value::F32(x) => Value::F32(f32::from_bits(one_nan_bits_f32(x))),
        other => other,
    }
}

/// Why an operation has no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trap {
    /// An integer division or remainder by zero.
    DivideByZero,
    /// `MIN / -1`.
    Overflow,
    /// An integer `**` with a negative exponent.
    NegativeExponent,
    /// A checked operation whose exact result is not a number of its type.
    DoesNotFit,
}

impl Trap {
    /// The text of the diagnostic.
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::DivideByZero => "integer division by zero",
            Self::Overflow => "the integer division overflows (the minimum divided by -1)",
            Self::NegativeExponent => "an integer power with a negative exponent",
            Self::DoesNotFit => "the result does not fit in the whole number",
        }
    }
}

/// `base ** exponent` for a non-negative exponent, wrapping, by squaring.
macro_rules! power {
    ($base:expr, $exponent:expr, $t:ty) => {{
        let mut result: $t = 1;
        let mut base = $base;
        let mut exponent = $exponent;
        while exponent != 0 {
            if exponent & 1 == 1 {
                result = result.wrapping_mul(base);
            }
            base = base.wrapping_mul(base);
            exponent >>= 1;
        }
        result
    }};
}

/// The operations every integer type shares; the shifts are given by the caller.
macro_rules! common {
    ($op:expr, $x:expr, $y:expr) => {{
        let (x, y) = ($x, $y);
        match $op {
            BinOp::Add => Some(x.wrapping_add(y)),
            BinOp::Sub => Some(x.wrapping_sub(y)),
            BinOp::Mul => Some(x.wrapping_mul(y)),
            BinOp::Div | BinOp::Rem if y == 0 => return Err(Trap::DivideByZero),
            BinOp::Div => Some(x.checked_div(y).ok_or(Trap::Overflow)?),
            BinOp::Rem => Some(x.wrapping_rem(y)),
            BinOp::BitAnd => Some(x & y),
            BinOp::BitOr => Some(x | y),
            BinOp::BitXor => Some(x ^ y),
            _ => None,
        }
    }};
}

fn op_i32(op: BinOp, x: i32, y: i32) -> Result<i32, Trap> {
    if let Some(v) = common!(op, x, y) {
        return Ok(v);
    }
    let count = y & 31;
    Ok(match op {
        BinOp::Pow if y < 0 => return Err(Trap::NegativeExponent),
        BinOp::Pow => power!(x, y, i32),
        BinOp::Shl => x << count,
        BinOp::Shr => (x.cast_unsigned() >> count).cast_signed(),
        _ => x >> count,
    })
}

fn op_i64(op: BinOp, x: i64, y: i64) -> Result<i64, Trap> {
    if let Some(v) = common!(op, x, y) {
        return Ok(v);
    }
    let count = y & 63;
    Ok(match op {
        BinOp::Pow if y < 0 => return Err(Trap::NegativeExponent),
        BinOp::Pow => power!(x, y, i64),
        BinOp::Shl => x << count,
        BinOp::Shr => (x.cast_unsigned() >> count).cast_signed(),
        _ => x >> count,
    })
}

fn op_u32(op: BinOp, x: u32, y: u32) -> Result<u32, Trap> {
    if let Some(v) = common!(op, x, y) {
        return Ok(v);
    }
    let count = y & 31;
    Ok(match op {
        BinOp::Pow => power!(x, y, u32),
        BinOp::Shl => x << count,
        BinOp::Shr => x >> count,
        _ => (x.cast_signed() >> count).cast_unsigned(),
    })
}

fn op_u64(op: BinOp, x: u64, y: u64) -> Result<u64, Trap> {
    if let Some(v) = common!(op, x, y) {
        return Ok(v);
    }
    let count = y & 63;
    Ok(match op {
        BinOp::Pow => power!(x, y, u64),
        BinOp::Shl => x << count,
        BinOp::Shr => x >> count,
        _ => (x.cast_signed() >> count).cast_unsigned(),
    })
}

/// `x ** y` on `f64`. Apart from the operations of a tick, which stay small without it.
#[inline(never)]
fn real_power(op: BinOp, x: f64, y: f64) -> f64 {
    one_nan(match op {
        BinOp::PowInt => det::powi(x, y as i32),
        _ => det::powf(x, y),
    })
}

/// A float operation but `**`.
macro_rules! float {
    ($op:expr, $x:expr, $y:expr) => {{
        let (x, y) = ($x, $y);
        match $op {
            BinOp::Add => x + y,
            BinOp::Sub => x - y,
            BinOp::Mul => x * y,
            BinOp::Div => x / y,
            _ => x % y,
        }
    }};
}

/// The result of `a op b` on slots of type `ty` (the verifier checked that `op` accepts `ty`).
pub(crate) fn binary(op: BinOp, ty: Type, a: u64, b: u64) -> Result<u64, Trap> {
    let value = match (Value::from_bits(ty, a), Value::from_bits(ty, b)) {
        (Value::I32(x), Value::I32(y)) => Value::I32(op_i32(op, x, y)?),
        (Value::I64(x), Value::I64(y)) => Value::I64(op_i64(op, x, y)?),
        (Value::U32(x), Value::U32(y)) => Value::U32(op_u32(op, x, y)?),
        (Value::U64(x), Value::U64(y)) => Value::U64(op_u64(op, x, y)?),
        (Value::F32(x), Value::F32(y)) => Value::F32(float!(op, x, y)),
        (Value::F64(x), Value::F64(y)) => Value::F64(match op {
            BinOp::Pow | BinOp::PowInt => real_power(op, x, y),
            _ => float!(op, x, y),
        }),
        (x, _) => x,
    };
    Ok(value.to_bits())
}

/// The exact `x op y`, with the division and the rest that go down.
fn whole(op: CheckedOp, x: i64, y: i64) -> Result<i64, Trap> {
    let exact = match op {
        CheckedOp::Add => x.checked_add(y),
        CheckedOp::Sub => x.checked_sub(y),
        CheckedOp::Mul => x.checked_mul(y),
        CheckedOp::FloorDiv | CheckedOp::FloorRem if y == 0 => return Err(Trap::DivideByZero),
        CheckedOp::FloorDiv => {
            // Rounded toward zero, which is one too many when the exact quotient is negative and
            // has a fraction. Then `y` is not 1 or -1, so there is room to take one away.
            let up = x.wrapping_rem(y) != 0 && (x < 0) != (y < 0);
            x.checked_div(y).map(|q| q - i64::from(up))
        }
        CheckedOp::FloorRem => {
            // The sign of `x`; what has the other sign than `y` plus `y` is between them.
            let rest = x.wrapping_rem(y);
            let up = rest != 0 && (rest < 0) != (y < 0);
            Some(if up { rest + y } else { rest })
        }
    };
    exact.ok_or(Trap::DoesNotFit)
}

/// The exact `a op b` on slots of type `ty`, `i32` or `i64` (the verifier checked it).
pub(crate) fn checked(op: CheckedOp, ty: Type, a: u64, b: u64) -> Result<u64, Trap> {
    if ty == Type::I32 {
        // Every answer on two `i32` fits in 64 bits, so only the narrow type can refuse it.
        let wide = |bits: u64| i64::from((bits as u32).cast_signed());
        let exact = whole(op, wide(a), wide(b))?;
        let narrow = i32::try_from(exact).map_err(|_| Trap::DoesNotFit)?;
        return Ok(Value::I32(narrow).to_bits());
    }
    whole(op, a.cast_signed(), b.cast_signed()).map(i64::cast_unsigned)
}

/// `op a` on a slot of type `ty`.
pub(crate) fn unary(op: UnOp, ty: Type, a: u64) -> u64 {
    let value = match (op, Value::from_bits(ty, a)) {
        (UnOp::Neg, Value::I32(x)) => Value::I32(x.wrapping_neg()),
        (UnOp::Neg, Value::I64(x)) => Value::I64(x.wrapping_neg()),
        (UnOp::Neg, Value::U32(x)) => Value::U32(x.wrapping_neg()),
        (UnOp::Neg, Value::U64(x)) => Value::U64(x.wrapping_neg()),
        (UnOp::Neg, Value::F32(x)) => Value::F32(-x),
        (UnOp::Neg, Value::F64(x)) => Value::F64(-x),
        (UnOp::Not, Value::Bool(x)) => Value::Bool(!x),
        (UnOp::Not, Value::I32(x)) => Value::I32(!x),
        (UnOp::Not, Value::I64(x)) => Value::I64(!x),
        (UnOp::Not, Value::U32(x)) => Value::U32(!x),
        (UnOp::Not, Value::U64(x)) => Value::U64(!x),
        (_, x) => x,
    };
    value.to_bits()
}

fn order<T: PartialOrd + Copy>(op: CmpOp, x: T, y: T) -> bool {
    match op {
        CmpOp::Eq => x == y,
        CmpOp::Ne => x != y,
        CmpOp::Lt => x < y,
        CmpOp::Le => x <= y,
        CmpOp::Gt => x > y,
        CmpOp::Ge => x >= y,
    }
}

/// `a op b` on slots of type `ty`; floats compare as IEEE 754 (NaN is unordered and unequal).
pub(crate) fn compare(op: CmpOp, ty: Type, a: u64, b: u64) -> bool {
    match (Value::from_bits(ty, a), Value::from_bits(ty, b)) {
        (Value::Bool(x), Value::Bool(y)) => order(op, x, y),
        (Value::I32(x), Value::I32(y)) => order(op, x, y),
        (Value::I64(x), Value::I64(y)) => order(op, x, y),
        (Value::U32(x), Value::U32(y)) => order(op, x, y),
        (Value::U64(x), Value::U64(y)) => order(op, x, y),
        (Value::F32(x), Value::F32(y)) => order(op, x, y),
        (Value::F64(x), Value::F64(y)) => order(op, x, y),
        _ => false,
    }
}

/// A number on the way between two types: an exact integer or a float.
enum Number {
    Int(i128),
    Real(f64),
}

/// The slot `a` of type `from` converted to `to` (both numeric, or both `bool`).
pub(crate) fn convert(from: Type, to: Type, a: u64) -> u64 {
    let number = match Value::from_bits(from, a) {
        Value::Bool(x) => return u64::from(x),
        Value::I32(x) => Number::Int(i128::from(x)),
        Value::I64(x) => Number::Int(i128::from(x)),
        Value::U32(x) => Number::Int(i128::from(x)),
        Value::U64(x) => Number::Int(i128::from(x)),
        // Exact: every f32 is an f64.
        Value::F32(x) => Number::Real(f64::from(x)),
        Value::F64(x) => Number::Real(x),
        // No conversion of a text passes the verifier.
        Value::Str(_) => return 0,
    };
    // `as` from a float saturates and maps NaN to 0; from an integer it wraps or rounds to
    // nearest even, both defined by the language.
    let value = match (to, number) {
        (Type::I32, Number::Int(x)) => Value::I32(x as i32),
        (Type::I32, Number::Real(x)) => Value::I32(x as i32),
        (Type::I64, Number::Int(x)) => Value::I64(x as i64),
        (Type::I64, Number::Real(x)) => Value::I64(x as i64),
        (Type::U32, Number::Int(x)) => Value::U32(x as u32),
        (Type::U32, Number::Real(x)) => Value::U32(x as u32),
        (Type::U64, Number::Int(x)) => Value::U64(x as u64),
        (Type::U64, Number::Real(x)) => Value::U64(x as u64),
        (Type::F32, Number::Int(x)) => Value::F32(x as f32),
        (Type::F32, Number::Real(x)) => Value::F32(x as f32),
        (Type::F64, Number::Int(x)) => Value::F64(x as f64),
        (Type::F64, Number::Real(x)) => Value::F64(x),
        (Type::Bool | Type::Str, _) => return 0,
    };
    value.to_bits()
}
