//! The host of one call into an `.as` script: it answers the imports the script was linked to
//! and keeps what the call asked for until it ends well.

use std::any::{Any, TypeId};

use atlas_core::{AtlasError, Result};
use atlas_ecs::{Entity, Timeline, World};
use atlas_lang::{Text, Type, Value};
use atlas_reflect::{Reflect, TypeRegistration, TypeRegistry, Value as Data};
use atlas_vm::Host;

use atlas_script::{Ask, Running};

use super::{tick_answer, Field, Link};
use crate::sema::View;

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

/// The component of each view in `types`, by the view's place; `None` when `types` lacks one, so
/// no entity can have them all.
pub(super) fn linked_views<'t>(
    views: &[View],
    types: &'t TypeRegistry,
) -> Option<Vec<&'t TypeRegistration>> {
    let find = |v: &View| types.get(&v.component).filter(|r| r.is_component());
    views.iter().map(find).collect()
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
    /// What the list was gathered from: the world, the version of its structure and the
    /// components asked for.
    from: Option<(Timeline, u64, Vec<TypeId>)>,
}

impl Targets {
    /// The entities of `world` that have every component of `views`, in entity order (`[None]`
    /// without views).
    pub(super) fn of(&mut self, world: &World, views: &[&TypeRegistration]) -> &[Option<Entity>] {
        let ids = || views.iter().map(|v| v.type_id);
        let kept = self.from.as_ref().is_some_and(|(timeline, structure, of)| {
            *structure == world.structure()
                && *timeline == world.timeline()
                && of.iter().copied().eq(ids())
        });
        if !kept {
            self.entities.clear();
            if views.is_empty() {
                self.entities.push(None);
            } else {
                world.for_each_chunk_view(|chunk| {
                    let stored = chunk.type_ids();
                    if ids().all(|id| stored.binary_search(&id).is_ok()) {
                        let entities = chunk.entities().iter().copied();
                        self.entities.extend(entities.map(Some));
                    }
                });
                self.entities.sort_unstable();
            }
            self.from = Some((world.timeline(), world.structure(), ids().collect()));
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
fn to_data(value: &Value) -> Data {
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
            Link::Set(index) => {
                let [value] = args else {
                    return Err(internal(format!("set {index} takes one value")));
                };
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
            Link::Get(..) | Link::Set(..) | Link::Tick(..) => {
                Err(internal("not asked of the run".to_owned()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use atlas_ecs::World;
    use atlas_reflect::{reflect, TypeRegistry};

    use atlas_script::{ActionState, Bindings, Frame};

    use crate::ScriptSystem;

    #[derive(Clone, Debug, Default, PartialEq)]
    struct Counter {
        count: i32,
    }
    reflect!(Counter { count: i32 });

    #[derive(Clone, Debug, Default, PartialEq)]
    struct Other {
        count: i32,
    }
    reflect!(Other { count: i32 });

    /// The list is emptied by hand after each run: a run that counts nothing used the kept
    /// list, and one that counts gathered it again.
    #[test]
    fn the_target_list_is_kept_until_an_entity_changes() {
        let mut types = TypeRegistry::new();
        types.register_component::<Counter>().unwrap();
        types.register_component::<Other>().unwrap();
        let bindings = Bindings::from_registry(&types);
        // The module variable keeps it on the road that has the list.
        let text = "int n = 0; void tick(Counter& c) { n = 1; c.count += n; }";
        let mut system = ScriptSystem::load("test.as", text, &bindings).unwrap();
        let mut world = World::new();
        let e = world.spawn((Counter { count: 0 },)).unwrap();
        let mut gathers = |world: &mut World| {
            let count = |world: &World| world.get::<Counter>(e).unwrap().count;
            let before = count(world);
            let frame = Frame {
                dt: 0.5,
                actions: &|_| ActionState::default(),
                screens: None,
                sounds: None,
                saves: None,
            };
            assert!(system.run(world, &types, &frame).is_empty());
            system.targets.entities.clear();
            count(world) != before
        };
        assert!(gathers(&mut world), "the first run");
        assert!(!gathers(&mut world), "nothing changed");
        world.get_mut::<Counter>(e).unwrap().count = 5;
        world.advance_tick();
        assert!(!gathers(&mut world), "only a value and the tick changed");
        let other = world.spawn((Other { count: 0 },)).unwrap();
        assert!(gathers(&mut world), "an entity appeared");
        assert!(!gathers(&mut world));
        assert!(world.insert(e, Other { count: 0 }));
        assert!(gathers(&mut world), "a component was added");
        assert!(world.remove::<Other>(e));
        assert!(gathers(&mut world), "a component was removed");
        assert!(world.despawn(other));
        assert!(gathers(&mut world), "an entity left");
        assert!(!gathers(&mut world));
        world.set_tick(0);
        assert!(gathers(&mut world), "the tick went back: a load");
    }
}
