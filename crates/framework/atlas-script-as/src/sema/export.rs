//! Exported fields (IN-1 of [inspector-scripts](../../../../docs/design/studio/inspector-scripts.md)
//! section 4.1): the metadata blocks of file-level declarations. An `[export]` module variable of
//! a number or bool type is a field with its default, range, step, unit, group, flags, earlier
//! names and `///` doc; `[behaviour]` on `tick` marks the script as a component. The list is read
//! from the tree, never by running the script (decision D7).

use atlas_lang::{Type, Value as Constant};
use atlas_reflect::{FieldRange, FieldSchema, Value};

use super::{rules, text, Cx};
use crate::errors::{
    ATTRIBUTE_ARGUMENTS, BAD_RANGE, EXPORT_TYPE, MISPLACED_ATTRIBUTE, NOT_CONSTANT, NO_BEHAVIOUR,
    UNKNOWN_ATTRIBUTE,
};
use crate::syntax::{Node, NodeKind as N};
use crate::token::{Token, TokenKind as T};
use atlas_script::ENTRY;

/// The attributes the analyser knows.
// fixed: inspector-scripts section 4.1 (later: slider, choices, multiline, drawer)
const KNOWN: [&str; 9] = [
    "export",
    "behaviour",
    "range",
    "step",
    "unit",
    "group",
    "hidden",
    "advanced",
    "was",
];

/// What the metadata of a file says.
pub(super) struct Exports {
    /// The exported fields in declaration order.
    pub(super) fields: Vec<FieldSchema>,
    /// `tick` carries `[behaviour]`.
    pub(super) behaviour: bool,
    /// The start of each declaration refused here (an exported type not supported yet): the
    /// main pass skips it, so it is reported once.
    pub(super) refused: Vec<usize>,
}

/// The attributes of one declaration, checked.
#[derive(Default)]
struct Attributes {
    /// Every attribute that was read, by name, with its name token (for placement errors).
    named: Vec<(&'static str, Token)>,
    range: Option<FieldRange>,
    step: Option<f64>,
    unit: Option<String>,
    /// `Some("")` ends the running group.
    group: Option<String>,
    was: Vec<String>,
}

impl Attributes {
    fn token(&self, name: &str) -> Option<Token> {
        self.named.iter().find(|(n, _)| *n == name).map(|(_, t)| *t)
    }

    fn has(&self, name: &str) -> bool {
        self.token(name).is_some()
    }
}

/// Reads the metadata of every file-level declaration of `root`, reporting misplaced or
/// malformed attributes.
pub(super) fn read(cx: &mut Cx<'_>, root: &Node) -> Exports {
    let tokens = cx.tree.tokens();
    let mut out = Exports {
        fields: Vec::new(),
        behaviour: false,
        refused: Vec::new(),
    };
    let mut group: Option<String> = None;
    let mut first_field: Option<Token> = None;
    for decl in root.nodes() {
        if decl.kind == N::Func {
            refuse_nested(cx, decl);
        }
        if decl.child(N::Metadata).is_none() {
            continue;
        }
        let attrs = attributes(cx, decl);
        match decl.kind {
            N::Var => {
                let ty = match exported_type(cx, decl, &attrs) {
                    Exported::Field(ty) => ty,
                    Exported::Refused => {
                        out.refused.push(decl.start);
                        continue;
                    }
                    Exported::NotAField => continue,
                };
                if let Some(g) = &attrs.group {
                    group = (!g.is_empty()).then(|| g.clone());
                }
                let doc = doc_above(cx, &tokens, decl);
                for declarator in decl.nodes().filter(|n| n.kind == N::Declarator) {
                    let Some(name) = declarator.token(T::Ident) else {
                        continue;
                    };
                    let text = cx.text(name).to_owned();
                    if out.fields.iter().any(|f| f.name == text) {
                        continue; // the main pass reports the duplicate
                    }
                    first_field.get_or_insert(*name);
                    let default = default_of(cx, declarator, ty, &text);
                    out.fields.push(FieldSchema {
                        name: text,
                        type_name: rust_name(ty).to_owned(),
                        doc: doc.clone(),
                        default,
                        range: attrs.range,
                        step: attrs.step,
                        unit: attrs.unit.clone(),
                        group: group.clone(),
                        hidden: attrs.has("hidden"),
                        advanced: attrs.has("advanced"),
                        was: attrs.was.clone(),
                    });
                }
            }
            N::Func => {
                let tick = decl.token(T::Ident).is_some_and(|t| cx.text(t) == ENTRY);
                for (name, token) in &attrs.named {
                    match *name {
                        "behaviour" if tick => out.behaviour = true,
                        "behaviour" => misplaced(cx, name, "a function other than tick", token),
                        _ => misplaced(cx, name, "a function", token),
                    }
                }
            }
            // Classes, namespaces and the rest are beyond L1: the level check reports them.
            _ => {}
        }
    }
    if let (false, Some(name)) = (out.behaviour, first_field) {
        let text = cx.text(&name).to_owned();
        cx.error(&NO_BEHAVIOUR, &[("name", text)], name.start, name.end);
    }
    out
}

/// What a variable with metadata is.
enum Exported {
    /// An exported field of this type.
    Field(Type),
    /// Exported, but of a type that cannot be exported yet (reported).
    Refused,
    /// Not a field (its misplaced attributes reported).
    NotAField,
}

/// Checks the placement of a variable's attributes and the type of an exported one.
fn exported_type(cx: &mut Cx<'_>, decl: &Node, attrs: &Attributes) -> Exported {
    let Some(ty) = decl.child(N::Type) else {
        return Exported::NotAField;
    };
    if let Some(token) = attrs.token("behaviour") {
        misplaced(cx, "behaviour", "a variable", &token);
    }
    let Some(export) = attrs.token("export") else {
        for (name, token) in attrs.named.iter().filter(|(n, _)| *n != "behaviour") {
            misplaced(cx, name, "a variable that is not exported", token);
        }
        return Exported::NotAField;
    };
    if ty.token(T::Const).is_some() {
        misplaced(cx, "export", "a const variable", &export);
        return Exported::NotAField;
    }
    let significant: Vec<&Token> = ty.tokens().collect();
    if let [only] = significant.as_slice() {
        if let Some(primitive) = rules::primitive(only.kind) {
            return Exported::Field(primitive);
        }
    }
    let first = significant.first().map(|t| cx.text(t)).unwrap_or_default();
    if first == text::TYPE && significant.len() == 1 && ty.child(N::TemplateArgs).is_none() {
        return Exported::Field(Type::Str);
    }
    let nested = ty.child(N::TemplateArgs).is_some() || ty.child(N::Scope).is_some();
    let slice = if nested
        || significant
            .iter()
            .any(|t| matches!(t.kind, T::LBracket | T::At))
    {
        "package IN-12"
    } else if significant.first().is_some_and(|t| t.kind == T::Ident) {
        "analyser slice S3 (package IN-11)"
    } else {
        "a later analyser slice"
    };
    let name = cx.tree.node_text(ty).trim().to_owned();
    cx.error(
        &EXPORT_TYPE,
        &[("type", name), ("slice", slice.to_owned())],
        ty.start,
        ty.end,
    );
    Exported::Refused
}

/// Metadata inside a function (on a local variable) is refused.
fn refuse_nested(cx: &mut Cx<'_>, func: &Node) {
    let blocks: Vec<&Node> = func
        .descendants()
        .into_iter()
        .filter(|n| n.kind == N::Metadata && !func.nodes().any(|c| std::ptr::eq(c, *n)))
        .collect();
    for attribute in blocks.iter().flat_map(|b| b.nodes()) {
        if let Some(token) = attribute.token(T::Ident) {
            let name = cx.text(token).to_owned();
            misplaced(cx, &name, "a local variable", token);
        }
    }
}

fn misplaced(cx: &mut Cx<'_>, attribute: &str, place: &str, token: &Token) {
    cx.error(
        &MISPLACED_ATTRIBUTE,
        &[
            ("attribute", attribute.to_owned()),
            ("place", place.to_owned()),
        ],
        token.start,
        token.end,
    );
}

/// Checks the attributes of every metadata block of `decl`.
fn attributes(cx: &mut Cx<'_>, decl: &Node) -> Attributes {
    let mut out = Attributes::default();
    let blocks = decl.nodes().filter(|n| n.kind == N::Metadata);
    for attribute in blocks.flat_map(|b| b.nodes().filter(|n| n.kind == N::Attribute)) {
        let Some(token) = attribute.token(T::Ident) else {
            continue;
        };
        let text = cx.text(token);
        let Some(&name) = KNOWN.iter().find(|k| **k == text) else {
            let text = text.to_owned();
            cx.error(
                &UNKNOWN_ATTRIBUTE,
                &[("name", text)],
                token.start,
                token.end,
            );
            continue;
        };
        if name != "was" && out.has(name) {
            misplaced(cx, name, "a declaration that already has it", token);
            continue;
        }
        let list = attribute.child(N::ArgList);
        let args: Vec<Option<&Node>> = list.map_or_else(Vec::new, |l| {
            l.nodes()
                .filter(|a| a.kind == N::Arg)
                .map(|a| a.token(T::Colon).map_or_else(|| a.nodes().next(), |_| None))
                .collect()
        });
        let wrong = |cx: &mut Cx<'_>, expected: &str| {
            cx.error(
                &ATTRIBUTE_ARGUMENTS,
                &[("name", name.to_owned()), ("expected", expected.to_owned())],
                attribute.start,
                attribute.end,
            );
        };
        match name {
            "range" => {
                let numbers: Vec<Option<f64>> = args.iter().map(|a| number(cx, *a)).collect();
                let [Some(min), Some(max)] = numbers.as_slice() else {
                    wrong(cx, "two numbers: range(min, max)");
                    continue;
                };
                if min > max {
                    let bounds = [("min", min.to_string()), ("max", max.to_string())];
                    cx.error(&BAD_RANGE, &bounds, attribute.start, attribute.end);
                    continue;
                }
                out.range = Some(FieldRange {
                    min: *min,
                    max: *max,
                });
            }
            "step" => {
                let step = if let [one] = args.as_slice() {
                    number(cx, *one).filter(|s| *s > 0.0 && s.is_finite())
                } else {
                    None
                };
                let Some(step) = step else {
                    wrong(cx, "one number above zero");
                    continue;
                };
                out.step = Some(step);
            }
            "unit" | "group" | "was" => {
                let value = if let [one] = args.as_slice() {
                    text_of(cx, *one)
                } else {
                    None
                };
                let empty_ok = name == "group";
                let value = value.filter(|v| empty_ok || !v.is_empty());
                let value = value.filter(|v| name != "was" || is_identifier(v));
                let Some(value) = value else {
                    wrong(cx, expected_text(name));
                    continue;
                };
                match name {
                    "unit" => out.unit = Some(value),
                    "group" => out.group = Some(value),
                    _ => out.was.push(value),
                }
            }
            _ if list.is_some() => {
                wrong(cx, "no arguments");
                continue;
            }
            _ => {}
        }
        out.named.push((name, *token));
    }
    out
}

fn expected_text(name: &str) -> &'static str {
    match name {
        "was" => "one earlier field name in double quotes",
        "group" => "one text in double quotes",
        _ => "one text in double quotes, not empty",
    }
}

fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A constant initialiser: a literal (several texts in a row are one) or a negated number literal.
enum Init {
    Bool(bool),
    Number(Constant, bool),
    Text(String),
    /// Not a constant.
    Other,
    /// A malformed literal the main pass reports.
    Invalid,
}

fn init_of(cx: &Cx<'_>, expr: &Node) -> Init {
    let (literal, negated) = match expr.kind {
        N::Literal => (expr, false),
        N::Prefix => {
            let signs: Vec<&Token> = expr.tokens().collect();
            match (signs.as_slice(), expr.child(N::Literal)) {
                ([sign], Some(literal)) if sign.kind == T::Minus => (literal, true),
                _ => return Init::Other,
            }
        }
        _ => return Init::Other,
    };
    let Some(token) = literal.tokens().next() else {
        return Init::Invalid;
    };
    match token.kind {
        T::String => {
            let mut whole = String::new();
            for token in literal.tokens() {
                text::read(cx.text(token), &mut whole);
            }
            Init::Text(whole)
        }
        T::True if !negated => Init::Bool(true),
        T::False if !negated => Init::Bool(false),
        T::Number => match rules::number(cx.text(token)) {
            Some(number) => Init::Number(number.value, negated),
            None => Init::Invalid,
        },
        _ => Init::Other,
    }
}

/// A number argument of an attribute.
fn number(cx: &Cx<'_>, expr: Option<&Node>) -> Option<f64> {
    match init_of(cx, expr?) {
        Init::Number(value, negated) => {
            let n = as_real(&value)?;
            Some(if negated { -n } else { n })
        }
        _ => None,
    }
}

fn as_real(value: &Constant) -> Option<f64> {
    Some(match *value {
        Constant::I32(n) => f64::from(n),
        Constant::I64(n) => n as f64,
        Constant::U32(n) => f64::from(n),
        Constant::U64(n) => n as f64,
        Constant::F32(n) => f64::from(n),
        Constant::F64(n) => n,
        Constant::Bool(_) | Constant::Str(_) => return None,
    })
}

/// A text argument of an attribute: one string in quotes, without escapes.
fn text_of(cx: &Cx<'_>, expr: Option<&Node>) -> Option<String> {
    let expr = expr?;
    if expr.kind != N::Literal {
        return None;
    }
    let token = expr.token(T::String)?;
    let text = cx.text(token);
    if text.starts_with("\"\"\"") || text.len() < 2 {
        return None;
    }
    let quote = text.get(..1)?;
    let inner = text.strip_prefix(quote)?.strip_suffix(quote)?;
    (!inner.contains(['\\', '\n', '\r'])).then(|| inner.to_owned())
}

/// The default of an exported field: its constant initialiser, or the value the variable
/// starts with when it has none. A non-constant initialiser is reported; one of the wrong
/// type gives no default (the main pass reports the mismatch).
fn default_of(cx: &mut Cx<'_>, declarator: &Node, ty: Type, name: &str) -> Option<Value> {
    let expr = if declarator.token(T::Eq).is_some() {
        declarator.nodes().next()
    } else if let Some(list) = declarator.child(N::ArgList) {
        let args: Vec<&Node> = list.nodes().filter(|n| n.kind == N::Arg).collect();
        match args.as_slice() {
            [one] => one.nodes().next(),
            _ => Some(list),
        }
    } else {
        return Some(zero(ty));
    };
    let expr = expr?;
    match init_of(cx, expr) {
        Init::Bool(b) => (ty == Type::Bool).then_some(Value::Bool(b)),
        Init::Number(value, negated) => number_value(&value, negated, ty),
        Init::Text(text) => (ty == Type::Str).then_some(Value::Str(text)),
        Init::Invalid => None,
        Init::Other => {
            cx.error(
                &NOT_CONSTANT,
                &[("name", name.to_owned())],
                expr.start,
                expr.end,
            );
            None
        }
    }
}

fn number_value(value: &Constant, negated: bool, ty: Type) -> Option<Value> {
    if ty.is_float() {
        let n = as_real(value)?;
        let n = if negated { -n } else { n };
        if ty == Type::F32 {
            // The shortest decimal of the 32-bit value the script holds: `2.1f` shows as 2.1,
            // and writing it back rounds to the same `f32`.
            return format!("{}", n as f32).parse().ok().map(Value::Float);
        }
        return Some(Value::Float(n));
    }
    let whole = match *value {
        Constant::I32(n) => i128::from(n),
        Constant::I64(n) => i128::from(n),
        Constant::U32(n) => i128::from(n),
        Constant::U64(n) => i128::from(n),
        _ => return None,
    };
    let whole = if negated { -whole } else { whole };
    if !rules::fits(whole, ty) {
        return None;
    }
    if ty.is_signed() {
        i64::try_from(whole).ok().map(Value::Int)
    } else {
        u64::try_from(whole).ok().map(Value::UInt)
    }
}

/// The value a variable of `ty` starts with.
fn zero(ty: Type) -> Value {
    match ty {
        Type::Bool => Value::Bool(false),
        Type::F32 | Type::F64 => Value::Float(0.0),
        Type::I32 | Type::I64 => Value::Int(0),
        Type::U32 | Type::U64 => Value::UInt(0),
        Type::Str => Value::Str(String::new()),
    }
}

/// The Rust name of a script type, as `FieldInfo::type_name` writes it.
fn rust_name(ty: Type) -> &'static str {
    match ty {
        Type::Bool => "bool",
        Type::I32 => "i32",
        Type::I64 => "i64",
        Type::U32 => "u32",
        Type::U64 => "u64",
        Type::F32 => "f32",
        Type::F64 => "f64",
        Type::Str => "String",
    }
}

/// The `///` lines directly above `decl` (no blank line between), one line each, without the
/// marker and one space after it; `////` is a plain comment.
fn doc_above(cx: &Cx<'_>, tokens: &[Token], decl: &Node) -> Option<String> {
    let first = decl
        .all_tokens()
        .into_iter()
        .find(|t| !t.kind.is_trivia())?;
    let mut at = tokens.partition_point(|t| t.start < first.start);
    let mut lines: Vec<String> = Vec::new();
    loop {
        let mut k = at;
        if let Some(space) = k.checked_sub(1).and_then(|i| tokens.get(i)) {
            if space.kind == T::Whitespace {
                if cx.text(space).matches('\n').count() > 1 {
                    break;
                }
                k -= 1;
            }
        }
        let Some(comment) = k.checked_sub(1).and_then(|i| tokens.get(i)) else {
            break;
        };
        let text = cx.text(comment);
        if comment.kind != T::LineComment || !text.starts_with("///") || text.starts_with("////") {
            break;
        }
        let own_line = match k.checked_sub(2).and_then(|i| tokens.get(i)) {
            None => true,
            Some(before) => before.kind == T::Whitespace && cx.text(before).contains('\n'),
        };
        if !own_line {
            break;
        }
        let line = text.get(3..).unwrap_or("");
        let line = line.strip_prefix(' ').unwrap_or(line).trim_end();
        lines.push(line.to_owned());
        at = k - 1;
    }
    lines.reverse();
    (!lines.is_empty()).then(|| lines.join("\n"))
}
