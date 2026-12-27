//! The lines of a function: what each one stores, and where the program goes from it.

use std::collections::BTreeMap;

use super::{name_of, Checker, Declared, Local, Made, Place, ReadView};
use crate::errors::{DOES_NOT_CHANGE, OTHER_RETURN, READ_ONLY};
use crate::syntax::{Node, NodeKind as N};
use crate::token::TokenKind as T;
use crate::tree::{Do, Expr, Keep, Kind, Stmt, Ty};

/// What an assignment changes.
enum Target {
    Slot(usize, Ty),
    Shared(usize),
    Field(usize, Keep, String),
}

impl<'a> Checker<'a> {
    /// The lines of a block, with names of their own.
    pub(super) fn block(&mut self, node: &'a Node) -> Vec<Stmt> {
        self.scopes.push(BTreeMap::new());
        let mut lines = Vec::new();
        for node in node.nodes() {
            let line = self.line_of(node);
            if let Some(kind) = self.statement(node) {
                lines.push(Stmt { kind, line });
            }
        }
        self.scopes.pop();
        lines
    }

    fn statement(&mut self, node: &'a Node) -> Option<Do> {
        match node.kind {
            N::Let | N::Var => self.binding(node),
            N::Assign => self.assign(node),
            N::Return => Some(self.returns(node)),
            N::Stop => Some(Do::Stop),
            N::Skip => Some(Do::Skip),
            N::Expression => {
                let call = node.nodes().next()?;
                self.expr(call).map(Do::Call)
            }
            N::If => {
                let (mut arms, mut other) = (Vec::new(), Vec::new());
                let mut condition = None;
                for part in node.nodes() {
                    if part.kind != N::Block {
                        condition = Some(self.condition(part));
                        continue;
                    }
                    let body = self.block(part);
                    match condition.take() {
                        Some(Some(condition)) => arms.push((condition, body)),
                        // Its message is out; the ways through the lines still count.
                        Some(None) => {
                            let line = self.line_of(part);
                            let unknown = Kind::Const(atlas_lang::Value::Bool(true));
                            arms.push((Expr::new(unknown, Ty::Bool, line), body));
                        }
                        None => other = body,
                    }
                }
                Some(Do::If(arms, other))
            }
            N::While => {
                let condition = node.nodes().next().and_then(|n| self.condition(n));
                let body = self.block(node.child(N::Block)?);
                Some(Do::While(condition?, body))
            }
            N::For => self.for_each(node),
            _ => None,
        }
    }

    fn binding(&mut self, node: &'a Node) -> Option<Do> {
        let token = name_of(node)?;
        let wanted = match node.child(N::Type) {
            None => Ok(None),
            Some(ty) => self.value_type(ty).map(Some).ok_or(()),
        };
        let value = super::value_node(node)?;
        let value = match wanted {
            Ok(Some(wanted)) => {
                let name = format!("`{}`", self.word(token));
                // The name is known even when its value has a message.
                let value = self.value_as(value, wanted, &name);
                (wanted, value)
            }
            Ok(None) => {
                let value = self.value(value);
                (value.as_ref().map_or(Ty::Nothing, |v| v.ty), value)
            }
            Err(()) => (Ty::Nothing, None),
        };
        let (ty, value) = value;
        let made = if node.kind == N::Var {
            Made::Var
        } else {
            Made::Let
        };
        let slot = self.slot(ty, self.word(token));
        self.bind(token, Local::Slot(slot, made));
        Some(Do::Set(slot, value?))
    }

    fn slot(&mut self, ty: Ty, name: &str) -> usize {
        self.now.slots.push((ty, name.to_owned()));
        self.now.slots.len() - 1
    }

    fn assign(&mut self, node: &'a Node) -> Option<Do> {
        let mut parts = node.nodes();
        let (place, value) = (parts.next()?, parts.next()?);
        let sign = node.tokens().next()?;
        let target = self.target(place, node);
        let what = match &target {
            Some(Target::Field(_, _, name)) => name.clone(),
            _ => self.quoted(place),
        };
        let ty = match &target {
            Some(Target::Slot(_, ty)) => Some(*ty),
            Some(Target::Shared(shared)) => {
                let keep = self.out.shared.get(*shared).map(|s| s.keep);
                keep.map(|keep| Ty::of(keep.ir))
            }
            Some(Target::Field(_, keep, _)) => Some(Ty::of(keep.ir)),
            None => None,
        };
        let value = if sign.kind == T::Assign {
            match ty {
                Some(ty) => self.value_as(value, ty, &what),
                None => self.value(value),
            }
        } else {
            let before = ty.and_then(|_| self.value(place));
            let by = self.value_or_whole(value);
            let made = self.operation(sign, (before?, place), (by?, value), node)?;
            self.as_type(made, ty?, node, &what)
        }?;
        let target = target?;
        Some(match target {
            Target::Slot(slot, _) => Do::Set(slot, value),
            Target::Shared(shared) => self.store(shared, value, what)?,
            Target::Field(field, keep, _) => Do::SetField(field, keep_as(value, keep, what)),
        })
    }

    /// The line that gives the shared value `shared`, `what` for a message, the value `value`.
    pub(super) fn store(&self, shared: usize, value: Expr, what: String) -> Option<Do> {
        let keep = self.out.shared.get(shared)?.keep;
        let value = if Ty::of(keep.ir) == Ty::Float && !value.is_a_number() {
            value.into(Ty::Float, |value| Kind::Number {
                value,
                what: what.clone(),
            })
        } else {
            value
        };
        Some(Do::SetShared(shared, keep_as(value, keep, what)))
    }

    /// The place an assignment changes; a message when nothing may change it.
    fn target(&mut self, place: &'a Node, whole: &'a Node) -> Option<Target> {
        let root = if place.kind == N::Postfix {
            place.nodes().next()?
        } else {
            place
        };
        let name = self.text_of(root);
        let local = self.local(name);
        if place.kind == N::Postfix {
            if matches!(local, Some(Local::View(_))) || self.of_entity(place).is_some() {
                let view = self.viewed(place)?;
                let (path, ir) = self.whole_path(view, place)?;
                let view = self.views.get_mut(view)?;
                // The place of the entity is written because a line writes it.
                view.write |= view.node.is_none();
                let ReadView {
                    node,
                    write,
                    component,
                } = *view;
                let component = component?.name.clone();
                if let (false, Some(node)) = (write, node) {
                    let uses = if node.kind == N::Uses { "uses " } else { "" };
                    let asks = self.text_of(node);
                    let asks = asks.strip_prefix(uses).unwrap_or(asks).trim_start();
                    let instead = format!("{uses}var {asks}");
                    let at = node.end - asks.len();
                    let args = [
                        ("component", format!("`{component}`")),
                        ("instead", format!("`{instead}`")),
                    ];
                    let fix = (at, at, "var ");
                    self.say_with_fix(&READ_ONLY, &args, whole, fix);
                    return None;
                }
                let name = format!("`{component}.{path}`");
                let field = self.field(&component, &path, ir);
                return Some(Target::Field(field, Keep::of(ir), name));
            }
        } else if let Some(Local::Slot(slot, made)) = local {
            if made == Made::Var {
                let ty = self.now.slots.get(slot)?.0;
                return Some(Target::Slot(slot, ty));
            }
            self.fixed(name, made, whole);
            return None;
        } else if let Some(Local::State(shared)) = local {
            return (!self.broken.contains(&shared)).then_some(Target::Shared(shared));
        } else if let Some((Declared::Shared(shared), _)) = self.file.get(name) {
            let known = !self.broken.contains(shared);
            return known.then_some(Target::Shared(*shared));
        }
        // It is read as a value first: an unknown name has a message of its own.
        self.value(place)?;
        let args = [
            ("name", self.quoted(place)),
            ("why", "is no place that keeps a value".to_owned()),
            ("instead", "Store it in a `var`".to_owned()),
        ];
        self.say(&DOES_NOT_CHANGE, &args, whole);
        None
    }

    /// Says why the value `name` does not change.
    fn fixed(&mut self, name: &str, made: Made, at: &'a Node) {
        let place = self.scopes.iter().find_map(|s| s.get(name)).map(|n| n.1);
        let start = place.unwrap_or(at.start);
        let line = self.line(start);
        let text = self.text.get(..start).unwrap_or("");
        let word = text.trim_end().strip_suffix("let").map(str::len);
        let (why, instead) = match made {
            Made::Parameter => (
                "is an argument".to_owned(),
                format!("Give it to a `var` first: `var next = {name}`"),
            ),
            Made::Count => (
                format!("is the count of the `for` on line {line}"),
                "Use `while` for a count that changes otherwise".to_owned(),
            ),
            Made::Let | Made::Var => (
                "was made with `let`".to_owned(),
                format!("Use `var {}` on line {line}", self.declared(start, name)),
            ),
        };
        let args = [
            ("name", format!("`{name}`")),
            ("why", why),
            ("instead", instead),
        ];
        match word {
            Some(word) if made == Made::Let => {
                let fix = (word, word + "let".len(), "var");
                self.say_with_fix(&DOES_NOT_CHANGE, &args, at, fix);
            }
            _ => self.say(&DOES_NOT_CHANGE, &args, at),
        }
    }

    /// The declaration of `name` at `start` as its line has it: `hp = 100`.
    fn declared(&self, start: usize, name: &str) -> &'a str {
        let line = self.text.get(start..).and_then(|t| t.lines().next());
        let line = line.unwrap_or("").trim_end();
        if line.contains('#') || line.len() < name.len() {
            return self.text.get(start..start + name.len()).unwrap_or("");
        }
        line
    }

    fn returns(&mut self, node: &'a Node) -> Do {
        let value = node.nodes().next();
        let name = self.now_name();
        match (self.now.ret, value) {
            (None, None) => Do::Return(None),
            (Some(ty), Some(value)) => {
                let what = format!("The answer of {name}");
                let value = self.value_as(value, ty, &what);
                // The way ends here, whatever became of its value.
                Do::Return(value)
            }
            (gives, value) => {
                let args = [
                    ("name", name),
                    ("gives", gives.map_or("nothing", Ty::a).to_owned()),
                    ("has", value.map_or("no value", |_| "a value").to_owned()),
                ];
                self.say(&OTHER_RETURN, &args, node);
                Do::Return(None)
            }
        }
    }

    fn for_each(&mut self, node: &'a Node) -> Option<Do> {
        let list = node.nodes().find(|n| n.kind != N::Block)?;
        let body = node.child(N::Block)?;
        let names = node.tokens().filter(|t| t.kind == T::Name);
        let range = list.nodes().next().filter(|first| {
            list.kind == N::Postfix
                && list.nodes().count() == 2
                && self.text_of(first) == "range"
                && list.child(N::Args).is_some()
        });
        let ends = match range {
            Some(_) if names.count() == 1 && node.token(T::Var).is_none() => self.range(list),
            _ => {
                self.not_built("`for` over anything but `range`", "ATS-7", list);
                None
            }
        };
        self.scopes.push(BTreeMap::new());
        let token = name_of(node)?;
        let slot = self.slot(Ty::Int, self.word(token));
        self.bind(token, Local::Slot(slot, Made::Count));
        let body = self.block(body);
        self.scopes.pop();
        let (from, to) = ends?;
        Some(Do::For(slot, from, to, body))
    }

    /// The first value and the one past the last of `range(n)` or `range(a, b)`.
    fn range(&mut self, call: &'a Node) -> Option<(Expr, Expr)> {
        let args: Vec<&Node> = call.child(N::Args)?.nodes().collect();
        let values = self.unnamed(&args)?;
        let line = self.line_of(call);
        let zero = Expr::new(Kind::Const(atlas_lang::Value::I64(0)), Ty::Int, line);
        let what = "An end of `range`";
        match values[..] {
            [to] => Some((zero, self.value_as(to, Ty::Int, what)?)),
            [from, to] => {
                let from = self.value_as(from, Ty::Int, what);
                let to = self.value_as(to, Ty::Int, what);
                Some((from?, to?))
            }
            _ => {
                self.count("range", "1 or 2 values", values.len(), call);
                None
            }
        }
    }

    /// Whether the lines that are read run in a step, and so have its length.
    pub(super) fn in_step(&self) -> bool {
        matches!(self.place, Place::System | Place::Tick)
    }
}

/// `value` in the IR type that `keep` has, refused when it does not fit.
pub(super) fn keep_as(value: Expr, keep: Keep, what: String) -> Expr {
    let ty = value.ty;
    if ty.ir() == keep.ir {
        return value;
    }
    let value = match (keep.range, &value.kind) {
        (Some((from, span)), Kind::Const(atlas_lang::Value::I64(n)))
            if u64::try_from(i128::from(*n) - i128::from(from)).is_ok_and(|n| n <= span) =>
        {
            value
        }
        (Some((from, span)), _) => value.into(ty, |value| Kind::Fits {
            value,
            from,
            span,
            what,
        }),
        (None, _) => value,
    };
    value.into(ty, |value| Kind::Convert(keep.ir, value))
}
