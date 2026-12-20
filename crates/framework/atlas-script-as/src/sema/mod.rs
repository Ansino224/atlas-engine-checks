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
mod rules;

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{AtlasError, Diagnostic, ErrorInfo, Result, Span};
use atlas_lang::ir::{FuncId, Global, Import, Module};
use atlas_lang::Type;
use atlas_reflect::FieldSchema;

use crate::bindings::Bindings;
use crate::errors::{BEYOND_L1, DUPLICATE, TYPE_MISMATCH};
use crate::parser::parse;
use crate::syntax::{Node, NodeKind as N, SyntaxTree};
use crate::token::{Token, TokenKind as T};

use body::Body;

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
    params: Vec<(String, Type, bool)>,
    ret: Option<Type>,
}

/// A module variable.
pub(crate) struct GlobalVar {
    ty: Type,
    constant: bool,
}

/// The analysis of one file.
pub(crate) struct Cx<'t> {
    tree: &'t SyntaxTree,
    diagnostics: Vec<Diagnostic>,
    symbols: BTreeMap<String, Symbol>,
    signatures: Vec<Signature>,
    globals: Vec<GlobalVar>,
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
    fn resolve_type(&mut self, node: &Node) -> Option<(Option<Type>, bool)> {
        let constant = node.token(T::Const).is_some();
        let named = node
            .tokens()
            .find(|t| t.kind != T::Const)
            .and_then(|t| match t.kind {
                T::Void => Some(None),
                kind => rules::primitive(kind).map(Some),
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

    /// A value type (not `void`) for a variable or parameter.
    fn value_type(&mut self, node: &Node) -> Option<(Type, bool)> {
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
        let ret = self.resolve_type(decl.child(N::Type)?)?.0;
        let name = decl.token(T::Ident)?;
        let mut params: Vec<(String, Type, bool)> = Vec::new();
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
            .is_some_and(|t| crate::game::is_entry(cx.text(t)))
}

/// The names of the module variables declared `const`; both lists are in declaration order.
fn constant_names(named: &[Global], globals: &[GlobalVar]) -> BTreeSet<String> {
    let both = named.iter().zip(globals);
    both.filter(|(_, global)| global.constant)
        .map(|(named, _)| named.name.clone())
        .collect()
}

fn analyse_in<'t>(tree: &'t SyntaxTree, bindings: Option<&'t Bindings>) -> Compiled {
    let mut cx = Cx {
        tree,
        diagnostics: Vec::new(),
        symbols: BTreeMap::new(),
        signatures: Vec::new(),
        globals: Vec::new(),
        bindings,
        imports: Vec::new(),
        views: Vec::new(),
    };
    let mut bodies: Vec<(&Node, usize)> = Vec::new();
    let mut inits: Vec<(&Node, usize)> = Vec::new();
    let mut module_globals = Vec::new();
    let exports = export::read(&mut cx, &tree.root);
    for decl in tree.root.nodes() {
        if exports.refused.contains(&decl.start) {
            cx.poison(decl);
            continue;
        }
        let entry = is_entry(&cx, decl);
        if let Some(beyond) = level::beyond_l1(decl, bindings.is_some(), entry) {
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
                    let index = cx.globals.len();
                    if cx.declare(name, Symbol::Global(index)) {
                        cx.globals.push(GlobalVar { ty, constant });
                        module_globals.push(Global {
                            name: cx.text(name).to_owned(),
                            ty,
                        });
                        inits.push((declarator, index));
                    }
                }
            }
            _ => {}
        }
    }
    let mut functions = Vec::new();
    for (decl, index) in bodies {
        functions.push(Body::function(&mut cx, decl, index));
    }
    let has_init = inits.iter().any(|(d, _)| d.nodes().next().is_some());
    let init = has_init.then(|| {
        functions.push(Body::initialiser(&mut cx, &inits));
        FuncId(functions.len() as u32 - 1)
    });
    let mut diagnostics = cx.diagnostics;
    diagnostics.sort_by_key(|d| d.span.as_ref().map_or(0, |s| s.start));
    Compiled {
        diagnostics,
        views: cx.views,
        fields: exports.fields,
        constants: constant_names(&module_globals, &cx.globals),
        behaviour: exports.behaviour,
        module: Module {
            globals: module_globals,
            imports: cx.imports,
            functions,
            init,
        },
    }
}
