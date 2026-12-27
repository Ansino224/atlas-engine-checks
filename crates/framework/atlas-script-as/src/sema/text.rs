//! Texts in a script (ASL-1): the literals, the operators on two of them, the methods of
//! `string` and the functions that write a number. Each is one operation of the IR
//! ([`TextOp`]), whose places and lengths are bytes.

use atlas_lang::ir::{Inst, Local};
use atlas_lang::{CmpOp, TextOp, Type, Value};

use super::body::Body;
use super::expr::{comparison, val, Ex, Val};
use super::whole::Item;
use crate::errors::{ARGUMENT_COUNT, UNDEFINED_NAME};
use crate::syntax::Node;
use crate::token::TokenKind as T;

/// The name of the type, which is an identifier and no keyword.
pub(super) const TYPE: &str = "string"; // fixed: the word of the language

/// A name, its operation, and how many of the arguments a script must write.
type Row = (&'static str, TextOp, usize);

/// The methods; `isEmpty` compares its length with 0.
const METHODS: [Row; 4] = [
    ("length", TextOp::Length, 0),
    ("isEmpty", TextOp::Length, 0),
    ("substr", TextOp::Sub, 1),
    ("findFirst", TextOp::Find, 1),
]; // fixed: the methods of L1

/// The functions.
const FUNCTIONS: [Row; 2] = [
    ("formatInt", TextOp::Int, 1),
    ("formatFloat", TextOp::Float, 1),
]; // fixed: the functions of L1

/// What an argument is that a script leaves out: a count is all that is left, any other is the
/// zero of its type.
fn left_out(op: TextOp, ty: Type) -> Value {
    if op == TextOp::Sub {
        Value::I32(-1)
    } else {
        Value::zero(ty)
    }
}

/// The text a string token stands for: a heredoc (`"""..."""`) as written, a quoted one with
/// `\\`, `\"`, `\'`, `\n`, `\r` and `\t` read as the character they stand for (another `\` stays
/// as written).
pub(super) fn read(token: &str, out: &mut String) {
    let heredoc = token.strip_prefix("\"\"\"");
    if let Some(inner) = heredoc.and_then(|t| t.strip_suffix("\"\"\"")) {
        out.push_str(inner);
        return;
    }
    let last = token.len().saturating_sub(1);
    let mut chars = token.get(1..last).unwrap_or_default().chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some(e @ ('\\' | '"' | '\'')) => out.push(e),
            other => {
                out.push('\\');
                out.extend(other);
            }
        }
    }
}

impl Body<'_, '_> {
    /// A string literal; several in a row are one text.
    pub(super) fn text_literal(&mut self, node: &Node) -> Ex {
        let mut text = String::new();
        for token in node.tokens().filter(|t| t.kind == T::String) {
            read(self.cx.text(token), &mut text);
        }
        let local = self.constant(Value::Str(text.into()));
        val(Type::Str, local)
    }

    fn text(&mut self, op: TextOp, args: Vec<Local>) -> Local {
        let dst = self.temp(op.ret());
        self.emit(Inst::Text { op, args, dst });
        dst
    }

    /// Compares `a`, of the type `ty`, with its zero.
    fn with_zero(&mut self, op: CmpOp, ty: Type, a: Local) -> Ex {
        let b = self.constant(Value::zero(ty));
        let dst = self.temp(Type::Bool);
        self.emit(Inst::Compare { op, ty, dst, a, b });
        val(Type::Bool, dst)
    }

    /// `a op b` for two texts; `None` when they have no such operator.
    pub(super) fn text_operator(&mut self, op: &str, a: Val, b: Val) -> Option<Ex> {
        let both = vec![a.local, b.local];
        if op == "+" {
            return Some(val(Type::Str, self.text(TextOp::Join, both)));
        }
        let cmp = comparison(op)?;
        let order = self.text(TextOp::Compare, both);
        Some(self.with_zero(cmp, Type::I32, order))
    }

    /// `s.length()`: a method of the value before the dot.
    pub(super) fn method(&mut self, callee: &Node, args: &[&Node], list: &Node) -> Ex {
        let (Some(of), Some(token)) = (callee.nodes().next(), callee.token(T::Ident)) else {
            return Ex::Error;
        };
        let name = self.cx.text(token);
        let Some(item) = self.item(of) else {
            return self.unused(args);
        };
        let row = METHODS.iter().find(|(n, ..)| *n == name);
        let (Some(row), Item::One(of @ Val { ty: Type::Str, .. })) = (row, item) else {
            let name = format!("{}.{name}", item.ty().name());
            self.cx
                .error(&UNDEFINED_NAME, &[("name", name)], token.start, token.end);
            return self.unused(args);
        };
        let Some(result) = self.text_call(*row, Some(of.local), args, list) else {
            return Ex::Error;
        };
        if name == "isEmpty" {
            return self.with_zero(CmpOp::Eq, Type::U32, result);
        }
        val(row.1.ret(), result)
    }

    /// A function of the language about texts; `None` when `name` is none.
    pub(super) fn text_function(&mut self, name: &str, args: &[&Node], list: &Node) -> Option<Ex> {
        if name == TYPE {
            let Some(arg) = self.only(name, args, list) else {
                return Some(Ex::Error);
            };
            let copy = self.value_as(arg, Type::Str);
            return Some(copy.map_or(Ex::Error, |local| val(Type::Str, local)));
        }
        let row = FUNCTIONS.iter().find(|(n, ..)| *n == name)?;
        let result = self.text_call(*row, None, args, list);
        Some(result.map_or(Ex::Error, |local| val(row.1.ret(), local)))
    }

    /// Checks the arguments of a call that is reported already.
    fn unused(&mut self, args: &[&Node]) -> Ex {
        for arg in args {
            let _ = self.expr(arg);
        }
        Ex::Error
    }

    /// The operation of `row` on `of`, for a method, and `args`; `None` after reporting.
    fn text_call(
        &mut self,
        (name, op, required): Row,
        of: Option<Local>,
        args: &[&Node],
        list: &Node,
    ) -> Option<Local> {
        let params = op.params().get(usize::from(of.is_some())..)?;
        if args.len() < required || args.len() > params.len() {
            let expected = if required == params.len() {
                required.to_string()
            } else {
                format!("{required} to {}", params.len())
            };
            self.count(name, expected, args, list);
            return None;
        }
        let mut locals: Vec<Option<Local>> = of.map(Some).into_iter().collect();
        for (at, ty) in params.iter().enumerate() {
            locals.push(match args.get(at) {
                Some(arg) => self.place_as(arg, *ty),
                None => Some(self.constant(left_out(op, *ty))),
            });
        }
        let locals = locals.into_iter().collect::<Option<Vec<_>>>()?;
        Some(self.text(op, locals))
    }

    /// [`value_as`](Self::value_as), where a place or a length may also be an `int`, as
    /// `findFirst` gives it: a negative one is past the end of every text, which the call
    /// refuses.
    fn place_as(&mut self, arg: &Node, ty: Type) -> Option<Local> {
        let v = self.value(arg)?;
        if (v.ty, ty) == (Type::I32, Type::U32) {
            return Some(self.convert(v, ty));
        }
        self.coerce(v, ty, arg)
    }

    /// Reports a wrong count of arguments, and checks them.
    fn count(&mut self, name: &str, expected: String, args: &[&Node], list: &Node) {
        let found = args.len().to_string();
        let words = [
            ("name", name.to_owned()),
            ("expected", expected),
            ("found", found),
        ];
        self.cx.error(&ARGUMENT_COUNT, &words, list.start, list.end);
        self.unused(args);
    }

    /// The one argument of `name`; `None` after reporting.
    fn only<'n>(&mut self, name: &str, args: &[&'n Node], list: &Node) -> Option<&'n Node> {
        if let [arg] = args {
            return Some(arg);
        }
        self.count(name, "1".to_owned(), args, list);
        None
    }
}
