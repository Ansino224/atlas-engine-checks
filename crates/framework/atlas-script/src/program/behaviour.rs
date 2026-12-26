//! Behaviour scripts (IN-3, inspector-scripts sections 3 and 5): a script that is a component. It
//! runs for the entities that carry it, and each of them has its own values of the fields the
//! script exports.
//!
//! The values are in the component [`Behaviours`] of the entity, in the order of the script's
//! fields: the run puts them in the module variables of the script before a call and reads them
//! back after one that ends well. An entity is made with what its scene sets, by name. It takes
//! the order and the types of the script at its first call, and again at the first one after a
//! reload, so a reload changes no entity by itself.
//!
//! Every language makes its [`Exports`] with [`Exports::new`] and reaches the values of an entity
//! through [`Behaviours::own`]: compiled scripts by their bits, Lua as values.

use std::any::Any;
use std::sync::Arc;

use atlas_core::{AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_lang::{Text, Type, Value as Number};
use atlas_reflect::{Describe, FieldSchema, Reflect, TypeInfo, Value, ValueSink};
use atlas_vm::{GlobalCarry, Machine, Program, Slot};

use super::host::{internal, to_data};
use super::own::Touches;
use crate::Carry;

/// The key of the script's name in the written form of [`Behaviours`].
const SCRIPT: &str = "script"; // fixed: a key of a saved game
/// The key of its values.
const VALUES: &str = "values"; // fixed: a key of a saved game

/// The component that a behaviour script is: its name and the fields it exports.
#[derive(Clone, Debug, PartialEq)]
pub struct Exports {
    component: String,
    fields: Vec<Field>,
}

/// An exported field with what an entity that does not set it has.
#[derive(Clone, Debug, PartialEq)]
struct Field {
    schema: FieldSchema,
    ty: Type,
    /// The bits of the first value; a text is the default of the schema.
    first: u64,
}

impl Field {
    /// Whether it takes `data`, with nothing lost.
    fn takes(&self, data: &Value) -> bool {
        match self.ty {
            Type::Str => matches!(data, Value::Str(_)),
            ty => fit(data, ty).is_some(),
        }
    }

    /// The text it starts with.
    fn first_text(&self) -> Text {
        match &self.schema.default {
            Some(Value::Str(text)) => text.as_str().into(),
            _ => Text::EMPTY,
        }
    }

    /// The place of its value among values of the names `names`: under its own name, else under
    /// the first of its earlier ones.
    fn place<'n>(&self, names: &(impl Iterator<Item = &'n str> + Clone)) -> Option<usize> {
        let mut known = std::iter::once(&self.schema.name).chain(&self.schema.was);
        known.find_map(|name| names.clone().position(|n| n == name))
    }
}

/// `data` as the bits of a value of type `ty`; `None` when it is of another kind or a part of it
/// would be lost. A document has 64-bit numbers only, so a float goes to the nearest `f32`.
fn fit(data: &Value, ty: Type) -> Option<u64> {
    let whole = match *data {
        Value::Bool(flag) => return (ty == Type::Bool).then_some(u64::from(flag)),
        Value::Int(n) => i128::from(n),
        Value::UInt(n) => i128::from(n),
        // A number too large for an `i128` fits no type below, and no fraction comes back.
        Value::Float(x) if !ty.is_float() => {
            let whole = x as i128;
            (whole as f64 - x == 0.0).then_some(whole)?
        }
        Value::Float(x) => return float(x, ty),
        _ => return None,
    };
    let number = match ty {
        Type::F32 | Type::F64 => {
            let near = whole as f64;
            return (near as i128 == whole).then(|| float(near, ty))?;
        }
        Type::I32 => Number::I32(whole.try_into().ok()?),
        Type::I64 => Number::I64(whole.try_into().ok()?),
        Type::U32 => Number::U32(whole.try_into().ok()?),
        Type::U64 => Number::U64(whole.try_into().ok()?),
        Type::Bool | Type::Str => return None,
    };
    Some(number.to_bits())
}

/// `x` as the bits of the float type `ty`, with its one `NaN`.
fn float(x: f64, ty: Type) -> Option<u64> {
    if ty == Type::F64 {
        return Some(atlas_math::one_nan_bits(x));
    }
    let near = x as f32;
    let fits = near.is_finite() || !x.is_finite();
    fits.then(|| u64::from(atlas_math::one_nan_bits_f32(near)))
}

/// Whether every value of `from` fits in `to`; `None` when none does.
fn always_fits(from: Type, to: Type) -> Option<bool> {
    use Type::{Bool, Str, F32, F64, I32, I64, U32, U64};
    match (from, to) {
        _ if from == to => Some(true),
        (Bool | Str, _) | (_, Bool | Str) => None,
        (I32 | U32 | F32, F32 | F64) | (I32 | U32, I64) | (U32, U64) => Some(true),
        _ => Some(false),
    }
}

impl Exports {
    /// The component that the behaviour script `file` is, with each field it exports and what an
    /// entity that does not set it has.
    pub fn new(file: &str, fields: impl IntoIterator<Item = (FieldSchema, Number)>) -> Self {
        let name = file.rsplit('/').next().unwrap_or(file);
        let name = name.rsplit_once('.').map_or(name, |(name, _)| name);
        let field = |(mut schema, first): (FieldSchema, Number)| {
            if let Number::Str(text) = &first {
                schema.default = Some(Value::Str(text.to_string()));
            }
            Field {
                schema,
                ty: first.ty(),
                first: first.to_bits(),
            }
        };
        Self {
            component: name.to_owned(),
            fields: fields.into_iter().map(field).collect(),
        }
    }

    /// The name of the component: the script's file without folders and extension.
    #[must_use]
    pub fn component(&self) -> &str {
        &self.component
    }

    /// The exported fields, in declaration order.
    pub fn fields(&self) -> impl Iterator<Item = &FieldSchema> {
        self.fields.iter().map(|field| &field.schema)
    }

    fn names(&self) -> impl Iterator<Item = &str> + Clone {
        self.fields.iter().map(|field| field.schema.name.as_str())
    }

    /// The values of `fields` that no field takes, each with why.
    #[must_use]
    pub fn refused(&self, fields: &[(String, Value)]) -> Vec<(String, String)> {
        let names = fields.iter().map(|(name, _)| name.as_str());
        let taken: Vec<Option<usize>> = (self.fields.iter()).map(|f| f.place(&names)).collect();
        let why = |(at, (name, value)): (usize, &(String, Value))| {
            let reason = match taken.iter().position(|place| *place == Some(at)) {
                None => "the script exports no field that takes it".to_owned(),
                Some(field) => {
                    let field = self.fields.get(field)?;
                    if field.takes(value) {
                        return None;
                    }
                    format!("{} does not fit in {}", shown(value), field.ty.name())
                }
            };
            Some((name.clone(), reason))
        };
        fields.iter().enumerate().filter_map(why).collect()
    }

    /// The values an entity has under this version of the script, given what `value` has at each
    /// place of `names`.
    fn bind<'n>(
        &self,
        names: &(impl Iterator<Item = &'n str> + Clone),
        value: impl Fn(usize) -> Option<Value>,
    ) -> Bits {
        let mut texts = Vec::new();
        let bits = |field: &Field| {
            let given = field.place(names).and_then(&value);
            if field.ty == Type::Str {
                texts.push(match given {
                    Some(Value::Str(text)) => text.into(),
                    _ => field.first_text(),
                });
                return texts.len() as u64 - 1;
            }
            let given = given.and_then(|value| fit(&value, field.ty));
            given.unwrap_or(field.first)
        };
        let bits: Vec<u64> = self.fields.iter().map(bits).collect();
        if texts.is_empty() {
            bits.into()
        } else {
            Bits::Texts(Box::new((bits, texts)))
        }
    }

    /// The value of the field at `place`, of those an entity has.
    fn value(&self, place: usize, own: &Bits) -> Option<Number> {
        let bits = *own.all().get(place)?;
        Some(match self.fields.get(place)?.ty {
            Type::Str => Number::Str(own.texts().get(bits as usize)?.clone()),
            ty => Number::from_bits(ty, bits),
        })
    }

    /// What becomes of each field when the version `new` of the script `file` follows `old`; each
    /// is `None` when the script is a system.
    ///
    /// # Errors
    /// `InvalidArgument` when one of the two is a behaviour and the other is not.
    pub fn follow(file: &str, new: Option<&Arc<Self>>, old: Option<&Arc<Self>>) -> Result<Carry> {
        let mut carry = GlobalCarry::default();
        let now = match (new, old) {
            (Some(new), Some(old)) => {
                new.tell(old, &mut carry);
                return Ok(carry.into());
            }
            (None, None) => return Ok(carry.into()),
            (Some(_), None) => "is now",
            (None, Some(_)) => "is no longer",
        };
        Err(AtlasError::InvalidArgument(format!(
            "{file} {now} a behaviour, which the entities of a run follow only from its start; \
             start it again"
        )))
    }

    /// Adds to `carry` what becomes of each field when this version of the script follows `old`.
    pub(super) fn tell(&self, old: &Self, carry: &mut GlobalCarry) {
        let mut used = Vec::new();
        for field in &self.fields {
            let name = field.schema.name.clone();
            let Some(place) = field.place(&old.names()) else {
                carry.added.push(name);
                continue;
            };
            used.push(place);
            let from = old.fields.get(place).map_or(field.ty, |f| f.ty);
            match always_fits(from, field.ty) {
                Some(true) => carry.kept.push(name),
                Some(false) => carry.reset.push(format!("{name} (where it does not fit)")),
                None => carry.reset.push(name),
            }
        }
        let gone = old.names().enumerate().filter(|(at, _)| !used.contains(at));
        carry.dropped.extend(gone.map(|(_, name)| name.to_owned()));
    }
}

/// A value as a warning shows it: a short text or number whole, the rest by its kind.
fn shown(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(flag) => flag.to_string(),
        Value::Int(n) => n.to_string(),
        Value::UInt(n) => n.to_string(),
        Value::Float(x) => crate::texts::of_float(*x),
        Value::Str(_) => "a text".to_owned(),
        Value::List(_) => "a list".to_owned(),
        Value::Struct(_) => "a struct".to_owned(),
    }
}

/// The behaviour of a loaded script: its component, and the module variables of the fields.
#[derive(Clone, Debug)]
pub(super) struct Behaviour {
    pub(super) exports: Arc<Exports>,
    slots: Vec<Slot>,
}

impl Behaviour {
    /// The behaviour of `file` with the fields `exported`; `machine` has run the initialiser of
    /// `program`, so its variables have the defaults.
    pub(super) fn link(
        file: &str,
        exported: &[FieldSchema],
        program: &Program,
        machine: &Machine<'_>,
    ) -> Result<Self> {
        let slot = |field: &FieldSchema| {
            let slot = program.slot(&field.name);
            slot.ok_or_else(|| internal(format!("the field {} is no number", field.name)))
        };
        let slots = exported.iter().map(slot).collect::<Result<Vec<_>>>()?;
        let fields = exported.iter().zip(&slots).map(|(schema, slot)| {
            let first = machine.number(*slot).unwrap_or(0);
            (schema.clone(), Number::from_bits(slot.ty(), first))
        });
        Ok(Self {
            exports: Arc::new(Exports::new(file, fields)),
            slots,
        })
    }

    /// Which fields a unit that `touches` these variables needs, by their place.
    pub(super) fn needs(&self, touches: &Touches<'_>) -> Needs {
        let fields = self.exports.names().zip(&self.slots).enumerate();
        let mut needs = Needs::default();
        for (place, (name, slot)) in fields {
            if touches.written.contains(name) {
                needs.back.push((place, *slot));
            } else if !touches.read.contains(name) {
                continue;
            }
            needs.there.push((place, *slot));
        }
        needs
    }

    /// Puts the defaults back, so that nothing of an entity stays in the script.
    pub(super) fn reset(&self, machine: &mut Machine<'_>) {
        for (field, slot) in self.exports.fields.iter().zip(&self.slots) {
            machine.put_number(*slot, field.first);
        }
    }
}

/// The fields a unit reads or writes: the others stay with the entity, which most fields that are
/// settings do on the way back.
#[derive(Clone, Debug, Default)]
pub(super) struct Needs {
    /// Those it reads or writes, which go to the script before a call.
    there: Vec<(usize, Slot)>,
    /// Those it may write, which come back after it.
    back: Vec<(usize, Slot)>,
}

impl Needs {
    /// Whether a call may change a value of its entity.
    pub(super) fn writes(&self) -> bool {
        !self.back.is_empty()
    }

    /// Puts the values `bits` of an entity in the variables of `machine`.
    #[inline]
    pub(super) fn put(&self, machine: &mut Machine<'_>, bits: &[u64]) {
        for (place, slot) in &self.there {
            if let Some(bits) = bits.get(*place) {
                machine.put_number(*slot, *bits);
            }
        }
    }

    /// Reads them back; whether one is another now.
    #[inline]
    pub(super) fn take(&self, machine: &Machine<'_>, bits: &mut [u64]) -> bool {
        let mut changed = false;
        for (place, slot) in &self.back {
            if let (Some(bits), Some(now)) = (bits.get_mut(*place), machine.number(*slot)) {
                changed |= *bits != now;
                *bits = now;
            }
        }
        changed
    }
}

/// The behaviour scripts an entity carries, each with the entity's own values of its exported
/// fields. A component of the run: a scene names each script as a component of its own.
#[derive(Clone, Debug, Default)]
pub struct Behaviours {
    carried: Row,
}

/// The behaviours of an entity, by name. Most entities carry one, which stays in the row of the
/// component: a run over many goes through one column of memory and no list of each entity.
#[derive(Clone, Debug)]
enum Row {
    One(Carried),
    Many(Vec<Carried>),
}

impl Default for Row {
    fn default() -> Self {
        Self::Many(Vec::new())
    }
}

impl Row {
    #[inline]
    fn all(&self) -> &[Carried] {
        match self {
            Self::One(one) => std::slice::from_ref(one),
            Self::Many(many) => many,
        }
    }

    #[inline]
    fn all_mut(&mut self) -> &mut [Carried] {
        match self {
            Self::One(one) => std::slice::from_mut(one),
            Self::Many(many) => many,
        }
    }

    fn insert(&mut self, at: usize, new: Carried) {
        let mut many = match std::mem::take(self) {
            Self::One(one) => vec![one],
            Self::Many(many) => many,
        };
        many.insert(at.min(many.len()), new);
        *self = match <[Carried; 1]>::try_from(many) {
            Ok([one]) => Self::One(one),
            Err(many) => Self::Many(many),
        };
    }
}

/// How many values of a behaviour stay in the row of the component.
const FEW: usize = 4; // fixed: with them a row is one cache line

/// The values of a behaviour, in the order of its fields.
#[derive(Clone, Debug)]
enum Bits {
    Few(u8, [u64; FEW]),
    Many(Vec<u64>),
    /// Texts among them: the bits of one are its place in the list of texts.
    Texts(Box<(Vec<u64>, Vec<Text>)>),
}

impl From<Vec<u64>> for Bits {
    fn from(values: Vec<u64>) -> Self {
        let mut few = [0; FEW];
        match (few.get_mut(..values.len()), u8::try_from(values.len())) {
            (Some(room), Ok(len)) => {
                room.copy_from_slice(&values);
                Self::Few(len, few)
            }
            _ => Self::Many(values),
        }
    }
}

impl Bits {
    #[inline]
    fn all(&self) -> &[u64] {
        match self {
            Self::Few(len, few) => few.get(..usize::from(*len)).unwrap_or_default(),
            Self::Many(many) => many,
            Self::Texts(both) => &both.0,
        }
    }

    #[inline]
    fn all_mut(&mut self) -> &mut [u64] {
        match self {
            Self::Few(len, few) => few.get_mut(..usize::from(*len)).unwrap_or_default(),
            Self::Many(many) => many,
            Self::Texts(both) => &mut both.0,
        }
    }

    fn texts(&self) -> &[Text] {
        match self {
            Self::Texts(both) => &both.1,
            Self::Few(..) | Self::Many(_) => &[],
        }
    }
}

#[derive(Clone, Debug)]
enum Carried {
    /// What a scene or a save wrote, until the script runs for the entity.
    Written {
        component: String,
        fields: Vec<(String, Value)>,
    },
    /// The value of each field of this version of the script.
    Bound { exports: Arc<Exports>, bits: Bits },
}

impl Carried {
    fn component(&self) -> &str {
        match self {
            Self::Written { component, .. } => component,
            Self::Bound { exports, .. } => &exports.component,
        }
    }

    /// The names and values it has, in order.
    fn values(&self) -> Vec<(&str, Value)> {
        match self {
            Self::Written { fields, .. } => {
                let fields = fields.iter();
                fields.map(|(n, v)| (n.as_str(), v.clone())).collect()
            }
            Self::Bound { exports, bits } => {
                let fields = exports.names().enumerate();
                fields
                    .filter_map(|(at, name)| Some((name, to_data(&exports.value(at, bits)?))))
                    .collect()
            }
        }
    }

    /// Takes the order and the types of `exports`.
    #[cold]
    fn bind(&mut self, exports: &Arc<Exports>) {
        let values = self.values();
        let names = values.iter().map(|(name, _)| *name);
        let bits = exports.bind(&names, |at| values.get(at).map(|(_, value)| value.clone()));
        *self = Self::Bound {
            exports: Arc::clone(exports),
            bits,
        };
    }
}

/// The values an entity has of the fields of one behaviour, in the order of the fields
/// ([`Behaviours::own`]).
#[derive(Debug)]
pub struct OwnValues<'a> {
    exports: &'a Exports,
    bits: &'a mut Bits,
    bound: bool,
}

impl OwnValues<'_> {
    /// Whether they took the order and the types of this version of the script just now, which
    /// changes the component.
    #[must_use]
    pub fn bound(&self) -> bool {
        self.bound
    }

    /// The bits of the values: of a text, its place among the texts.
    #[inline]
    pub(super) fn bits(&mut self) -> &mut [u64] {
        self.bits.all_mut()
    }

    /// Every value, in the order of the fields.
    pub fn all(&self) -> impl Iterator<Item = Number> + '_ {
        (0..self.exports.fields.len()).map_while(|place| self.exports.value(place, self.bits))
    }

    /// Gives the field at `place` the value `new`, and says whether it had another. A value of
    /// another type than the field is left out. A `NaN` becomes the one `NaN`.
    pub fn set(&mut self, place: usize, new: &Number) -> bool {
        let field = self.exports.fields.get(place);
        let ty = field.map(|field| field.ty);
        if ty != Some(new.ty()) {
            return false;
        }
        if let (Number::Str(text), Bits::Texts(both)) = (new, &mut *self.bits) {
            let (bits, texts) = &mut **both;
            let at = bits.get(place).map(|at| *at as usize);
            let old = at.and_then(|at| texts.get_mut(at));
            return old.is_some_and(|old| {
                let changed = old != text;
                old.clone_from(text);
                changed
            });
        }
        let new = match *new {
            Number::F64(x) => atlas_math::one_nan_bits(x),
            Number::F32(x) => u64::from(atlas_math::one_nan_bits_f32(x)),
            ref whole => whole.to_bits(),
        };
        let old = self.bits.all_mut().get_mut(place);
        old.is_some_and(|old| std::mem::replace(old, new) != new)
    }
}

impl Behaviours {
    /// Carries the behaviour `component` with the values `fields` for the fields it sets, in place
    /// of what it had for it.
    pub fn carry(&mut self, component: &str, fields: Vec<(String, Value)>) {
        let new = Carried::Written {
            component: component.to_owned(),
            fields,
        };
        let found = self
            .carried
            .all()
            .binary_search_by(|carried| carried.component().cmp(component));
        match found {
            Ok(at) => {
                if let Some(place) = self.carried.all_mut().get_mut(at) {
                    *place = new;
                }
            }
            Err(at) => self.carried.insert(at, new),
        }
    }

    /// The names of the behaviours it carries, in order.
    pub fn carried(&self) -> impl Iterator<Item = &str> {
        self.carried.all().iter().map(Carried::component)
    }

    /// The value of the field `field` of the behaviour `component`. Before the first call for the
    /// entity it is known only when the scene sets it.
    #[must_use]
    pub fn value(&self, component: &str, field: &str) -> Option<Value> {
        let mut carried = self.carried.all().iter();
        let values = carried.find(|c| c.component() == component)?.values();
        let found = values.into_iter().find(|(name, _)| *name == field);
        found.map(|(_, value)| value)
    }

    /// Lets `with` read and change the values that `entity` has of the fields of `exports`; it says
    /// whether it changed one. Gives whether the entity is there and carries the behaviour.
    pub fn visit_own(
        world: &mut World,
        entity: Entity,
        exports: &Arc<Exports>,
        with: impl FnOnce(&mut OwnValues<'_>) -> bool,
    ) -> bool {
        let mut carries = false;
        world.modify::<Self>(entity, |carried| {
            let Some(mut own) = carried.own(exports) else {
                return false;
            };
            carries = true;
            // The call comes first: it must run whether the values are bound or not.
            with(&mut own) || own.bound
        });
        carries
    }

    /// The bits of the values of [`own`](Self::own), and whether they were bound just now.
    #[inline]
    pub(super) fn numbers<'a>(
        &'a mut self,
        exports: &'a Arc<Exports>,
    ) -> Option<(&'a mut [u64], bool)> {
        let own = self.own(exports)?;
        Some((own.bits.all_mut(), own.bound))
    }

    /// The values of the fields of `exports`, which take its order and types when it is another
    /// version of the script; `None` when the entity does not carry the behaviour.
    #[inline]
    pub fn own<'a>(&'a mut self, exports: &'a Arc<Exports>) -> Option<OwnValues<'a>> {
        let same = |c: &Carried| matches!(c, Carried::Bound { exports: of, .. } if Arc::ptr_eq(of, exports));
        let (at, bound) = if let Some(at) = self.carried.all().iter().position(same) {
            (at, false)
        } else {
            (self.bind(exports)?, true)
        };
        match self.carried.all_mut().get_mut(at)? {
            Carried::Bound { bits, .. } => Some(OwnValues {
                exports,
                bits,
                bound,
            }),
            Carried::Written { .. } => None,
        }
    }

    /// Binds what it has of the behaviour `exports`, and gives its place.
    #[cold]
    fn bind(&mut self, exports: &Arc<Exports>) -> Option<usize> {
        let of = |c: &Carried| c.component() == exports.component;
        let at = self.carried.all().iter().position(of)?;
        self.carried.all_mut().get_mut(at)?.bind(exports);
        Some(at)
    }
}

/// The written form: a list of `{ script: "Mover", values: { speed: 3.0 } }`, by name.
impl Reflect for Behaviours {
    fn to_value(&self) -> Value {
        let one = |carried: &Carried| {
            let values = carried.values().into_iter();
            let values = values.map(|(name, value)| (name.to_owned(), value));
            let script = Value::Str(carried.component().to_owned());
            Value::Struct(vec![
                (SCRIPT.to_owned(), script),
                (VALUES.to_owned(), Value::Struct(values.collect())),
            ])
        };
        Value::List(self.carried.all().iter().map(one).collect())
    }

    fn visit(&self, sink: &mut dyn ValueSink) {
        sink.begin_list(self.carried.all().len());
        for carried in self.carried.all() {
            sink.begin_struct(2);
            sink.field_name(SCRIPT);
            sink.str(carried.component());
            sink.field_name(VALUES);
            match carried {
                Carried::Written { fields, .. } => {
                    sink.begin_struct(fields.len());
                    for (name, value) in fields {
                        sink.field_name(name);
                        value.visit(sink);
                    }
                }
                Carried::Bound { exports, bits } => {
                    let values = exports.fields.iter().enumerate();
                    let values =
                        values.filter_map(|(at, field)| Some((field, exports.value(at, bits)?)));
                    sink.begin_struct(bits.all().len());
                    for (field, value) in values {
                        sink.field_name(&field.schema.name);
                        match value {
                            Number::Bool(flag) => sink.bool(flag),
                            Number::I32(n) => sink.int(n.into()),
                            Number::I64(n) => sink.int(n),
                            Number::U32(n) => sink.uint(n.into()),
                            Number::U64(n) => sink.uint(n),
                            Number::F32(x) => sink.float(x.into()),
                            Number::F64(x) => sink.float(x),
                            Number::Str(text) => sink.str(&text),
                        }
                    }
                }
            }
        }
    }

    fn apply(&mut self, value: &Value) -> Result<()> {
        let wrong = || {
            let form = "expected a list of { script, values }";
            AtlasError::InvalidArgument(format!("{form}, got {value:?}"))
        };
        let Value::List(items) = value else {
            return Err(wrong());
        };
        let mut new = Self::default();
        for item in items {
            let (Some(Value::Str(script)), Some(Value::Struct(values))) =
                (item.field(SCRIPT), item.field(VALUES))
            else {
                return Err(wrong());
            };
            new.carry(script, values.clone());
        }
        *self = new;
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl Describe for Behaviours {
    const PERSISTENCE: atlas_reflect::Persistence = atlas_reflect::Persistence::Persisted;

    fn type_info() -> TypeInfo {
        TypeInfo::new("Behaviours", Vec::new())
    }
}

#[cfg(test)]
#[path = "behaviour_tests.rs"]
mod tests;
