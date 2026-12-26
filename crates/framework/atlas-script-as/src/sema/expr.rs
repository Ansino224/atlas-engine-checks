//! Expressions: type checking and IR at once. Every expression evaluates left to right into a
//! local; a variable is read in place (no copy), so a variable written later in the same
//! expression is read with its value at the time of the operation that reads it.

use atlas_lang::ir::{Inst, Local, Terminator};
use atlas_lang::{BinOp, CmpOp, Type, UnOp, Value};

use super::body::{Binding, Body, Lookup};
use super::rules::{self, common, explicit, implicit, type_name, Operand, Ty};
use super::whole::{Item, Whole};
use super::Symbol;
use crate::errors::{
    ARGUMENT_COUNT, BAD_OPERANDS, BEYOND_L1, NOT_CALLABLE, NUMBER_RANGE, UNDEFINED_NAME,
};
use crate::syntax::{Node, NodeKind as N};
use crate::token::TokenKind as T;

/// The result of an expression.
pub(super) enum Ex {
    /// An error was reported (here or in an operand): nothing more is said about it.
    Error,
    /// A call of a `void` function.
    Void,
    /// A value of one number, flag or text.
    Val(Val),
    /// A value of several numbers.
    Whole(Whole),
}

/// A value in a local.
#[derive(Clone, Copy)]
pub(super) struct Val {
    pub(super) ty: Type,
    pub(super) local: Local,
    /// The exact value of an integer literal (possibly negated), for the fitting rule.
    pub(super) constant: Option<i128>,
}

/// One of a type (for `++` and `--`).
fn one(ty: Type) -> Value {
    match ty {
        Type::I32 => Value::I32(1),
        Type::I64 => Value::I64(1),
        Type::U32 => Value::U32(1),
        Type::U64 => Value::U64(1),
        Type::F32 => Value::F32(1.0),
        Type::F64 => Value::F64(1.0),
        Type::Bool | Type::Str => Value::Bool(true),
    }
}

/// The comparison `op` is, if it is one.
pub(super) fn comparison(op: &str) -> Option<CmpOp> {
    Some(match op {
        "==" => CmpOp::Eq,
        "!=" => CmpOp::Ne,
        "<" => CmpOp::Lt,
        "<=" => CmpOp::Le,
        ">" => CmpOp::Gt,
        ">=" => CmpOp::Ge,
        _ => return None,
    })
}

/// The operator a node's own tokens spell (`>` `>` `=` gives `>>=`).
fn operator(body: &Body<'_, '_>, node: &Node) -> String {
    node.tokens().map(|t| body.cx.text(t)).collect()
}

impl Body<'_, '_> {
    pub(super) fn bad_operands(&mut self, op: &str, operands: &str, node: &Node) -> Ex {
        self.cx.error(
            &BAD_OPERANDS,
            &[("op", op.to_owned()), ("operands", operands.to_owned())],
            node.start,
            node.end,
        );
        Ex::Error
    }

    /// Checks and writes an expression.
    pub(super) fn expr(&mut self, node: &Node) -> Ex {
        let around = self.enter_line(node.first_byte());
        let ex = self.expr_here(node);
        self.leave_line(around);
        ex
    }

    fn expr_here(&mut self, node: &Node) -> Ex {
        match node.kind {
            N::Literal => self.literal(node),
            N::Name => self.name(node),
            N::Member => self.kept(node),
            N::Paren => match node.nodes().next() {
                Some(inner) => self.expr(inner),
                None => Ex::Error,
            },
            N::Prefix => self.prefix(node),
            N::Postfix => match (node.nodes().next(), node.token(T::PlusPlus)) {
                (Some(target), add) => self.step(target, add.is_some(), false),
                (None, _) => Ex::Error,
            },
            N::Binary => self.binary(node),
            N::Assign => self.assign(node),
            N::Cond => self.conditional(node),
            N::Call => self.call(node),
            N::Type => {
                self.cx.mismatch("a value", "a type", node);
                Ex::Error
            }
            _ => Ex::Error,
        }
    }

    /// `v` in a local of type `to`, written by an implicit conversion if needed.
    pub(super) fn coerce(&mut self, v: Val, to: Type, node: &Node) -> Option<Local> {
        if implicit(v.ty, to, v.constant) {
            Some(self.convert(v, to))
        } else {
            self.cx
                .mismatch(type_name(Some(to)), type_name(Some(v.ty)), node);
            None
        }
    }

    pub(super) fn convert(&mut self, v: Val, to: Type) -> Local {
        if v.ty == to {
            return v.local;
        }
        let dst = self.temp(to);
        self.emit(Inst::Convert {
            from: v.ty,
            to,
            dst,
            src: v.local,
        });
        dst
    }

    fn literal(&mut self, node: &Node) -> Ex {
        let Some(token) = node.tokens().next() else {
            return Ex::Error;
        };
        let number = match token.kind {
            T::True | T::False => {
                let local = self.constant(Value::Bool(token.kind == T::True));
                return val(Type::Bool, local);
            }
            T::Number => rules::number(self.cx.text(token)),
            T::String => return self.text_literal(node),
            _ => return Ex::Error,
        };
        let Some(number) = number else {
            let text = self.cx.text(token).to_owned();
            self.cx
                .error(&NUMBER_RANGE, &[("text", text)], token.start, token.end);
            return Ex::Error;
        };
        let ty = number.value.ty();
        let local = self.constant(number.value);
        Ex::Val(Val {
            ty,
            local,
            constant: number.constant,
        })
    }

    /// Reports an undefined name, or a component the system entry does not declare.
    pub(super) fn undefined(&mut self, node: &Node, name: &str) {
        if self.undeclared(node, name) {
            return;
        }
        self.cx.error(
            &UNDEFINED_NAME,
            &[("name", name.to_owned())],
            node.start,
            node.end,
        );
    }

    fn name(&mut self, node: &Node) -> Ex {
        let Some(token) = node.token(T::Ident) else {
            return Ex::Error;
        };
        let name = self.cx.text(token);
        match self.lookup(name) {
            Lookup::File(Symbol::Function(_)) => {
                self.cx.error(
                    &BEYOND_L1,
                    &[("feature", "A function used as a value".to_owned())],
                    node.start,
                    node.end,
                );
                Ex::Error
            }
            Lookup::Local(Binding::View(_)) => {
                self.cx.error(
                    &BEYOND_L1,
                    &[("feature", "A whole component as a value".to_owned())],
                    node.start,
                    node.end,
                );
                Ex::Error
            }
            _ => self.kept(node),
        }
    }

    /// `++x`, `--x`, `x++`, `x--`.
    fn step(&mut self, target: &Node, add: bool, prefix: bool) -> Ex {
        let Some(place) = self.place(target) else {
            return Ex::Error;
        };
        let Some(ty) = place.ty.number() else {
            let op = if add { "++" } else { "--" };
            return self.bad_operands(op, place.ty.name(), target);
        };
        let old = self.read(place).slots()[0];
        let saved = if prefix {
            None
        } else {
            let saved = self.temp(ty);
            self.emit(Inst::Copy {
                dst: saved,
                src: old,
            });
            Some(saved)
        };
        let delta = self.constant(one(ty));
        let new = self.temp(ty);
        self.emit(Inst::Binary {
            op: if add { BinOp::Add } else { BinOp::Sub },
            ty,
            dst: new,
            a: old,
            b: delta,
        });
        self.write(place, &Item::one(ty, new));
        val(ty, saved.unwrap_or(new))
    }

    fn prefix(&mut self, node: &Node) -> Ex {
        let (Some(op), Some(operand)) = (node.tokens().next(), node.nodes().next()) else {
            return Ex::Error;
        };
        match op.kind {
            T::PlusPlus | T::MinusMinus => return self.step(operand, op.kind == T::PlusPlus, true),
            T::Minus | T::Plus | T::Bang | T::Not | T::Tilde => {}
            _ => return Ex::Error,
        }
        let Some(item) = self.item(operand) else {
            return Ex::Error;
        };
        let text = self.cx.text(op).to_owned();
        let v = match item {
            Item::One(v) => v,
            Item::Whole(whole) if op.kind == T::Minus => return self.negated(whole),
            Item::Whole(whole) => return self.bad_operands(&text, whole.of.name, node),
        };
        let (un, accepted) = match op.kind {
            T::Minus => (UnOp::Neg, v.ty.is_numeric()),
            T::Plus => {
                return if v.ty.is_numeric() {
                    Ex::Val(v)
                } else {
                    self.bad_operands(&text, type_name(Some(v.ty)), node)
                };
            }
            T::Tilde => (UnOp::Not, v.ty.is_integer()),
            _ => (UnOp::Not, v.ty == Type::Bool),
        };
        if !accepted {
            return self.bad_operands(&text, type_name(Some(v.ty)), node);
        }
        let dst = self.temp(v.ty);
        self.emit(Inst::Unary {
            op: un,
            ty: v.ty,
            dst,
            src: v.local,
        });
        Ex::Val(Val {
            ty: v.ty,
            local: dst,
            constant: v.constant.filter(|_| un == UnOp::Neg).map(|c| -c),
        })
    }

    fn binary(&mut self, node: &Node) -> Ex {
        let op = operator(self, node);
        let parts: Vec<&Node> = node.nodes().collect();
        let [lhs, rhs] = parts.as_slice() else {
            return Ex::Error;
        };
        match op.as_str() {
            "&&" | "and" => return self.logical(lhs, rhs, true),
            "||" | "or" => return self.logical(lhs, rhs, false),
            _ => {}
        }
        let a = self.item(lhs);
        let b = self.item(rhs);
        match (a, b) {
            (Some(a), Some(b)) => self.operate(&op, a, b, node),
            _ => Ex::Error,
        }
    }

    /// `a op b` of single values, for every operator but the short-circuit ones.
    pub(super) fn arith(&mut self, op: &str, a: Val, b: Val, node: &Node) -> Ex {
        if (a.ty, b.ty) == (Type::Str, Type::Str) {
            if let Some(ex) = self.text_operator(op, a, b) {
                return ex;
            }
        }
        let operands = format!("{} and {}", type_name(Some(a.ty)), type_name(Some(b.ty)));
        let bin = match op {
            "+" => BinOp::Add,
            "-" => BinOp::Sub,
            "*" => BinOp::Mul,
            "/" => BinOp::Div,
            "%" => BinOp::Rem,
            "**" => BinOp::Pow,
            "&" => BinOp::BitAnd,
            "|" => BinOp::BitOr,
            "^" => BinOp::BitXor,
            "<<" => BinOp::Shl,
            ">>" => BinOp::Shr,
            ">>>" => BinOp::Sar,
            _ => return self.compare(op, a, b, node, &operands),
        };
        if matches!(bin, BinOp::Shl | BinOp::Shr | BinOp::Sar) {
            if !(a.ty.is_integer() && b.ty.is_integer()) {
                return self.bad_operands(op, &operands, node);
            }
            let count = self.convert(b, a.ty);
            let dst = self.temp(a.ty);
            self.emit(Inst::Binary {
                op: bin,
                ty: a.ty,
                dst,
                a: a.local,
                b: count,
            });
            return val(a.ty, dst);
        }
        let Some(ty) = common(operand(a), operand(b)) else {
            return self.bad_operands(op, &operands, node);
        };
        if bin == BinOp::Pow && ty.is_float() {
            return self.real_power(a, b, ty);
        }
        if !bin.accepts(ty) {
            return self.bad_operands(op, &operands, node);
        }
        let (x, y) = (self.convert(a, ty), self.convert(b, ty));
        let dst = self.temp(ty);
        self.emit(Inst::Binary {
            op: bin,
            ty,
            dst,
            a: x,
            b: y,
        });
        val(ty, dst)
    }

    /// `a ** b` of the float type `ty`, always as `double`: `powi` by an `int`, else `powf`.
    fn real_power(&mut self, a: Val, b: Val, ty: Type) -> Ex {
        let op = if b.ty == Type::I32 {
            BinOp::PowInt
        } else {
            BinOp::Pow
        };
        let (x, y) = (self.convert(a, Type::F64), self.convert(b, Type::F64));
        let dst = self.temp(Type::F64);
        self.emit(Inst::Binary {
            op,
            ty: Type::F64,
            dst,
            a: x,
            b: y,
        });
        let wide = Val {
            ty: Type::F64,
            local: dst,
            constant: None,
        };
        val(ty, self.convert(wide, ty))
    }

    fn compare(&mut self, op: &str, a: Val, b: Val, node: &Node, operands: &str) -> Ex {
        let logical = matches!(op, "^^" | "xor");
        let cmp = comparison(op).or(logical.then_some(CmpOp::Ne));
        let Some(cmp) = cmp else {
            return self.bad_operands(op, operands, node);
        };
        let ty = common(operand(a), operand(b))
            .filter(|&ty| cmp.accepts(ty) && (!logical || ty == Type::Bool));
        let Some(ty) = ty else {
            return self.bad_operands(op, operands, node);
        };
        let (x, y) = (self.convert(a, ty), self.convert(b, ty));
        let dst = self.temp(Type::Bool);
        self.emit(Inst::Compare {
            op: cmp,
            ty,
            dst,
            a: x,
            b: y,
        });
        val(Type::Bool, dst)
    }

    /// `&&` and `||`: the right side runs only when it decides the result.
    fn logical(&mut self, lhs: &Node, rhs: &Node, and: bool) -> Ex {
        let a = self.value_as(lhs, Type::Bool);
        let result = self.temp(Type::Bool);
        let cond = match a {
            Some(a) => {
                self.emit(Inst::Copy {
                    dst: result,
                    src: a,
                });
                a
            }
            None => self.constant(Value::Bool(false)),
        };
        let right = self.new_block();
        let end = self.new_block();
        if and {
            self.branch(cond, right, end);
        } else {
            self.branch(cond, end, right);
        }
        self.switch_to(right);
        let b = self.value_as(rhs, Type::Bool);
        if let Some(b) = b {
            self.emit(Inst::Copy {
                dst: result,
                src: b,
            });
        }
        self.jump_if_open(end);
        self.switch_to(end);
        match (a, b) {
            (Some(_), Some(_)) => val(Type::Bool, result),
            _ => Ex::Error,
        }
    }

    /// `c ? x : y`: the two sides convert to their common type in their own blocks.
    fn conditional(&mut self, node: &Node) -> Ex {
        let parts: Vec<&Node> = node.nodes().collect();
        let [cond, then_node, else_node] = parts.as_slice() else {
            return Ex::Error;
        };
        let c = self.value_as(cond, Type::Bool);
        let c = match c {
            Some(c) => c,
            None => self.constant(Value::Bool(false)),
        };
        let then = self.new_block();
        let otherwise = self.new_block();
        let end = self.new_block();
        self.branch(c, then, otherwise);
        self.switch_to(then);
        let x = self.item(then_node);
        let then_end = self.current_block();
        self.switch_to(otherwise);
        let y = self.item(else_node);
        let else_end = self.current_block();
        let ty = match (x, y) {
            (Some(x), Some(y)) => {
                let ty = match (x, y) {
                    (Item::One(x), Item::One(y)) => common(operand(x), operand(y)).map(Ty::One),
                    _ => Some(x.ty()).filter(|&ty| ty == y.ty()),
                };
                if ty.is_none() {
                    let found = format!("{} and {}", x.ty().name(), y.ty().name());
                    self.cx.mismatch("one type for both sides", &found, node);
                }
                ty
            }
            _ => None,
        };
        let result = ty.map(|ty| match ty {
            Ty::One(ty) => Item::one(ty, self.temp(ty)),
            Ty::Whole(of) => Item::Whole(Whole::of(of, |_| self.temp(of.part))),
        });
        for (side, block) in [(x, then_end), (y, else_end)] {
            self.switch_to(block);
            if let (Some(side), Some(ty), Some(result)) = (side, ty, result) {
                let side = match side {
                    Item::One(v) => Item::one(ty.part(), self.convert(v, ty.part())),
                    whole @ Item::Whole(_) => whole,
                };
                for (&dst, &src) in result.slots().iter().zip(side.slots()) {
                    self.emit(Inst::Copy { dst, src });
                }
            }
            self.terminate(Terminator::Jump(atlas_lang::ir::BlockId(end as u32)));
        }
        self.switch_to(end);
        result.map_or(Ex::Error, Ex::from)
    }

    fn assign(&mut self, node: &Node) -> Ex {
        let op = operator(self, node);
        let parts: Vec<&Node> = node.nodes().collect();
        let [lhs, rhs] = parts.as_slice() else {
            return Ex::Error;
        };
        let place = self.place(lhs);
        let old = place.filter(|_| op != "=").map(|p| self.read(p));
        let value = self.item(rhs);
        let (Some(place), Some(value)) = (place, value) else {
            return Ex::Error;
        };
        let value = match (op.strip_suffix('='), old) {
            (Some(binary), Some(old)) if !binary.is_empty() => {
                match self.operate(binary, old, value, node) {
                    Ex::Val(v) => Item::One(v),
                    Ex::Whole(whole) => Item::Whole(whole),
                    Ex::Void | Ex::Error => return Ex::Error,
                }
            }
            _ => value,
        };
        let Some(src) = self.fitted(value, place.ty, rhs) else {
            return Ex::Error;
        };
        self.write(place, &src);
        src.into()
    }

    fn call(&mut self, node: &Node) -> Ex {
        let (Some(callee), Some(list)) = (node.nodes().next(), node.child(N::ArgList)) else {
            return Ex::Error;
        };
        let args: Vec<&Node> = list.nodes().filter_map(|a| a.nodes().next()).collect();
        match callee.kind {
            N::Type => return self.conversion(callee, &args, list),
            N::Member => return self.method(callee, &args, list),
            _ => {}
        }
        let Some(token) = callee.token(T::Ident) else {
            return Ex::Error;
        };
        let name = self.cx.text(token);
        let index = match self.lookup(name) {
            Lookup::File(Symbol::Function(index)) => Some(index),
            Lookup::Undefined => {
                let ex = self.host_call(name, &args, list);
                if let Some(ex) = ex.or_else(|| self.text_function(name, &args, list)) {
                    return ex;
                }
                if let Some(of) = self.cx.whole_type(name) {
                    return self.construct(of, &args, list).map_or(Ex::Error, Ex::Whole);
                }
                self.undefined(callee, name);
                None
            }
            Lookup::Local(Binding::Var(_) | Binding::View(_)) | Lookup::File(Symbol::Global(_)) => {
                self.cx.error(
                    &NOT_CALLABLE,
                    &[("name", name.to_owned())],
                    callee.start,
                    callee.end,
                );
                None
            }
            Lookup::Local(Binding::Poisoned) | Lookup::File(Symbol::Poisoned) => None,
        };
        let Some(index) = index else {
            for arg in args {
                let _ = self.expr(arg);
            }
            return Ex::Error;
        };
        let signature = self.cx.signatures[index].clone();
        if args.len() != signature.params.len() {
            self.cx.error(
                &ARGUMENT_COUNT,
                &[
                    ("name", name.to_owned()),
                    ("expected", signature.params.len().to_string()),
                    ("found", args.len().to_string()),
                ],
                list.start,
                list.end,
            );
            for arg in args {
                let _ = self.expr(arg);
            }
            return Ex::Error;
        }
        let mut locals = Vec::new();
        for (arg, (_, ty, _)) in args.iter().zip(&signature.params) {
            locals.push(self.item_as(arg, *ty));
        }
        let Some(items) = locals.into_iter().collect::<Option<Vec<_>>>() else {
            return Ex::Error;
        };
        let locals = items.iter().flat_map(Item::slots).copied().collect();
        let dst = signature.ret.map(|ty| self.temp(ty));
        self.emit(Inst::Call {
            func: atlas_lang::ir::FuncId(index as u32),
            args: locals,
            dst,
        });
        match (signature.ret, dst) {
            (Some(ty), Some(dst)) => val(ty, dst),
            _ => Ex::Void,
        }
    }

    /// `int(x)`, `double(x)`, ...: an explicit conversion.
    fn conversion(&mut self, callee: &Node, args: &[&Node], list: &Node) -> Ex {
        let Some((Ty::One(to), _)) = self.cx.value_type(callee) else {
            return Ex::Error;
        };
        let [arg] = args else {
            self.cx.error(
                &ARGUMENT_COUNT,
                &[
                    ("name", type_name(Some(to)).to_owned()),
                    ("expected", "1".to_owned()),
                    ("found", args.len().to_string()),
                ],
                list.start,
                list.end,
            );
            return Ex::Error;
        };
        let Some(v) = self.value(arg) else {
            return Ex::Error;
        };
        if !explicit(v.ty, to) {
            self.cx
                .mismatch(type_name(Some(to)), type_name(Some(v.ty)), arg);
            return Ex::Error;
        }
        let local = self.convert(v, to);
        val(to, local)
    }
}

pub(super) fn val(ty: Type, local: Local) -> Ex {
    Ex::Val(Val {
        ty,
        local,
        constant: None,
    })
}

fn operand(v: Val) -> Operand {
    Operand {
        ty: v.ty,
        constant: v.constant,
    }
}
