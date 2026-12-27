//! The host of one call into a script: it answers the imports the script was linked to
//! and keeps what the call asked for until it ends well.

use std::any::{Any, TypeId};

use atlas_core::{AtlasError, Result};
use atlas_ecs::{Entity, Timeline, World};
use atlas_lang::{Text, Type, Value};
use atlas_reflect::{Reflect, TypeRegistration, TypeRegistry, Value as Data};
use atlas_vm::Host;

use super::link::{Fault, Nan};
use super::{tick_answer, Behaviours, Field, Link, Unit};
use crate::{Ask, Running};

/// The host of one call: the entity's components through reflection, and the engine calls.
pub(super) struct EcsHost<'a> {
    pub(super) world: &'a mut World,
    /// The engine calls, with the entity of the call and what it asked for.
    pub(super) calls: Running<'a>,
    /// The answers of the tick by link.
    pub(super) ticks: &'a [Option<Value>],
    /// The fields the script uses, found once for the run ([`Paths::link`]).
    pub(super) fields: &'a [LinkedField<'a>],
    pub(super) links: &'a [Link],
    /// The bits of the writes of this call by field index, applied when it ends well (a few per
    /// call, so a list searched in order beats a map).
    pub(super) pending: Vec<(usize, u64)>,
}

pub(super) fn internal(what: String) -> AtlasError {
    AtlasError::Internal(what)
}

/// The entities a unit runs for, as the components of the registry.
pub(super) struct Select<'t> {
    /// The component of each view, by the view's place.
    pub(super) views: Vec<&'t TypeRegistration>,
    /// The other components an entity must have.
    pub(super) with: Vec<&'t TypeRegistration>,
    /// Those it must not have.
    pub(super) without: Vec<TypeId>,
    /// It must carry a behaviour ([`Behaviours`]); which one, its row says.
    pub(super) carries: bool,
}

impl<'t> Select<'t> {
    /// What `unit` runs for; `None` when `types` lacks a component it asks for, so no entity can
    /// have them all.
    pub(super) fn of(unit: &Unit, types: &'t TypeRegistry, carries: bool) -> Option<Self> {
        let find = |name: &String| types.get(name).filter(|r| r.is_component());
        let views = unit.views.iter().map(|v| find(&v.component));
        Some(Self {
            carries,
            views: views.collect::<Option<_>>()?,
            with: unit.with.iter().map(find).collect::<Option<_>>()?,
            // No entity has a component the registry lacks.
            without: unit
                .without
                .iter()
                .filter_map(find)
                .map(|r| r.type_id)
                .collect(),
        })
    }

    /// The components an entity must have.
    fn asked(&self) -> impl Iterator<Item = TypeId> + '_ {
        let named = self.views.iter().chain(&self.with).map(|v| v.type_id);
        named.chain(self.carries.then(TypeId::of::<Behaviours>))
    }

    /// Whether a chunk that holds the components `stored`, in order, has one it must not have.
    pub(super) fn leaves_out(&self, stored: &[TypeId]) -> bool {
        self.without
            .iter()
            .any(|id| stored.binary_search(id).is_ok())
    }
}

/// The text of a log line, its one value.
pub(super) fn line(args: &[Value]) -> Result<&Text> {
    match args {
        [Value::Str(text)] => Ok(text),
        _ => Err(internal("a log line without a text".to_owned())),
    }
}

/// What a write to a field keeps until the call ends well: numbers and flags, as the analyser
/// binds no field of text.
#[inline]
pub(super) fn field_bits(value: &Value) -> Result<u64> {
    match value {
        Value::Str(_) => Err(internal("a field of text".to_owned())),
        value => Ok(value.to_bits()),
    }
}

/// The Rust type a script type is.
fn type_id(ty: Type) -> TypeId {
    match ty {
        Type::Bool => TypeId::of::<bool>(),
        Type::I32 => TypeId::of::<i32>(),
        Type::I64 => TypeId::of::<i64>(),
        Type::U32 => TypeId::of::<u32>(),
        Type::U64 => TypeId::of::<u64>(),
        Type::F32 => TypeId::of::<f32>(),
        Type::F64 => TypeId::of::<f64>(),
        Type::Str => TypeId::of::<String>(),
    }
}

/// The path of each field for one call that knows its type ([`TypeRegistration::bits_path`]),
/// kept while the components are the same types: finding one makes a component.
#[derive(Debug, Default)]
pub(super) struct Paths {
    /// By the field's index; `None` for a field reached by name.
    paths: Vec<Option<Vec<usize>>>,
    from: Option<Vec<TypeId>>,
}

/// A field of a component by handle: the component's registration, the steps to the field and,
/// when it has one, its path.
pub(super) struct LinkedField<'a> {
    view: &'a TypeRegistration,
    pub(super) field: &'a Field,
    pub(super) path: Option<&'a [usize]>,
}

impl LinkedField<'_> {
    /// The field, reached by name, of the component `of`.
    pub(super) fn at<'c>(&self, of: &'c dyn Reflect) -> Option<&'c dyn Reflect> {
        let mut steps = self.field.segments.iter();
        steps.try_fold(of, |at, segment| at.field(segment))
    }

    /// [`at`](Self::at), to write to.
    pub(super) fn at_mut<'c>(&self, of: &'c mut dyn Reflect) -> Option<&'c mut dyn Reflect> {
        let mut steps = self.field.segments.iter();
        steps.try_fold(of, |at, segment| at.field_mut(segment))
    }

    /// The value of the field that `bits` is.
    pub(super) fn value(&self, bits: u64) -> Value {
        Value::from_bits(self.field.ty, bits)
    }

    /// Refuses a `NaN` on its way to the field.
    #[inline]
    pub(super) fn a_number(&self, value: &Value) -> Result<()> {
        match value {
            Value::F64(x) if x.is_nan() => Err(self.nan()),
            Value::F32(x) if x.is_nan() => Err(self.nan()),
            _ => Ok(()),
        }
    }

    #[cold]
    fn nan(&self) -> AtlasError {
        let field = format!("`{}.{}`", self.view.info.name, self.field.path);
        Fault::NotANumber.refusal(&field, &[])
    }

    /// The refusal of a field the entity does not have, or not of the type the script knows.
    #[cold]
    pub(super) fn missing(&self) -> AtlasError {
        let (component, field) = (self.view.info.name, &self.field.path);
        internal(format!("{component} has no field {field}"))
    }
}

impl Paths {
    /// The fields of a script with the component each is in, by the field's index.
    pub(super) fn link<'a>(
        &'a mut self,
        fields: &'a [Field],
        views: &[&'a TypeRegistration],
    ) -> Vec<LinkedField<'a>> {
        let ids = views.iter().map(|v| v.type_id);
        if !self
            .from
            .as_ref()
            .is_some_and(|of| ids.clone().eq(of.iter().copied()))
        {
            let path = |field: &Field| {
                let (path, of) = views.get(field.view)?.bits_path(&field.segments)?;
                (of == type_id(field.ty)).then_some(path)
            };
            self.paths = fields.iter().map(path).collect();
            self.from = Some(ids.collect());
        }
        let link = |(field, path): (&'a Field, &'a Option<Vec<usize>>)| {
            let view = *views.get(field.view)?;
            let path = path.as_deref();
            Some(LinkedField { view, field, path })
        };
        fields.iter().zip(&self.paths).map_while(link).collect()
    }
}

/// The entities a script runs for, kept from run to run while no entity of the world appears,
/// leaves or changes its components.
#[derive(Debug, Default)]
pub(super) struct Targets {
    entities: Vec<Option<Entity>>,
    /// What the list was gathered from.
    from: Option<Gathered>,
}

/// The world, the version of its structure, and the components asked for and left out.
type Gathered = (Timeline, u64, Vec<TypeId>, Vec<TypeId>);

impl Targets {
    /// The entities of `world` that `select` is for, in entity order (`[None]` when it asks for
    /// no component).
    pub(super) fn of(&mut self, world: &World, select: &Select<'_>) -> &[Option<Entity>] {
        let kept = self.from.as_ref();
        let kept = kept.is_some_and(|(timeline, structure, of, without)| {
            *structure == world.structure()
                && *timeline == world.timeline()
                && of.iter().copied().eq(select.asked())
                && *without == select.without
        });
        if !kept {
            self.entities.clear();
            if select.asked().next().is_none() {
                self.entities.push(None);
            } else {
                world.for_each_chunk_view(|chunk| {
                    let stored = chunk.type_ids();
                    let has = select.asked().all(|id| stored.binary_search(&id).is_ok());
                    if has && !select.leaves_out(stored) {
                        let entities = chunk.entities().iter().copied();
                        self.entities.extend(entities.map(Some));
                    }
                });
                self.entities.sort_unstable();
            }
            let asked = select.asked().collect();
            let without = select.without.clone();
            self.from = Some((world.timeline(), world.structure(), asked, without));
        }
        &self.entities
    }
}

/// The field `at`, reached by name, as a script value of type `ty`: straight from a field of the
/// same type, through a reflected value from any other (`Real` built as `f32`).
pub(super) fn load(at: &dyn Reflect, ty: Type) -> Option<Value> {
    let any: &dyn Any = at;
    let same = match ty {
        Type::Bool => any.downcast_ref().map(|v| Value::Bool(*v)),
        Type::I32 => any.downcast_ref().map(|v| Value::I32(*v)),
        Type::I64 => any.downcast_ref().map(|v| Value::I64(*v)),
        Type::U32 => any.downcast_ref().map(|v| Value::U32(*v)),
        Type::U64 => any.downcast_ref().map(|v| Value::U64(*v)),
        Type::F32 => any.downcast_ref().map(|v| Value::F32(*v)),
        Type::F64 => any.downcast_ref().map(|v| Value::F64(*v)),
        Type::Str => None,
    };
    same.or_else(|| to_script(&at.to_value(), ty))
}

/// Writes `value` to the field `at`, straight or through a reflected value as [`load`] reads, and
/// says whether the field holds other bits now.
pub(super) fn store(at: &mut dyn Reflect, value: &Value) -> Result<bool> {
    fn put<T: 'static>(at: &mut dyn Reflect, value: T) -> bool {
        let any: &mut dyn Any = at;
        let slot = any.downcast_mut();
        slot.map(|slot| *slot = value).is_some()
    }
    let before = at.bits(&[]);
    let same = match *value {
        Value::Bool(v) => put(at, v),
        Value::I32(v) => put(at, v),
        Value::I64(v) => put(at, v),
        Value::U32(v) => put(at, v),
        Value::U64(v) => put(at, v),
        Value::F32(v) => put(at, v),
        Value::F64(v) => put(at, v),
        Value::Str(_) => false,
    };
    if !same {
        at.apply(&to_data(value))?;
    }
    Ok(before.is_none() || at.bits(&[]) != before)
}

/// A reflected value as a script value of type `ty`.
fn to_script(data: &Data, ty: Type) -> Option<Value> {
    Some(match (ty, data) {
        (Type::Bool, Data::Bool(b)) => Value::Bool(*b),
        (Type::I32, Data::Int(i)) => Value::I32(i32::try_from(*i).ok()?),
        (Type::I64, Data::Int(i)) => Value::I64(*i),
        (Type::U32, Data::UInt(u)) => Value::U32(u32::try_from(*u).ok()?),
        (Type::U64, Data::UInt(u)) => Value::U64(*u),
        (Type::F32, Data::Float(f)) => Value::F32(*f as f32),
        (Type::F64, Data::Float(f)) => Value::F64(*f),
        (Type::Str, Data::Str(s)) => Value::Str(s.as_str().into()),
        _ => return None,
    })
}

/// A script value as a reflected value.
pub(super) fn to_data(value: &Value) -> Data {
    match *value {
        Value::Bool(b) => Data::Bool(b),
        Value::I32(i) => Data::Int(i64::from(i)),
        Value::I64(i) => Data::Int(i),
        Value::U32(u) => Data::UInt(u64::from(u)),
        Value::U64(u) => Data::UInt(u),
        Value::F32(f) => Data::Float(f64::from(f)),
        Value::F64(f) => Data::Float(f),
        Value::Str(ref s) => Data::Str(s.to_string()),
    }
}

impl<'a> EcsHost<'a> {
    /// Starts the call for `entity` with nothing left of the call before.
    pub(super) fn begin(&mut self, entity: Option<Entity>) {
        self.pending.clear();
        self.calls.begin(entity);
    }

    fn entity(&self) -> Result<Entity> {
        self.calls
            .entity()
            .ok_or_else(|| internal("a component field read outside an entity".to_owned()))
    }

    fn field(&self, index: usize) -> Result<&'a LinkedField<'a>> {
        self.fields
            .get(index)
            .ok_or_else(|| internal(format!("field {index} is not linked")))
    }

    fn read(&self, index: usize, ty: Type) -> Result<Value> {
        if let Some((_, bits)) = self.pending.iter().find(|(i, _)| *i == index) {
            return Ok(Value::from_bits(ty, *bits));
        }
        let linked = self.field(index)?;
        let entity = self.entity()?;
        if let Some(path) = linked.path {
            let bits = linked.view.component_bits(self.world, entity, path);
            let bits = bits.ok_or_else(|| linked.missing())?;
            return Ok(Value::from_bits(ty, bits));
        }
        let component = linked.view.component(self.world, entity);
        component
            .and_then(|component| linked.at(component))
            .and_then(|at| load(at, ty))
            .ok_or_else(|| linked.missing())
    }

    /// Applies the writes of a call that ended well, in field order.
    pub(super) fn commit(&mut self) -> Result<()> {
        self.pending.sort_unstable_by_key(|(i, _)| *i);
        for k in 0..self.pending.len() {
            let Some(&(index, bits)) = self.pending.get(k) else {
                break;
            };
            let entity = self.entity()?;
            let linked = self.field(index)?;
            if let Some(path) = linked.path {
                let view = linked.view;
                view.write_component_bits(self.world, entity, path, bits)
                    .ok_or_else(|| linked.missing())?;
                continue;
            }
            let mut stored = None;
            linked
                .view
                .modify_component(self.world, entity, &mut |component| {
                    let Some(at) = linked.at_mut(component) else {
                        return false;
                    };
                    let result = store(at, &linked.value(bits));
                    // A refused value may have changed part of the field.
                    let changed = *result.as_ref().unwrap_or(&true);
                    stored = Some(result);
                    changed
                });
            stored.ok_or_else(|| linked.missing())??;
        }
        self.pending.clear();
        self.calls.end(self.world)
    }
}

impl Host for EcsHost<'_> {
    fn call(&mut self, index: usize, args: &[Value]) -> Result<Option<Value>> {
        let link = self
            .links
            .get(index)
            .ok_or_else(|| internal(format!("import {index} is not linked")))?;
        match link {
            Link::Get(index, ty) => self.read(*index, *ty).map(Some),
            Link::Set(index, nan) => {
                let [value] = args else {
                    return Err(internal(format!("set {index} takes one value")));
                };
                if *nan == Nan::Refused {
                    self.field(*index)?.a_number(value)?;
                }
                let bits = field_bits(value)?;
                match self.pending.iter_mut().find(|(i, _)| i == index) {
                    Some((_, slot)) => *slot = bits,
                    None => self.pending.push((*index, bits)),
                }
                Ok(None)
            }
            Link::Tick(..) => Ok(tick_answer(self.ticks, index)),
            _ => self.ask(link, args),
        }
    }
}

impl EcsHost<'_> {
    /// Every other call. Kept out of the call of a field, which would pay for its frame.
    #[inline(never)]
    fn ask(&mut self, link: &Link, args: &[Value]) -> Result<Option<Value>> {
        match link {
            Link::Line(level, category) => {
                self.calls.line(*level, category, line(args)?);
                Ok(None)
            }
            Link::Call(call, names) => self.calls.answer(&Ask {
                call,
                names,
                values: args,
                world: Some(self.world),
            }),
            Link::Fault(fault, what) => Err(fault.refusal(what, args)),
            Link::Get(..) | Link::Set(..) | Link::Tick(..) | Link::Elsewhere => {
                Err(internal("not asked of the run".to_owned()))
            }
        }
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
