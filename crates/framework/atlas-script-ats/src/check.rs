//! What a file means: every name, type and conversion, and the messages when one does not hold.
//!
//! [`check`] reads the file, refuses the parts of the language that are not built, and then goes
//! over the declarations twice: once for their names, once for what they do. It gives the
//! [checked program](crate::tree), which has no name left to look up.

mod calls;
mod constants;
mod exprs;
mod lookup;
mod names;
mod statements;

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{Applicability, Diagnostic, ErrorInfo};
use atlas_lang::Type;
use atlas_script::{Bindings, BoundComponent, Unit, View};

use crate::errors::{
    COMPONENT_TWICE, ENGINE_NAME, MISSING_RETURN, NAME_TWICE, NOT_BUILT, STORAGE_ONLY,
    UNKNOWN_COMPONENT, UNKNOWN_TYPE,
};
use crate::later;
use crate::parser::Said;
use crate::syntax::{Node, NodeKind as N};
use crate::token::{Token, TokenKind as T};
use crate::tree::{Checked, Function, Keep, Stmt, Ty};
use constants::Constant;
use names::{guess, is_engine_name, KEPT, STORAGE};

/// What [`check`](crate::check) knows of the file and of what it may name.
struct Checker<'a> {
    text: &'a str,
    bindings: &'a Bindings,
    said: Said,
    /// The declarations of the file, by name.
    file: BTreeMap<&'a str, (Declared, usize)>,
    constants: Vec<Constant<'a>>,
    /// The nodes of the functions and systems, by their place in `out.functions`.
    functions: Vec<&'a Node>,
    /// The nodes of the shared ones, by their place in `out.shared`.
    shared_nodes: Vec<&'a Node>,
    out: Checked,
    /// The names of the function that is read, the innermost block last.
    scopes: Vec<BTreeMap<&'a str, (Local, usize)>>,
    /// The function that is read.
    now: Function,
    /// The component of each view of the system that is read.
    views: Vec<ReadView<'a>>,
    place: Place,
    /// The shared values whose declaration has a message: a line that uses one needs no other.
    broken: BTreeSet<usize>,
}

/// What a name of the file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Declared {
    Constant(usize),
    Shared(usize),
    Function(usize),
    System,
}

/// What a name inside a function is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Local {
    Slot(usize, Made),
    View(usize),
}

/// How a value got its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Made {
    Let,
    Var,
    Parameter,
    Count,
}

/// A view of the system that is read.
struct ReadView<'a> {
    node: &'a Node,
    write: bool,
    component: Option<&'a BoundComponent>,
}

/// Where an expression stands, which says what it may use.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    Function,
    System,
    /// The value of a constant or of a shared value, by its name.
    Before(String),
}

/// The checked program of the tree `root`, and its messages.
pub(crate) fn check(
    file: &str,
    text: &str,
    root: &Node,
    bindings: &Bindings,
) -> (Checked, Vec<Diagnostic>) {
    let mut c = Checker {
        text,
        bindings,
        said: Said::of(file, text),
        file: BTreeMap::new(),
        constants: Vec::new(),
        functions: Vec::new(),
        shared_nodes: Vec::new(),
        out: Checked::default(),
        scopes: Vec::new(),
        now: Function::default(),
        views: Vec::new(),
        place: Place::Function,
        broken: BTreeSet::new(),
    };
    c.declare(root);
    c.all_constants();
    c.all_shared();
    for (i, node) in c.functions.clone().into_iter().enumerate() {
        c.function(i, node);
    }
    let mut diagnostics = c.said.diagnostics;
    diagnostics.sort_by_key(|d| d.span.as_ref().map_or(0, |s| s.start));
    (c.out, diagnostics)
}

/// The name a declaration or a binding gives: its first name after the words that begin it.
fn name_of(node: &Node) -> Option<&Token> {
    let words = usize::from(node.kind == N::System);
    let named = |t: &&Token| matches!(t.kind, T::Name | T::Capital);
    node.tokens().filter(named).nth(words)
}

/// The value a declaration or a binding has.
fn value_node(node: &Node) -> Option<&Node> {
    node.nodes()
        .find(|n| !matches!(n.kind, N::Type | N::Attribute))
}

impl<'a> Checker<'a> {
    // Messages.

    fn say(&mut self, info: &ErrorInfo, args: &[(&str, String)], at: &Node) {
        self.said.say(info, args, at.start, at.end);
    }

    /// A message with the fix that writes `text` in place of `from..to`.
    fn say_with_fix(
        &mut self,
        info: &ErrorInfo,
        args: &[(&str, String)],
        at: &Node,
        (from, to, text): (usize, usize, &str),
    ) {
        let title = if from == to { "Add" } else { "Write" };
        let title = format!("{title} `{}`", text.trim());
        let fix = self.said.fix(&title, Applicability::Maybe, from, to, text);
        if let Some(d) = self.said.say(info, args, at.start, at.end) {
            d.fixes.push(fix);
        }
    }

    /// `what` is a part of the language that `package` brings.
    fn not_built(&mut self, what: &str, package: &str, at: &Node) {
        self.say(&NOT_BUILT, &later::args(what, package), at);
    }

    /// The text of a node.
    fn text_of(&self, node: &Node) -> &'a str {
        self.text.get(node.start..node.end).unwrap_or("").trim()
    }

    fn word(&self, token: &Token) -> &'a str {
        self.text.get(token.start..token.end).unwrap_or("")
    }

    /// The text of a node as a message shows it.
    fn quoted(&self, node: &Node) -> String {
        format!("`{}`", self.text_of(node))
    }

    /// The line of a place, from 1.
    fn line(&self, at: usize) -> usize {
        self.said.line_of(at) + 1
    }

    fn line_of(&self, node: &Node) -> u32 {
        u32::try_from(self.line(node.start)).unwrap_or(u32::MAX)
    }

    // Declarations.

    fn declare(&mut self, root: &'a Node) {
        for node in root.nodes() {
            if let Some(attribute) = node.child(N::Attribute) {
                self.not_built("an attribute", "ATS-3", attribute);
            }
            let Some(token) = name_of(node) else {
                continue;
            };
            let declared = match node.kind {
                N::Const => Declared::Constant(self.constants.len()),
                N::Shared => Declared::Shared(self.out.shared.len()),
                N::Func => Declared::Function(self.functions.len()),
                N::System => Declared::System,
                _ => continue,
            };
            if !self.free(token) {
                continue;
            }
            self.file.insert(self.word(token), (declared, token.start));
            match node.kind {
                N::Const => self.constants.push(Constant::new(node)),
                N::Shared => self.shared(self.word(token), node),
                _ => {
                    self.functions.push(node);
                    let function = self.head(self.word(token), node);
                    self.out.functions.push(function);
                }
            }
        }
    }

    /// Whether nothing in reach has the name `token`; says so when something has.
    fn free(&mut self, token: &Token) -> bool {
        let name = self.word(token);
        let (from, to) = (token.start, token.end);
        if is_engine_name(name) {
            let args = [("name", format!("`{name}`"))];
            self.said.say(&ENGINE_NAME, &args, from, to);
            return false;
        }
        let inside = self.scopes.iter().find_map(|s| s.get(name)).map(|n| n.1);
        let Some(first) = inside.or(self.file.get(name).map(|n| n.1)) else {
            return true;
        };
        let args = [
            ("line", self.line(from).to_string()),
            ("name", format!("`{name}`")),
            ("first", self.line(first).to_string()),
        ];
        self.said.say(&NAME_TWICE, &args, from, to);
        false
    }

    /// Gives `token` its meaning in the innermost block.
    fn bind(&mut self, token: &Token, what: Local) {
        if self.free(token) {
            let name = self.word(token);
            if let Some(scope) = self.scopes.last_mut() {
                scope.insert(name, (what, token.start));
            }
        }
    }

    /// The name, the parameters and the result of a function.
    fn head(&mut self, name: &str, node: &Node) -> Function {
        let mut function = Function {
            name: name.to_owned(),
            line: self.line_of(node),
            ..Function::default()
        };
        let params = node.child(N::Params);
        for param in params.iter().flat_map(|p| p.nodes()) {
            let ty = param.child(N::Type).and_then(|t| self.value_type(t));
            let name = name_of(param).map_or("", |t| self.word(t));
            if let Some(value) = param.nodes().find(|n| n.kind != N::Type) {
                self.not_built("a value for an argument that is left out", "ATS-4", value);
            }
            function
                .slots
                .push((ty.unwrap_or(Ty::Nothing), name.to_owned()));
        }
        function.params = function.slots.len();
        let ret = node.child(N::Type);
        function.ret = ret.map(|t| self.value_type(t).unwrap_or(Ty::Nothing));
        function
    }

    /// The type of a value from its text.
    fn value_type(&mut self, node: &Node) -> Option<Ty> {
        match self.kept_type(node)? {
            (ty, None) => Some(ty),
            (ty, Some(_)) => {
                let instead = if ty == Ty::Int { "`int`" } else { "`float`" };
                let args = [("type", self.quoted(node)), ("instead", instead.to_owned())];
                let fix = (node.start, node.end, instead.trim_matches('`'));
                self.say_with_fix(&STORAGE_ONLY, &args, node, fix);
                None
            }
        }
    }

    /// The type of a `shared var` from its text: a storage type says how it is kept too.
    fn kept_type(&mut self, node: &Node) -> Option<(Ty, Option<Keep>)> {
        let name = self.text_of(node);
        if let Some((_, ty)) = KEPT.iter().find(|(n, _)| *n == name) {
            return Some((*ty, None));
        }
        if let Some((_, keep)) = STORAGE.iter().find(|(n, _)| *n == name) {
            return Some((Ty::of(keep.ir), Some(*keep)));
        }
        let built_later = match name {
            "duration" => Some("a time"),
            "angle" => Some("an angle"),
            "Vec2" | "Vec3" | "Quat" | "Color" => Some("a value of several numbers"),
            _ => None,
        };
        if let Some(what) = built_later {
            self.not_built(what, "ATS-4", node);
            return None;
        }
        let known = KEPT.iter().map(|(n, _)| *n);
        let args = [("name", self.quoted(node)), ("guess", guess(name, known).0)];
        self.say(&UNKNOWN_TYPE, &args, node);
        None
    }

    // Functions and systems.

    fn function(&mut self, index: usize, node: &'a Node) {
        let Some(head) = self.out.functions.get(index) else {
            return;
        };
        self.now = head.clone();
        self.scopes = vec![BTreeMap::new()];
        self.views.clear();
        if node.kind == N::System {
            self.place = Place::System;
            self.system(node);
        } else {
            self.place = Place::Function;
            let params = node.child(N::Params);
            for (slot, param) in params.iter().flat_map(|p| p.nodes()).enumerate() {
                if let Some(token) = name_of(param) {
                    self.bind(token, Local::Slot(slot, Made::Parameter));
                }
            }
        }
        if let Some(body) = node.child(N::Block) {
            self.now.body = self.block(body);
        }
        let ret = self.now.ret.filter(|ret| *ret != Ty::Nothing);
        if let (Some(ret), false) = (ret, leaves(&self.now.body)) {
            if let Some(token) = name_of(node) {
                let args = [
                    ("name", format!("`{}`", self.now.name)),
                    ("type", ret.a().to_owned()),
                ];
                self.said
                    .say(&MISSING_RETURN, &args, token.start, token.end);
            }
        }
        self.scopes.clear();
        if let Some(place) = self.out.functions.get_mut(index) {
            *place = std::mem::take(&mut self.now);
        }
    }

    /// What a system runs for.
    fn system(&mut self, node: &'a Node) {
        let mut unit = Unit {
            entry: self.now.name.clone(),
            ..Unit::default()
        };
        let mut named: Vec<&str> = Vec::new();
        let views = node.child(N::Views);
        for view in views.iter().flat_map(|v| v.nodes()) {
            let Some(capital) = view.token(T::Capital) else {
                continue;
            };
            let component = self.word(capital);
            let bound = self.bindings.component(component);
            let quoted = format!("`{component}`");
            if bound.is_none() {
                let known = self.bindings.components().iter().map(|c| c.name.as_str());
                let (text, one) = guess(component, known);
                let args = [("name", quoted), ("guess", text)];
                if let Some(one) = one {
                    let fix = (capital.start, capital.end, one);
                    self.say_with_fix(&UNKNOWN_COMPONENT, &args, view, fix);
                } else {
                    self.say(&UNKNOWN_COMPONENT, &args, view);
                }
            } else if named.contains(&component) {
                self.say(&COMPONENT_TWICE, &[("component", quoted)], view);
            }
            named.push(component);
            let write = view.token(T::Var).is_some();
            if view.token(T::Colon).is_none() {
                let first = view.token(T::Name).map(|t| self.word(t));
                let list = if first == Some("with") {
                    &mut unit.with
                } else {
                    &mut unit.without
                };
                list.push(component.to_owned());
                continue;
            }
            if let Some(token) = view.token(T::Name) {
                self.bind(token, Local::View(self.views.len()));
                unit.views.push(View {
                    name: self.word(token).to_owned(),
                    component: component.to_owned(),
                    write,
                });
            }
            self.views.push(ReadView {
                node: view,
                write,
                component: bound,
            });
        }
        self.out.units.push(unit);
    }

    /// The number of the field `path` of `component` in the file.
    fn field(&mut self, component: &str, path: &str, ir: Type) -> usize {
        let field = crate::tree::Field {
            name: format!("{component}.{path}"),
            ir,
        };
        let place = self.out.fields.iter().position(|f| *f == field);
        place.unwrap_or_else(|| {
            self.out.fields.push(field);
            self.out.fields.len() - 1
        })
    }
}

/// Whether every way through the lines ends in a `return`, or in a word that leaves a loop.
fn leaves(lines: &[Stmt]) -> bool {
    use crate::tree::Do;
    match lines.last().map(|line| &line.kind) {
        Some(Do::Return(_) | Do::Stop | Do::Skip) => true,
        Some(Do::If(arms, other)) => leaves(other) && arms.iter().all(|(_, body)| leaves(body)),
        _ => false,
    }
}
