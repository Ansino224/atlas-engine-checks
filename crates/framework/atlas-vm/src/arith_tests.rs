use std::hint::black_box;

use atlas_lang::{BinOp, CmpOp, Type, UnOp, Value};

use crate::arith::{binary, compare, convert, one_nan, unary, Trap};

#[expect(
    clippy::needless_pass_by_value,
    reason = "the operands are written in place"
)]
fn bin(op: BinOp, a: Value, b: Value) -> Result<Value, Trap> {
    binary(op, a.ty(), a.to_bits(), b.to_bits()).map(|bits| Value::from_bits(a.ty(), bits))
}

fn ok(op: BinOp, a: Value, b: Value) -> Value {
    bin(op, a, b).unwrap()
}

#[test]
fn integer_arithmetic_wraps_and_truncates() {
    use BinOp::{Add, Div, Mul, Rem, Sub};
    use Value::{I32, I64, U32, U64};
    assert_eq!(ok(Add, I32(i32::MAX), I32(1)), I32(i32::MIN));
    assert_eq!(ok(Add, I32(2), I32(3)), I32(5));
    assert_eq!(ok(Sub, I32(i32::MIN), I32(1)), I32(i32::MAX));
    assert_eq!(ok(Sub, I32(2), I32(7)), I32(-5));
    assert_eq!(ok(Mul, I32(65_536), I32(65_536)), I32(0));
    assert_eq!(ok(Mul, I32(-3), I32(7)), I32(-21));
    assert_eq!(ok(Div, I32(-7), I32(2)), I32(-3));
    assert_eq!(ok(Rem, I32(-7), I32(2)), I32(-1));
    assert_eq!(ok(Rem, I32(7), I32(-2)), I32(1));
    assert_eq!(ok(Rem, I32(i32::MIN), I32(-1)), I32(0));
    assert_eq!(ok(Add, I64(i64::MAX), I64(1)), I64(i64::MIN));
    assert_eq!(ok(Sub, I64(5), I64(9)), I64(-4));
    assert_eq!(
        ok(Mul, I64(3_037_000_499), I64(3_037_000_499)),
        I64(9_223_372_030_926_249_001)
    );
    assert_eq!(ok(Div, I64(-9), I64(4)), I64(-2));
    assert_eq!(ok(Rem, I64(-9), I64(4)), I64(-1));
    assert_eq!(ok(Sub, U32(0), U32(1)), U32(u32::MAX));
    assert_eq!(ok(Add, U32(u32::MAX), U32(2)), U32(1));
    assert_eq!(ok(Mul, U32(1 << 31), U32(2)), U32(0));
    assert_eq!(ok(Div, U32(u32::MAX), U32(2)), U32(u32::MAX / 2));
    assert_eq!(ok(Rem, U32(17), U32(5)), U32(2));
    assert_eq!(ok(Sub, U64(0), U64(1)), U64(u64::MAX));
    assert_eq!(ok(Add, U64(u64::MAX), U64(1)), U64(0));
    assert_eq!(ok(Mul, U64(1 << 63), U64(2)), U64(0));
    assert_eq!(ok(Div, U64(u64::MAX), U64(3)), U64(u64::MAX / 3));
    assert_eq!(ok(Rem, U64(u64::MAX), U64(10)), U64(5));
}

#[test]
fn integer_traps_are_exact() {
    use BinOp::{Div, Pow, Rem};
    use Value::{I32, I64, U32, U64};
    for (a, b) in [
        (I32(1), I32(0)),
        (I64(1), I64(0)),
        (U32(1), U32(0)),
        (U64(1), U64(0)),
    ] {
        assert_eq!(bin(Div, a.clone(), b.clone()), Err(Trap::DivideByZero));
        assert_eq!(bin(Rem, a, b), Err(Trap::DivideByZero));
    }
    assert_eq!(bin(Div, I32(i32::MIN), I32(-1)), Err(Trap::Overflow));
    assert_eq!(bin(Div, I64(i64::MIN), I64(-1)), Err(Trap::Overflow));
    assert_eq!(bin(Div, I32(i32::MIN), I32(1)), Ok(I32(i32::MIN)));
    assert_eq!(bin(Pow, I32(2), I32(-1)), Err(Trap::NegativeExponent));
    assert_eq!(bin(Pow, I64(2), I64(-1)), Err(Trap::NegativeExponent));
    assert_eq!(bin(Pow, I32(2), I32(0)), Ok(I32(1)));
    assert_eq!(bin(Pow, I64(2), I64(0)), Ok(I64(1)));
    let texts = [
        Trap::DivideByZero,
        Trap::Overflow,
        Trap::NegativeExponent,
        Trap::DoesNotFit,
    ]
    .map(Trap::text);
    assert_eq!(
        texts,
        [
            "integer division by zero",
            "the integer division overflows (the minimum divided by -1)",
            "an integer power with a negative exponent",
            "the result does not fit in the whole number",
        ]
    );
}

#[test]
fn integer_power_wraps() {
    use BinOp::Pow;
    use Value::{I32, I64, U32, U64};
    assert_eq!(ok(Pow, I32(2), I32(10)), I32(1024));
    assert_eq!(ok(Pow, I32(3), I32(40)), I32(3_i32.wrapping_pow(40)));
    assert_eq!(ok(Pow, I32(-3), I32(3)), I32(-27));
    assert_eq!(ok(Pow, I32(7), I32(1)), I32(7));
    assert_eq!(ok(Pow, I64(3), I64(41)), I64(3_i64.wrapping_pow(41)));
    assert_eq!(ok(Pow, I64(-2), I64(63)), I64(i64::MIN));
    assert_eq!(ok(Pow, U32(3), U32(21)), U32(3_u32.wrapping_pow(21)));
    assert_eq!(ok(Pow, U32(5), U32(0)), U32(1));
    assert_eq!(ok(Pow, U64(3), U64(45)), U64(3_u64.wrapping_pow(45)));
    // An exponent past 32 bits still ends: (-1) ** odd is -1 even then.
    assert_eq!(ok(Pow, U64(u64::MAX), U64(u64::MAX)), U64(u64::MAX));
    assert_eq!(ok(Pow, I64(-1), I64(i64::MAX)), I64(-1));
}

#[test]
fn bits_and_shifts_mask_the_count() {
    use BinOp::{BitAnd, BitOr, BitXor, Sar, Shl, Shr};
    use Value::{I32, I64, U32, U64};
    assert_eq!(ok(BitAnd, I32(0b1100), I32(0b1010)), I32(0b1000));
    assert_eq!(ok(BitOr, I32(0b1100), I32(0b1010)), I32(0b1110));
    assert_eq!(ok(BitXor, I32(0b1100), I32(0b1010)), I32(0b0110));
    assert_eq!(ok(BitXor, U64(u64::MAX), U64(1)), U64(u64::MAX - 1));
    assert_eq!(ok(Shl, I32(1), I32(33)), I32(2));
    assert_eq!(ok(Shl, I32(1), I32(31)), I32(i32::MIN));
    assert_eq!(ok(Shl, I32(3), I32(32)), I32(3));
    assert_eq!(ok(Shr, I32(-1), I32(28)), I32(15));
    assert_eq!(ok(Shr, I32(-1), I32(32)), I32(-1));
    assert_eq!(ok(Sar, I32(-16), I32(2)), I32(-4));
    assert_eq!(ok(Sar, I32(-16), I32(34)), I32(-4));
    assert_eq!(ok(Shl, I64(1), I64(65)), I64(2));
    assert_eq!(ok(Shl, I64(1), I64(63)), I64(i64::MIN));
    assert_eq!(ok(Shr, I64(-1), I64(60)), I64(15));
    assert_eq!(ok(Shr, I64(-1), I64(64)), I64(-1));
    assert_eq!(ok(Sar, I64(-64), I64(3)), I64(-8));
    assert_eq!(ok(Sar, I64(-64), I64(67)), I64(-8));
    assert_eq!(ok(Shl, U32(1), U32(35)), U32(8));
    assert_eq!(ok(Shr, U32(u32::MAX), U32(28)), U32(15));
    assert_eq!(ok(Shr, U32(u32::MAX), U32(33)), U32(u32::MAX >> 1));
    assert_eq!(ok(Sar, U32(0x8000_0000), U32(4)), U32(0xF800_0000));
    assert_eq!(ok(Sar, U32(0x8000_0000), U32(36)), U32(0xF800_0000));
    assert_eq!(ok(Shl, U64(1), U64(66)), U64(4));
    assert_eq!(ok(Shr, U64(u64::MAX), U64(60)), U64(15));
    assert_eq!(ok(Shr, U64(u64::MAX), U64(65)), U64(u64::MAX >> 1));
    assert_eq!(ok(Sar, U64(1 << 63), U64(4)), U64(0xF800_0000_0000_0000));
    assert_eq!(ok(Sar, U64(1 << 63), U64(68)), U64(0xF800_0000_0000_0000));
}

#[test]
fn floats_are_ieee_754() {
    use BinOp::{Add, Div, Mul, Rem, Sub};
    use Value::{F32, F64};
    assert_eq!(
        ok(Add, F64(0.1), F64(0.2)),
        F64(f64::from_bits(0x3FD3_3333_3333_3334))
    );
    assert_eq!(ok(Sub, F64(1.0), F64(0.25)), F64(0.75));
    assert_eq!(ok(Mul, F64(1.5), F64(-4.0)), F64(-6.0));
    assert_eq!(ok(Div, F64(1.0), F64(3.0)), F64(1.0 / 3.0));
    assert_eq!(ok(Div, F64(1.0), F64(0.0)), F64(f64::INFINITY));
    assert_eq!(ok(Rem, F64(7.5), F64(2.0)), F64(1.5));
    assert_eq!(ok(Rem, F64(-7.5), F64(2.0)), F64(-1.5));
    assert_eq!(ok(Add, F32(0.1), F32(0.2)), F32(0.1_f32 + 0.2_f32));
    assert_eq!(ok(Sub, F32(1.0), F32(0.5)), F32(0.5));
    assert_eq!(ok(Mul, F32(3.0), F32(0.5)), F32(1.5));
    assert_eq!(ok(Div, F32(1.0), F32(4.0)), F32(0.25));
    assert_eq!(ok(Rem, F32(5.5), F32(2.0)), F32(1.5));
}

#[test]
fn unary_operations() {
    let un = |op, v: Value| Value::from_bits(v.ty(), unary(op, v.ty(), v.to_bits()));
    assert_eq!(un(UnOp::Neg, Value::I32(i32::MIN)), Value::I32(i32::MIN));
    assert_eq!(un(UnOp::Neg, Value::I32(5)), Value::I32(-5));
    assert_eq!(un(UnOp::Neg, Value::I64(-5)), Value::I64(5));
    assert_eq!(un(UnOp::Neg, Value::U32(1)), Value::U32(u32::MAX));
    assert_eq!(un(UnOp::Neg, Value::U64(1)), Value::U64(u64::MAX));
    assert_eq!(un(UnOp::Neg, Value::F32(1.5)), Value::F32(-1.5));
    assert_eq!(
        un(UnOp::Neg, Value::F64(0.0)).to_bits(),
        Value::F64(-0.0).to_bits()
    );
    assert_eq!(un(UnOp::Not, Value::Bool(true)), Value::Bool(false));
    assert_eq!(un(UnOp::Not, Value::Bool(false)), Value::Bool(true));
    assert_eq!(un(UnOp::Not, Value::I32(0)), Value::I32(-1));
    assert_eq!(un(UnOp::Not, Value::I64(5)), Value::I64(-6));
    assert_eq!(un(UnOp::Not, Value::U32(0)), Value::U32(u32::MAX));
    assert_eq!(un(UnOp::Not, Value::U64(1)), Value::U64(u64::MAX - 1));
    // Slots are written in their canonical form.
    assert_eq!(unary(UnOp::Not, Type::I32, 0), 0xFFFF_FFFF);
}

#[test]
fn comparisons_respect_signedness_and_nan() {
    let ops = [
        CmpOp::Eq,
        CmpOp::Ne,
        CmpOp::Lt,
        CmpOp::Le,
        CmpOp::Gt,
        CmpOp::Ge,
    ];
    // [eq, ne, lt, le, gt, ge]
    let table = |a: Value, b: Value| ops.map(|op| compare(op, a.ty(), a.to_bits(), b.to_bits()));
    let less = [false, true, true, true, false, false];
    let greater = [false, true, false, false, true, true];
    let equal = [true, false, false, true, false, true];
    assert_eq!(table(Value::I32(-1), Value::I32(1)), less);
    assert_eq!(table(Value::I32(4), Value::I32(4)), equal);
    assert_eq!(table(Value::I64(9), Value::I64(-9)), greater);
    assert_eq!(table(Value::U32(u32::MAX), Value::U32(1)), greater);
    assert_eq!(table(Value::U64(1), Value::U64(u64::MAX)), less);
    assert_eq!(table(Value::F32(1.0), Value::F32(2.0)), less);
    assert_eq!(
        table(Value::F64(f64::NAN), Value::F64(f64::NAN)),
        [false, true, false, false, false, false]
    );
    assert_eq!(table(Value::F64(-0.0), Value::F64(0.0)), equal);
    assert_eq!(table(Value::Bool(true), Value::Bool(false)), greater);
}

#[test]
fn conversions_wrap_saturate_and_round() {
    let conv = |v: Value, to: Type| Value::from_bits(to, convert(v.ty(), to, v.to_bits()));
    assert_eq!(conv(Value::I32(-1), Type::I64), Value::I64(-1));
    assert_eq!(conv(Value::I32(-1), Type::U32), Value::U32(u32::MAX));
    assert_eq!(conv(Value::I32(-1), Type::U64), Value::U64(u64::MAX));
    assert_eq!(conv(Value::I64(0x1_0000_0005), Type::I32), Value::I32(5));
    assert_eq!(
        conv(Value::U32(u32::MAX), Type::I64),
        Value::I64(4_294_967_295)
    );
    assert_eq!(conv(Value::U32(u32::MAX), Type::I32), Value::I32(-1));
    assert_eq!(conv(Value::U64(u64::MAX), Type::I64), Value::I64(-1));
    assert_eq!(conv(Value::F64(1e20), Type::I32), Value::I32(i32::MAX));
    assert_eq!(conv(Value::F64(-1e20), Type::I32), Value::I32(i32::MIN));
    assert_eq!(conv(Value::F64(-1.9), Type::I32), Value::I32(-1));
    assert_eq!(conv(Value::F64(f64::NAN), Type::I64), Value::I64(0));
    assert_eq!(conv(Value::F64(-1.0), Type::U32), Value::U32(0));
    assert_eq!(conv(Value::F64(1e30), Type::U64), Value::U64(u64::MAX));
    assert_eq!(conv(Value::F32(3.9), Type::U32), Value::U32(3));
    assert_eq!(conv(Value::F32(-2.5), Type::I64), Value::I64(-2));
    assert_eq!(
        conv(Value::I32(16_777_217), Type::F32),
        Value::F32(16_777_216.0)
    );
    assert_eq!(
        conv(Value::I64(9_007_199_254_740_993), Type::F64),
        Value::F64(9_007_199_254_740_992.0)
    );
    assert_eq!(
        conv(Value::U64(u64::MAX), Type::F64),
        Value::F64(18_446_744_073_709_551_615.0)
    );
    assert_eq!(conv(Value::F64(0.1), Type::F32), Value::F32(0.1));
    assert_eq!(
        conv(Value::F32(0.1), Type::F64),
        Value::F64(f64::from(0.1_f32))
    );
    assert_eq!(conv(Value::F64(2.5), Type::F64), Value::F64(2.5));
    assert_eq!(conv(Value::Bool(true), Type::Bool), Value::Bool(true));
    assert_eq!(conv(Value::Bool(false), Type::Bool), Value::Bool(false));
}

/// Bases and exponents where a power changes what it does.
const POWERS: [f64; 13] = [
    0.0,
    -0.0,
    1.0,
    -1.0,
    1.1,
    -2.5,
    17.0,
    -3.0,
    1.0e200,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NAN,
    f64::from_bits(0xfff8_0000_0000_0001),
];

#[test]
fn float_powers_are_the_det_ones_with_one_nan() {
    use atlas_math::det;
    let power = |op, x: f64, y: f64| binary(op, Type::F64, x.to_bits(), y.to_bits()).unwrap();
    let bits = |x: f64| {
        if x.is_nan() {
            0x7ff8_0000_0000_0000
        } else {
            x.to_bits()
        }
    };
    for x in POWERS {
        for y in POWERS {
            assert_eq!(power(BinOp::Pow, x, y), bits(det::powf(x, y)), "{x}^{y}");
            // The exponent of the other one is a whole number: a fraction is cut, as a
            // conversion cuts it, and what is past the ends stays at them.
            let n = y as i32;
            assert_eq!(power(BinOp::PowInt, x, y), bits(det::powi(x, n)), "{x}^{n}");
        }
    }
    assert_ne!(
        power(BinOp::Pow, 1.1, 17.0),
        power(BinOp::PowInt, 1.1, 17.0),
        "the two are different functions"
    );
}

/// The processor gives each of these `NaN`s its own sign and payload: `x86_64` a set sign bit,
/// aarch64 a clear one. The optimiser sees the operation and [`one_nan`] together only in an
/// optimised build, where it dropped a choice between two floats after a square root
/// (llvm/llvm-project#235648), so this test proves the most with `--release`. The answers leave
/// as floats: a caller that takes the bits at once hides the fault.
#[test]
fn one_nan_has_one_pattern_in_a_release_build() {
    type Row = (&'static str, fn(f64) -> f64, f64);
    let rows: [Row; 10] = [
        ("sqrt(-0.9)", |x| one_nan(x.sqrt()), -0.9),
        ("sqrt(-inf)", |x| one_nan(x.sqrt()), f64::NEG_INFINITY),
        // A NaN goes through a square root with its payload, so aarch64 needs the choice too.
        (
            "sqrt(a NaN)",
            |x| one_nan(x.sqrt()),
            f64::from_bits(u64::MAX),
        ),
        ("0 / 0", |x| one_nan(x / x), 0.0),
        ("inf - inf", |x| one_nan(x - x), f64::INFINITY),
        ("0 * inf", |x| one_nan(x * f64::INFINITY), 0.0),
        ("inf % 3", |x| one_nan(x % 3.0), f64::INFINITY),
        ("a NaN", one_nan, f64::NAN),
        ("the lowest", one_nan, f64::from_bits(0x7ff0_0000_0000_0001)),
        ("a negative", one_nan, f64::from_bits(u64::MAX)),
    ];
    for (name, of, x) in rows {
        let found = black_box(of)(black_box(x)).to_bits();
        assert_eq!(found, 0x7ff8_0000_0000_0000, "{name}: {found:#x}");
    }
    // Every other number stays as it is, an infinity and the zeros too.
    for x in [0.0, -0.0, 5.0e-324, -2.5, f64::INFINITY, -f64::INFINITY] {
        assert_eq!(one_nan(black_box(x)).to_bits(), x.to_bits(), "{x}");
    }
    assert_eq!(
        one_nan(black_box(6.25_f64).sqrt()).to_bits(),
        2.5_f64.to_bits()
    );
}
