//! Calls: of a function of the file, of an engine call by its grouped or its short name, and of
//! what every number can do.

use atlas_lang::{BinOp, Type, Value};
use atlas_script::errors::refused;
use atlas_script::{Arg, Call, Does, Param};

use super::component::OF_ENTITY;
use super::lookup::widened;
use super::names::{ROUNDS, SHORT, SHORT_LATER};
use super::statements::keep_as;
use super::{Checker, Declared, Local, Place};
use crate::errors::{
    ARGUMENT_COUNT, GIVES_NOTHING, NOT_A_FUNCTION, NO_OPERATION, NO_STEP, OTHER_TYPE, UNKNOWN_NAME,
};
use crate::syntax::{Node, NodeKind as N};
use crate::token::TokenKind as T;
use crate::tree::{Expr, Keep, Kind, Rounding, Ty};

impl<'a> Checker<'a> {
    /// A value and what is taken from it.
    pub(super) fn postfix(&mut self, node: &'a Node) -> Option<Expr> {
        let parts: Vec<&'a Node> = node.nodes().collect();
        let root = *parts.first()?;
        let (mut value, used) = if root.kind == N::Name {
            self.begun(node, root, &parts)?
        } else {
            (self.value(root)?, 1)
        };
        let mut at = used;
        while let Some(part) = parts.get(at) {
            let args = parts.get(at + 1).filter(|n| n.kind == N::Args);
            if value.ty == Ty::Nothing {
                self.say(&GIVES_NOTHING, &[("call", self.quoted(root))], node);
                return None;
            }
            value = match (part.kind, args) {
                (N::Member, Some(args)) => {
                    at += 1;
                    self.method(value, node, at - 1, args)?
                }
                (N::Member, None) => self.member(value, node, at)?,
                (N::Index, _) => {
                    self.not_built("a place in a list", "ATS-7", part);
                    return None;
                }
                _ => {
                    self.not_called("The answer of a call", "a value", part);
                    return None;
                }
            };
            value = self.not_too_deep(value, part)?;
            at += 1;
        }
        Some(value)
    }

    /// What the name `root` and the parts right after it are, and how many parts that takes.
    fn begun(
        &mut self,
        node: &'a Node,
        root: &'a Node,
        parts: &[&'a Node],
    ) -> Option<(Expr, usize)> {
        let name = self.text_of(root);
        let next = parts.get(1).filter(|n| n.kind == N::Args);
        let line = self.line_of(root);
        if matches!(self.local(name), Some(Local::View(_))) || self.of_entity(node).is_some() {
            let view = self.viewed(node)?;
            let (used, path, ir) = self.path(view, node)?;
            return Some((self.field_value(view, &path, ir, line)?, used + 1));
        }
        match (self.local(name), self.file.get(name).map(|n| n.0)) {
            (Some(Local::Function(function)), _) => {
                if let Some(args) = next {
                    if let Place::First(..) = self.place {
                        self.too_early(format!("`{name}`"), node);
                        return None;
                    }
                    return Some((self.function_call(function, name, args)?, 2));
                }
            }
            (None, Some(Declared::Function(function))) => {
                if let Some(args) = next {
                    return Some((self.function_call(function, name, args)?, 2));
                }
            }
            (None, Some(Declared::System)) if next.is_some() => {
                self.not_called(
                    &format!("`{name}`"),
                    "a system, which the engine runs",
                    node,
                );
                return None;
            }
            (None, None) => return self.of_the_engine(node, root, parts),
            _ => {}
        }
        let value = self.named(root)?;
        if next.is_some() {
            self.not_called(&format!("`{name}`"), value.ty.a(), node);
            return None;
        }
        Some((value, 1))
    }

    /// `name(...)` or `group.name(...)` of the engine.
    fn of_the_engine(
        &mut self,
        node: &'a Node,
        root: &'a Node,
        parts: &[&'a Node],
    ) -> Option<(Expr, usize)> {
        let name = self.text_of(root);
        if let Some(args) = parts.get(1).filter(|n| n.kind == N::Args) {
            return Some((self.short_call(name, node, root, args)?, 2));
        }
        if name == "dt" {
            return Some((self.named(root)?, 1));
        }
        let member = parts.get(1).filter(|n| n.kind == N::Member);
        let member = member.and_then(|m| m.tokens().nth(1));
        let group = format!("{name}.");
        let of_group = |c: &&Call| c.name.starts_with(&group);
        let known: Vec<&str> = self
            .bindings
            .calls()
            .iter()
            .filter(of_group)
            .filter_map(|c| c.name.get(group.len()..))
            .collect();
        let (Some(member), false) = (member, known.is_empty()) else {
            self.named(root)?;
            return None;
        };
        let word = self.word(member);
        if !known.contains(&word) {
            let mut known = known;
            if name == "entity" {
                known.extend(OF_ENTITY.iter().map(|(name, _)| *name));
            }
            self.no_field(&format!("`{name}`"), node, 1, &known);
            return None;
        }
        let full = format!("{name}.{word}");
        let Some(args) = parts.get(2).filter(|n| n.kind == N::Args) else {
            self.not_built("a function as a value", "ATS-16", node);
            return None;
        };
        Some((self.engine_call(&full, &full, args)?, 3))
    }

    fn not_called(&mut self, name: &str, what: &str, at: &Node) {
        let args = [("name", name.to_owned()), ("what", what.to_owned())];
        self.say(&NOT_A_FUNCTION, &args, at);
    }

    /// The values of the arguments; a message for one with a name, which comes later.
    pub(super) fn unnamed(&mut self, args: &[&'a Node]) -> Option<Vec<&'a Node>> {
        if let Some(named) = args.iter().find(|a| a.token(T::Colon).is_some()) {
            self.not_built("an argument with a name", "ATS-4", named);
            return None;
        }
        Some(args.iter().filter_map(|a| a.nodes().next()).collect())
    }

    fn values_of(&mut self, args: &'a Node) -> Option<Vec<&'a Node>> {
        let args: Vec<&Node> = args.nodes().collect();
        self.unnamed(&args)
    }

    pub(super) fn count(&mut self, call: &str, expected: &str, found: usize, at: &Node) {
        let args = [
            ("call", format!("`{call}`")),
            ("expected", expected.to_owned()),
            ("found", found.to_string()),
        ];
        self.say(&ARGUMENT_COUNT, &args, at);
    }

    fn function_call(&mut self, index: usize, name: &str, args: &'a Node) -> Option<Expr> {
        if matches!(self.place, Place::Before(_)) {
            self.only_while_running(format!("the answer of `{name}`"), args);
            return None;
        }
        let nodes = self.values_of(args)?;
        let function = self.out.functions.get(index)?;
        let (count, ret) = (function.params, function.ret);
        let params: Vec<_> = function.slots.iter().take(count).cloned().collect();
        if nodes.len() != count {
            self.count(name, &values(count), nodes.len(), args);
            return None;
        }
        let given: Vec<Option<Expr>> = nodes
            .into_iter()
            .zip(&params)
            .map(|(node, (ty, param))| self.value_as(node, *ty, &format!("The argument `{param}`")))
            .collect();
        let given = given.into_iter().collect::<Option<Vec<_>>>()?;
        if ret == Some(Ty::Nothing) {
            return None;
        }
        let line = self.line_of(args);
        Some(Expr::new(
            Kind::Call(index, given),
            ret.unwrap_or(Ty::Nothing),
            line,
        ))
    }

    /// `name(...)`: a short name of the engine, or a number made into another.
    fn short_call(
        &mut self,
        name: &'a str,
        node: &'a Node,
        root: &'a Node,
        args: &'a Node,
    ) -> Option<Expr> {
        if ROUNDS.contains(&name) || ["float", "u64"].contains(&name) {
            return self.number_of(name, args);
        }
        if let Some((_, grouped)) = SHORT.iter().find(|(short, _)| *short == name) {
            return self.engine_call(name, grouped, args);
        }
        if let Some((_, package)) = SHORT_LATER.iter().find(|(short, _)| *short == name) {
            self.not_built(&format!("`{name}`"), package, node);
            return None;
        }
        match name {
            "range" => self.not_built("a `range` outside a `for`", "ATS-7", node),
            "bool" | "text" => self.not_called(&format!("`{name}`"), "a type", node),
            _ => {
                // A flat name of the other languages has a grouped one here.
                let flat = self.bindings.call(name, 0);
                if let Some(call) = flat {
                    let args = [
                        ("name", format!("`{name}`")),
                        ("guess", format!(". Did you mean `{}`?", call.name)),
                    ];
                    let fix = (root.start, root.end, call.name);
                    self.say_with_fix(&UNKNOWN_NAME, &args, root, fix);
                } else {
                    self.unknown(root);
                }
            }
        }
        None
    }

    /// `int(x)`, `round(x)`, `float(x)` and their family.
    fn number_of(&mut self, name: &str, args: &'a Node) -> Option<Expr> {
        let nodes = self.values_of(args)?;
        let [node] = nodes[..] else {
            self.count(name, "1 value", nodes.len(), args);
            return None;
        };
        if name == "float" || name == "u64" {
            let value = self.value_or_whole(node)?;
            return match (name, value.ty, &value.kind) {
                ("float", Ty::U64, _) => {
                    Some(value.into(Ty::Float, |x| Kind::Convert(Type::F64, x)))
                }
                ("float", Ty::Text, _) => {
                    let line = value.line;
                    let kind = Kind::Engine {
                        import: "float_of_text".to_owned(),
                        args: vec![value],
                        ret: Some(Type::F64),
                    };
                    Some(Expr::new(kind, Ty::Float, line))
                }
                ("u64", Ty::Int, kind) if !matches!(kind, Kind::Whole(_)) => {
                    let value = value.into(Ty::Int, |value| Kind::Fits {
                        value,
                        from: 0,
                        span: u64::MAX >> 1,
                        what: "a `u64`".to_owned(),
                    });
                    Some(value.into(Ty::U64, |x| Kind::Convert(Type::U64, x)))
                }
                ("float", ..) => self.as_type(value, Ty::Float, node, "The value"),
                _ => self.as_type(value, Ty::U64, node, "The value"),
            };
        }
        let value = self.value(node)?;
        let how = match name {
            "floor" => Rounding::Floor,
            "ceil" => Rounding::Ceil,
            "round" => Rounding::Nearest,
            _ => Rounding::Zero,
        };
        match value.ty {
            Ty::Int => Some(value),
            Ty::U64 if how == Rounding::Zero => Some(value.into(Ty::Int, |x| Kind::ToInt(how, x))),
            _ => {
                let value = self.as_type(value, Ty::Float, node, "The value")?;
                Some(value.into(Ty::Int, |x| Kind::ToInt(how, x)))
            }
        }
    }

    /// The call `grouped` of the table, written as `name`.
    fn engine_call(&mut self, name: &str, grouped: &str, args: &'a Node) -> Option<Expr> {
        let nodes = self.values_of(args)?;
        let bindings = self.bindings;
        let forms: Vec<&'static Call> = bindings.named(grouped).collect();
        let first = *forms.first()?;
        let line = self.line_of(args);
        if grouped == "tick.length" && !self.in_step() {
            self.say(&NO_STEP, &[], args);
            return None;
        }
        if matches!(self.place, Place::Before(_)) && !matches!(first.does, Does::Maths(_)) {
            self.only_while_running(format!("the answer of `{name}`"), args);
            return None;
        }
        if let Some((info, list)) = refused(bindings.permissions(), &self.said.file, first) {
            self.say(info, &list, args);
            return None;
        }
        let mut fitting: Vec<_> = forms
            .iter()
            .filter(|f| f.params.len() == nodes.len())
            .collect();
        if fitting.is_empty() {
            let mut counts: Vec<usize> = forms.iter().map(|f| f.params.len()).collect();
            counts.dedup();
            let last = counts.pop().unwrap_or(0);
            let mut expected = values(last);
            for count in counts.iter().rev() {
                expected = format!("{count} or {expected}");
            }
            self.count(name, &expected, nodes.len(), args);
            return None;
        }
        // The forms that take whole numbers of 64 bits come first: an `int` fits them as it is.
        let narrow = |f: &&&Call| {
            let short = |p: &&Arg| p.takes == Param::Value(Type::I32);
            f.params.iter().filter(short).count()
        };
        fitting.sort_by_key(narrow);
        let values: Vec<Option<Expr>> = nodes.iter().map(|n| self.value_or_whole(n)).collect();
        let values: Vec<Expr> = values.into_iter().collect::<Option<_>>()?;
        let fits = |form: &&&&Call| form.params.iter().zip(&values).all(|(p, v)| takes(p, v));
        // The last form takes the most, so its message is the one that helps.
        let call: &'static Call = fitting.iter().find(fits).or(fitting.last())?;
        if call.unit.starts_with("rad") || call.params.iter().any(|p| p.unit.starts_with("rad")) {
            self.not_built("an angle", "ATS-4", args);
            return None;
        }
        if let ("math.abs", [value]) = (grouped, &values[..]) {
            // The machine's own answer for the least `int` is that number again; here it is a bug.
            if value.ty == Ty::Int {
                let value = self.as_type(value.clone(), Ty::Int, args, "The value")?;
                return Some(value.into(Ty::Int, Kind::Abs));
            }
        }
        let mut import = call.flat.to_owned();
        let mut given = Vec::new();
        for ((param, value), node) in call.params.iter().zip(values).zip(nodes) {
            let what = format!("The argument `{}` of `{name}`", param.name);
            match param.takes {
                Param::Name | Param::Layers => {
                    import.push(':');
                    import.push_str(&self.name_in(value, node, param.takes == Param::Layers)?);
                }
                Param::Value(ty) => {
                    let value = self.as_type(value, Ty::of(ty), node, &what)?;
                    let what = format!("the argument `{}` of `{name}`", param.name);
                    let calculates = matches!(call.does, Does::Maths(_));
                    let value = if value.ty != Ty::Float || calculates || value.is_a_number() {
                        value
                    } else {
                        value.into(Ty::Float, |value| Kind::Number {
                            value,
                            what: what.clone(),
                        })
                    };
                    given.push(keep_as(value, Keep::of(ty), what));
                }
            }
        }
        let kind = Kind::Engine {
            import,
            args: given,
            ret: call.ret,
        };
        let Some(ret) = call.ret else {
            return Some(Expr::new(kind, Ty::Nothing, line));
        };
        let mut value = widened(kind, Keep::of(ret), line);
        if call.unit == "s" {
            value.ty = Ty::Time;
        }
        Some(value)
    }

    /// The letters of a name the engine looks up, which are part of the call: a text that is
    /// known now. `list` allows several, or none: the collision layers.
    fn name_in(&mut self, value: Expr, node: &Node, list: bool) -> Option<String> {
        let plain = |text: &str| {
            (list || !text.is_empty())
                && text.bytes().all(|b| {
                    b.is_ascii_alphanumeric()
                        || b"_-./".contains(&b)
                        || (list && b", ".contains(&b))
                })
        };
        let text = match value.kind {
            Kind::Const(Value::Str(text)) if plain(&text) => text,
            _ => {
                let args = [
                    ("what", self.quoted(node)),
                    ("found", value.ty.a().to_owned()),
                    (
                        "wanted",
                        "a name of letters, digits, `_`, `-`, `.` and `/`".to_owned(),
                    ),
                    ("instead", ", written here or kept in a `const`".to_owned()),
                ];
                self.say(&OTHER_TYPE, &args, node);
                return None;
            }
        };
        Some(text.to_string())
    }

    /// `value.name`, of a value that is no component.
    fn member(&mut self, value: Expr, node: &'a Node, at: usize) -> Option<Expr> {
        let word = node.nodes().nth(at).and_then(|m| m.tokens().nth(1));
        let word = word.map_or("", |t| self.word(t));
        if (value.ty, word) == (Ty::Time, "seconds") {
            return Some(Expr {
                ty: Ty::Float,
                ..value
            });
        }
        let known: &[&str] = match value.ty {
            Ty::Time => &["seconds"],
            _ => &[],
        };
        self.no_field(&capital(value.ty), node, at, known);
        None
    }

    /// `value.name(...)`: what a whole number does by its bits.
    fn method(&mut self, value: Expr, node: &'a Node, at: usize, args: &'a Node) -> Option<Expr> {
        let ty = value.ty;
        let word = node.nodes().nth(at).and_then(|m| m.tokens().nth(1));
        let word = word.map_or("", |t| self.word(t));
        let bits = BITS.iter().find(|(name, ..)| *name == word);
        let works = |of: &[Ty]| of.contains(&ty);
        let Some((_, op, _)) = bits.filter(|(.., of)| works(of)) else {
            if let Some((.., of)) = bits {
                let first = of.first().map_or("", |ty| ty.a());
                let args = [
                    ("sign", format!("`{word}`")),
                    ("types", ty.a().to_owned()),
                    ("instead", format!("It is for {first}")),
                ];
                self.say(&NO_OPERATION, &args, args_or(node, at));
                return None;
            }
            let known: Vec<&str> = BITS
                .iter()
                .filter(|(.., of)| works(of))
                .map(|(name, ..)| *name)
                .collect();
            self.no_field(&capital(ty), node, at, &known);
            return None;
        };
        let nodes = self.values_of(args)?;
        let [other] = nodes[..] else {
            self.count(word, "1 value", nodes.len(), args);
            return None;
        };
        let shifts = matches!(op, BinOp::Shl | BinOp::Shr);
        let name = format!("The argument of `{word}`");
        let other = if shifts {
            let by = self.value_as(other, Ty::Int, &name)?;
            let by = by.into(Ty::Int, |value| Kind::Fits {
                value,
                from: 0,
                span: 63,
                what: "a shift, which goes from 0 to 63".to_owned(),
            });
            by.into(ty, |x| Kind::Convert(ty.ir(), x))
        } else {
            self.value_as(other, ty, &name)?
        };
        // The bits of an `int` that come in from the left are those of its sign.
        let op = if (*op, ty) == (BinOp::Shr, Ty::Int) {
            BinOp::Sar
        } else {
            *op
        };
        let line = value.line;
        let kind = Kind::Binary(op, Box::new(value), Box::new(other));
        Some(Expr::new(kind, ty, line))
    }
}

/// What a whole number does by its bits, and which ones do.
const BITS: [(&str, BinOp, &[Ty]); 8] = [
    ("bit_and", BinOp::BitAnd, &[Ty::Int, Ty::U64]),
    ("bit_or", BinOp::BitOr, &[Ty::Int, Ty::U64]),
    ("bit_xor", BinOp::BitXor, &[Ty::Int, Ty::U64]),
    ("shift_left", BinOp::Shl, &[Ty::Int, Ty::U64]),
    ("shift_right", BinOp::Shr, &[Ty::Int, Ty::U64]),
    ("wrapping_add", BinOp::Add, &[Ty::U64]),
    ("wrapping_sub", BinOp::Sub, &[Ty::U64]),
    ("wrapping_mul", BinOp::Mul, &[Ty::U64]),
]; // fixed: grammar page, sections 6 and 7.1

/// The part `at` of `node`, for a message about it.
fn args_or(node: &Node, at: usize) -> &Node {
    node.nodes().nth(at).unwrap_or(node)
}

/// `1 value`, `3 values`.
fn values(count: usize) -> String {
    match count {
        0 => "no value".to_owned(),
        1 => "1 value".to_owned(),
        n => format!("{n} values"),
    }
}

/// The type at the start of a message.
fn capital(ty: Ty) -> String {
    ty.a().replacen('a', "A", 1)
}

/// Whether `value` goes to `param` by itself.
fn takes(param: &Arg, value: &Expr) -> bool {
    let whole = matches!(value.kind, Kind::Whole(_));
    match param.takes {
        Param::Name | Param::Layers => value.ty == Ty::Text,
        Param::Value(ty) => {
            let wanted = Ty::of(ty);
            value.ty == wanted
                || (value.ty == Ty::Int && wanted == Ty::Float)
                || (whole && wanted == Ty::U64)
        }
    }
}
