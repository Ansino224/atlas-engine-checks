//! The L1 analyser and code generator (slice S2): a syntax tree without syntax errors to the typed
//! IR of `atlas-lang`, with coded diagnostics (`ATL-LANG-0010` onwards) and recovery.
//!
//! Two passes over the file-level declarations: the first collects the functions' signatures
//! and the module variables (so a function may call one declared after it); the second checks
//! each body and writes its IR at the same time. A declaration that uses a feature beyond L1 is
//! reported once and skipped; its names still resolve, silently, so the skip does not cascade.
//! An expression with an error has no type, and nothing built on it is reported again.

mod body;
mod export;
mod expr;
mod host;
mod level;
mod own;
mod place;
mod rules;
mod text;
mod whole;

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{AtlasError, Diagnostic, ErrorInfo, Result, Span};
use atlas_lang::ir::{FuncId, Global, Import, Module};
use atlas_lang::Type;
use atlas_reflect::FieldSchema;

use crate::errors::{BEYOND_L1, DUPLICATE, RETURNS_WHOLE, TYPE_MISMATCH};
use crate::ide::LineIndex;
use crate::parser::parse;
use crate::syntax::{Node, NodeKind as N, SyntaxTree};
use crate::token::{Token, TokenKind as T};
use atlas_script::{Bindings, ValueType};

use body::Body;
use rules::Ty;

/// The name of the function that initialises the module variables (not callable from script).
pub(crate) const INIT: &str = "$init"; // fixed: a name no script identifier can take

/// A component the system entry declares: a parameter `const Tag& t` (read) or `Mover& m`
/// (write) of `tick`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    /// The parameter name.
    pub name: String,
    /// The component's reflected name.
    pub component: String,
    /// Declared for writing (not `const`, not `&in`).
    pub write: bool,
}

/// The result of compiling a file: every diagnostic, and the IR of what was checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Compiled {
    /// Syntax or semantic diagnostics, in source order.
    pub diagnostics: Vec<Diagnostic>,
    /// The components the system entry declares, in parameter order (empty without bindings).
    pub views: Vec<View>,
    /// The `[export]` module variables of number and bool types, in declaration order: the
    /// per-entity fields of a `[behaviour]` script (inspector-scripts section 4.1).
    pub fields: Vec<FieldSchema>,
    /// The module variables declared `const`, by name: code, not state.
    pub constants: BTreeSet<String>,
    /// `tick` carries `[behaviour]`: the script is a component, not a system over every match.
    pub behaviour: bool,
    /// The system entries (`tick`, `tick_paused`) that write only the components of the entity
    /// they run for: the runs for different entities may go at the same time.
    pub own_entries: BTreeSet<String>,
    /// The IR of every declaration inside the L1 subset. It is well typed even when there are
    /// diagnostics (an expression with an error writes no instruction), but only a module
    /// without diagnostics means what its source says.
    pub module: Module,
}

impl Compiled {
    /// The module, or the first diagnostic as an error.
    ///
    /// # Errors
    /// The first diagnostic of the file (`ATL-LANG-*`).
    pub fn into_module(self) -> Result<Module> {
        match self.diagnostics.into_iter().next() {
            Some(first) => Err(AtlasError::coded(first)),
            None => Ok(self.module),
        }
    }

    /// The verified bytecode of the module.
    ///
    /// # Errors
    /// The first diagnostic of the file (`ATL-LANG-*`), or a refusal of the verifier.
    pub fn into_program(self) -> Result<atlas_vm::Program> {
        atlas_vm::Program::from_module(&self.into_module()?)
    }
}

/// Parses and analyses `text` (of `file`, used in spans). A file with syntax errors is not
/// analysed: its diagnostics are the syntax errors.
#[must_use]
pub fn compile(file: &str, text: &str) -> Compiled {
    compile_in(file, text, None)
}

/// Parses and analyses `text` with `bindings`, or returns the syntax errors.
fn compile_in(file: &str, text: &str, bindings: Option<&Bindings>) -> Compiled {
    let parsed = parse(file, text);
    if !parsed.diagnostics.is_empty() {
        return Compiled {
            diagnostics: parsed.diagnostics,
            views: Vec::new(),
            fields: Vec::new(),
            constants: BTreeSet::new(),
            behaviour: false,
            own_entries: BTreeSet::new(),
            module: Module {
                globals: Vec::new(),
                imports: Vec::new(),
                functions: Vec::new(),
                init: None,
            },
        };
    }
    analyse_in(&parsed.tree, bindings)
}

/// [`compile`] with the components and host functions of `bindings` visible: the system entry
/// `tick` takes components by reference, reads and writes their fields, and calls the host.
#[must_use]
pub fn compile_with(file: &str, text: &str, bindings: &Bindings) -> Compiled {
    compile_in(file, text, Some(bindings))
}

/// What a file-level name refers to.
#[derive(Clone, Copy)]
enum Symbol {
    Function(usize),
    Global(usize),
    /// A declaration beyond L1 or with an error: uses are not reported again.
    Poisoned,
}

/// A function's signature: its name, its parameters (name, type, `const`) and its result.
#[derive(Clone)]
pub(crate) struct Signature {
    name: String,
    params: Vec<(String, Ty, bool)>,
    ret: Option<Type>,
}

/// A module variable.
pub(crate) struct GlobalVar {
    ty: Ty,
    constant: bool,
    /// The place of its first slot among the module's variables.
    first: u32,
}

/// The analysis of one file.
pub(crate) struct Cx<'t> {
    tree: &'t SyntaxTree,
    lines: LineIndex,
    diagnostics: Vec<Diagnostic>,
    symbols: BTreeMap<String, Symbol>,
    signatures: Vec<Signature>,
    globals: Vec<GlobalVar>,
    /// The names of the types the file declares, which win over a value type of that name.
    own_types: BTreeSet<&'t str>,
    /// The components and host functions in scope (none for plain [`compile`]).
    bindings: Option<&'t Bindings>,
    /// The host functions the module calls, by first use.
    imports: Vec<Import>,
    /// The components the system entry declares.
    views: Vec<View>,
}

impl<'t> Cx<'t> {
    fn text(&self, token: &Token) -> &'t str {
        self.tree.text_of(token)
    }

    /// Reports an error at a byte range, narrowed to its significant tokens (a node's range
    /// starts with the trivia before it).
    fn error(&mut self, info: &ErrorInfo, args: &[(&str, String)], start: usize, end: usize) {
        let inside: Vec<Token> = self
            .tree
            .tokens()
            .into_iter()
            .filter(|t| !t.kind.is_trivia() && t.start >= start && t.end <= end)
            .collect();
        let (start, end) = match (inside.first(), inside.last()) {
            (Some(first), Some(last)) => (first.start, last.end),
            _ => (start, end),
        };
        let span = Span::new(&self.tree.file, start, end);
        self.diagnostics
            .push(Diagnostic::new(info, args).with_span(span));
    }

    fn mismatch(&mut self, expected: &str, found: &str, node: &Node) {
        self.error(
            &TYPE_MISMATCH,
            &[
                ("expected", expected.to_owned()),
                ("found", found.to_owned()),
            ],
            node.start,
            node.end,
        );
    }

    /// The type a `Type` node names, and whether it is `const`; `None` after reporting.
    fn resolve_type(&mut self, node: &Node) -> Option<(Option<Ty>, bool)> {
        let constant = node.token(T::Const).is_some();
        let named = node
            .tokens()
            .find(|t| t.kind != T::Const)
            .and_then(|t| match t.kind {
                T::Void => Some(None),
                T::Ident if self.text(t) == text::TYPE => Some(Some(Ty::One(Type::Str))),
                T::Ident => self.whole_type(self.text(t)).map(|of| Some(Ty::Whole(of))),
                kind => rules::primitive(kind).map(|ty| Some(Ty::One(ty))),
            });
        if named.is_none() {
            self.error(
                &BEYOND_L1,
                &[("feature", "This type".to_owned())],
                node.start,
                node.end,
            );
        }
        named.map(|ty| (ty, constant))
    }

    /// The value type `name` names, unless the file declares a type of that name.
    fn whole_type(&self, name: &str) -> Option<&'static ValueType> {
        ValueType::named(name).filter(|_| !self.own_types.contains(name))
    }

    /// The result type of a function (`Some(None)` for `void`); `None` after reporting.
    #[expect(clippy::option_option, reason = "`void` is not an error")]
    fn result_type(&mut self, decl: &Node) -> Option<Option<Type>> {
        let node = decl.child(N::Type)?;
        match self.resolve_type(node)?.0 {
            None => Some(None),
            Some(Ty::One(ty)) => Some(Some(ty)),
            Some(Ty::Whole(of)) => {
                let name = decl.token(T::Ident).map_or("", |t| self.text(t));
                let args = [
                    ("name", name.to_owned()),
                    ("type", of.name.to_owned()),
                    ("slice", "package ATS-4".to_owned()),
                ];
                self.error(&RETURNS_WHOLE, &args, node.start, node.end);
                None
            }
        }
    }

    /// The type (not `void`) of a variable or parameter.
    fn value_type(&mut self, node: &Node) -> Option<(Ty, bool)> {
        if let (Some(ty), constant) = self.resolve_type(node)? {
            return Some((ty, constant));
        }
        self.mismatch("a value type", "void", node);
        None
    }

    /// Declares a file-level name; reports a duplicate.
    fn declare(&mut self, token: &Token, symbol: Symbol) -> bool {
        let name = self.text(token);
        if self.symbols.contains_key(name) {
            self.error(
                &DUPLICATE,
                &[("name", name.to_owned())],
                token.start,
                token.end,
            );
            return false;
        }
        self.symbols.insert(name.to_owned(), symbol);
        true
    }

    /// Declares a module variable and adds its slots to the module's variables and, for a
    /// `const`, to its constants; its index in the file, `None` for a duplicate.
    fn module_variable(
        &mut self,
        name: &Token,
        ty: Ty,
        constant: bool,
        (variables, constants): (&mut Vec<Global>, &mut BTreeSet<String>),
    ) -> Option<usize> {
        let index = self.globals.len();
        if !self.declare(name, Symbol::Global(index)) {
            return None;
        }
        self.globals.push(GlobalVar {
            ty,
            constant,
            first: variables.len() as u32,
        });
        let names = ty.slot_names(self.text(name));
        if constant {
            constants.extend(names.iter().cloned());
        }
        let ty = ty.part();
        variables.extend(names.into_iter().map(|name| Global { name, ty }));
        Some(index)
    }

    /// Every name a skipped declaration declares resolves silently.
    fn poison(&mut self, decl: &Node) {
        let declarators: Vec<&Node> = decl.nodes().filter(|n| n.kind == N::Declarator).collect();
        let names: Vec<&Token> = if declarators.is_empty() {
            decl.tokens().filter(|t| t.kind == T::Ident).collect()
        } else {
            declarators
                .iter()
                .filter_map(|d| d.token(T::Ident))
                .collect()
        };
        for token in names {
            let name = self.text(token).to_owned();
            self.symbols.entry(name).or_insert(Symbol::Poisoned);
        }
    }

    /// Collects a function's signature.
    fn signature(&mut self, decl: &Node) -> Option<Signature> {
        let ret = self.result_type(decl)?;
        let name = decl.token(T::Ident)?;
        let mut params: Vec<(String, Ty, bool)> = Vec::new();
        let mut ok = true;
        for param in decl.child(N::ParamList)?.nodes() {
            let Some((ty, constant)) = param.child(N::Type).and_then(|t| self.value_type(t)) else {
                ok = false;
                continue;
            };
            let (pname, start, end) = match param.token(T::Ident) {
                Some(t) => (self.text(t).to_owned(), t.start, t.end),
                None => (String::new(), param.start, param.end),
            };
            if !pname.is_empty() && params.iter().any(|(n, ..)| *n == pname) {
                self.error(&DUPLICATE, &[("name", pname.clone())], start, end);
            }
            params.push((pname, ty, constant));
        }
        ok.then(|| Signature {
            name: self.text(name).to_owned(),
            params,
            ret,
        })
    }
}

/// Analyses a tree without syntax errors.
#[must_use]
pub fn analyse(tree: &SyntaxTree) -> Compiled {
    analyse_in(tree, None)
}

/// Whether `decl` is a system entry (`tick` or `tick_paused`) of a file analysed with bindings.
fn is_entry(cx: &Cx<'_>, decl: &Node) -> bool {
    cx.bindings.is_some()
        && decl.kind == N::Func
        && decl
            .token(T::Ident)
            .is_some_and(|t| atlas_script::is_entry(cx.text(t)))
}

/// The names of the types a file declares.
fn type_names(tree: &SyntaxTree) -> BTreeSet<&str> {
    let declares = |n: &&Node| {
        matches!(
            n.kind,
            N::Class | N::Interface | N::Enum | N::Typedef | N::Funcdef | N::Mixin
        )
    };
    let tokens = tree.root.nodes().filter(declares).flat_map(Node::tokens);
    tokens
        .filter(|t| t.kind == T::Ident)
        .map(|t| tree.text_of(t))
        .collect()
}

fn analyse_in<'t>(tree: &'t SyntaxTree, bindings: Option<&'t Bindings>) -> Compiled {
    let mut cx = Cx {
        tree,
        lines: LineIndex::new(&tree.text),
        diagnostics: Vec::new(),
        symbols: BTreeMap::new(),
        signatures: Vec::new(),
        globals: Vec::new(),
        own_types: type_names(tree),
        bindings,
        imports: Vec::new(),
        views: Vec::new(),
    };
    let mut bodies: Vec<(&Node, usize)> = Vec::new();
    let mut inits: Vec<(&Node, usize)> = Vec::new();
    let mut module_globals = Vec::new();
    let mut constants = BTreeSet::new();
    let exports = export::read(&mut cx, &tree.root);
    for decl in tree.root.nodes() {
        if exports.refused.contains(&decl.start) {
            cx.poison(decl);
            continue;
        }
        let entry = is_entry(&cx, decl);
        if let Some(beyond) = level::beyond_l1(&cx, decl, entry) {
            cx.error(
                &BEYOND_L1,
                &[("feature", beyond.feature.to_owned())],
                beyond.start,
                beyond.end,
            );
            cx.poison(decl);
            continue;
        }
        match decl.kind {
            N::Func => {
                let Some(name) = decl.token(T::Ident) else {
                    continue;
                };
                let signature = if entry {
                    cx.entry_signature(decl)
                } else {
                    cx.signature(decl)
                };
                match signature {
                    Some(signature) => {
                        let index = cx.signatures.len();
                        if cx.declare(name, Symbol::Function(index)) {
                            cx.signatures.push(signature);
                            bodies.push((decl, index));
                        }
                    }
                    None => cx.poison(decl),
                }
            }
            N::Var => {
                let Some((ty, constant)) = decl.child(N::Type).and_then(|t| cx.value_type(t))
                else {
                    cx.poison(decl);
                    continue;
                };
                for declarator in decl.nodes().filter(|n| n.kind == N::Declarator) {
                    let Some(name) = declarator.token(T::Ident) else {
                        continue;
                    };
                    let kept = (&mut module_globals, &mut constants);
                    if let Some(index) = cx.module_variable(name, ty, constant, kept) {
                        inits.push((declarator, index));
                    }
                }
            }
            _ => {}
        }
    }
    let compile = |(decl, index)| Body::function(&mut cx, decl, index);
    let mut functions: Vec<_> = bodies.into_iter().map(compile).collect();
    let has_init = inits.iter().any(|(d, _)| d.nodes().next().is_some());
    let init = has_init.then(|| {
        functions.push(Body::initialiser(&mut cx, &inits));
        FuncId(functions.len() as u32 - 1)
    });
    let mut diagnostics = cx.diagnostics;
    diagnostics.sort_by_key(|d| d.span.as_ref().map_or(0, |s| s.start));
    let module = Module {
        globals: module_globals,
        imports: cx.imports,
        functions,
        init,
    };
    Compiled {
        diagnostics,
        own_entries: own::own_entries(&module, &cx.views, bindings),
        views: cx.views,
        fields: exports.fields,
        constants,
        behaviour: exports.behaviour,
        module,
    }
}
