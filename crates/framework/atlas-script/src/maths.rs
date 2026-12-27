//! The maths calls of a script that `atlas_math::det` does not have. Every operation here is exact
//! in IEEE 754, so a result is the same on every machine, and none is a function of the platform:
//! `f64::floor` may be a call of the C library.
//!
//! - `min`, `max` and `clamp` of numbers: a `NaN` gives `NaN`, so a wrong number is not hidden,
//!   and -0 is below 0 (`minimum` and `maximum` of IEEE 754-2019). `clamp(x, low, high)` is
//!   `min(max(x, low), high)`: with `low` above `high` the answer is `high`.
//! - A `NaN` has the same bits whatever made it ([`one_nan`]).

use std::cmp::Ordering;

use atlas_core::Result;
use atlas_lang::Value;
use atlas_math::det;
use atlas_vm::one_nan;

use crate::log::range;
use crate::run::wrong;

/// The first number from which every one is whole.
const WHOLE: f64 = 4_503_599_627_370_496.0; // fixed: 2^52, the precision of an `f64`

/// `value` as a script gets it.
pub(crate) fn settled(value: Value) -> Value {
    match value {
        Value::F64(x) => Value::F64(one_nan(x)),
        other => other,
    }
}

/// The greatest whole number not above `x`; an infinity, a `NaN` and a zero stay.
pub(crate) fn floor(x: f64) -> f64 {
    if x.abs() < WHOLE {
        let whole = x as i64 as f64;
        let below = if whole > x { whole - 1.0 } else { whole };
        // The zero keeps the sign of `x`.
        below.copysign(x)
    } else {
        x
    }
}

/// The lower of two numbers.
pub(crate) fn min(a: f64, b: f64) -> f64 {
    match a.partial_cmp(&b) {
        Some(Ordering::Less) => a,
        Some(Ordering::Equal) if a.is_sign_negative() => a,
        None if a.is_nan() => a,
        _ => b,
    }
}

/// The higher of two numbers.
pub(crate) fn max(a: f64, b: f64) -> f64 {
    -min(-a, -b)
}

/// `powi`: the exponent is an `i32`, and Lua gives an integer past it as it is.
pub(crate) fn powi(values: &[Value]) -> Result<Value> {
    match values {
        [Value::F64(base), Value::I32(power)] => Ok(settled(Value::F64(det::powi(*base, *power)))),
        [Value::F64(_), Value::I64(power)] => {
            let takes = "an integer of 32 bits";
            Err(range("powi", "a power", &power.to_string(), takes))
        }
        _ => Err(wrong("powi")),
    }
}
