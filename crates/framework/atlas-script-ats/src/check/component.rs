//! `component`: what an entity carries (language page, section 7.2; grammar page, sections 3 and
//! 10). Every field is state of the entity, an exported one is also set in the scene, and the
//! handlers and functions of the component read them by name.
//!
//! In the program a field is a variable, as a `shared var` is: the run puts the values of an
//! entity there before a call and takes them back after it. What happens once for an entity is a
//! variable too, a flag nobody else sees: `Start` for `on start`, and one for each first value
//! that is worked out in the run (`pub var current = maximum`).

use std::collections::BTreeMap;

use atlas_lang::{Type, Value};
use atlas_reflect::{FieldRange, FieldSchema, Value as Data};
use atlas_script::{Does, OwnComponent, OwnField, Unit, View};

use super::names::guess;
use super::{name_of, value_node, Checker, Local, Place, ReadView};
use crate::errors::{
    ATTRIBUTE_ARGUMENTS, ATTRIBUTE_PLACE, HANDLER_TWICE, NO_ENTITY, NO_FIRST_VALUE,
    UNKNOWN_ATTRIBUTE, USED_TOO_EARLY,
};
use crate::syntax::{Node, NodeKind as N};
use crate::token::TokenKind as T;
use crate::tree::{Do, Expr, Function, Keep, Kind, Shared, Stmt, Ty};

/// The component every place of an entity is in.
const PLACE: &str = "LocalTransform"; // fixed: the engine's component, atlas-scene
/// What `entity` has of it, and the field each one is.
pub(super) const OF_ENTITY: [(&str, &str); 3] = [
    ("position", "translation"),
    ("rotation", "rotation"),
    ("scale", "scale"),
]; // fixed: language page, section 5

/// The flag of `on start`. A field begins with a small letter, so none has the name of a flag.
const START: &str = "Start"; // fixed: a key of a saved game
/// What the name of the flag of a first value begins with, before the name of the field.
const HAS: &str = "Has_"; // fixed: a key of a saved game

/// The attributes of a field.
const ATTRIBUTES: [&str; 7] = [
    "range", "step", "unit", "group", "hidden", "advanced", "was",
]; // fixed: those of every language, inspector-scripts section 4
/// Those of a later package.
const ATTRIBUTES_LATER: [(&str, &str); 3] = [
    ("replicate", "NW-17"),
    ("batch", "SRT-12"),
    ("visual", "SRT-19"),
]; // fixed: the packages page and the network page

/// A component of the file while it is read.
pub(super) struct Component<'a> {
    name: &'a str,
    /// Its fields, functions and the components it uses, by name.
    pub(super) scope: BTreeMap<&'a str, (Local, usize)>,
    pub(super) views: Vec<ReadView<'a>>,
    /// The nodes of its fields with their place among the shared values.
    fields: Vec<(&'a Node, usize)>,
    /// `on start` and `on tick`: the place among the functions and in the text.
    start: Option<(usize, usize)>,
    tick: Option<(usize, usize)>,
    /// The first values that the run works out: the field and how it gets it.
    first: Vec<(usize, Stmt)>,
    own: Vec<OwnField>,
}

/// What the attributes of a field say.
#[derive(Default)]
struct Attributes {
    range: Option<FieldRange>,
    step: Option<f64>,
    unit: Option<String>,
    group: Option<String>,
    hidden: bool,
    advanced: bool,
    was: Vec<String>,
}

/// The name of an attribute, and its values.
fn attribute_name(node: &Node) -> Option<&crate::token::Token> {
    node.tokens().find(|t| t.kind != T::At)
}

/// Whether `on` of a handler is followed by `word`.
fn moment<'t>(text: &'t str, node: &Node) -> &'t str {
    let after = node.tokens().skip_while(|t| t.kind != T::On).nth(1);
    after
        .and_then(|t| text.get(t.start..t.end))
        .unwrap_or_default()
}

/// The value of the inspector for `value`, a value of the program.
fn data(value: &Value) -> Data {
    match value {
        Value::Bool(flag) => Data::Bool(*flag),
        Value::I32(n) => Data::Int(i64::from(*n)),
        Value::I64(n) => Data::Int(*n),
        Value::U32(n) => Data::UInt(u64::from(*n)),
        Value::U64(n) => Data::UInt(*n),
        // The shortest number that is the same `f32`: 2.1, not 2.0999999046325684.
        Value::F32(x) => Data::Float(format!("{x}").parse().unwrap_or(f64::from(*x))),
        Value::F64(x) => Data::Float(*x),
        Value::Str(text) => Data::Str(text.to_string()),
    }
}

/// The value a field without one starts with.
fn zero(ty: Type) -> Value {
    match ty {
        Type::Str => Value::Str(atlas_lang::Text::EMPTY),
        ty => Value::from_bits(ty, 0),
    }
}

/// The name the inspector knows a type by.
fn type_name(ty: Type) -> &'static str {
    match ty {
        Type::Str => "String",
        ty => ty.name(),
    }
}

impl<'a> Checker<'a> {
    /// Declares the parts of the component `node`.
    pub(super) fn component(&mut self, name: &'a str, node: &'a Node) {
        let index = self.components.len();
        let mut used = Vec::new();
        self.scopes = vec![BTreeMap::new()];
        self.views.clear();
        let mut component = Component {
            name,
            scope: BTreeMap::new(),
            views: Vec::new(),
            fields: Vec::new(),
            start: None,
            tick: None,
            first: Vec::new(),
            own: Vec::new(),
        };
        for part in node.child(N::Block).into_iter().flat_map(Node::nodes) {
            if part.kind != N::Variable {
                self.misplaced_attributes(part);
            }
            match part.kind {
                N::Uses => {
                    if self.asked(part, &mut used).is_some() {
                        self.view(part);
                    }
                }
                N::Variable => {
                    let Some(token) = name_of(part) else {
                        continue;
                    };
                    let shared = self.out.shared.len();
                    self.bind(token, Local::State(shared));
                    self.out.shared.push(Shared {
                        name: format!("{name} {}", self.word(token)),
                        keep: Keep::of(Type::I64),
                        value: Value::I64(0),
                    });
                    component.fields.push((part, shared));
                }
                N::Func => {
                    let Some(token) = name_of(part) else {
                        continue;
                    };
                    self.bind(token, Local::Function(self.functions.len()));
                    self.part(index, &format!("{name}.{}", self.word(token)), part);
                }
                N::Handler => {
                    let word = moment(self.text, part);
                    let place = if word == "start" {
                        &mut component.start
                    } else {
                        &mut component.tick
                    };
                    let here = (self.functions.len(), part.start);
                    if let Some((_, first)) = place.replace(here) {
                        let args = [
                            ("component", format!("`{name}`")),
                            ("handler", format!("`on {word}`")),
                            ("first", self.line(first).to_string()),
                        ];
                        self.say(&HANDLER_TWICE, &args, part);
                    }
                    self.part(index, &format!("{name}.on {word}"), part);
                }
                _ => {}
            }
        }
        component.scope = self.scopes.pop().unwrap_or_default();
        component.views = std::mem::take(&mut self.views);
        self.components.push(component);
    }

    /// Declares a function or a handler of the component `index`.
    fn part(&mut self, index: usize, name: &str, node: &'a Node) {
        self.functions.push((node, Some(index)));
        let function = self.head(name, node);
        self.out.functions.push(function);
    }

    /// Goes to the component `index`, or to none.
    pub(super) fn enter(&mut self, index: Option<usize>) {
        self.inside = index;
        let component = index.and_then(|i| self.components.get(i));
        self.scopes = component.map(|c| c.scope.clone()).into_iter().collect();
        self.views = component.map(|c| c.views.clone()).unwrap_or_default();
        self.scopes.push(BTreeMap::new());
    }

    /// Leaves it, and keeps what its lines asked of the entity.
    pub(super) fn leave(&mut self) {
        let views = std::mem::take(&mut self.views);
        if let Some(component) = self.inside.and_then(|i| self.components.get_mut(i)) {
            component.views = views;
        }
        self.inside = None;
        self.scopes.clear();
    }

    /// The view of the place of the entity, for `entity.position` and its family.
    pub(super) fn entity_view(&mut self, node: &'a Node) -> Option<usize> {
        if let Place::Before(_) = self.place {
            self.only_while_running("the entity".to_owned(), node);
            return None;
        }
        if self.inside.is_none() && self.place != Place::System {
            self.say(&NO_ENTITY, &[("what", self.quoted(node))], node);
            return None;
        }
        let here = |v: &ReadView<'_>| v.component.is_some_and(|c| c.name == PLACE);
        if let Some(view) = self.views.iter().position(here) {
            return Some(view);
        }
        let Some(component) = self.bindings.component(PLACE) else {
            self.not_built("a place of an entity in this program", "ATS-3", node);
            return None;
        };
        self.views.push(ReadView {
            node: None,
            write: false,
            component: Some(component),
        });
        Some(self.views.len() - 1)
    }

    // First values.

    /// Works out the first value of every field, and what the scene and the inspector know of it.
    pub(super) fn first_values(&mut self) {
        for index in 0..self.components.len() {
            let fields = self
                .components
                .get_mut(index)
                .map(|c| std::mem::take(&mut c.fields));
            let mut group = None;
            for (node, shared) in fields.unwrap_or_default() {
                self.enter(Some(index));
                let attributes = self.attributes(node);
                let field = self.field_of(node, shared, attributes, &mut group);
                self.leave();
                let Some(component) = self.components.get_mut(index) else {
                    continue;
                };
                match field {
                    Some((own, first)) => {
                        component.own.push(own);
                        component.first.extend(first.map(|first| (shared, first)));
                    }
                    None => {
                        self.broken.insert(shared);
                    }
                }
            }
        }
    }

    /// A field, and the line that gives it its first value when that is worked out in the run;
    /// `None` when it has a message.
    fn field_of(
        &mut self,
        node: &'a Node,
        shared: usize,
        attributes: Attributes,
        group: &mut Option<String>,
    ) -> Option<(OwnField, Option<Stmt>)> {
        let token = name_of(node)?;
        let name = self.word(token);
        let shown = node.token(T::Export).is_some();
        let typed = match node.child(N::Type) {
            None => None,
            Some(ty) => Some((ty, self.kept_type(ty)?)),
        };
        let mut later = None;
        let (keep, value) = match (value_node(node), typed) {
            (Some(_), _) if shown => self.first_value(node)?,
            (Some(value), typed) => {
                let wanted = typed.map(|(_, (ty, _))| ty);
                let quoted = format!("`{name}`");
                self.place = Place::First(quoted.clone(), shared);
                let found = match wanted {
                    Some(wanted) => self.value_as(value, wanted, &quoted),
                    None => self.value(value),
                };
                self.place = Place::Function;
                let found = found?;
                if self.is_known(&found) {
                    self.first_value(node)?
                } else {
                    let keep = typed.and_then(|(_, (_, keep))| keep);
                    let keep = keep.unwrap_or(Keep::of(found.ty.ir()));
                    self.set_shared(shared, keep, zero(keep.ir));
                    later = self.store(shared, found, quoted).map(|kind| Stmt {
                        kind,
                        line: self.line_of(node),
                    });
                    (keep, zero(keep.ir))
                }
            }
            (None, Some((_, (ty, keep)))) if shown => {
                let keep = keep.unwrap_or(Keep::of(ty.ir()));
                (keep, zero(keep.ir))
            }
            (None, _) => {
                self.say(&NO_FIRST_VALUE, &[("name", format!("`{name}`"))], node);
                return None;
            }
        };
        if let Some(named) = attributes.group.filter(|_| shown) {
            *group = (!named.is_empty()).then_some(named);
        }
        let short = typed.filter(|(_, (_, keep))| keep.is_some());
        let ty = short.map_or(type_name(keep.ir), |(node, _)| self.text_of(node));
        let schema = FieldSchema {
            name: name.to_owned(),
            type_name: ty.to_owned(),
            doc: self.docs_of(node),
            default: later.is_none().then(|| data(&value)),
            range: attributes.range,
            step: attributes.step,
            unit: attributes.unit,
            group: group.clone().filter(|_| shown),
            hidden: attributes.hidden,
            advanced: attributes.advanced,
            was: attributes.was,
        };
        self.set_shared(shared, keep, value);
        let own = OwnField {
            schema,
            variable: self.out.shared.get(shared)?.name.clone(),
            shown,
            range: keep.range,
        };
        Some((own, later))
    }

    fn set_shared(&mut self, index: usize, keep: Keep, value: Value) {
        if let Some(shared) = self.out.shared.get_mut(index) {
            (shared.keep, shared.value) = (keep, value);
        }
    }

    /// Whether the machine can work `value` out before the run.
    fn is_known(&self, value: &Expr) -> bool {
        match &value.kind {
            Kind::Const(_) | Kind::Whole(_) => true,
            Kind::Slot(_) | Kind::Shared(_) | Kind::Field(_) | Kind::Call(..) => false,
            Kind::Convert(_, x)
            | Kind::Fits { value: x, .. }
            | Kind::Number { value: x, .. }
            | Kind::ToInt(_, x)
            | Kind::Negate(x)
            | Kind::CheckedNegate(x)
            | Kind::Abs(x)
            | Kind::Not(x) => self.is_known(x),
            Kind::Binary(_, a, b) | Kind::Checked(_, a, b) | Kind::Compare(_, a, b) => {
                self.is_known(a) && self.is_known(b)
            }
            Kind::Choice(parts) => parts.iter().all(|x| self.is_known(x)),
            Kind::And(list) | Kind::Or(list) | Kind::Join(list) => {
                list.iter().all(|x| self.is_known(x))
            }
            Kind::Engine { import, args, ret } => {
                let params: Vec<Type> = args.iter().map(|x| x.ty.ir()).collect();
                let call = self.bindings.linked(import, &params, *ret);
                call.is_some_and(|(call, _)| matches!(call.does, Does::Maths(_)))
                    && args.iter().all(|x| self.is_known(x))
            }
        }
    }

    /// Says that the first value of a field uses `what`, which comes after it.
    pub(super) fn too_early(&mut self, what: String, at: &Node) {
        if let Place::First(name, _) = &self.place {
            let args = [("name", name.clone()), ("what", what)];
            self.say(&USED_TOO_EARLY, &args, at);
        }
    }

    /// The `##` lines above a declaration, one line each.
    fn docs_of(&self, node: &Node) -> Option<String> {
        let line = |t: &crate::token::Token| {
            let text = self.word(t).trim_start_matches('#');
            text.strip_prefix(' ').unwrap_or(text).trim_end()
        };
        let docs = node.tokens().filter(|t| t.kind == T::Doc);
        let lines: Vec<&str> = docs.map(line).collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    // Attributes.

    /// Refuses the attributes of a declaration that is no field.
    pub(super) fn misplaced_attributes(&mut self, node: &'a Node) {
        for attribute in node.nodes().filter(|n| n.kind == N::Attribute) {
            if let Some(name) = self.known_attribute(attribute) {
                self.attribute_place(name, "it is for a field of a component", attribute);
            }
        }
    }

    fn attribute_place(&mut self, name: &str, why: &str, at: &Node) {
        let args = [("name", format!("`@{name}`")), ("why", why.to_owned())];
        self.say(&ATTRIBUTE_PLACE, &args, at);
    }

    /// The name of an attribute of the language; a message for any other.
    fn known_attribute(&mut self, node: &'a Node) -> Option<&'static str> {
        let token = attribute_name(node)?;
        let name = self.word(token);
        if let Some(known) = ATTRIBUTES.iter().find(|known| **known == name) {
            return Some(known);
        }
        if let Some((_, package)) = ATTRIBUTES_LATER.iter().find(|(later, _)| *later == name) {
            self.not_built(&format!("`@{name}`"), package, node);
            return None;
        }
        let (text, one) = guess(name, ATTRIBUTES.into_iter());
        let args = [("name", format!("`@{name}`")), ("guess", text)];
        match one {
            Some(one) => {
                let fix = (token.start, token.end, one);
                self.say_with_fix(&UNKNOWN_ATTRIBUTE, &args, node, fix);
            }
            None => self.say(&UNKNOWN_ATTRIBUTE, &args, node),
        }
        None
    }

    /// What the attributes of the field `node` say.
    fn attributes(&mut self, node: &'a Node) -> Attributes {
        let mut out = Attributes::default();
        let shown = node.token(T::Export).is_some();
        let mut seen = Vec::new();
        for attribute in node.nodes().filter(|n| n.kind == N::Attribute) {
            let Some(name) = self.known_attribute(attribute) else {
                continue;
            };
            if name != "was" && !shown {
                let why = "it is for a field the inspector shows, an `export var`";
                self.attribute_place(name, why, attribute);
                continue;
            }
            if name != "was" && seen.contains(&name) {
                self.attribute_place(name, "the field already has one", attribute);
                continue;
            }
            seen.push(name);
            let takes = match name {
                "range" => "two numbers, the smaller one first",
                "step" => "one number above zero",
                "was" => "an earlier name of the field, in quotes",
                "unit" => "one text in quotes",
                "group" => "one text in quotes, empty to end the group",
                _ => "no value",
            };
            if self.attribute(name, attribute, &mut out).is_none() {
                let args = [
                    ("name", format!("`@{name}`")),
                    ("expected", takes.to_owned()),
                ];
                self.say(&ATTRIBUTE_ARGUMENTS, &args, attribute);
            }
        }
        out
    }

    /// Reads the attribute `name`; `None` when its values are not the ones it takes.
    fn attribute(&mut self, name: &str, node: &'a Node, out: &mut Attributes) -> Option<()> {
        let args = node.child(N::Args);
        let args: Vec<&'a Node> = args.into_iter().flat_map(Node::nodes).collect();
        if args.iter().any(|a| a.token(T::Colon).is_some()) {
            return None;
        }
        let args: Vec<&'a Node> = args.iter().filter_map(|a| a.nodes().next()).collect();
        let values: Vec<Value> = args
            .into_iter()
            .map(|arg| self.attribute_value(name, arg))
            .collect::<Option<_>>()?;
        let number = |value: &Value| match *value {
            Value::I64(n) => Some(n as f64),
            Value::F64(x) => Some(x).filter(|x| x.is_finite()),
            _ => None,
        };
        match (name, &values[..]) {
            ("range", [min, max]) => {
                let (min, max) = (number(min)?, number(max)?);
                out.range = (min <= max).then_some(FieldRange { min, max });
                out.range.map(|_| ())
            }
            ("step", [step]) => {
                out.step = number(step).filter(|step| *step > 0.0);
                out.step.map(|_| ())
            }
            ("unit", [Value::Str(text)]) if !text.is_empty() => {
                out.unit = Some(text.to_string());
                Some(())
            }
            ("group", [Value::Str(text)]) => {
                out.group = Some(text.to_string());
                Some(())
            }
            ("was", [Value::Str(text)]) if !text.is_empty() => {
                out.was.push(text.to_string());
                Some(())
            }
            ("hidden", []) => {
                out.hidden = true;
                Some(())
            }
            ("advanced", []) => {
                out.advanced = true;
                Some(())
            }
            _ => None,
        }
    }

    /// A value of an attribute, known now.
    fn attribute_value(&mut self, name: &str, node: &'a Node) -> Option<Value> {
        let name = format!("`@{name}`");
        let outside = std::mem::replace(&mut self.place, Place::Before(name.clone()));
        let found = self.value(node);
        self.place = outside;
        self.worked_out(name, found?, node).map(|(_, value)| value)
    }

    // The end.

    /// Makes the units of the components and what the run knows of them. First what happens once
    /// for an entity, component by component; then the systems and `on tick`, as the file has them.
    pub(super) fn finish(&mut self) {
        let mut units = std::mem::take(&mut self.units);
        for (index, component) in std::mem::take(&mut self.components).into_iter().enumerate() {
            let views: Vec<View> = component.views.iter().filter_map(ReadView::unit).collect();
            let unit = |entry: String, once: Vec<String>| Unit {
                entry,
                views: views.clone(),
                component: Some(index),
                once,
                ..Unit::default()
            };
            let mut own = component.own;
            let (mut once, mut lines) = (Vec::new(), Vec::new());
            for (shared, first) in component.first {
                let name = own.iter().find(|f| {
                    let of = self.out.shared.get(shared);
                    of.is_some_and(|s| s.name == f.variable)
                });
                let Some(field) = name.map(|f| f.schema.clone()) else {
                    continue;
                };
                let was = field.was.iter().map(|was| format!("{HAS}{was}")).collect();
                let flag = self.flag(component.name, &format!("{HAS}{}", field.name), was);
                lines.push(unless_done(flag.0, vec![first]));
                once.push(flag.1.variable.clone());
                own.push(flag.1);
            }
            let started = component.start.map(|(function, _)| function);
            if started.is_some() {
                let flag = self.flag(component.name, START, Vec::new());
                let body = started.and_then(|f| self.out.functions.get_mut(f));
                let body = body.map(|f| std::mem::take(&mut f.body));
                let body = body.unwrap_or_default();
                // The flag goes first: `return` ends the lines, and a call that fails keeps none.
                lines.push(unless_done(flag.0, body));
                once.push(flag.1.variable.clone());
                own.push(flag.1);
            }
            if !lines.is_empty() {
                let function = started.unwrap_or_else(|| {
                    self.out.functions.push(Function {
                        name: format!("{}.first values", component.name),
                        ..Function::default()
                    });
                    self.out.functions.len() - 1
                });
                if let Some(function) = self.out.functions.get_mut(function) {
                    function.body = lines;
                    let entry = function.name.clone();
                    let at = component.start.map_or(0, |(_, at)| at);
                    units.push((false, (index, at), unit(entry, once)));
                }
            }
            if let Some((function, at)) = component.tick {
                let entry = self.out.functions.get(function).map(|f| f.name.clone());
                units.push((true, (0, at), unit(entry.unwrap_or_default(), Vec::new())));
            }
            self.out.components.push(OwnComponent {
                name: component.name.to_owned(),
                uses: views.iter().map(|v| v.component.clone()).collect(),
                fields: own,
            });
        }
        units.sort_by_key(|(after, at, _)| (*after, *at));
        self.out.units = units.into_iter().map(|(.., unit)| unit).collect();
    }

    /// A new flag of the component `of`: its place among the shared values, and the field it is.
    fn flag(&mut self, of: &str, name: &str, was: Vec<String>) -> (usize, OwnField) {
        let variable = format!("{of} {name}");
        self.out.shared.push(Shared {
            name: variable.clone(),
            keep: Keep::of(Type::Bool),
            value: Value::Bool(false),
        });
        let schema = FieldSchema {
            was,
            // Nobody wrote it, so no message names it.
            hidden: true,
            ..FieldSchema::new(name, "bool")
        };
        let field = OwnField {
            schema,
            variable,
            shown: false,
            range: None,
        };
        (self.out.shared.len() - 1, field)
    }
}

/// The `lines`, only while the flag is not set, which they set.
fn unless_done(flag: usize, mut lines: Vec<Stmt>) -> Stmt {
    let line = lines.first().map_or(0, |l| l.line);
    let done = Expr::new(Kind::Shared(flag), Ty::Bool, line);
    let not = Expr::new(Kind::Not(Box::new(done)), Ty::Bool, line);
    let yes = Expr::new(Kind::Const(Value::Bool(true)), Ty::Bool, line);
    let set = Stmt {
        kind: Do::SetShared(flag, yes),
        line,
    };
    lines.insert(0, set);
    Stmt {
        kind: Do::If(vec![(not, lines)], Vec::new()),
        line,
    }
}
