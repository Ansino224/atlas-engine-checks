//! Where a value is kept: a local, a module variable, a field of a component, or a member of one
//! of them. Reading or writing a member touches that number only, never the rest of its value.

use atlas_lang::ir::{GlobalId, Inst, Local};
use atlas_lang::Type;
use atlas_vm::errors::UNDECLARED_WRITE;

use super::body::{Binding, Body, Lookup};
use super::expr::{val, Ex};
use super::rules::Ty;
use super::whole::{Item, Whole};
use super::Symbol;
use crate::errors::{BEYOND_L1, NOT_ASSIGNABLE, UNDEFINED_NAME};
use crate::syntax::{Node, NodeKind as N};
use crate::token::TokenKind as T;

/// Something that is kept. The numbers of one value are neighbours in each of the three.
#[derive(Clone, Copy)]
pub(super) struct Place {
    pub(super) root: Root,
    pub(super) ty: Ty,
    pub(super) constant: bool,
}

/// The first number of a place.
#[derive(Clone, Copy)]
pub(super) enum Root {
    Local(Local),
    Global(u32),
    /// A field of a declared component: the view and the field's index in its component.
    Field(usize, usize),
}

impl Root {
    fn at(self, i: usize) -> Self {
        match self {
            Self::Local(Local(first)) => Self::Local(Local(first + i as u32)),
            Self::Global(first) => Self::Global(first + i as u32),
            Self::Field(view, first) => Self::Field(view, first + i),
        }
    }
}

impl Body<'_, '_> {
    /// The place a name or a member names: `Some(None)` for what is kept nowhere (the result of
    /// an operator or a call), `None` after reporting.
    #[expect(clippy::option_option, reason = "kept nowhere is not an error")]
    fn locate(&mut self, node: &Node) -> Option<Option<Place>> {
        match node.kind {
            N::Paren => self.locate(node.nodes().next()?),
            N::Member => {
                if let Some(view) = self.view_of(node) {
                    return self.field_ref(node, view).map(Some);
                }
                let Some(whole) = self.locate(node.nodes().next()?)? else {
                    return Some(None);
                };
                let (i, part) = self.part(whole.ty, node)?;
                Some(Some(Place {
                    root: whole.root.at(i),
                    ty: Ty::One(part),
                    ..whole
                }))
            }
            N::Name => {
                let name = self.cx.text(node.token(T::Ident)?);
                match self.lookup(name) {
                    Lookup::Local(Binding::Var(var)) => Some(Some(Place {
                        root: Root::Local(var.local),
                        ty: var.ty,
                        constant: var.constant,
                    })),
                    Lookup::File(Symbol::Global(index)) => {
                        let global = &self.cx.globals[index];
                        Some(Some(Place {
                            root: Root::Global(global.first),
                            ty: global.ty,
                            constant: global.constant,
                        }))
                    }
                    Lookup::Local(Binding::Poisoned) | Lookup::File(Symbol::Poisoned) => None,
                    Lookup::Undefined => {
                        self.undefined(node, name);
                        None
                    }
                    _ => Some(None),
                }
            }
            _ => Some(None),
        }
    }

    /// The component at the start of a chain of members (`m` of `m.offset.x`).
    fn view_of(&self, node: &Node) -> Option<usize> {
        let mut at = node;
        while at.kind == N::Member {
            at = at.nodes().next()?;
        }
        let name = at.token(T::Ident).filter(|_| at.kind == N::Name)?;
        match self.lookup(self.cx.text(name)) {
            Lookup::Local(Binding::View(view)) => Some(view),
            _ => None,
        }
    }

    /// The number a member names in a value of the type `of`: its place and its type.
    fn part(&mut self, of: Ty, member: &Node) -> Option<(usize, Type)> {
        let token = member.token(T::Ident)?;
        let name = self.cx.text(token);
        let Ty::Whole(of) = of else {
            let feature = [("feature", "Member access".to_owned())];
            self.cx
                .error(&BEYOND_L1, &feature, member.start, member.end);
            return None;
        };
        let found = of.parts.iter().position(|part| *part == name);
        if found.is_none() {
            let name = [("name", format!("{}.{name}", of.name))];
            self.cx
                .error(&UNDEFINED_NAME, &name, token.start, token.end);
        }
        found.map(|i| (i, of.part))
    }

    /// The value of a variable, of a field or of a member of any value.
    pub(super) fn kept(&mut self, node: &Node) -> Ex {
        let Some(found) = self.locate(node) else {
            return Ex::Error;
        };
        if let Some(place) = found {
            return self.read(place).into();
        }
        let of = node.nodes().next().and_then(|inner| self.item(inner));
        let Some(of) = of else {
            return Ex::Error;
        };
        match (self.part(of.ty(), node), of) {
            (Some((i, part)), Item::Whole(whole)) => val(part, whole.at[i]),
            _ => Ex::Error,
        }
    }

    /// The place a node names, for an assignment; `None` after reporting.
    pub(super) fn place(&mut self, node: &Node) -> Option<Place> {
        let what = match node.kind {
            N::Name => format!("`{}`", self.cx.text(node.token(T::Ident)?)),
            N::Member => "A member of a constant or of a value that no variable holds".to_owned(),
            _ => "This expression".to_owned(),
        };
        match self.locate(node)? {
            Some(place) if !place.constant => self.writable(place, node),
            _ => {
                let what = [("what", what)];
                self.cx.error(&NOT_ASSIGNABLE, &what, node.start, node.end);
                None
            }
        }
    }

    /// `place`, unless it is a field of a component the entry only reads.
    fn writable(&mut self, place: Place, node: &Node) -> Option<Place> {
        let Root::Field(view, _) = place.root else {
            return Some(place);
        };
        let declared = &self.cx.views[view];
        if declared.write {
            return Some(place);
        }
        let script = self.cx.tree.file.clone();
        let args = [
            ("script", script),
            ("component", declared.component.clone()),
        ];
        self.cx
            .error(&UNDECLARED_WRITE, &args, node.start, node.end);
        None
    }

    pub(super) fn read(&mut self, place: Place) -> Item {
        match place.ty {
            Ty::One(ty) => Item::one(ty, self.read_number(place.root, ty)),
            Ty::Whole(of) => Item::Whole(Whole::of(of, |i| {
                self.read_number(place.root.at(i), of.part)
            })),
        }
    }

    fn read_number(&mut self, root: Root, ty: Type) -> Local {
        match root {
            Root::Local(local) => local,
            Root::Global(index) => {
                let dst = self.temp(ty);
                self.emit(Inst::Load {
                    dst,
                    global: GlobalId(index),
                });
                dst
            }
            Root::Field(view, field) => self.read_field(view, field, ty),
        }
    }

    /// Writes `src`, which has the type of `place`.
    pub(super) fn write(&mut self, place: Place, src: &Item) {
        for (i, &src) in src.slots().iter().enumerate() {
            match place.root.at(i) {
                Root::Local(dst) => self.emit(Inst::Copy { dst, src }),
                Root::Global(index) => self.emit(Inst::Store {
                    global: GlobalId(index),
                    src,
                }),
                Root::Field(view, field) => self.write_field(view, field, place.ty.part(), src),
            }
        }
    }
}
