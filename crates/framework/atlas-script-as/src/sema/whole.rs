//! Values of several numbers (ASL-6): `Vec2`, `Vec3`, `Vec4` and `Color`. The IR has one local
//! for each number, so an operation on a value is the same operation on each of its numbers, in
//! their order, and the machine knows nothing of them.

use atlas_lang::ir::{Inst, Local};
use atlas_lang::{BinOp, CmpOp, Type, UnOp};
use atlas_script::{ValueType, MAX_PARTS};

use super::body::Body;
use super::expr::{comparison, Ex, Val};
use super::rules::{implicit, type_name, Ty};
use crate::errors::ARGUMENT_COUNT;
use crate::syntax::Node;

/// A value of several numbers, each in a local.
#[derive(Clone, Copy)]
pub(super) struct Whole {
    pub(super) of: &'static ValueType,
    /// The local of each number; those past the last one are not used.
    pub(super) at: [Local; MAX_PARTS],
}

/// A value: one number (or flag, or text), or several.
#[derive(Clone, Copy)]
pub(super) enum Item {
    One(Val),
    Whole(Whole),
}

impl Whole {
    /// A value of the type `of` whose number `i` is in the local `at(i)`.
    pub(super) fn of(of: &'static ValueType, mut at: impl FnMut(usize) -> Local) -> Self {
        let mut slots = [Local(0); MAX_PARTS];
        for (i, slot) in slots.iter_mut().take(of.parts.len()).enumerate() {
            *slot = at(i);
        }
        Self { of, at: slots }
    }
}

impl Item {
    pub(super) fn one(ty: Type, local: Local) -> Self {
        Self::One(Val {
            ty,
            local,
            constant: None,
        })
    }

    pub(super) fn ty(&self) -> Ty {
        match self {
            Self::One(v) => Ty::One(v.ty),
            Self::Whole(whole) => Ty::Whole(whole.of),
        }
    }

    /// The local of each of its numbers.
    pub(super) fn slots(&self) -> &[Local] {
        match self {
            Self::One(v) => std::slice::from_ref(&v.local),
            Self::Whole(whole) => &whole.at[..whole.of.parts.len()],
        }
    }
}

impl From<Item> for Ex {
    fn from(item: Item) -> Self {
        match item {
            Item::One(v) => Self::Val(v),
            Item::Whole(whole) => Self::Whole(whole),
        }
    }
}

impl Body<'_, '_> {
    /// An expression that must have a value, of one number or of several.
    pub(super) fn item(&mut self, node: &Node) -> Option<Item> {
        match self.expr(node) {
            Ex::Val(v) => Some(Item::One(v)),
            Ex::Whole(whole) => Some(Item::Whole(whole)),
            Ex::Void => {
                self.cx.mismatch("a value", "void", node);
                None
            }
            Ex::Error => None,
        }
    }

    /// An expression that must have a value of type `to`; one number is converted as
    /// [`value_as`](Self::value_as) does, a value of several never is.
    pub(super) fn item_as(&mut self, node: &Node, to: Ty) -> Option<Item> {
        let item = self.item(node)?;
        self.fitted(item, to, node)
    }

    /// `item` as a value of type `to`; `None` after reporting.
    pub(super) fn fitted(&mut self, item: Item, to: Ty, node: &Node) -> Option<Item> {
        match (item, to) {
            (Item::One(v), Ty::One(ty)) => Some(Item::one(ty, self.coerce(v, ty, node)?)),
            (Item::Whole(whole), Ty::Whole(of)) if whole.of == of => Some(item),
            _ => {
                self.cx.mismatch(to.name(), item.ty().name(), node);
                None
            }
        }
    }

    /// `Vec3(x, y, z)`, each number converted as an argument is, or a copy, `Vec3(v)`. The
    /// numbers are read here: a variable among them may change before the value is used.
    pub(super) fn construct(
        &mut self,
        of: &'static ValueType,
        args: &[&Node],
        list: &Node,
    ) -> Option<Whole> {
        let mut at = Vec::new();
        if args.len() == of.parts.len() {
            for arg in args {
                at.push(self.value_as(arg, of.part));
            }
        } else {
            let mut items = args.iter().map(|arg| self.item(arg)).collect::<Vec<_>>();
            if let ([arg], Some(Some(item @ Item::Whole(_)))) = (args, items.pop()) {
                let copy = self.fitted(item, Ty::Whole(of), arg)?;
                return Some(Whole::of(of, |i| self.held(copy.slots()[i])));
            }
            let words = [
                ("name", of.name.to_owned()),
                ("expected", of.parts.len().to_string()),
                ("found", args.len().to_string()),
            ];
            self.cx.error(&ARGUMENT_COUNT, &words, list.start, list.end);
            return None;
        }
        let at = at.into_iter().collect::<Option<Vec<_>>>()?;
        Some(Whole::of(of, |i| self.held(at[i])))
    }

    /// `a op b` for every operator but the short-circuit ones.
    pub(super) fn operate(&mut self, op: &str, a: Item, b: Item, node: &Node) -> Ex {
        let bin = match op {
            "+" => Some(BinOp::Add),
            "-" => Some(BinOp::Sub),
            "*" => Some(BinOp::Mul),
            "/" => Some(BinOp::Div),
            _ => None,
        };
        let scales = |v: Val, of: &ValueType| implicit(v.ty, of.part, v.constant);
        match (a, b, bin) {
            (Item::One(a), Item::One(b), _) => return self.arith(op, a, b, node),
            (Item::Whole(a), Item::Whole(b), Some(bin @ (BinOp::Add | BinOp::Sub)))
                if a.of == b.of =>
            {
                return self.each(bin, a.of, a.at, b.at);
            }
            (Item::Whole(a), Item::Whole(b), None) if a.of == b.of => {
                if let Some(cmp @ (CmpOp::Eq | CmpOp::Ne)) = comparison(op) {
                    return self.equal(cmp, a, b);
                }
            }
            (Item::Whole(a), Item::One(b), Some(bin @ (BinOp::Mul | BinOp::Div)))
                if scales(b, a.of) =>
            {
                let by = self.convert(b, a.of.part);
                return self.each(bin, a.of, a.at, [by; MAX_PARTS]);
            }
            (Item::One(a), Item::Whole(b), Some(bin @ BinOp::Mul)) if scales(a, b.of) => {
                let by = self.convert(a, b.of.part);
                return self.each(bin, b.of, [by; MAX_PARTS], b.at);
            }
            _ => {}
        }
        let operands = format!("{} and {}", a.ty().name(), b.ty().name());
        self.bad_operands(op, &operands, node)
    }

    /// The value of `a op b` for each number.
    fn each(
        &mut self,
        op: BinOp,
        of: &'static ValueType,
        a: [Local; MAX_PARTS],
        b: [Local; MAX_PARTS],
    ) -> Ex {
        Ex::Whole(Whole::of(of, |i| {
            let dst = self.temp(of.part);
            self.emit(Inst::Binary {
                op,
                ty: of.part,
                dst,
                a: a[i],
                b: b[i],
            });
            dst
        }))
    }

    /// `-v`.
    pub(super) fn negated(&mut self, v: Whole) -> Ex {
        Ex::Whole(Whole::of(v.of, |i| {
            let dst = self.temp(v.of.part);
            self.emit(Inst::Unary {
                op: UnOp::Neg,
                ty: v.of.part,
                dst,
                src: v.at[i],
            });
            dst
        }))
    }

    /// `==` when every number is equal, `!=` when one is not: the first pair that decides ends
    /// it.
    fn equal(&mut self, op: CmpOp, a: Whole, b: Whole) -> Ex {
        let result = self.temp(Type::Bool);
        let end = self.new_block();
        for i in 0..a.of.parts.len() {
            if i > 0 {
                let next = self.new_block();
                if op == CmpOp::Eq {
                    self.branch(result, next, end);
                } else {
                    self.branch(result, end, next);
                }
                self.switch_to(next);
            }
            self.emit(Inst::Compare {
                op,
                ty: a.of.part,
                dst: result,
                a: a.at[i],
                b: b.at[i],
            });
        }
        self.jump(end);
        self.switch_to(end);
        Item::one(Type::Bool, result).into()
    }

    /// An expression that must have a value of one number (or flag, or text).
    pub(super) fn value(&mut self, node: &Node) -> Option<Val> {
        match self.item(node)? {
            Item::One(v) => Some(v),
            Item::Whole(whole) => {
                self.cx.mismatch("a single value", whole.of.name, node);
                None
            }
        }
    }

    /// An expression that must have a value of type `to` (implicitly converted).
    pub(super) fn value_as(&mut self, node: &Node, to: Type) -> Option<Local> {
        match self.item(node)? {
            Item::One(v) => self.coerce(v, to, node),
            Item::Whole(whole) => {
                self.cx.mismatch(type_name(Some(to)), whole.of.name, node);
                None
            }
        }
    }
}
