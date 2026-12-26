//! The rows of the inspector, with no UI: what each field of an entity is edited as. The
//! editor follows the value, the reflected type of a registered component (an enum type is a
//! dropdown) and the engine's field meanings (`atlas_scene::field_meaning`: names to choose
//! from, colours). A rotation of the transform is shown as Euler degrees. The range, step and
//! unit of a number come from its reflected field (`atlas_reflect::FieldInfo`); the scene's
//! `transform` takes them from the engine's `LocalTransform`.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use atlas_project::{ComponentTypes, EntityRow, SceneDoc};
use atlas_reflect::{Describe, FieldInfo, FieldRange, Value, VariantKind};
use atlas_scene::{FieldMeaning, LocalTransform};

use super::inspector_list::{list_of, list_rows};
use super::inspector_script::{script_rows, ScriptRow};
use super::number::{euler_degrees, quat_from_euler_degrees, tidy, NumberKind};

/// The row of the name field.
pub const NAME_ROW: &str = "r:name";
/// The widest declared range drawn as a slider; a wider one (a guard such as 0 to 10 000)
/// keeps the steppers.
pub const SLIDER_SPAN: f64 = 360.0; // fixed: separates ranges to drag across from guard ranges

/// A row of numbers on one line.
#[derive(Clone, Debug, PartialEq)]
pub struct VectorRow {
    /// The numbers shown (degrees for a rotation).
    pub values: Vec<f64>,
    /// The field names when the value is a struct (`{ x: .., y: .., z: .. }`), else a list.
    pub names: Option<Vec<String>>,
    /// Stored as a quaternion `[x, y, z, w]`, shown as Euler degrees.
    pub euler: bool,
}

impl VectorRow {
    /// The stored value with the number at `index` set to `v`.
    #[must_use]
    pub fn with(&self, index: usize, v: f64) -> Value {
        let mut values = self.values.clone();
        if let Some(slot) = values.get_mut(index) {
            *slot = v;
        }
        if self.euler {
            let e = [
                values.first().copied().unwrap_or(0.0),
                values.get(1).copied().unwrap_or(0.0),
                values.get(2).copied().unwrap_or(0.0),
            ];
            return Value::List(
                quat_from_euler_degrees(e)
                    .into_iter()
                    .map(Value::Float)
                    .collect(),
            );
        }
        match &self.names {
            Some(names) => Value::Struct(
                names
                    .iter()
                    .zip(values)
                    .map(|(n, v)| (n.clone(), Value::Float(v)))
                    .collect(),
            ),
            None => Value::List(values.into_iter().map(Value::Float).collect()),
        }
    }
}

/// What a row edits.
#[derive(Clone, Debug, PartialEq)]
pub enum RowKind {
    /// The entity name.
    Name,
    /// The header of a component.
    Section {
        /// Shown or folded.
        open: bool,
    },
    /// The band of a group of a script's fields.
    Group {
        /// Shown or folded.
        open: bool,
    },
    /// A number, text or flag.
    Scalar(Value),
    /// Up to four numbers on one row.
    Vector(VectorRow),
    /// One name of a fixed set (a reflected enum or an engine field's names).
    Choice {
        /// The names to choose from.
        options: Vec<String>,
        /// The name now.
        current: String,
    },
    /// A linear colour, `r g b` or `r g b a` from 0 to 1 (empty: none).
    Color(Vec<f64>),
    /// Anything else, shown as text.
    Other(String),
    /// The add-component button.
    Add,
    /// The header of a list of structs or of text: its length.
    List {
        /// How many items it holds.
        len: usize,
        /// Shown or folded.
        open: bool,
    },
    /// The header of one struct of a list (its fields follow).
    Item,
}

/// Where an item sits in its list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemAt {
    /// Its place, from 0.
    pub index: usize,
    /// The length of the list.
    pub len: usize,
}

/// One row of the grid.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The row's name (its local key): `r:name`, `c:<component>`, `f:<path>`, `r:add`.
    pub key: String,
    /// The component (or top-level field) it belongs to.
    pub component: Option<String>,
    /// The field inside the component, if any.
    pub field: Option<String>,
    /// The label.
    pub label: String,
    /// The editor.
    pub kind: RowKind,
    /// The declared type of the field, when the component is registered.
    pub type_name: Option<&'static str>,
    /// The range its numbers are kept in.
    pub range: Option<FieldRange>,
    /// The declared change of one step, instead of the step of its kind.
    pub step: Option<f64>,
    /// The unit shown after its numbers.
    pub unit: Option<Cow<'static, str>>,
    /// Which of its values differ among the selected entities (one per number of a vector).
    pub mixed: Vec<bool>,
    /// The item of a list it is (an item header, or a text item), with its move and remove
    /// buttons.
    pub item: Option<ItemAt>,
    /// The fields of the component that are its value together, a channel each
    /// ([`atlas_scene::COLOR_FIELDS`]); none for a row of one field.
    pub parts: &'static [&'static str],
    /// The everyday span of its number ([`atlas_scene::field_span`]).
    pub span: Option<[f64; 2]>,
    /// What it has as a row of a behaviour script.
    pub script: Option<Box<ScriptRow>>,
}

impl Row {
    pub(super) fn new(
        key: String,
        component: Option<String>,
        field: Option<String>,
        kind: RowKind,
    ) -> Self {
        let label = field
            .clone()
            .or_else(|| component.clone())
            .unwrap_or_default();
        Self {
            key,
            component,
            field,
            label,
            kind,
            type_name: None,
            range: None,
            step: None,
            unit: None,
            mixed: Vec::new(),
            item: None,
            parts: &[],
            span: None,
            script: None,
        }
    }

    /// What sets the row of the entity `id` at `path` to `value`: one `{id, path, value}`, or one
    /// for each of its [`Row::parts`].
    pub(super) fn sets(&self, id: &str, path: &str, value: Value) -> Vec<Value> {
        let set = |path: &str, value: Value| {
            let (id, path) = (Value::Str(id.to_owned()), Value::Str(path.to_owned()));
            crate::project::obj(&[("id", id), ("path", path), ("value", value)])
        };
        match (value, self.component.as_deref()) {
            (Value::List(items), Some(c)) if !self.parts.is_empty() => self
                .parts
                .iter()
                .zip(items)
                .map(|(part, v)| set(&format!("{c}.{part}"), v))
                .collect(),
            (value, _) => vec![set(path, value)],
        }
    }

    /// The component of `e` with the row's [`Row::parts`] set to `value`, and its name; none for
    /// a row of one field.
    pub(super) fn whole(&self, e: &EntityRow, value: &Value) -> Option<(String, Value)> {
        let component = self.component.as_ref().filter(|_| !self.parts.is_empty())?;
        let (_, Value::Struct(mut fields)) = e.fields.iter().find(|(n, _)| n == component)?.clone()
        else {
            return None;
        };
        let Value::List(items) = value else {
            return None;
        };
        for (name, held) in &mut fields {
            let part = self.parts.iter().position(|p| p == name);
            if let Some(v) = part.and_then(|i| items.get(i)) {
                held.clone_from(v);
            }
        }
        Some((component.clone(), Value::Struct(fields)))
    }

    /// Whether the value at `index` (any of them for none) differs among the selection.
    #[must_use]
    pub fn is_mixed(&self, index: Option<usize>) -> bool {
        match index {
            Some(i) => self.mixed.get(i).copied().unwrap_or(false),
            None => self.mixed.iter().any(|m| *m),
        }
    }

    /// The scene path the row's value is set at (`Component.field`, or the top-level field).
    #[must_use]
    pub fn path(&self) -> Option<String> {
        match (&self.component, &self.field) {
            (Some(c), Some(f)) => Some(format!("{c}.{f}")),
            (Some(c), None) => Some(c.clone()),
            _ => None,
        }
    }

    /// Whether it is the position, the rotation or the scale of a transform.
    pub(super) fn is_transform(&self) -> bool {
        self.component.as_deref() == Some(TRANSFORM) && matches!(self.kind, RowKind::Vector(_))
    }

    /// Whether the number of the row is a whole number.
    #[must_use]
    pub fn is_integer(&self) -> bool {
        match (&self.kind, self.type_name) {
            (_, Some(t)) => t.starts_with('i') || t.starts_with('u'),
            (RowKind::Scalar(v), None) => matches!(v, Value::Int(_) | Value::UInt(_)),
            _ => false,
        }
    }

    /// Whether the number of the row is never below zero by its type.
    #[must_use]
    pub fn is_unsigned(&self) -> bool {
        self.type_name.is_some_and(|t| t.starts_with('u'))
            || matches!(self.kind, RowKind::Scalar(Value::UInt(_)))
    }

    /// The kind of the row's numbers, for their step.
    #[must_use]
    pub fn number_kind(&self) -> NumberKind {
        NumberKind::of(
            self.component.as_deref().unwrap_or_default(),
            self.field.as_deref().unwrap_or_default(),
            self.type_name,
            self.is_integer(),
        )
    }

    /// The change of one step of the row's numbers: the declared one, else its kind's.
    #[must_use]
    pub fn step(&self) -> f64 {
        self.step.unwrap_or_else(|| self.number_kind().step())
    }

    /// `v` kept inside the row's range (unchanged without one).
    #[must_use]
    pub fn clamp(&self, v: f64) -> f64 {
        match self.range {
            Some(r) if r.min <= r.max => v.clamp(r.min, r.max),
            _ => v,
        }
    }

    /// `start` moved by `steps` of the row's step with `modifiers` held, kept in its range.
    #[must_use]
    pub fn stepped(&self, start: f64, steps: f64, modifiers: atlas_ui::input::Modifiers) -> f64 {
        self.clamp(super::number::stepped(
            start,
            steps,
            self.step(),
            self.is_integer(),
            modifiers,
        ))
    }

    /// The ends of the slider of a single number: its everyday span, widened to the value it
    /// has, else its declared range when that is small enough to drag across (a wider range only
    /// guards the value and keeps the steppers).
    #[must_use]
    pub fn slider_range(&self) -> Option<[f64; 2]> {
        let RowKind::Scalar(v) = &self.kind else {
            return None;
        };
        let now = number(v)?;
        if let Some([min, max]) = self.span {
            return Some([min.min(now), max.max(now)]);
        }
        let r = self.range?;
        let small = r.min.is_finite() && r.max.is_finite() && r.max - r.min <= SLIDER_SPAN;
        (r.min < r.max && small).then_some([r.min, r.max])
    }

    /// The first number of the row outside its declared range: its index (none for a scalar)
    /// and its value.
    #[must_use]
    pub fn outside(&self) -> Option<(Option<usize>, f64)> {
        let r = self.range.filter(|r| r.min <= r.max)?;
        let bad = |v: f64| v < r.min || v > r.max;
        match &self.kind {
            RowKind::Scalar(v) => number(v).filter(|v| bad(*v)).map(|v| (None, v)),
            RowKind::Vector(v) if !v.euler => v
                .values
                .iter()
                .enumerate()
                .find(|(_, x)| bad(**x))
                .map(|(i, x)| (Some(i), *x)),
            _ => None,
        }
    }

    /// The number at `index` (none for a scalar), if the row holds numbers.
    #[must_use]
    pub fn number(&self, index: Option<usize>) -> Option<f64> {
        match (&self.kind, index) {
            (RowKind::Scalar(v), None) => number(v),
            (RowKind::Vector(v), Some(i)) => v.values.get(i).copied(),
            _ => None,
        }
    }

    /// The stored value with the number at `index` set to `v`.
    #[must_use]
    pub fn with_number(&self, index: Option<usize>, v: f64) -> Option<Value> {
        match (&self.kind, index) {
            (RowKind::Scalar(Value::Str(_) | Value::Bool(_)), None) => None,
            (RowKind::Scalar(_), None) if self.is_integer() => {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "a whole number within the field range"
                )]
                let whole = v.round() as i64;
                Some(Value::Int(whole))
            }
            (RowKind::Scalar(_), None) => Some(Value::Float(tidy(v))),
            (RowKind::Vector(row), Some(i)) => {
                Some(row.with(i, if row.euler { v } else { tidy(v) }))
            }
            _ => None,
        }
    }
}

/// A number of a value.
#[must_use]
pub fn number(v: &Value) -> Option<f64> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "scene numbers shown in a field are well within 2^53"
    )]
    match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        Value::UInt(u) => Some(*u as f64),
        _ => None,
    }
}

/// The reflected field `field` of `component`: a registered component's, or for the scene's
/// `transform` the engine's `LocalTransform` (whose `translation` the scene calls `position`).
pub(super) fn field_info(
    types: &ComponentTypes,
    component: &str,
    field: &str,
) -> Option<FieldInfo> {
    if component == "transform" {
        let name = if field == "position" {
            "translation"
        } else {
            field
        };
        return LocalTransform::type_info()
            .fields
            .into_iter()
            .find(|f| f.name == name);
    }
    types
        .info(component)?
        .fields
        .iter()
        .find(|f| f.name == field)
        .cloned()
}

/// The names of a reflected enum of unit variants named `type_name`, if registered.
fn variants(types: &ComponentTypes, type_name: Option<&str>) -> Option<Vec<String>> {
    let info = types.info(type_name?)?;
    let all_unit = info.variants.iter().all(|v| v.kind == VariantKind::Unit);
    (!info.variants.is_empty() && all_unit)
        .then(|| info.variants.iter().map(|v| v.name.to_owned()).collect())
}

/// Whether `field` holds a colour by its name (`color`, `ground_color`, `edgeColor`): three or
/// four numbers from 0 to 1. A number outside is no colour that a swatch and a hex can show, so
/// such a list keeps its boxes.
fn named_color(field: &str, items: &[Value]) -> bool {
    let key = crate::shared::name_key(field);
    let named = key == "color" || key.ends_with("_color");
    let channel = |v: &Value| number(v).is_some_and(|n| (0.0..=1.0).contains(&n));
    named && (3..=4).contains(&items.len()) && items.iter().all(channel)
}

/// The editor of the field `field` of `component` holding `value`.
pub(super) fn kind_of(
    types: &ComponentTypes,
    component: &str,
    field: &str,
    type_name: Option<&str>,
    value: &Value,
) -> RowKind {
    match (atlas_scene::field_meaning(component, field), value) {
        (Some(FieldMeaning::OneOf(names)), Value::Str(s)) => {
            return RowKind::Choice {
                options: names.iter().map(|n| (*n).to_owned()).collect(),
                current: s.clone(),
            };
        }
        (Some(FieldMeaning::Color), Value::List(items))
            if items.len() <= 4 && items.iter().all(|i| number(i).is_some()) =>
        {
            return RowKind::Color(items.iter().filter_map(number).collect());
        }
        (None, Value::List(items)) if named_color(field, items) => {
            return RowKind::Color(items.iter().filter_map(number).collect());
        }
        _ => {}
    }
    if let (Some(options), Value::Str(s)) = (variants(types, type_name), value) {
        return RowKind::Choice {
            options,
            current: s.clone(),
        };
    }
    match value {
        Value::List(items)
            if component == "transform" && field == "rotation" && items.len() == 4 =>
        {
            let numbers: Vec<f64> = items.iter().filter_map(number).collect();
            match <[f64; 4]>::try_from(numbers.as_slice()) {
                Ok(quat) => RowKind::Vector(VectorRow {
                    values: euler_degrees(quat).to_vec(),
                    names: None,
                    euler: true,
                }),
                Err(_) => RowKind::Other(format!("{value:?}")),
            }
        }
        Value::Struct(fields)
            if (2..=4).contains(&fields.len())
                && fields.iter().all(|(_, v)| number(v).is_some()) =>
        {
            RowKind::Vector(VectorRow {
                values: fields.iter().filter_map(|(_, v)| number(v)).collect(),
                names: Some(fields.iter().map(|(n, _)| n.clone()).collect()),
                euler: false,
            })
        }
        other => scalar_kind(other),
    }
}

pub(super) fn scalar_kind(value: &Value) -> RowKind {
    match value {
        Value::Bool(_) | Value::Int(_) | Value::UInt(_) | Value::Float(_) | Value::Str(_) => {
            RowKind::Scalar(value.clone())
        }
        Value::List(items)
            if (2..=4).contains(&items.len()) && items.iter().all(|i| number(i).is_some()) =>
        {
            RowKind::Vector(VectorRow {
                values: items.iter().filter_map(number).collect(),
                names: None,
                euler: false,
            })
        }
        other => RowKind::Other(format!("{other:?}")),
    }
}

/// Which fields the inspector shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The fields a person edits every day: a field its type marks `advanced` is left out.
    #[default]
    Simple,
    /// Every field.
    Complete,
}

impl Mode {
    /// The other mode.
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::Simple => Self::Complete,
            Self::Complete => Self::Simple,
        }
    }

    /// The key of its name.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Simple => "inspector.mode.simple",
            Self::Complete => "inspector.mode.complete",
        }
    }
}

/// The component of an object made of parts and its field that names one.
const GROUP: &str = "Group"; // fixed: the name of atlas_scene::Group
const PRIMARY: &str = "primary"; // fixed: its field
/// The scene's transform field.
pub(super) const TRANSFORM: &str = "transform"; // fixed: the scene format's transform field
/// The parts of a transform in the order shown, with the value of each the file leaves out
/// (the identity of `LocalTransform`: no move, no turn, a scale of one).
pub(super) const TRANSFORM_PARTS: [(&str, &[f64]); 3] = [
    ("position", &[0.0, 0.0, 0.0]),
    ("rotation", &[0.0, 0.0, 0.0, 1.0]),
    ("scale", &[1.0, 1.0, 1.0]),
]; // fixed: the scene transform's parts and LocalTransform's identity

/// The fields of a transform: position, rotation and scale always (a part the file leaves out
/// shows its identity value, and an edit of it writes it), then any other field as stored.
pub(super) fn transform_fields(stored: &[(String, Value)]) -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = TRANSFORM_PARTS
        .iter()
        .map(|(part, identity)| {
            let value = stored.iter().find(|(f, _)| f == part).map_or_else(
                || Value::List(identity.iter().copied().map(Value::Float).collect()),
                |(_, v)| v.clone(),
            );
            ((*part).to_owned(), value)
        })
        .collect();
    let known = |f: &str| TRANSFORM_PARTS.iter().any(|(p, _)| *p == f);
    out.extend(stored.iter().filter(|(f, _)| !known(f)).cloned());
    out
}

/// The fields of a component as stored, a Group's primary part (none) among them when its text
/// leaves it out, as a new group's does: its row is where it is chosen.
fn with_primary(component: &str, stored: &[(String, Value)]) -> Vec<(String, Value)> {
    let mut out = stored.to_vec();
    if component == GROUP && !stored.iter().any(|(f, _)| f == PRIMARY) {
        out.push((PRIMARY.to_owned(), Value::Str(String::new())));
    }
    out
}

/// The entities the row `row` of the entities `of` may name, when not every one: the primary
/// part of a Group is under it (of several, under each).
pub(super) fn nameable<'a>(
    row: &Row,
    of: &'a [String],
    scene: &'a SceneDoc,
) -> Option<BTreeSet<&'a str>> {
    let is_primary = row
        .path()
        .is_some_and(|p| p == format!("{GROUP}.{PRIMARY}"));
    let under = |id: &'a String| -> BTreeSet<&'a str> { scene.subtree(id).into_iter().collect() };
    let each = of.iter().map(under).reduce(|a, b| &a & &b);
    each.filter(|_| is_primary)
}

/// The row of the colour that fields of `component` are together, when it has them all.
fn color_row(component: &str, fields: &[(String, Value)]) -> Option<Row> {
    let of = |c: &&(&str, &str, [&str; 3])| c.0 == component;
    let (_, name, parts) = atlas_scene::COLOR_FIELDS.iter().find(of)?;
    let channel = |part: &&str| number(&fields.iter().find(|(n, _)| n == part)?.1);
    let channels: Option<Vec<f64>> = parts.iter().map(channel).collect();
    let mut row = Row::new(
        format!("f:{component}.{name}"),
        Some(component.to_owned()),
        Some((*name).to_owned()),
        RowKind::Color(channels?),
    );
    row.parts = parts;
    Some(row)
}

/// The rows of an entity: its name, then every field; a struct field is a component section
/// with its fields under it unless folded (in `Simple` mode without its advanced fields); the
/// add row last.
#[must_use]
pub fn rows(
    entity: &EntityRow,
    types: &ComponentTypes,
    folded: &BTreeSet<String>,
    mode: Mode,
) -> Vec<Row> {
    let mut out = vec![Row::new(NAME_ROW.to_owned(), None, None, RowKind::Name)];
    if let Some(first) = out.first_mut() {
        first.label = String::new();
    }
    for (name, value) in &entity.fields {
        if let Value::Struct(inner) = value {
            let open = !folded.contains(name);
            let script = types.script(name);
            let mut head = Row::new(
                format!("c:{name}"),
                Some(name.clone()),
                None,
                RowKind::Section { open },
            );
            head.script = script.map(|s| Box::new(ScriptRow::head(s, inner)));
            out.push(head);
            if !open {
                continue;
            }
            if let Some(script) = script {
                script_rows(&mut out, (name, script), inner, folded, mode);
                continue;
            }
            let registered = types.info(name).is_some();
            let inner = if name == TRANSFORM {
                transform_fields(inner)
            } else {
                with_primary(name, inner)
            };
            let color = color_row(name, &inner);
            out.extend(color.clone());
            for (field, v) in &inner {
                let parts = color.as_ref().map_or(&[][..], |c| c.parts);
                if parts.contains(&field.as_str()) {
                    continue;
                }
                let meta = field_info(types, name, field);
                let advanced = meta.as_ref().is_some_and(|m| m.advanced)
                    || atlas_scene::is_advanced(name, field);
                if advanced && mode == Mode::Simple {
                    continue;
                }
                let type_name = meta.as_ref().filter(|_| registered).map(|f| f.type_name);
                if let Some(items) = list_of(v, type_name) {
                    list_rows(&mut out, types, (name, field), items, type_name, folded);
                    continue;
                }
                let mut row = Row::new(
                    format!("f:{name}.{field}"),
                    Some(name.clone()),
                    Some(field.clone()),
                    kind_of(types, name, field, type_name, v),
                );
                row.type_name = type_name;
                row.span = atlas_scene::field_span(name, field);
                if let Some(meta) = meta {
                    row.range = meta.range;
                    row.step = meta.step;
                    row.unit = meta.unit.map(Cow::Borrowed);
                }
                out.push(row);
            }
        } else {
            out.push(Row::new(
                format!("f:{name}"),
                Some(name.clone()),
                None,
                scalar_kind(value),
            ));
        }
    }
    let mut add = Row::new("r:add".to_owned(), None, None, RowKind::Add);
    add.label = String::new();
    out.push(add);
    out
}

/// Which values of `a` differ from `b` (one flag per number of a vector, none for a header).
fn differs(a: &RowKind, b: &RowKind) -> Vec<bool> {
    match (a, b) {
        (RowKind::Vector(x), RowKind::Vector(y)) if x.values.len() == y.values.len() => x
            .values
            .iter()
            .zip(&y.values)
            .map(|(p, q)| p.to_bits() != q.to_bits())
            .collect(),
        (
            RowKind::Name
            | RowKind::Section { .. }
            | RowKind::Group { .. }
            | RowKind::Item
            | RowKind::Add,
            _,
        ) => Vec::new(),
        (RowKind::List { len: m, .. }, RowKind::List { len: n, .. }) => vec![m != n],
        _ => vec![a != b],
    }
}

/// The rows of several entities (the primary first): the rows of the first that every other
/// one has too (the components they all have, the list items they all reach), each marked
/// `mixed` where a value differs. One entity gives its own rows.
#[must_use]
pub fn common_rows(
    entities: &[&EntityRow],
    types: &ComponentTypes,
    folded: &BTreeSet<String>,
    mode: Mode,
) -> Vec<Row> {
    let Some((first, rest)) = entities.split_first() else {
        return Vec::new();
    };
    let mut out = rows(first, types, folded, mode);
    let mut keep = vec![true; out.len()];
    for e in rest {
        let theirs = rows(e, types, folded, mode);
        let by_key: BTreeMap<&str, &Row> = theirs.iter().map(|r| (r.key.as_str(), r)).collect();
        for (row, kept) in out.iter_mut().zip(keep.iter_mut()) {
            if !*kept {
                continue;
            }
            let Some(other) = by_key.get(row.key.as_str()) else {
                *kept = false;
                continue;
            };
            let mut d = differs(&row.kind, &other.kind);
            if row.kind == RowKind::Name {
                d = vec![first.name != e.name];
            }
            if row.mixed.len() < d.len() {
                row.mixed.resize(d.len(), false);
            }
            for (m, x) in row.mixed.iter_mut().zip(d) {
                *m |= x;
            }
            if let (Some(own), Some(theirs)) = (&mut row.script, &other.script) {
                own.join(theirs);
            }
        }
    }
    let mut kept = keep.into_iter();
    out.retain(|_| kept.next().unwrap_or(false));
    out
}
