//! Expressions: type checking and IR at once. Every expression evaluates left to right into a
//! local; a variable is read in place (no copy), so a variable written later in the same
//! expression is read with its value at the time of the operation that reads it.

use atlas_lang::ir::{GlobalId, Inst, Local, Terminator};
use atlas_lang::{BinOp, CmpOp, Type, UnOp, Value};

use super::body::{Binding, Body, Lookup, Var};
use super::rules::{self, common, explicit, implicit, type_name, Operand};
use super::Symbol;
use crate::errors::{
    ARGUMENT_COUNT, BAD_OPERANDS, BEYOND_L1, NOT_ASSIGNABLE, NOT_CALLABLE, NUMBER_RANGE,
    UNDEFINED_NAME,
};
use crate::syntax::{Node, NodeKind as N};
use crate::token::TokenKind as T;

/// The result of an expression.
pub(super) enum Ex {
    /// An error was reported (here or in an operand): nothing more is said about it.
    Error,
    /// A call of a `void` function.
    Void,
    /// A value.
    Val(Val),
}

/// A value in a local.
#[derive(Clone, Copy)]
pub(super) struct Val {
    pub(super) ty: Type,
    pub(super) local: Local,
    /// The exact value of an integer literal (possibly negated), for the fitting rule.
    pub(super) constant: Option<i128>,
}

/// Something that can be assigned.
#[derive(Clone, Copy)]
pub(super) enum Place {
    Local(Var),
    Global(u32, Type),
    /// A field of a declared component: the view and the field's index in its component.
    Field(usize, usize, Type),
}

impl Place {
    fn ty(self) -> Type {
        match self {
            Self::Local(var) => var.ty,
            Self::Global(_, ty) | Self::Field(_, _, ty) => ty,
        }
    }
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
        Type::Bool => Value::Bool(true),
    }
}

/// The operator a node's own tokens spell (`>` `>` `=` gives `>>=`).
fn operator(body: &Body<'_, '_>, node: &Node) -> String {
    node.tokens().map(|t| body.cx.text(t)).collect()
}

impl Body<'_, '_> {
    fn bad_operands(&mut self, op: &str, operands: &str, node: &Node) -> Ex {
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
        match node.kind {
            N::Literal => self.literal(node),
            N::Name => self.name(node),
            N::Member => self.member(node),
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

    /// An expression that must have a value.
    pub(super) fn value(&mut self, node: &Node) -> Option<Val> {
        match self.expr(node) {
            Ex::Val(v) => Some(v),
            Ex::Void => {
                self.cx.mismatch("a value", "void", node);
                None
            }
            Ex::Error => None,
        }
    }

    /// `v` in a local of type `to`, written by an implicit conversion if needed.
    fn coerce(&mut self, v: Val, to: Type, node: &Node) -> Option<Local> {
        if implicit(v.ty, to, v.constant) {
            Some(self.convert(v, to))
        } else {
            self.cx
                .mismatch(type_name(Some(to)), type_name(Some(v.ty)), node);
            None
        }
    }

    /// An expression that must have a value of type `to` (implicitly converted).
    pub(super) fn value_as(&mut self, node: &Node, to: Type) -> Option<Local> {
        let v = self.value(node)?;
        self.coerce(v, to, node)
    }

    fn convert(&mut self, v: Val, to: Type) -> Local {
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
            T::String => {
                self.cx.error(
                    &BEYOND_L1,
                    &[("feature", "A string".to_owned())],
                    token.start,
                    token.end,
                );
                return Ex::Error;
            }
            _ => return Ex::Error,
        };
        let Some(number) = number else {
            let text = self.cx.text(token).to_owned();
            self.cx
                .error(&NUMBER_RANGE, &[("text", text)], token.start, token.end);
            return Ex::Error;
        };
        let local = self.constant(number.value);
        Ex::Val(Val {
            ty: number.value.ty(),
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
            Lookup::Local(Binding::Var(var)) => val(var.ty, var.local),
            Lookup::File(Symbol::Global(index)) => {
                let ty = self.cx.globals[index].ty;
                let dst = self.temp(ty);
                self.emit(Inst::Load {
                    dst,
                    global: GlobalId(index as u32),
                });
                val(ty, dst)
            }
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
            Lookup::Local(Binding::Poisoned) | Lookup::File(Symbol::Poisoned) => Ex::Error,
            Lookup::Undefined => {
                self.undefined(node, name);
                Ex::Error
            }
        }
    }

    /// The variable a node names, for an assignment; `None` after reporting.
    fn place(&mut self, node: &Node) -> Option<Place> {
        let not_assignable = |body: &mut Self, what: String| {
            body.cx
                .error(&NOT_ASSIGNABLE, &[("what", what)], node.start, node.end);
            None
        };
        match node.kind {
            N::Paren => return self.place(node.nodes().next()?),
            N::Member => return self.member_place(node),
            N::Name => {}
            _ => return not_assignable(self, "This expression".to_owned()),
        }
        let name = self.cx.text(node.token(T::Ident)?);
        match self.lookup(name) {
            Lookup::Local(Binding::Var(var)) if !var.constant => Some(Place::Local(var)),
            Lookup::File(Symbol::Global(index)) if !self.cx.globals[index].constant => {
                Some(Place::Global(index as u32, self.cx.globals[index].ty))
            }
            Lookup::Local(Binding::Poisoned) | Lookup::File(Symbol::Poisoned) => None,
            Lookup::Undefined => {
                self.undefined(node, name);
                None
            }
            _ => not_assignable(self, format!("`{name}`")),
        }
    }

    fn read(&mut self, place: Place) -> Local {
        match place {
            Place::Local(var) => var.local,
            Place::Global(index, ty) => {
                let dst = self.temp(ty);
                self.emit(Inst::Load {
                    dst,
                    global: GlobalId(index),
                });
                dst
            }
            Place::Field(view, field, ty) => self.read_field(view, field, ty),
        }
    }

    fn write(&mut self, place: Place, src: Local) {
        match place {
            Place::Local(var) => self.emit(Inst::Copy {
                dst: var.local,
                src,
            }),
            Place::Global(index, _) => self.emit(Inst::Store {
                global: GlobalId(index),
                src,
            }),
            Place::Field(view, field, ty) => self.write_field(view, field, ty, src),
        }
    }

    /// `++x`, `--x`, `x++`, `x--`.
    fn step(&mut self, target: &Node, add: bool, prefix: bool) -> Ex {
        let Some(place) = self.place(target) else {
            return Ex::Error;
        };
        let ty = place.ty();
        if !ty.is_numeric() {
            let op = if add { "++" } else { "--" };
            return self.bad_operands(op, type_name(Some(ty)), target);
        }
        let old = self.read(place);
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
        self.write(place, new);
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
        let Some(v) = self.value(operand) else {
            return Ex::Error;
        };
        let text = self.cx.text(op).to_owned();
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
        let a = self.value(lhs);
        let b = self.value(rhs);
        match (a, b) {
            (Some(a), Some(b)) => self.arith(&op, a, b, node),
            _ => Ex::Error,
        }
    }

    /// `a op b` for every operator but the short-circuit ones.
    fn arith(&mut self, op: &str, a: Val, b: Val, node: &Node) -> Ex {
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
            self.cx.error(
                &BEYOND_L1,
                &[("feature", "The ** operator on float and double".to_owned())],
                node.start,
                node.end,
            );
            return Ex::Error;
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

    fn compare(&mut self, op: &str, a: Val, b: Val, node: &Node, operands: &str) -> Ex {
        let cmp = match op {
            "==" => CmpOp::Eq,
            "!=" | "^^" | "xor" => CmpOp::Ne,
            "<" => CmpOp::Lt,
            "<=" => CmpOp::Le,
            ">" => CmpOp::Gt,
            ">=" => CmpOp::Ge,
            _ => return self.bad_operands(op, operands, node),
        };
        let logical = matches!(op, "^^" | "xor");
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
        let x = self.value(then_node);
        let then_end = self.current_block();
        self.switch_to(otherwise);
        let y = self.value(else_node);
        let else_end = self.current_block();
        let ty = match (x, y) {
            (Some(x), Some(y)) => {
                let ty = common(operand(x), operand(y));
                if ty.is_none() {
                    let found = format!("{} and {}", type_name(Some(x.ty)), type_name(Some(y.ty)));
                    self.cx.mismatch("one type for both sides", &found, node);
                }
                ty
            }
            _ => None,
        };
        let result = ty.map(|ty| self.temp(ty));
        for (side, block) in [(x, then_end), (y, else_end)] {
            self.switch_to(block);
            if let (Some(v), Some(ty), Some(result)) = (side, ty, result) {
                let src = self.convert(v, ty);
                self.emit(Inst::Copy { dst: result, src });
            }
            self.terminate(Terminator::Jump(atlas_lang::ir::BlockId(end as u32)));
        }
        self.switch_to(end);
        match (ty, result) {
            (Some(ty), Some(result)) => val(ty, result),
            _ => Ex::Error,
        }
    }

    fn assign(&mut self, node: &Node) -> Ex {
        let op = operator(self, node);
        let parts: Vec<&Node> = node.nodes().collect();
        let [lhs, rhs] = parts.as_slice() else {
            return Ex::Error;
        };
        let place = self.place(lhs);
        let old = place.filter(|_| op != "=").map(|p| self.read(p));
        let value = self.value(rhs);
        let (Some(place), Some(value)) = (place, value) else {
            return Ex::Error;
        };
        let ty = place.ty();
        let value = match (op.strip_suffix('='), old) {
            (Some(binary), Some(old)) if !binary.is_empty() => {
                let current = Val {
                    ty,
                    local: old,
                    constant: None,
                };
                match self.arith(binary, current, value, node) {
                    Ex::Val(v) => v,
                    _ => return Ex::Error,
                }
            }
            _ => value,
        };
        let Some(src) = self.coerce(value, ty, rhs) else {
            return Ex::Error;
        };
        self.write(place, src);
        val(ty, src)
    }

    fn call(&mut self, node: &Node) -> Ex {
        let (Some(callee), Some(list)) = (node.nodes().next(), node.child(N::ArgList)) else {
            return Ex::Error;
        };
        let args: Vec<&Node> = list.nodes().filter_map(|a| a.nodes().next()).collect();
        if callee.kind == N::Type {
            return self.conversion(callee, &args, list);
        }
        let Some(token) = callee.token(T::Ident) else {
            return Ex::Error;
        };
        let name = self.cx.text(token);
        let index = match self.lookup(name) {
            Lookup::File(Symbol::Function(index)) => Some(index),
            Lookup::Undefined => {
                if let Some(ex) = self.host_call(name, &args, list) {
                    return ex;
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
            locals.push(self.value_as(arg, *ty));
        }
        let Some(locals) = locals.into_iter().collect::<Option<Vec<_>>>() else {
            return Ex::Error;
        };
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
        let Some((to, _)) = self.cx.value_type(callee) else {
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
