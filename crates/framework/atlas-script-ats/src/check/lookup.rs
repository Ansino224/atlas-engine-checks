//! What a name stands for: a value of the function, a constant, a shared value, the length of the
//! step, and the fields of a component.

use atlas_core::Applicability;
use atlas_lang::Type;

use super::names::guess;
use super::{Checker, Declared, Local, Place};
use crate::errors::{NOT_READ, NO_FIELD, NO_STEP, UNKNOWN_NAME};
use crate::syntax::{Node, NodeKind as N};
use crate::tree::{Expr, Keep, Kind, Ty};

impl<'a> Checker<'a> {
    /// What `name` means inside the function that is read.
    pub(super) fn local(&self, name: &str) -> Option<Local> {
        self.scopes.iter().find_map(|s| s.get(name)).map(|n| n.0)
    }

    /// The value of a name alone.
    pub(super) fn named(&mut self, node: &'a Node) -> Option<Expr> {
        let name = self.text_of(node);
        let line = self.line_of(node);
        match self.local(name) {
            Some(Local::Slot(slot, _)) => {
                let ty = self.now.slots.get(slot)?.0;
                if ty == Ty::Nothing {
                    return None;
                }
                return Some(Expr::new(Kind::Slot(slot), ty, line));
            }
            Some(Local::View(_)) => {
                self.not_built("a component as a value", "ATS-3", node);
                return None;
            }
            None => {}
        }
        match self.file.get(name).map(|n| n.0) {
            Some(Declared::Constant(index)) => {
                let (ty, value) = self.constant(index)?;
                return Some(Expr::new(Kind::Const(value), ty, line));
            }
            Some(Declared::Shared(index)) => {
                if matches!(self.place, Place::Before(_)) {
                    return self.only_while_running(format!("`{name}`"), node);
                }
                if self.broken.contains(&index) {
                    return None;
                }
                let keep = self.out.shared.get(index)?.keep;
                return Some(widened(Kind::Shared(index), keep, line));
            }
            Some(Declared::Function(_) | Declared::System) => {
                self.not_built("a function as a value", "ATS-16", node);
                return None;
            }
            None => {}
        }
        if name == "dt" {
            if matches!(self.place, Place::Before(_)) {
                return self.only_while_running("`dt`".to_owned(), node);
            }
            if !self.in_system() {
                self.say(&NO_STEP, &[], node);
                return None;
            }
            let kind = Kind::Engine {
                import: "dt".to_owned(),
                args: Vec::new(),
                ret: Some(Type::F64),
            };
            return Some(Expr::new(kind, Ty::Time, line));
        }
        if name == "entity" {
            self.not_built("`entity` as a value", "ATS-3", node);
            return None;
        }
        self.unknown(node);
        None
    }

    /// Says that nothing has the name `node`, with the nearest name in reach.
    pub(super) fn unknown(&mut self, node: &Node) {
        let name = self.text_of(node);
        let inside = self.scopes.iter().flat_map(|s| s.keys());
        let short = super::names::SHORT.iter().map(|(short, _)| short);
        let known = inside.chain(self.file.keys()).chain(short).copied();
        let (text, one) = guess(name, known.chain(super::names::ROUNDS));
        let args = [("name", format!("`{name}`")), ("guess", text)];
        if let Some(one) = one {
            let fix = (node.start, node.end, one);
            self.say_with_fix(&UNKNOWN_NAME, &args, node, fix);
        } else {
            self.say(&UNKNOWN_NAME, &args, node);
        }
    }

    // Fields.

    /// The words after the first in `m.at.x`, up to the first that is no member, and how many.
    fn members(&self, node: &'a Node) -> Vec<&'a str> {
        let members = node.nodes().skip(1).take_while(|n| n.kind == N::Member);
        members
            .filter_map(|m| m.tokens().nth(1))
            .map(|t| self.word(t))
            .collect()
    }

    /// The field that all of `m.at.x` names: its path and its type.
    pub(super) fn whole_path(&mut self, view: usize, node: &'a Node) -> Option<(String, Type)> {
        let (used, path, ir) = self.path(view, node)?;
        if used + 1 == node.nodes().count() {
            return Some((path, ir));
        }
        let owner = format!("`{path}`");
        self.no_field(&owner, node, used + 1, &[]);
        None
    }

    /// The field the first members of `m.at.x` name: how many of them, the path and the type.
    pub(super) fn path(&mut self, view: usize, node: &'a Node) -> Option<(usize, String, Type)> {
        let members = self.members(node);
        let component = self.views.get(view)?.component?;
        for used in 1..=members.len() {
            let path = members.get(..used)?.join(".");
            if let Some(field) = component.field(&path) {
                return Some((used, path, field.ty));
            }
        }
        let name = &component.name;
        // The deepest group of fields that is there, for a message about what comes after it.
        let mut at = 0;
        while at < members.len() && component.is_struct(&members[..=at].join(".")) {
            at += 1;
        }
        let group = members[..at].join(".");
        if at == members.len() {
            let what = if group.is_empty() {
                "a component as a value"
            } else {
                "a value of several numbers"
            };
            let package = if group.is_empty() { "ATS-3" } else { "ATS-4" };
            self.not_built(what, package, node);
            return None;
        }
        let path = members[..=at].join(".");
        let full = format!("{name}.{path}");
        if let Some(kept) = self.bindings.unbound().iter().find(|u| u.path == full) {
            let args = [
                ("field", format!("`{full}`")),
                ("reason", kept.reason.clone()),
            ];
            self.say(&NOT_READ, &args, node);
            return None;
        }
        let before = if group.is_empty() {
            String::new()
        } else {
            format!("{group}.")
        };
        let next = |f: &'a atlas_script::BoundField| {
            let rest = f.path.strip_prefix(before.as_str())?;
            rest.split('.').next()
        };
        let known: Vec<&str> = component.fields.iter().filter_map(next).collect();
        let owner = if group.is_empty() {
            format!("`{name}`")
        } else {
            format!("`{name}.{group}`")
        };
        self.no_field(&owner, node, at + 1, &known);
        None
    }

    /// Says that `owner` has nothing with the name of the part `at` of `node`.
    pub(super) fn no_field(&mut self, owner: &str, node: &Node, at: usize, known: &[&str]) {
        let Some(token) = node.nodes().nth(at).and_then(|m| m.tokens().nth(1)) else {
            return;
        };
        let name = self.word(token);
        let (text, one) = guess(name, known.iter().copied());
        let args = [
            ("owner", owner.to_owned()),
            ("name", format!("`{name}`")),
            ("guess", text),
        ];
        let fix = one.map(|one| {
            let title = format!("Write `{one}`");
            let how = Applicability::Maybe;
            self.said.fix(&title, how, token.start, token.end, one)
        });
        if let Some(d) = self.said.say(&NO_FIELD, &args, token.start, token.end) {
            d.fixes.extend(fix);
        }
    }

    /// The value of the field `path`.
    pub(super) fn field_value(
        &mut self,
        view: usize,
        path: &str,
        ir: Type,
        line: u32,
    ) -> Option<Expr> {
        let component = self.views.get(view)?.component?.name.clone();
        let field = self.field(&component, path, ir);
        Some(widened(Kind::Field(field), Keep::of(ir), line))
    }
}

/// What `kind` reads, in the type a program has for it.
pub(super) fn widened(kind: Kind, keep: Keep, line: u32) -> Expr {
    let ty = Ty::of(keep.ir);
    let value = Expr::new(kind, ty, line);
    if ty.ir() == keep.ir {
        value
    } else {
        value.into(ty, |x| Kind::Convert(ty.ir(), x))
    }
}
