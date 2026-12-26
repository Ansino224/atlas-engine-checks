//! One function body: scopes, the blocks under construction, and the statements.
//!
//! Blocks are written in order; the current block is `None` after a jump or a return, and code
//! after that goes to a fresh block that nothing reaches. A block is reachable when a reachable
//! block jumps to it; structured control flow only jumps forward or back to a block already
//! reached, so this is known when the jump is written. Reachability gives the missing-return
//! check; every block left open at the end gets a return of zero (it is never run).

use std::collections::BTreeMap;

use atlas_lang::ir::{Block, BlockId, Function, Inst, Local, LocalInfo, Mark, Terminator};
use atlas_lang::{CmpOp, Type, Value};

use super::expr::Ex;
use super::rules::{fits, type_name, Ty};
use super::whole::Item;
use super::{Cx, Symbol, INIT};
use crate::errors::{ARGUMENT_COUNT, BAD_CASE, DUPLICATE, MISSING_RETURN, OUTSIDE_LOOP};
use crate::syntax::{Node, NodeKind as N};
use crate::token::TokenKind as T;
use atlas_script::is_entry;

/// A local variable.
#[derive(Clone, Copy)]
pub(super) struct Var {
    /// The first of its slots.
    pub(super) local: Local,
    pub(super) ty: Ty,
    pub(super) constant: bool,
}

/// What a local name refers to.
#[derive(Clone, Copy)]
pub(super) enum Binding {
    Var(Var),
    /// A component the system entry declares (an index into the declared views).
    View(usize),
    /// A variable whose declaration had an error: uses are not reported again.
    Poisoned,
}

/// What a name refers to, innermost first.
pub(super) enum Lookup {
    Local(Binding),
    File(Symbol),
    Undefined,
}

struct Building {
    insts: Vec<Inst>,
    marks: Vec<Mark>,
    term: Option<Terminator>,
}

impl Building {
    /// What comes next in the block is of this line.
    fn mark(&mut self, line: u32) {
        if self.marks.last().is_none_or(|m| m.line != line) {
            let at = self.insts.len() as u32;
            self.marks.push(Mark { at, line });
        }
    }
}

/// Where `break` and `continue` go.
struct Loop {
    exit: BlockId,
    next: Option<BlockId>,
}

pub(super) struct Body<'c, 't> {
    pub(super) cx: &'c mut Cx<'t>,
    ret: Option<Type>,
    locals: Vec<LocalInfo>,
    blocks: Vec<Building>,
    reachable: Vec<bool>,
    current: Option<usize>,
    scopes: Vec<BTreeMap<String, Binding>>,
    loops: Vec<Loop>,
    /// The line of the source (from 1) of the statement or expression being written.
    line: u32,
    /// Whether host functions can be called (not in the module initialiser).
    pub(super) host: bool,
}

impl<'c, 't> Body<'c, 't> {
    fn new(cx: &'c mut Cx<'t>, ret: Option<Type>) -> Self {
        let mut body = Self {
            cx,
            ret,
            locals: Vec::new(),
            blocks: Vec::new(),
            reachable: Vec::new(),
            current: Some(0),
            scopes: vec![BTreeMap::new()],
            loops: Vec::new(),
            line: 0,
            host: true,
        };
        body.new_block();
        body.reachable[0] = true;
        body
    }

    /// The IR of a function whose signature was collected.
    pub(super) fn function(cx: &'c mut Cx<'t>, decl: &Node, index: usize) -> Function {
        let signature = cx.signatures[index].clone();
        let mut body = Self::new(cx, signature.ret);
        body.enter_line(decl.first_byte());
        for (name, ty, constant) in &signature.params {
            let local = body.variable(*ty, name);
            if !name.is_empty() {
                let var = Var {
                    local,
                    ty: *ty,
                    constant: *constant,
                };
                body.scopes[0].insert(name.clone(), Binding::Var(var));
            }
        }
        let params = body.locals.len();
        if body.cx.bindings.is_some() && is_entry(&signature.name) {
            for (index, view) in body.cx.views.iter().enumerate() {
                if !view.name.is_empty() {
                    body.scopes[0].insert(view.name.clone(), Binding::View(index));
                }
            }
        }
        if let Some(block) = decl.child(N::Block) {
            for statement in block.nodes() {
                body.statement(statement);
            }
        }
        // What the end of the function writes is of its last line.
        body.enter_line(decl.end.saturating_sub(1));
        let at = decl.token(T::Ident).map(|t| (t.start, t.end));
        body.finish(signature.name, params, at)
    }

    /// The module initialiser: each module variable's initial value, in declaration order.
    pub(super) fn initialiser(cx: &'c mut Cx<'t>, inits: &[(&Node, usize)]) -> Function {
        let mut body = Self::new(cx, None);
        body.host = false;
        for &(declarator, index) in inits {
            body.enter_line(declarator.first_byte());
            let (ty, first) = (body.cx.globals[index].ty, body.cx.globals[index].first);
            if let Some(value) = body.initial_value(declarator, ty) {
                for (&src, global) in value.slots().iter().zip(first..) {
                    let global = atlas_lang::ir::GlobalId(global);
                    body.emit(Inst::Store { global, src });
                }
            }
        }
        body.finish(INIT.to_owned(), 0, None)
    }

    fn finish(mut self, name: String, params: usize, at: Option<(usize, usize)>) -> Function {
        if let (Some(current), Some(_)) = (self.current, self.ret) {
            if self.reachable[current] {
                let (start, end) = at.unwrap_or((0, 0));
                self.cx
                    .error(&MISSING_RETURN, &[("name", name.clone())], start, end);
            }
        }
        for b in 0..self.blocks.len() {
            if self.blocks[b].term.is_none() {
                self.blocks[b].mark(self.line);
                let value = self.ret.map(|ty| {
                    let local = self.local(ty, None);
                    self.blocks[b].insts.push(Inst::Const {
                        dst: local,
                        value: Value::zero(ty),
                    });
                    local
                });
                self.blocks[b].term = Some(Terminator::Return(value));
            }
        }
        Function {
            name,
            params: params as u32,
            ret: self.ret,
            locals: self.locals,
            blocks: self
                .blocks
                .into_iter()
                .map(|b| Block {
                    insts: b.insts,
                    marks: b.marks,
                    term: b.term.unwrap_or(Terminator::Return(None)),
                })
                .collect(),
        }
    }

    // ---- Locals, blocks and instructions.

    pub(super) fn local(&mut self, ty: Type, name: Option<&str>) -> Local {
        self.locals.push(LocalInfo {
            ty,
            name: name.map(str::to_owned),
        });
        Local(self.locals.len() as u32 - 1)
    }

    /// The slots of a variable, neighbours; the first one.
    fn variable(&mut self, ty: Ty, name: &str) -> Local {
        let first = self.locals.len() as u32;
        for name in ty.slot_names(name) {
            self.local(ty.part(), Some(&name));
        }
        Local(first)
    }

    /// `local`, or a copy when it is a variable, which may change before the value is used.
    pub(super) fn held(&mut self, local: Local) -> Local {
        let info = &self.locals[local.0 as usize];
        if info.name.is_none() {
            return local;
        }
        let dst = self.temp(info.ty);
        self.emit(Inst::Copy { dst, src: local });
        dst
    }

    pub(super) fn temp(&mut self, ty: Type) -> Local {
        self.local(ty, None)
    }

    pub(super) fn constant(&mut self, value: Value) -> Local {
        let dst = self.temp(value.ty());
        self.emit(Inst::Const { dst, value });
        dst
    }

    pub(super) fn new_block(&mut self) -> usize {
        self.blocks.push(Building {
            insts: Vec::new(),
            marks: Vec::new(),
            term: None,
        });
        self.reachable.push(false);
        self.blocks.len() - 1
    }

    /// The current block (a fresh, unreached one after a jump or a return).
    pub(super) fn current_block(&mut self) -> usize {
        self.open()
    }

    fn open(&mut self) -> usize {
        if let Some(b) = self.current {
            return b;
        }
        let b = self.new_block();
        self.current = Some(b);
        b
    }

    pub(super) fn emit(&mut self, inst: Inst) {
        let b = self.open();
        self.blocks[b].mark(self.line);
        self.blocks[b].insts.push(inst);
    }

    /// What is written from here on is of the line of the byte `at`; gives the line before, for
    /// [`leave_line`](Self::leave_line).
    pub(super) fn enter_line(&mut self, at: usize) -> u32 {
        let line = self.cx.lines.line(at) as u32 + 1;
        std::mem::replace(&mut self.line, line)
    }

    pub(super) fn leave_line(&mut self, around: u32) {
        self.line = around;
    }

    pub(super) fn switch_to(&mut self, b: usize) {
        self.current = Some(b);
    }

    pub(super) fn terminate(&mut self, term: Terminator) {
        let b = self.open();
        if self.reachable[b] {
            let targets = match &term {
                Terminator::Jump(to) => vec![*to],
                Terminator::Branch {
                    then, otherwise, ..
                } => vec![*then, *otherwise],
                Terminator::Return(_) => Vec::new(),
            };
            for to in targets {
                self.reachable[to.0 as usize] = true;
            }
        }
        self.blocks[b].mark(self.line);
        self.blocks[b].term = Some(term);
        self.current = None;
    }

    pub(super) fn jump(&mut self, to: usize) {
        self.terminate(Terminator::Jump(BlockId(to as u32)));
    }

    pub(super) fn branch(&mut self, cond: Local, then: usize, otherwise: usize) {
        self.terminate(Terminator::Branch {
            cond,
            then: BlockId(then as u32),
            otherwise: BlockId(otherwise as u32),
        });
    }

    /// Jumps to `to` unless the current block already ended.
    pub(super) fn jump_if_open(&mut self, to: usize) {
        if self.current.is_some() {
            self.jump(to);
        }
    }

    // ---- Names.

    pub(super) fn lookup(&self, name: &str) -> Lookup {
        for scope in self.scopes.iter().rev() {
            if let Some(binding) = scope.get(name) {
                return Lookup::Local(*binding);
            }
        }
        match self.cx.symbols.get(name) {
            Some(symbol) => Lookup::File(*symbol),
            None => Lookup::Undefined,
        }
    }

    fn bind(&mut self, node: &Node, name: &str, binding: Binding) {
        let scope = self.scopes.len() - 1;
        if self.scopes[scope].contains_key(name) {
            self.cx.error(
                &DUPLICATE,
                &[("name", name.to_owned())],
                node.start,
                node.end,
            );
        }
        self.scopes[scope].insert(name.to_owned(), binding);
    }

    // ---- Statements.

    fn statement(&mut self, node: &Node) {
        let around = self.enter_line(node.first_byte());
        self.statement_here(node);
        self.leave_line(around);
    }

    fn statement_here(&mut self, node: &Node) {
        match node.kind {
            N::Block => {
                self.scopes.push(BTreeMap::new());
                for child in node.nodes() {
                    self.statement(child);
                }
                self.scopes.pop();
            }
            N::Var => self.local_var(node),
            N::ExprStat => {
                if let Some(e) = node.nodes().next() {
                    let _ = self.expr(e);
                }
            }
            N::If => self.if_statement(node),
            N::While => self.while_statement(node),
            N::DoWhile => self.do_statement(node),
            N::For => self.for_statement(node),
            N::Switch => self.switch_statement(node),
            N::Return => self.return_statement(node),
            N::Break => match self.loops.last().map(|l| l.exit) {
                Some(exit) => self.terminate(Terminator::Jump(exit)),
                None => self.outside_loop("break", node),
            },
            N::Continue => match self.loops.iter().rev().find_map(|l| l.next) {
                Some(next) => self.terminate(Terminator::Jump(next)),
                None => self.outside_loop("continue", node),
            },
            _ => {}
        }
    }

    fn outside_loop(&mut self, word: &str, node: &Node) {
        self.cx.error(
            &OUTSIDE_LOOP,
            &[("word", word.to_owned())],
            node.start,
            node.end,
        );
    }

    /// The value a declarator starts with, converted to `ty`: `= value`, `(value)` or, for a value
    /// of several numbers, `(x, y, z)`.
    fn initial_value(&mut self, declarator: &Node, ty: Ty) -> Option<Item> {
        let value = match declarator.child(N::ArgList) {
            Some(list) => {
                let args: Vec<&Node> = list.nodes().filter_map(|a| a.nodes().next()).collect();
                if let Ty::Whole(of) = ty {
                    return self.construct(of, &args, list).map(Item::Whole);
                }
                if args.len() != 1 {
                    let name = declarator.token(T::Ident).map_or("", |t| self.cx.text(t));
                    self.cx.error(
                        &ARGUMENT_COUNT,
                        &[
                            ("name", name.to_owned()),
                            ("expected", "1".to_owned()),
                            ("found", args.len().to_string()),
                        ],
                        list.start,
                        list.end,
                    );
                    return None;
                }
                args[0]
            }
            None => declarator.nodes().next()?,
        };
        self.item_as(value, ty)
    }

    fn local_var(&mut self, node: &Node) {
        let declared = node.child(N::Type).and_then(|t| self.cx.value_type(t));
        for declarator in node.nodes().filter(|n| n.kind == N::Declarator) {
            let Some(name_token) = declarator.token(T::Ident) else {
                continue;
            };
            let name = self.cx.text(name_token);
            let Some((ty, constant)) = declared else {
                self.bind(declarator, name, Binding::Poisoned);
                continue;
            };
            let has_value = declarator.nodes().next().is_some();
            let value = self.initial_value(declarator, ty);
            let local = self.variable(ty, name);
            if value.is_none() && has_value {
                self.bind(declarator, name, Binding::Poisoned);
                continue;
            }
            for (i, dst) in (local.0..self.locals.len() as u32).map(Local).enumerate() {
                self.emit(match value.as_ref().and_then(|v| v.slots().get(i)) {
                    Some(&src) => Inst::Copy { dst, src },
                    None => Inst::Const {
                        dst,
                        value: Value::zero(ty.part()),
                    },
                });
            }
            let var = Var {
                local,
                ty,
                constant,
            };
            self.bind(declarator, name, Binding::Var(var));
        }
    }

    /// A `bool` condition; a wrong one is reported and read as `false`.
    fn condition(&mut self, node: &Node) -> Local {
        match self.value_as(node, Type::Bool) {
            Some(local) => local,
            None => self.constant(Value::Bool(false)),
        }
    }

    /// The literal `true` (possibly in parentheses): a loop on it has no exit test.
    fn is_true(node: &Node) -> bool {
        match node.kind {
            N::Literal => node.token(T::True).is_some(),
            N::Paren => node.nodes().next().is_some_and(Self::is_true),
            _ => false,
        }
    }

    /// Branches on `cond` to `then` or `otherwise` (straight to `then` for literal `true`).
    fn test(&mut self, cond: &Node, then: usize, otherwise: usize) {
        if Self::is_true(cond) {
            self.jump(then);
        } else {
            let c = self.condition(cond);
            self.branch(c, then, otherwise);
        }
    }

    fn if_statement(&mut self, node: &Node) {
        let parts: Vec<&Node> = node.nodes().collect();
        let [cond, then_node, rest @ ..] = parts.as_slice() else {
            return;
        };
        let c = self.condition(cond);
        let then = self.new_block();
        let otherwise = rest.first().map(|_| self.new_block());
        let end = self.new_block();
        self.branch(c, then, otherwise.unwrap_or(end));
        self.switch_to(then);
        self.statement(then_node);
        self.jump_if_open(end);
        if let (Some(block), Some(else_node)) = (otherwise, rest.first()) {
            self.switch_to(block);
            self.statement(else_node);
            self.jump_if_open(end);
        }
        self.switch_to(end);
    }

    fn while_statement(&mut self, node: &Node) {
        let parts: Vec<&Node> = node.nodes().collect();
        let [cond, body_node] = parts.as_slice() else {
            return;
        };
        let header = self.new_block();
        let body = self.new_block();
        let exit = self.new_block();
        self.jump(header);
        self.switch_to(header);
        self.test(cond, body, exit);
        self.loop_body(body_node, body, exit, header, header);
        self.switch_to(exit);
    }

    /// Writes a loop body in `body`, with `break` to `exit` and `continue` to `next`, then jumps
    /// to `after`.
    fn loop_body(&mut self, node: &Node, body: usize, exit: usize, next: usize, after: usize) {
        self.loops.push(Loop {
            exit: BlockId(exit as u32),
            next: Some(BlockId(next as u32)),
        });
        self.switch_to(body);
        self.statement(node);
        self.jump_if_open(after);
        self.loops.pop();
    }

    fn do_statement(&mut self, node: &Node) {
        let parts: Vec<&Node> = node.nodes().collect();
        let [body_node, cond] = parts.as_slice() else {
            return;
        };
        let body = self.new_block();
        let check = self.new_block();
        let exit = self.new_block();
        self.jump(body);
        self.loop_body(body_node, body, exit, check, check);
        self.switch_to(check);
        self.test(cond, body, exit);
        self.switch_to(exit);
    }

    fn for_statement(&mut self, node: &Node) {
        let parts: Vec<&Node> = node.nodes().collect();
        let [init, cond, steps @ .., body_node] = parts.as_slice() else {
            return;
        };
        self.scopes.push(BTreeMap::new());
        self.statement(init);
        let header = self.new_block();
        let body = self.new_block();
        let step = self.new_block();
        let exit = self.new_block();
        self.jump(header);
        self.switch_to(header);
        match cond.nodes().next() {
            Some(c) => self.test(c, body, exit),
            None => self.jump(body),
        }
        self.loop_body(body_node, body, exit, step, step);
        self.switch_to(step);
        for s in steps {
            let _ = self.expr(s);
        }
        self.jump(header);
        self.switch_to(exit);
        self.scopes.pop();
    }

    /// An integer constant case label: a literal, possibly negated.
    fn case_value(&self, node: &Node) -> Option<i128> {
        match node.kind {
            N::Literal => super::rules::number(self.cx.text(node.token(T::Number)?))?.constant,
            N::Paren => self.case_value(node.nodes().next()?),
            N::Prefix => {
                let inner = self.case_value(node.nodes().next()?)?;
                match node.tokens().next()?.kind {
                    T::Minus => Some(-inner),
                    T::Plus => Some(inner),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn bad_case(&mut self, node: &Node) {
        let text = self.cx.tree.node_text(node).to_owned();
        self.cx
            .error(&BAD_CASE, &[("value", text)], node.start, node.end);
    }

    fn switch_statement(&mut self, node: &Node) {
        let parts: Vec<&Node> = node.nodes().collect();
        let [value_node, cases @ ..] = parts.as_slice() else {
            return;
        };
        let mut value = self.value(value_node);
        if let Some(v) = value.filter(|v| !v.ty.is_integer()) {
            self.cx
                .mismatch("an integer", type_name(Some(v.ty)), value_node);
            value = None;
        }
        let exit = self.new_block();
        let blocks: Vec<usize> = cases.iter().map(|_| self.new_block()).collect();
        let mut seen = Vec::new();
        let mut default = None;
        for (case, &block) in cases.iter().zip(&blocks) {
            if case.token(T::Case).is_none() {
                if default.is_some() {
                    self.bad_case(case);
                }
                default = Some(block);
                continue;
            }
            let Some(label) = case.nodes().next() else {
                continue;
            };
            let Some(value) = value else {
                continue;
            };
            match self.case_value(label) {
                Some(c) if fits(c, value.ty) && !seen.contains(&c) => {
                    seen.push(c);
                    let k = self.constant(Value::from_bits(value.ty, c as u64));
                    let hit = self.temp(Type::Bool);
                    self.emit(Inst::Compare {
                        op: CmpOp::Eq,
                        ty: value.ty,
                        dst: hit,
                        a: value.local,
                        b: k,
                    });
                    let next = self.new_block();
                    self.branch(hit, block, next);
                    self.switch_to(next);
                }
                _ => self.bad_case(label),
            }
        }
        self.jump(default.unwrap_or(exit));
        self.loops.push(Loop {
            exit: BlockId(exit as u32),
            next: None,
        });
        self.scopes.push(BTreeMap::new());
        for (i, (case, &block)) in cases.iter().zip(&blocks).enumerate() {
            self.switch_to(block);
            let skip = usize::from(case.token(T::Case).is_some());
            for statement in case.nodes().skip(skip) {
                self.statement(statement);
            }
            self.jump_if_open(blocks.get(i + 1).copied().unwrap_or(exit));
        }
        self.scopes.pop();
        self.loops.pop();
        self.switch_to(exit);
    }

    fn return_statement(&mut self, node: &Node) {
        let value = node.nodes().next();
        let src = match (value, self.ret) {
            (Some(e), Some(ty)) => Some(
                self.value_as(e, ty)
                    .unwrap_or_else(|| self.constant(Value::zero(ty))),
            ),
            (Some(e), None) => {
                match self.expr(e) {
                    Ex::Val(v) => self.cx.mismatch("void", type_name(Some(v.ty)), e),
                    Ex::Whole(v) => self.cx.mismatch("void", v.of.name, e),
                    Ex::Void | Ex::Error => {}
                }
                None
            }
            (None, Some(ty)) => {
                self.cx.mismatch(type_name(Some(ty)), "void", node);
                Some(self.constant(Value::zero(ty)))
            }
            (None, None) => None,
        };
        self.terminate(Terminator::Return(src));
    }
}
