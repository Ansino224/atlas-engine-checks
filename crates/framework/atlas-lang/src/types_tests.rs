use crate::ir::{Block, CheckedOp, Function, Inst, Local, LocalInfo, Terminator};
use crate::{BinOp, CmpOp, Type, UnOp, Value};

const TYPES: [Type; 8] = [
    Type::Bool,
    Type::I32,
    Type::I64,
    Type::U32,
    Type::U64,
    Type::F32,
    Type::F64,
    Type::Str,
];

#[test]
fn codes_round_trip_and_are_stable() {
    for (i, ty) in TYPES.into_iter().enumerate() {
        assert_eq!(usize::from(ty.code()), i);
        assert_eq!(Type::from_code(ty.code()), Some(ty));
    }
    assert_eq!(Type::from_code(8), None);
    for code in 0..13 {
        let op = BinOp::from_code(code).unwrap();
        assert_eq!(op.code(), code);
    }
    assert_eq!(BinOp::from_code(13), None);
    assert_eq!(BinOp::Sar.code(), 11);
    assert_eq!(BinOp::PowInt.code(), 12);
    for code in 0..6 {
        assert_eq!(CmpOp::from_code(code).unwrap().code(), code);
    }
    assert_eq!(CmpOp::Ge.code(), 5);
    assert_eq!(CmpOp::from_code(6), None);
    assert_eq!(UnOp::from_code(0), Some(UnOp::Neg));
    assert_eq!(UnOp::from_code(1), Some(UnOp::Not));
    assert_eq!(UnOp::Not.code(), 1);
    assert_eq!(UnOp::from_code(2), None);
}

#[test]
fn type_classes() {
    let integers: Vec<Type> = TYPES.into_iter().filter(|t| t.is_integer()).collect();
    assert_eq!(integers, [Type::I32, Type::I64, Type::U32, Type::U64]);
    let floats: Vec<Type> = TYPES.into_iter().filter(|t| t.is_float()).collect();
    assert_eq!(floats, [Type::F32, Type::F64]);
    let signed: Vec<Type> = TYPES.into_iter().filter(|t| t.is_signed()).collect();
    assert_eq!(signed, [Type::I32, Type::I64]);
    assert!(!Type::Bool.is_numeric() && !Type::Str.is_numeric());
    assert!(Type::F32.is_numeric() && Type::U64.is_numeric());
    let names: Vec<&str> = TYPES.into_iter().map(Type::name).collect();
    assert_eq!(
        names,
        ["bool", "i32", "i64", "u32", "u64", "f32", "f64", "str"]
    );
}

#[test]
fn slot_form_is_canonical() {
    assert_eq!(Value::I32(-1).to_bits(), 0xFFFF_FFFF);
    assert_eq!(Value::I64(-1).to_bits(), u64::MAX);
    assert_eq!(Value::Bool(true).to_bits(), 1);
    assert_eq!(Value::F32(1.0).to_bits(), 0x3F80_0000);
    assert_eq!(Value::from_bits(Type::I32, 0xFFFF_FFFF), Value::I32(-1));
    assert_eq!(Value::from_bits(Type::Bool, 2), Value::Bool(true));
    assert!(Value::is_canonical(Type::I32, 0xFFFF_FFFF));
    assert!(!Value::is_canonical(Type::I32, 0x1_0000_0000));
    assert!(!Value::is_canonical(Type::Bool, 2));
    assert!(Value::is_canonical(Type::U64, u64::MAX));
    assert_eq!(Value::zero(Type::F64), Value::F64(0.0));
    for ty in TYPES {
        assert_eq!(Value::zero(ty).ty(), ty);
    }
}

#[test]
fn operations_accept_the_documented_types() {
    for ty in TYPES {
        let numeric = !matches!(ty, Type::Bool | Type::Str);
        let integer = ty.is_integer();
        assert_eq!(BinOp::Add.accepts(ty), numeric, "{ty}");
        assert_eq!(BinOp::Rem.accepts(ty), numeric, "{ty}");
        let wide = ty == Type::F64;
        assert_eq!(BinOp::Pow.accepts(ty), integer || wide, "{ty}");
        assert_eq!(BinOp::PowInt.accepts(ty), wide, "{ty}");
        assert_eq!(BinOp::Shl.accepts(ty), integer, "{ty}");
        assert_eq!(BinOp::BitXor.accepts(ty), integer, "{ty}");
        assert_eq!(CmpOp::Eq.accepts(ty), ty != Type::Str, "{ty}");
        assert_eq!(CmpOp::Ne.accepts(ty), ty != Type::Str, "{ty}");
        assert_eq!(CmpOp::Lt.accepts(ty), numeric, "{ty}");
        assert_eq!(UnOp::Neg.accepts(ty), numeric, "{ty}");
        assert_eq!(UnOp::Not.accepts(ty), integer || ty == Type::Bool, "{ty}");
    }
}

#[test]
fn checked_operations_are_stable_and_take_signed_whole_numbers() {
    for (code, name) in (0..5).zip(["add", "sub", "mul", "floordiv", "floorrem"]) {
        let op = CheckedOp::from_code(code).unwrap();
        assert_eq!((op.code(), op.name()), (code, name));
    }
    assert_eq!(CheckedOp::from_code(5), None);
    let taken: Vec<Type> = TYPES
        .into_iter()
        .filter(|&t| CheckedOp::accepts(t))
        .collect();
    assert_eq!(taken, [Type::I32, Type::I64]);
}

#[test]
fn checked_operations_show_their_line_in_the_text() {
    let insts = vec![
        Inst::Checked {
            op: CheckedOp::FloorDiv,
            ty: Type::I64,
            dst: Local(1),
            a: Local(0),
            b: Local(0),
            line: 3,
        },
        Inst::CheckedNeg {
            ty: Type::I64,
            dst: Local(0),
            src: Local(1),
            line: 14,
        },
    ];
    let function = Function {
        name: "f".to_owned(),
        params: 1,
        ret: None,
        locals: vec![LocalInfo::temp(Type::I64), LocalInfo::temp(Type::I64)],
        blocks: vec![Block {
            insts,
            marks: vec![],
            term: Terminator::Return(None),
        }],
    };
    let shown = function.to_text();
    assert!(
        shown.contains("%1 = checked.floordiv.i64 %0, %0 line 3\n"),
        "{shown}"
    );
    assert!(
        shown.contains("%0 = checked.neg.i64 %1 line 14\n"),
        "{shown}"
    );
}
