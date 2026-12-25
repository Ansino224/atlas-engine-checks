use crate::ir::{Block, Function, Inst, Local, LocalInfo, Module, Terminator};
use crate::{Text, TextOp, Type, Value};

#[test]
fn a_text_is_its_characters() {
    let text = Text::from("caf\u{e9}");
    assert_eq!(text.as_str(), "caf\u{e9}");
    assert_eq!(text.len(), 5);
    assert_eq!(text, text.clone());
    assert_eq!(text, Text::from("caf\u{e9}".to_owned()));
    assert_ne!(text, Text::from("cafe"));
    assert_eq!(Text::from(""), Text::EMPTY);
    assert_eq!(Text::default().as_str(), "");
    assert_eq!(format!("{text} {text:?}"), "caf\u{e9} \"caf\u{e9}\"");
}

#[test]
fn a_value_stays_two_words() {
    assert_eq!(std::mem::size_of::<Value>(), 16);
    assert_eq!(std::mem::size_of::<Option<Value>>(), 16);
}

#[test]
fn a_text_has_no_slot_form_but_the_empty_one() {
    assert_eq!(Value::zero(Type::Str), Value::Str(Text::EMPTY));
    assert_eq!(Value::Str(Text::from("a")).to_bits(), 0);
    assert!(Value::is_canonical(Type::Str, 0));
    for bits in [1, 1 << 63, u64::MAX] {
        assert!(!Value::is_canonical(Type::Str, bits));
    }
}

#[test]
fn text_operations_have_stable_codes_and_signatures() {
    let all: Vec<TextOp> = (0..=u8::MAX).map_while(TextOp::from_code).collect();
    assert!(all
        .iter()
        .enumerate()
        .all(|(i, op)| usize::from(op.code()) == i));
    let shown: Vec<String> = all
        .iter()
        .map(|op| {
            let params: Vec<&str> = op.params().iter().map(|t| t.name()).collect();
            format!("{}({}) {}", op.name(), params.join(" "), op.ret())
        })
        .collect();
    assert_eq!(
        shown,
        [
            "join(str str) str",
            "compare(str str) i32",
            "length(str) u32",
            "substr(str u32 i32) str",
            "find(str str u32) i32",
            "int_text(i64 str u32) str",
            "float_text(f64 str u32 u32) str",
        ]
    );
}

#[test]
fn texts_show_in_the_text_of_a_module() {
    let function = Function {
        name: "f".to_owned(),
        params: 0,
        ret: Some(Type::Str),
        locals: vec![LocalInfo::temp(Type::Str)],
        blocks: vec![Block {
            insts: vec![
                Inst::Const {
                    dst: Local(0),
                    value: Value::Str(Text::from("a\"\n\u{e9}")),
                },
                Inst::Text {
                    op: TextOp::Join,
                    args: vec![Local(0), Local(0)],
                    dst: Local(0),
                },
            ],
            marks: vec![],
            term: Terminator::Return(Some(Local(0))),
        }],
    };
    let module = Module {
        globals: vec![],
        imports: vec![],
        functions: vec![function],
        init: None,
    };
    let shown = module.to_text();
    assert!(shown.contains(r#"%0 = const str "a\"\n\u{e9}""#), "{shown}");
    assert!(shown.contains("%0 = text.join(%0, %0)"), "{shown}");
}
