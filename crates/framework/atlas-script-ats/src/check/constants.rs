//! `const` and the first value of a `shared var`: worked out while compiling by the machine that
//! runs the game, so the bits are the same.

use atlas_core::{AtlasError, Result};
use atlas_lang::Value;
use atlas_script::{Bindings, Does};
use atlas_vm::{Host, ImportSlot, Limits, Machine, Program};

use super::{Checker, Place};
use crate::errors::{CONSTANT_FAILS, NOT_CONSTANT, TOO_LARGE};
use crate::lower;
use crate::syntax::{Node, NodeKind as N};
use crate::tree::{Expr, Keep, Kind, Shared, Ty};

/// A `const` of the file.
pub(super) struct Constant<'a> {
    node: &'a Node,
    state: State,
}

#[derive(Clone, Debug)]
enum State {
    New,
    /// Its value is being worked out: whoever asks now is part of it.
    Open,
    Done(Option<(Ty, Value)>),
}

impl<'a> Constant<'a> {
    pub(super) fn new(node: &'a Node) -> Self {
        Self {
            node,
            state: State::New,
        }
    }
}

/// Answers the calls of a constant: those of the maths, which need no game.
struct Maths<'a> {
    bindings: &'a Bindings,
    imports: &'a [ImportSlot],
}

impl Host for Maths<'_> {
    fn call(&mut self, index: usize, args: &[Value]) -> Result<Option<Value>> {
        let import = self.imports.get(index);
        let call =
            import.and_then(|i| self.bindings.linked(&i.name, &i.params, i.ret).map(|c| c.0));
        match (call.map(|c| c.does), import) {
            (Some(Does::Maths(answer)), _) => answer(args).map(Some),
            (_, Some(import)) => Err(atlas_script::fault(&import.name, args)),
            _ => Err(AtlasError::Internal("a call without a name".to_owned())),
        }
    }
}

/// What `value` is.
fn work_out(name: &str, value: Expr, bindings: &Bindings) -> Result<Value> {
    if let Kind::Const(value) = value.kind {
        return Ok(value);
    }
    let program = Program::from_module(&lower::one_value(name, value))?;
    let mut host = Maths {
        bindings,
        imports: program.imports(),
    };
    let limits = Limits::default();
    let mut machine = Machine::new(&program, limits)?;
    let outcome = machine.call_with(name, &[], limits, &mut host)?;
    outcome
        .value
        .ok_or_else(|| AtlasError::Internal("a constant without a value".to_owned()))
}

/// What a refusal says, without where it was.
fn why(error: &AtlasError) -> String {
    match error {
        AtlasError::Coded(d) => {
            // The message of the machine names the function, which here is the constant.
            let what = d.args.iter().find(|(name, _)| name == "what");
            match what {
                Some((_, what)) if d.code == atlas_vm::errors::ARITHMETIC.code => what.clone(),
                _ => d.message.clone(),
            }
        }
        other => other.to_string(),
    }
}

impl<'a> Checker<'a> {
    pub(super) fn all_constants(&mut self) {
        for index in 0..self.constants.len() {
            self.constant(index);
        }
    }

    /// The type and the value of a constant; `None` when it has a message.
    pub(super) fn constant(&mut self, index: usize) -> Option<(Ty, Value)> {
        let constant = self.constants.get_mut(index)?;
        let node = constant.node;
        match std::mem::replace(&mut constant.state, State::Open) {
            State::New => {}
            State::Done(value) => {
                constant.state = State::Done(value.clone());
                return value;
            }
            State::Open => {
                let args = [
                    ("name", self.name(node)),
                    ("why", "it is part of its own value".to_owned()),
                ];
                self.say(&CONSTANT_FAILS, &args, node);
                return None;
            }
        }
        let wanted = match node.child(N::Type) {
            None => Some(None),
            Some(ty) => self.value_type(ty).map(Some),
        };
        let value = wanted.and_then(|wanted| self.before(node, wanted));
        if let Some(constant) = self.constants.get_mut(index) {
            constant.state = State::Done(value.clone());
        }
        value
    }

    fn name(&self, node: &Node) -> String {
        let name = super::name_of(node).map_or("", |t| self.word(t));
        format!("`{name}`")
    }

    /// The value of the declaration `node`, worked out now.
    fn before(&mut self, node: &'a Node, wanted: Option<Ty>) -> Option<(Ty, Value)> {
        let value = super::value_node(node)?;
        let name = self.name(node);
        let outside = std::mem::replace(&mut self.place, Place::Before(name.clone()));
        let found = match wanted {
            Some(wanted) => self.value_as(value, wanted, &name),
            None => self.value(value),
        };
        self.place = outside;
        self.worked_out(name, found?, value)
    }

    /// The type and the value of `found`, worked out now for `name`; a message at `value` when it
    /// has none.
    pub(super) fn worked_out(
        &mut self,
        name: String,
        found: Expr,
        value: &Node,
    ) -> Option<(Ty, Value)> {
        let ty = found.ty;
        match work_out(name.trim_matches('`'), found, self.bindings) {
            Ok(Value::F64(x)) if x.is_nan() => {
                let why = "it is the answer of a calculation that has none".to_owned();
                self.say(&CONSTANT_FAILS, &[("name", name), ("why", why)], value);
                None
            }
            Ok(done) => Some((ty, done)),
            Err(error) => {
                let args = [("name", name), ("why", why(&error))];
                self.say(&CONSTANT_FAILS, &args, value);
                None
            }
        }
    }

    /// Declares a `shared var`. Its value may use every constant, also one below it.
    pub(super) fn shared(&mut self, name: &str, node: &'a Node) {
        self.out.shared.push(Shared {
            name: name.to_owned(),
            keep: Keep::of(atlas_lang::Type::I64),
            value: Value::I64(0),
        });
        self.shared_nodes.push(node);
    }

    /// Works out the first values of the shared ones.
    pub(super) fn all_shared(&mut self) {
        for (index, node) in self.shared_nodes.clone().into_iter().enumerate() {
            match self.first_value(node) {
                Some((keep, value)) => {
                    if let Some(shared) = self.out.shared.get_mut(index) {
                        (shared.keep, shared.value) = (keep, value);
                    }
                }
                None => {
                    self.broken.insert(index);
                }
            }
        }
    }

    /// How a `shared var` or a field is kept, and what it starts with; `None` when it has a message.
    pub(super) fn first_value(&mut self, node: &'a Node) -> Option<(Keep, Value)> {
        let wanted = match node.child(N::Type) {
            None => None,
            Some(ty) => Some(self.kept_type(ty)?),
        };
        let (ty, value) = self.before(node, wanted.map(|w| w.0))?;
        let keep = wanted.and_then(|w| w.1).unwrap_or(Keep::of(ty.ir()));
        let kept = kept(&value, keep);
        if let (None, Value::I64(n)) = (&kept, value) {
            let ty = node
                .child(N::Type)
                .map_or(String::new(), |t| self.quoted(t));
            let args = [("number", format!("`{n}`")), ("type", ty)];
            self.say(&TOO_LARGE, &args, node);
        }
        Some((keep, kept?))
    }

    /// Says that `what` is not known before the game runs; `None` for the caller to give back.
    pub(super) fn only_while_running(&mut self, what: String, at: &Node) -> Option<Expr> {
        if let Place::Before(name) = &self.place {
            let args = [("name", name.clone()), ("what", what)];
            self.say(&NOT_CONSTANT, &args, at);
        }
        None
    }
}

/// `value` as `keep` holds it; `None` when it does not fit.
fn kept(value: &Value, keep: Keep) -> Option<Value> {
    use atlas_lang::Type;
    let Value::I64(n) = *value else {
        return Some(match (value, keep.ir) {
            (Value::F64(x), Type::F32) => Value::F32(*x as f32),
            _ => value.clone(),
        });
    };
    if let Some((from, span)) = keep.range {
        if u64::try_from(i128::from(n) - i128::from(from)).ok()? > span {
            return None;
        }
    }
    match keep.ir {
        Type::I32 => i32::try_from(n).ok().map(Value::I32),
        Type::U32 => u32::try_from(n).ok().map(Value::U32),
        _ => Some(value.clone()),
    }
}
