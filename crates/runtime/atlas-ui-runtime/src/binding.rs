//! Bindings: what a label, a bar or a list shows, read from the world. A binding is read from
//! the document ([`Reader::bind`]), resolved when the document loads (the entity, the component
//! or the resource reader, the field path checked against the reflected types) and read once
//! per tick from those handles; the interface never writes the world. A binding inside a list
//! template reads a field of its row's item, checked against the item type at load. A label or
//! a bar may bind a game value of the run by name instead (GS-1b), read through the reader the
//! run gives [`UiSources::values`]; a value never set shows nothing.

use std::any::TypeId;
use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_core::{err, AtlasError, Resources, Result};
use atlas_ecs::{Entity, World};
use atlas_reflect::{Describe, Reflect, TypeInfo, TypeRegistry, Value};

use crate::document::{join, BindMax, BindSource, BindSpec, ElementKind, Reader};
use crate::errors::BINDING_UNRESOLVED;

/// Reads a resource of the project as a reflected value.
type ResourceReader = fn(&Resources) -> Option<&dyn Reflect>;

fn read_resource<T: Reflect>(resources: &Resources) -> Option<&dyn Reflect> {
    resources.get::<T>().map(|r| r as &dyn Reflect)
}

/// What bindings can name: the reflected components (the run's type registry), the resources
/// the project registers for the interface, the entities of the scene by id and the game
/// values of the run.
pub struct UiSources {
    types: Arc<TypeRegistry>,
    resources: BTreeMap<&'static str, (ResourceReader, TypeInfo, TypeId)>,
    entities: BTreeMap<String, Entity>,
    values: Option<ValueReader>,
}

impl std::fmt::Debug for UiSources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiSources")
            .field("resources", &self.resources.keys().collect::<Vec<_>>())
            .field("entities", &self.entities.len())
            .field("values", &self.values.is_some())
            .finish_non_exhaustive()
    }
}

impl UiSources {
    /// Sources over the components of `types`, with no resource, no entity and no game values
    /// yet.
    #[must_use]
    pub fn new(types: Arc<TypeRegistry>) -> Self {
        Self {
            types,
            resources: BTreeMap::new(),
            entities: BTreeMap::new(),
            values: None,
        }
    }

    /// Lets `value` bindings read the game values of the run through `reader` (the run gives
    /// its `GameState`). Without a reader every value binding shows nothing.
    pub fn values(&mut self, reader: ValueReader) {
        self.values = Some(reader);
    }

    /// Lets bindings read the resource `T` by its reflected name.
    ///
    /// # Errors
    /// `InvalidArgument` when another type is registered under that name.
    pub fn resource<T: Describe>(&mut self) -> Result<()> {
        let info = T::type_info();
        let id = TypeId::of::<T>();
        if let Some((_, _, existing)) = self.resources.get(info.name) {
            if *existing != id {
                return Err(AtlasError::InvalidArgument(format!(
                    "two resources are registered for the interface as `{}`",
                    info.name
                )));
            }
        }
        self.resources
            .insert(info.name, (read_resource::<T>, info, id));
        Ok(())
    }

    /// Names the entity `entity` by its scene id.
    pub fn entity(&mut self, id: &str, entity: Entity) {
        self.entities.insert(id.to_owned(), entity);
    }

    /// The type registry of the components.
    #[must_use]
    pub fn types(&self) -> &TypeRegistry {
        &self.types
    }
}

impl Reader<'_> {
    /// A binding; `row` inside a list template, where it names only a `field` of the row.
    pub(crate) fn bind(
        &self,
        value: &Value,
        at: &str,
        kind: ElementKind,
        row: bool,
    ) -> Result<BindSpec> {
        let fields = self.fields(
            value,
            at,
            &["resource", "entity", "component", "field", "max", "value"],
        )?;
        let get = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, v)| v);
        let text = |name: &str| -> Result<Option<String>> {
            get(name)
                .map(|v| self.text(v, &join(at, name)).map(str::to_owned))
                .transpose()
        };
        let in_row = || {
            self.fail(
                at,
                "a binding in a list row reads its row: give only its `field`",
            )
        };
        if let Some(name) = get("value") {
            if row {
                return Err(in_row());
            }
            if kind == ElementKind::List {
                return Err(self.fail(
                    at,
                    "a list binds a list field of a resource or a component, not a value",
                ));
            }
            if fields.iter().any(|(n, _)| n != "value" && n != "max") {
                return Err(self.fail(
                    at,
                    "a value binding names only its `value` and a bar's `max`",
                ));
            }
            let name = self.value_name(name, &join(at, "value"))?;
            let max = self.max(get("max"), at, kind, true)?;
            return Ok(BindSpec {
                source: BindSource::Value(name),
                field: String::new(),
                max,
            });
        }
        let source = match (text("resource")?, text("entity")?, text("component")?) {
            (None, None, None) if row => BindSource::Row,
            _ if row => return Err(in_row()),
            (Some(resource), None, None) => BindSource::Resource(resource),
            (None, Some(entity), Some(component)) => BindSource::Component { entity, component },
            _ => {
                return Err(self.fail(
                    at,
                    "a binding names a `resource`, an `entity` and its `component`, or a `value`",
                ))
            }
        };
        let field =
            text("field")?.ok_or_else(|| self.fail(&join(at, "field"), "the field is missing"))?;
        if field.is_empty() || field.split('.').any(str::is_empty) {
            return Err(self.fail(&join(at, "field"), "a field path is names joined by dots"));
        }
        let max = self.max(get("max"), at, kind, false)?;
        Ok(BindSpec { source, field, max })
    }

    /// The `max` of a bar: a number, or a text naming a field of the same source (a game value
    /// when `value` is set).
    fn max(
        &self,
        max: Option<&Value>,
        at: &str,
        kind: ElementKind,
        value: bool,
    ) -> Result<Option<BindMax>> {
        let at = join(at, "max");
        match max {
            None => Ok(None),
            Some(_) if kind != ElementKind::Bar => Err(self.fail(&at, "only a bar has a maximum")),
            Some(v @ Value::Str(_)) if value => Ok(Some(BindMax::Field(self.value_name(v, &at)?))),
            Some(Value::Str(path)) => Ok(Some(BindMax::Field(path.clone()))),
            Some(v) => Ok(Some(BindMax::Value(self.number(v, &at)?))),
        }
    }

    /// The name of a game value: 1 to [`VALUE_NAME_MAX`] bytes of ASCII letters, digits, `_`
    /// and `.` (the rule of `atlas_script_as::value_name_ok`, which this crate does not
    /// depend on).
    fn value_name(&self, value: &Value, at: &str) -> Result<String> {
        let name = self.text(value, at)?;
        let ok = (1..=VALUE_NAME_MAX).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'));
        if !ok {
            return Err(self.fail(
                at,
                format!("a value name is 1 to {VALUE_NAME_MAX} ASCII letters, digits, `_` and `.`"),
            ));
        }
        Ok(name.to_owned())
    }
}

/// The longest game value name, in bytes.
pub const VALUE_NAME_MAX: usize = 64; // fixed: the name rule of game values (game-script-calls 2.2)

/// Reads a game value of the run by its name from the resources: `Value::Float` for a number,
/// `Value::Bool` for a flag, `None` when it was never set (the run gives one, GS-1b).
pub type ValueReader = fn(&Resources, &str) -> Option<Value>;

/// Where a resolved binding reads.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Handle {
    Resource(&'static str),
    Component(Entity, String),
    /// The item of a list row, given by the caller.
    Row,
    /// A game value by name, read through [`UiSources::values`].
    Value(String),
}

/// A binding resolved to handles.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Resolved {
    handle: Handle,
    field: Vec<String>,
    max: Option<Max>,
}

#[derive(Clone, Debug, PartialEq)]
enum Max {
    Value(f64),
    Field(Vec<String>),
    /// Another game value by name.
    Named(String),
}

/// A game value read now, kept as the reflected number or flag a label formats.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Scalar {
    /// A number.
    Number(f64),
    /// A flag.
    Flag(bool),
}

impl Scalar {
    /// The value as a reflected one, formatted as a number or a bool field is.
    pub(crate) fn reflect(&self) -> &dyn Reflect {
        match self {
            Self::Number(n) => n,
            Self::Flag(b) => b,
        }
    }
}

/// A game value from a reader's answer; `None` for anything but a number or a flag.
fn scalar(value: Value) -> Option<Scalar> {
    match value {
        Value::Bool(b) => Some(Scalar::Flag(b)),
        other => number(&other).map(Scalar::Number),
    }
}

pub(crate) fn path(text: &str) -> Vec<String> {
    text.split('.').map(str::to_owned).collect()
}

/// The text of a binding in messages: `Meter.current`, `ent_meter1/Meter.current` or
/// `row.name`.
pub(crate) fn spelling(spec: &BindSpec) -> String {
    match &spec.source {
        BindSource::Resource(name) => format!("{name}.{}", spec.field),
        BindSource::Component { entity, component } => {
            format!("{entity}/{component}.{}", spec.field)
        }
        BindSource::Row => format!("row.{}", spec.field),
        BindSource::Value(name) => format!("value {name}"),
    }
}

/// `ATL-UIR-0002` for the binding `spec` of the document `file`.
pub(crate) fn unresolved(
    spec: &BindSpec,
    file: &str,
    reason: impl std::fmt::Display,
) -> AtlasError {
    err!(
        BINDING_UNRESOLVED,
        binding = spelling(spec),
        file = file,
        reason = reason
    )
}

/// The item type of a list type as reflection spells it (`Vec<Item>` gives `Item`).
fn item_type(type_name: &str) -> Option<&str> {
    let inner = type_name
        .trim()
        .strip_prefix("Vec")?
        .trim_start()
        .strip_prefix('<')?
        .strip_suffix('>')?
        .trim();
    inner.rsplit("::").next()
}

impl Resolved {
    /// Resolves `spec` of the document `file`.
    ///
    /// # Errors
    /// `ATL-UIR-0002` for an unknown entity, component, resource or field, or an entity without
    /// the component.
    pub(crate) fn new(
        spec: &BindSpec,
        file: &str,
        sources: &UiSources,
        world: &World,
    ) -> Result<Self> {
        if let BindSource::Value(name) = &spec.source {
            // A value is checked by its name at parse; one never set shows nothing.
            let max = match &spec.max {
                None => None,
                Some(BindMax::Value(v)) => Some(Max::Value(*v)),
                Some(BindMax::Field(other)) => Some(Max::Named(other.clone())),
            };
            return Ok(Self {
                handle: Handle::Value(name.clone()),
                field: Vec::new(),
                max,
            });
        }
        let (handle, info) = Self::source(spec, file, sources, world)?;
        Self::finish(spec, file, sources, handle, info)
    }

    /// Whether this binding reads a game value ([`Resolved::game_value`]).
    pub(crate) fn is_value(&self) -> bool {
        matches!(self.handle, Handle::Value(_))
    }

    /// A game value binding's value and maximum now; `None` for any other binding, and when
    /// the value, or the value its maximum names, was never set, is not a number or a flag (a
    /// maximum must be a number), or the run gave no reader.
    pub(crate) fn game_value(
        &self,
        sources: &UiSources,
        resources: &Resources,
    ) -> Option<(Scalar, Option<f64>)> {
        let Handle::Value(name) = &self.handle else {
            return None;
        };
        let reader = sources.values?;
        let value = scalar(reader(resources, name)?)?;
        let max = match &self.max {
            None => None,
            Some(Max::Value(v)) => Some(*v),
            Some(Max::Named(other)) => match scalar(reader(resources, other)?)? {
                Scalar::Number(n) => Some(n),
                Scalar::Flag(_) => return None,
            },
            // A value binding never holds a field path.
            Some(Max::Field(_)) => return None,
        };
        Some((value, max))
    }

    /// Resolves the binding `spec` of a list row, whose items are of the type `item`.
    ///
    /// # Errors
    /// `ATL-UIR-0002` for an item type that is not registered or a field it does not have.
    pub(crate) fn in_row(
        spec: &BindSpec,
        file: &str,
        sources: &UiSources,
        item: Option<&TypeInfo>,
    ) -> Result<Self> {
        let info = item.ok_or_else(|| {
            unresolved(
                spec,
                file,
                "the items of the list are not of a registered type",
            )
        })?;
        Self::finish(spec, file, sources, Handle::Row, info)
    }

    /// Resolves the list binding `spec`: its field must be a list (`Vec<T>`). Returns the
    /// binding and the registered type of the items, `None` when the item type is not
    /// registered (a row may then name none of its fields).
    ///
    /// # Errors
    /// As [`Resolved::new`], and `ATL-UIR-0002` for a field that is not a list.
    pub(crate) fn list<'s>(
        spec: &BindSpec,
        file: &str,
        sources: &'s UiSources,
        world: &World,
    ) -> Result<(Self, Option<&'s TypeInfo>)> {
        let (handle, info) = Self::source(spec, file, sources, world)?;
        let field = path(&spec.field);
        let type_name =
            field_type(&sources.types, info, &field).map_err(|r| unresolved(spec, file, r))?;
        let item = item_type(type_name).ok_or_else(|| {
            unresolved(
                spec,
                file,
                format!("`{}` is a `{type_name}`, not a list", spec.field),
            )
        })?;
        let item = sources.types.get(item).map(|r| &r.info);
        Ok((
            Self {
                handle,
                field,
                max: None,
            },
            item,
        ))
    }

    /// The handle and the reflected type a binding's source names.
    fn source<'s>(
        spec: &BindSpec,
        file: &str,
        sources: &'s UiSources,
        world: &World,
    ) -> Result<(Handle, &'s TypeInfo)> {
        let fail = |reason: String| unresolved(spec, file, reason);
        match &spec.source {
            BindSource::Resource(name) => {
                let (key, (_, info, _)) = sources
                    .resources
                    .get_key_value(name.as_str())
                    .ok_or_else(|| {
                        fail(format!(
                            "no resource `{name}` is registered for the interface"
                        ))
                    })?;
                Ok((Handle::Resource(key), info))
            }
            BindSource::Component { entity, component } => {
                let id = *sources
                    .entities
                    .get(entity)
                    .ok_or_else(|| fail(format!("the scene has no entity `{entity}`")))?;
                let registration = sources
                    .types
                    .get(component)
                    .filter(|r| r.is_component())
                    .ok_or_else(|| fail(format!("`{component}` is not a registered component")))?;
                sources
                    .types
                    .component(world, id, component)
                    .map_err(|_| fail(format!("the entity `{entity}` has no `{component}`")))?;
                Ok((Handle::Component(id, component.clone()), &registration.info))
            }
            BindSource::Row => Err(fail("a row binding outside a list".to_owned())),
            BindSource::Value(_) => Err(fail(
                "a list binds a list field of a resource or a component, not a value".to_owned(),
            )),
        }
    }

    /// Checks the field and the maximum of `spec` against `info`.
    fn finish(
        spec: &BindSpec,
        file: &str,
        sources: &UiSources,
        handle: Handle,
        info: &TypeInfo,
    ) -> Result<Self> {
        let check = |text: &str| -> Result<Vec<String>> {
            let segments = path(text);
            field_type(&sources.types, info, &segments).map_err(|r| unresolved(spec, file, r))?;
            Ok(segments)
        };
        let field = check(&spec.field)?;
        let max = match &spec.max {
            None => None,
            Some(BindMax::Value(v)) => Some(Max::Value(*v)),
            Some(BindMax::Field(f)) => Some(Max::Field(check(f)?)),
        };
        Ok(Self { handle, field, max })
    }

    /// The root this binding reads from: its resource or component (`None` for a row binding,
    /// whose root the caller gives, or a value that cannot be read now).
    pub(crate) fn root<'a>(
        &self,
        sources: &'a UiSources,
        world: &'a World,
        resources: &'a Resources,
    ) -> Option<&'a dyn Reflect> {
        match &self.handle {
            Handle::Resource(name) => (sources.resources.get(name)?.0)(resources),
            Handle::Component(entity, name) => sources.types.component(world, *entity, name).ok(),
            Handle::Row | Handle::Value(_) => None,
        }
    }

    /// The field and the maximum now, borrowed from the world (nothing is copied); `None` for a
    /// value that cannot be read (an entity that lost the component, a resource not inserted
    /// yet).
    pub(crate) fn read<'a>(
        &self,
        sources: &'a UiSources,
        world: &'a World,
        resources: &'a Resources,
    ) -> Option<(&'a dyn Reflect, Option<f64>)> {
        self.read_in(self.root(sources, world, resources)?)
    }

    /// The field and the maximum of this binding inside `root` (a row's item).
    pub(crate) fn read_in<'a>(
        &self,
        root: &'a dyn Reflect,
    ) -> Option<(&'a dyn Reflect, Option<f64>)> {
        let value = walk(root, &self.field)?;
        let max = match &self.max {
            None => None,
            Some(Max::Value(v)) => Some(*v),
            Some(Max::Field(p)) => Some(number(&walk(root, p)?.to_value())?),
            // Only a value binding names another value, and it is read by `game_value`.
            Some(Max::Named(_)) => return None,
        };
        Some((value, max))
    }
}

/// Checks a field path against the reflected types, going through registered struct types;
/// the type name of the last field.
pub(crate) fn field_type(
    types: &TypeRegistry,
    info: &TypeInfo,
    segments: &[String],
) -> Result<&'static str, String> {
    let mut info = info;
    let mut last = "";
    for (i, segment) in segments.iter().enumerate() {
        let field = info
            .fields
            .iter()
            .find(|f| f.name == segment)
            .ok_or_else(|| format!("`{}` has no field `{segment}`", info.name))?;
        last = field.type_name;
        if i + 1 < segments.len() {
            info = &types
                .get(field.type_name)
                .ok_or_else(|| {
                    format!(
                        "the field `{segment}` is a `{}`, which is not a registered type",
                        field.type_name
                    )
                })?
                .info;
        }
    }
    Ok(last)
}

pub(crate) fn walk<'a>(root: &'a dyn Reflect, segments: &[String]) -> Option<&'a dyn Reflect> {
    let mut at = root;
    for segment in segments {
        at = at.field(segment)?;
    }
    Some(at)
}

/// A reflected number as `f64`.
pub(crate) fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Int(i) => Some(*i as f64),
        Value::UInt(u) => Some(*u as f64),
        Value::Float(f) => Some(*f),
        _ => None,
    }
}
