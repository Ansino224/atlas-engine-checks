//! Expressions: the type of every value, and the conversions the program does not write
//! (grammar page, section 7.2). `int` turns into `float` by itself and nothing else does.

use atlas_lang::ir::CheckedOp;
use atlas_lang::{BinOp, CmpOp, Type, Value};

use super::Checker;
use crate::errors::{
    GIVES_NOTHING, HAS_FRACTION, NOT_A_CONDITION, NO_OPERATION, OTHER_TYPE, TOO_DEEP, TOO_LARGE,
};
use crate::syntax::{Node, NodeKind as N};
use crate::token::{Token, TokenKind as T};
use crate::tree::{Expr, Kind, Ty};

/// The deepest value: a sum of so many parts, or a chain of so many calls.
const DEEPEST: usize = 256; // fixed: what walks a value needs less stack than the parser may use

/// The value of a whole number as it is written.
fn whole(text: &str) -> Option<i128> {
    let digits = text.replace('_', "");
    match digits.get(..2) {
        Some("0x" | "0X") => i128::from_str_radix(&digits[2..], 16).ok(),
        Some("0b" | "0B") => i128::from_str_radix(&digits[2..], 2).ok(),
        _ => digits.parse().ok(),
    }
}

/// The text between the quotes, or between a brace and the next.
fn letters(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            '\\' => match rest.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('u') => {
                    let digits: String = rest.by_ref().take_while(|c| *c != '}').skip(1).collect();
                    let letter = u32::from_str_radix(&digits, 16).ok();
                    out.extend(letter.and_then(char::from_u32));
                }
                other => out.extend(other),
            },
            '{' | '}' => {
                rest.next_if_eq(&c);
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

impl<'a> Checker<'a> {
    fn constant_value(&self, value: Value, node: &Node) -> Expr {
        let ty = Ty::of(value.ty());
        Expr::new(Kind::Const(value), ty, self.line_of(node))
    }

    /// The value of an expression; a whole number of the text is an `int`.
    pub(super) fn value(&mut self, node: &'a Node) -> Option<Expr> {
        let value = self.value_or_whole(node)?;
        self.settle(value, node)
    }

    /// The value of an expression as `wanted`, for `name`.
    pub(super) fn value_as(&mut self, node: &'a Node, wanted: Ty, name: &str) -> Option<Expr> {
        let value = self.value_or_whole(node)?;
        self.as_type(value, wanted, node, name)
    }

    /// The value of an expression, a whole number of the text still without a type.
    pub(super) fn value_or_whole(&mut self, node: &'a Node) -> Option<Expr> {
        let value = self.expr(node)?;
        if value.ty == Ty::Nothing {
            self.say(&GIVES_NOTHING, &[("call", self.quoted(node))], node);
            return None;
        }
        Some(value)
    }

    /// Gives a whole number of the text the type `int`.
    fn settle(&mut self, value: Expr, node: &Node) -> Option<Expr> {
        let Kind::Whole(n) = value.kind else {
            return Some(value);
        };
        let Ok(n) = i64::try_from(n) else {
            return self.too_large(n, Ty::Int, node);
        };
        Some(Expr::new(Kind::Const(Value::I64(n)), Ty::Int, value.line))
    }

    fn too_large(&mut self, n: i128, ty: Ty, node: &Node) -> Option<Expr> {
        let args = [("number", format!("`{n}`")), ("type", ty.a().to_owned())];
        self.say(&TOO_LARGE, &args, node);
        None
    }

    /// `value` as `wanted`: by itself when nothing is lost, else a message that says what to
    /// write. `name` is what the value goes to.
    pub(super) fn as_type(
        &mut self,
        value: Expr,
        wanted: Ty,
        node: &Node,
        name: &str,
    ) -> Option<Expr> {
        // The place has a message already.
        if wanted == Ty::Nothing {
            return None;
        }
        let line = value.line;
        if let (Kind::Whole(n), Ty::Float | Ty::U64) = (&value.kind, wanted) {
            let n = *n;
            let exact = match wanted {
                Ty::U64 => u64::try_from(n).ok().map(Value::U64),
                _ => Some(n as f64).filter(|x| *x as i128 == n).map(Value::F64),
            };
            return match exact {
                Some(value) => Some(Expr::new(Kind::Const(value), wanted, line)),
                None => self.too_large(n, wanted, node),
            };
        }
        let value = self.settle(value, node)?;
        if value.ty == wanted {
            return Some(value);
        }
        if (value.ty, wanted) == (Ty::Int, Ty::Float) {
            return Some(value.into(Ty::Float, |x| Kind::Convert(Type::F64, x)));
        }
        let text = self.text_of(node);
        if (&value.ty, wanted) == (&Ty::Float, Ty::Int) {
            if let (Kind::Const(_), N::Literal | N::Negate) = (&value.kind, node.kind) {
                let args = [
                    ("name", name.to_owned()),
                    ("type", wanted.a().to_owned()),
                    ("number", format!("`{text}`")),
                    ("instead", format!("`round({text})`")),
                ];
                self.say(&HAS_FRACTION, &args, node);
                return None;
            }
        }
        let instead = match (value.ty, wanted) {
            (Ty::Float, Ty::Int) => {
                format!(". Write `round({text})`, `floor({text})` or `ceil({text})`")
            }
            (Ty::Time, Ty::Float) => format!(". Write `{text}.seconds`"),
            (Ty::Text, Ty::Float) => format!(". Write `float({text})`"),
            (Ty::U64, Ty::Int) => format!(". Write `int({text})`"),
            (Ty::Int, Ty::U64) => format!(". Write `u64({text})`"),
            (_, Ty::Text) => format!(". Write `\"{{{text}}}\"`"),
            _ => String::new(),
        };
        let args = [
            ("what", self.quoted(node)),
            ("found", value.ty.a().to_owned()),
            ("wanted", wanted.a().to_owned()),
            ("instead", instead),
        ];
        self.say(&OTHER_TYPE, &args, node);
        None
    }

    /// The value of a condition.
    pub(super) fn condition(&mut self, node: &'a Node) -> Option<Expr> {
        let inner = match node.kind {
            N::Paren => node.nodes().next(),
            _ => None,
        };
        if let Some(inner) = inner {
            return self.condition(inner);
        }
        let value = self.value(node)?;
        let nothing = match value.ty {
            Ty::Bool => return Some(value),
            Ty::Int => " > 0",
            Ty::Float => " > 0.0",
            Ty::U64 => " != 0",
            Ty::Text => " != \"\"",
            Ty::Time | Ty::Nothing => ".seconds > 0.0",
        };
        let text = self.text_of(node);
        let instead = if node.kind == N::Choice {
            format!("`({text}){nothing}`")
        } else {
            format!("`{text}{nothing}`")
        };
        let args = [
            ("what", self.quoted(node)),
            ("type", value.ty.a().to_owned()),
            ("instead", instead),
        ];
        self.say(&NOT_A_CONDITION, &args, node);
        None
    }

    /// What an expression is; a call without an answer is of the type `Nothing`.
    pub(super) fn expr(&mut self, node: &'a Node) -> Option<Expr> {
        let line = self.line_of(node);
        match node.kind {
            N::Paren => self.expr(node.nodes().next()?),
            N::Literal => self.literal(node),
            N::Template => self.template(node),
            N::Name => self.named(node),
            N::Postfix => self.postfix(node),
            N::Negate => self.negated(node),
            N::Not => {
                let value = self.condition(node.nodes().next()?)?;
                Some(value.into(Ty::Bool, Kind::Not))
            }
            N::And | N::Or => {
                let parts: Vec<_> = node.nodes().map(|part| self.condition(part)).collect();
                let parts: Vec<Expr> = parts.into_iter().collect::<Option<_>>()?;
                let kind = if node.kind == N::And {
                    Kind::And(parts)
                } else {
                    Kind::Or(parts)
                };
                Some(Expr::new(kind, Ty::Bool, line))
            }
            N::Choice => self.choice(node),
            N::Compare => self.compared(node),
            N::Sum | N::Product => self.chain(node),
            _ => None,
        }
    }

    fn literal(&mut self, node: &Node) -> Option<Expr> {
        let token = node.tokens().next()?;
        let text = self.word(token);
        let value = match token.kind {
            T::True => Value::Bool(true),
            T::False => Value::Bool(false),
            T::Int => {
                let Some(n) = whole(text) else {
                    let args = [
                        ("number", format!("`{text}`")),
                        ("type", Ty::Int.a().to_owned()),
                    ];
                    self.say(&TOO_LARGE, &args, node);
                    return None;
                };
                return Some(Expr::new(Kind::Whole(n), Ty::Int, self.line_of(node)));
            }
            T::Float => Value::F64(text.replace('_', "").parse().ok()?),
            T::Text => {
                let inside = text.strip_prefix('"').and_then(|t| t.strip_suffix('"'));
                Value::Str(letters(inside?).into())
            }
            T::None => {
                self.not_built("`none`", "ATS-6", node);
                return None;
            }
            _ => return None,
        };
        Some(self.constant_value(value, node))
    }

    fn template(&mut self, node: &'a Node) -> Option<Expr> {
        use crate::syntax::Element;
        let mut parts = Vec::new();
        for child in &node.children {
            match child {
                Element::Token(token) if token.kind != T::Format => {
                    let text = self.word(token);
                    let from = usize::from(!text.is_empty());
                    let to = text.len().saturating_sub(1).max(from);
                    let text = letters(text.get(from..to).unwrap_or(""));
                    if !text.is_empty() {
                        parts.push(self.constant_value(Value::Str(text.into()), node));
                    }
                }
                Element::Token(_) => {}
                Element::Node(value) => {
                    let of = self.value(value);
                    parts.push(self.as_text(of?, value)?);
                }
            }
        }
        // One part alone is still a text; none is the empty one.
        Some(Expr::new(Kind::Join(parts), Ty::Text, self.line_of(node)))
    }

    /// The text that shows `value`.
    fn as_text(&mut self, value: Expr, node: &Node) -> Option<Expr> {
        let line = value.line;
        let text = |text: &str| Expr::new(Kind::Const(Value::Str(text.into())), Ty::Text, line);
        let call = |import: &str, value| {
            let kind = Kind::Engine {
                import: import.to_owned(),
                args: vec![value],
                ret: Some(Type::Str),
            };
            Some(Expr::new(kind, Ty::Text, line))
        };
        match value.ty {
            Ty::Text => Some(value),
            Ty::Int => call("text_of_int", value),
            Ty::Float => call("text_of_float", value),
            Ty::Bool => {
                let parts = Box::new([value, text("true"), text("false")]);
                Some(Expr::new(Kind::Choice(parts), Ty::Text, line))
            }
            Ty::U64 => {
                self.not_built("a `u64` in a text", "ATS-4", node);
                None
            }
            Ty::Time | Ty::Nothing => {
                self.not_built("a time in a text", "ATS-4", node);
                None
            }
        }
    }

    fn negated(&mut self, node: &'a Node) -> Option<Expr> {
        let inner = node.nodes().next()?;
        let value = self.value_or_whole(inner)?;
        if let Kind::Whole(n) = value.kind {
            return Some(Expr::new(Kind::Whole(-n), Ty::Int, value.line));
        }
        match value.ty {
            Ty::Int => Some(value.into(Ty::Int, Kind::CheckedNegate)),
            Ty::Float => Some(match value.kind {
                Kind::Const(Value::F64(x)) => {
                    Expr::new(Kind::Const(Value::F64(-x)), Ty::Float, value.line)
                }
                _ => value.into(Ty::Float, Kind::Negate),
            }),
            Ty::Time => {
                self.not_built("a time below zero", "ATS-4", node);
                None
            }
            ty => self.no_operation("-", ty.a().to_owned(), "Only a number has a sign", node),
        }
    }

    fn no_operation(
        &mut self,
        sign: &str,
        types: String,
        instead: &str,
        at: &Node,
    ) -> Option<Expr> {
        let args = [
            ("sign", format!("`{sign}`")),
            ("types", types),
            ("instead", instead.to_owned()),
        ];
        self.say(&NO_OPERATION, &args, at);
        None
    }

    /// `if c then a else b`.
    fn choice(&mut self, node: &'a Node) -> Option<Expr> {
        let parts: Vec<&Node> = node.nodes().collect();
        let [condition, yes, no] = parts[..] else {
            return None;
        };
        let condition = self.condition(condition);
        let (a, b) = (self.value_or_whole(yes), self.value_or_whole(no));
        let (a, b) = (a?, b?);
        let ty = match (&a.kind, &b.kind) {
            (Kind::Whole(_), Kind::Whole(_)) => Ty::Int,
            (Kind::Whole(_), _) if matches!(b.ty, Ty::Float | Ty::U64) => b.ty,
            (_, Kind::Whole(_)) if matches!(a.ty, Ty::Float | Ty::U64) => a.ty,
            _ if (a.ty, b.ty) == (Ty::Int, Ty::Float) => Ty::Float,
            _ => a.ty,
        };
        let a = self.as_type(a, ty, yes, "The value")?;
        let b = self.as_type(b, ty, no, "The value")?;
        let line = self.line_of(node);
        Some(Expr::new(
            Kind::Choice(Box::new([condition?, a, b])),
            ty,
            line,
        ))
    }

    /// Two numbers in one type: the whole number of the text takes the type of the other, and an
    /// `int` beside a `float` becomes one.
    fn together(
        &mut self,
        (a, left): (Expr, &'a Node),
        (b, right): (Expr, &'a Node),
    ) -> Option<Result<(Expr, Expr), (Ty, Ty)>> {
        let whole = |e: &Expr| matches!(e.kind, Kind::Whole(_));
        let ty = match (a.ty, b.ty) {
            (Ty::Float, Ty::Int) | (Ty::Int, Ty::Float) => Ty::Float,
            (Ty::U64, Ty::Int) if whole(&b) => Ty::U64,
            (Ty::Int, Ty::U64) if whole(&a) => Ty::U64,
            (x, y) if x == y => x,
            (x, y) => return Some(Err((x, y))),
        };
        let a = self.as_type(a, ty, left, "The value");
        let b = self.as_type(b, ty, right, "The value");
        Some(Ok((a?, b?)))
    }

    fn compared(&mut self, node: &'a Node) -> Option<Expr> {
        let parts: Vec<&Node> = node.nodes().collect();
        let sign = node.tokens().next()?;
        let [left, right] = parts[..] else {
            return None;
        };
        let op = match sign.kind {
            T::Equal => CmpOp::Eq,
            T::NotEqual => CmpOp::Ne,
            T::Less => CmpOp::Lt,
            T::LessEqual => CmpOp::Le,
            T::Greater => CmpOp::Gt,
            T::GreaterEqual => CmpOp::Ge,
            _ => {
                self.not_built("`in` as a question", "ATS-7", node);
                return None;
            }
        };
        let (a, b) = (self.value_or_whole(left), self.value_or_whole(right));
        let (a, b) = (a?, b?);
        let line = self.line_of(node);
        let equal = matches!(op, CmpOp::Eq | CmpOp::Ne);
        let sign = self.word(sign);
        // A whole number of the text is as exact as the other side; a value is not.
        let whole = |e: &Expr| matches!(e.kind, Kind::Whole(_));
        let mixed = matches!((a.ty, b.ty), (Ty::Int, Ty::Float) | (Ty::Float, Ty::Int));
        if equal && mixed && !whole(&a) && !whole(&b) {
            let number = if a.ty == Ty::Int { left } else { right };
            let text = self.text_of(number);
            let types = format!("{} and {}", a.ty.a(), b.ty.a());
            let instead = format!("Write `float({text})`");
            return self.no_operation(sign, types, &instead, node);
        }
        if a.ty == Ty::Time || b.ty == Ty::Time {
            self.not_built("comparing times", "ATS-4", node);
            return None;
        }
        let (a, b) = match self.together((a, left), (b, right))? {
            Ok(both) => both,
            Err((x, y)) => {
                let types = format!("{} and {}", x.a(), y.a());
                return self.no_operation(sign, types, "Compare two values of one type", node);
            }
        };
        if !equal && matches!(a.ty, Ty::Bool | Ty::Text) {
            let types = format!("{} and {}", a.ty.a(), b.ty.a());
            return self.no_operation(sign, types, "Only numbers have an order", node);
        }
        let kind = Kind::Compare(op, Box::new(a), Box::new(b));
        Some(Expr::new(kind, Ty::Bool, line))
    }

    /// `a + b - c`, `a * b / c`: from the left.
    fn chain(&mut self, node: &'a Node) -> Option<Expr> {
        let mut parts = node.nodes();
        let first = parts.next()?;
        let mut so_far = self.value_or_whole(first);
        // The part of the text that is done, for a message about it.
        let mut left = first;
        for (sign, part) in node.tokens().zip(parts) {
            let value = self.value_or_whole(part);
            so_far = match (so_far, value) {
                (Some(a), Some(b)) => self.operation(sign, (a, left), (b, part), node),
                _ => None,
            };
            so_far = so_far.and_then(|e| self.not_too_deep(e, part));
            left = node;
        }
        so_far
    }

    /// `value`, or a message at `node` when it is deeper than what walks it can go.
    pub(super) fn not_too_deep(&mut self, value: Expr, node: &Node) -> Option<Expr> {
        if value.depth > DEEPEST {
            self.say(&TOO_DEEP, &[("limit", DEEPEST.to_string())], node);
            return None;
        }
        Some(value)
    }

    /// `a sign b`, also of `a += b`.
    pub(super) fn operation(
        &mut self,
        sign: &Token,
        (a, left): (Expr, &'a Node),
        (b, right): (Expr, &'a Node),
        node: &'a Node,
    ) -> Option<Expr> {
        let line = a.line;
        let op = match sign.kind {
            T::Plus | T::PlusAssign => BinOp::Add,
            T::Minus | T::MinusAssign => BinOp::Sub,
            T::Star | T::StarAssign => BinOp::Mul,
            T::Slash | T::SlashAssign => BinOp::Div,
            T::Floor | T::FloorAssign => {
                return self.whole_division(CheckedOp::FloorDiv, sign, (a, left), (b, right), node)
            }
            T::Percent | T::PercentAssign => {
                return self.whole_division(CheckedOp::FloorRem, sign, (a, left), (b, right), node)
            }
            _ => return None,
        };
        let types = format!("{} and {}", a.ty.a(), b.ty.a());
        let word = self.word(sign);
        if a.ty == Ty::Time || b.ty == Ty::Time {
            // In `*` and `/` a time is its seconds.
            if matches!(op, BinOp::Add | BinOp::Sub) {
                self.not_built("adding times", "ATS-4", node);
                return None;
            }
            let seconds = |mut e: Expr| {
                if e.ty == Ty::Time {
                    e.ty = Ty::Float;
                }
                e
            };
            let (a, b) = (seconds(a), seconds(b));
            return self.floats(op, (a, left), (b, right), line);
        }
        if op == BinOp::Div && (a.ty, b.ty) == (Ty::Int, Ty::Int) {
            return self.floats(op, (a, left), (b, right), line);
        }
        let Ok((a, b)) = self.together((a, left), (b, right))? else {
            let instead = "Both sides are numbers of one type";
            return self.no_operation(word, types, instead, node);
        };
        match a.ty {
            Ty::Int => {
                let op = match op {
                    BinOp::Add => CheckedOp::Add,
                    BinOp::Sub => CheckedOp::Sub,
                    _ => CheckedOp::Mul,
                };
                let kind = Kind::Checked(op, Box::new(a), Box::new(b));
                Some(Expr::new(kind, Ty::Int, line))
            }
            Ty::Float => {
                let kind = Kind::Binary(op, Box::new(a), Box::new(b));
                Some(Expr::new(kind, Ty::Float, line))
            }
            Ty::U64 => {
                let name = match op {
                    BinOp::Add => "Write `a.wrapping_add(b)`",
                    BinOp::Sub => "Write `a.wrapping_sub(b)`",
                    BinOp::Mul => "Write `a.wrapping_mul(b)`",
                    _ => "Write `//` for the whole part",
                };
                self.no_operation(word, types, name, node)
            }
            Ty::Text => self.no_operation(word, types, "Write `\"{a}{b}\"`", node),
            _ => self.no_operation(word, types, "Both sides are numbers", node),
        }
    }

    fn floats(
        &mut self,
        op: BinOp,
        (a, left): (Expr, &'a Node),
        (b, right): (Expr, &'a Node),
        line: u32,
    ) -> Option<Expr> {
        let a = self.as_type(a, Ty::Float, left, "The value");
        let b = self.as_type(b, Ty::Float, right, "The value");
        let kind = Kind::Binary(op, Box::new(a?), Box::new(b?));
        Some(Expr::new(kind, Ty::Float, line))
    }

    /// `//` and `%`, of whole numbers alone.
    fn whole_division(
        &mut self,
        op: CheckedOp,
        sign: &Token,
        (a, left): (Expr, &'a Node),
        (b, right): (Expr, &'a Node),
        node: &'a Node,
    ) -> Option<Expr> {
        let line = a.line;
        let word = self.word(sign);
        let types = format!("{} and {}", a.ty.a(), b.ty.a());
        if a.ty == Ty::Time || b.ty == Ty::Time {
            self.not_built("dividing times", "ATS-4", node);
            return None;
        }
        let instead = match op {
            CheckedOp::FloorDiv => "Write `floor(a / b)`",
            _ => "Write `a - b * floor(a / b)`",
        };
        match self.together((a, left), (b, right))? {
            Ok((a, b)) if a.ty == Ty::Int => {
                let kind = Kind::Checked(op, Box::new(a), Box::new(b));
                Some(Expr::new(kind, Ty::Int, line))
            }
            Ok((a, b)) if a.ty == Ty::U64 => {
                let op = if op == CheckedOp::FloorDiv {
                    BinOp::Div
                } else {
                    BinOp::Rem
                };
                let kind = Kind::Binary(op, Box::new(a), Box::new(b));
                Some(Expr::new(kind, Ty::U64, line))
            }
            Ok((a, _)) if a.ty == Ty::Float => self.no_operation(word, types, instead, node),
            _ => self.no_operation(word, types, "Both sides are whole numbers", node),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{letters, whole};

    #[test]
    fn a_text_and_a_number_are_read_as_written() {
        assert_eq!(
            letters("a\\n\\t\\\"\\\\{{x}}\\u{E9}b"),
            "a\n\t\"\\{x}\u{e9}b"
        );
        assert_eq!(letters(""), "");
        let read = |text| whole(text).unwrap();
        assert_eq!(
            (read("1_000"), read("0xFF"), read("0b1010")),
            (1000, 255, 10)
        );
        assert_eq!((read("0"), whole(&"9".repeat(40))), (0, None));
    }
}
