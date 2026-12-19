//! Prefab documents: entities, instances of other prefabs and the overrides an instance carries.

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_format::{index_ids, StableId};
use atlas_reflect::Value;

use crate::errors::BAD_PREFAB;

/// The version of prefab documents this build reads (`//! atlas prefab 1`); [`Prefab::from_text`]
/// refuses a newer file. A scene is a prefab document of the same version.
pub const PREFAB_VERSION: u32 = 1; // fixed: the prefab schema version; a change is a format upgrade

/// Longest relation kind.
const KIND_MAX: usize = 64; // fixed: a kind is a short name, as long as a field name may be

/// One authored entity: its identifier and its fields (the identifier is not repeated in them).
#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    /// The stable identifier, unique in the document.
    pub id: StableId,
    /// The fields in file order.
    pub fields: Vec<(String, Value)>,
}

/// What an override does.
#[derive(Clone, Debug, PartialEq)]
pub enum OverrideOp {
    /// Set the field at the path, merging structs.
    Set(Value),
    /// Set the field at the path, replacing what is there.
    Replace(Value),
    /// Revert the path to the value the base gives.
    Unset,
    /// Remove the entity (or every entity of the instance) the target names.
    Remove,
}

/// A recorded operation on an entity inside an instance.
#[derive(Clone, Debug, PartialEq)]
pub struct Override {
    /// The entity, as a chain: nested instances first, the entity last.
    pub target: Vec<StableId>,
    /// The path of the field (empty for `Remove`).
    pub path: Vec<String>,
    /// The operation.
    pub op: OverrideOp,
}

/// An instance of another prefab with its overrides.
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    /// The identifier of the instance, unique in the document.
    pub id: StableId,
    /// The name of the prefab in the library.
    pub prefab: String,
    /// The overrides, applied in order.
    pub overrides: Vec<Override>,
}

/// A typed relation between two entities of a prefab, by identifier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relation {
    /// The kind: lowercase letters, digits and underscores, starting with a letter.
    pub kind: String,
    /// The source entity, as a chain: nested instances first, the entity last.
    pub from: Vec<StableId>,
    /// The target entity, as a chain.
    pub to: Vec<StableId>,
}

/// Whether the instances of a prefab may override a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    /// No override may touch the path or anything below it.
    Locked,
    /// Overrides may touch the path and what is below it (the default of a prefab that is not
    /// sealed).
    Open,
}

/// A `locked` or `open` mark on an entity or on a path inside one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathMark {
    /// The entity, as a chain: nested instances first, the entity last.
    pub entity: Vec<StableId>,
    /// The path inside the entity; empty means the whole entity.
    pub path: Vec<String>,
    /// The mark.
    pub kind: MarkKind,
}

/// A prefab or a scene: the same thing, a table of entities and instances.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prefab {
    /// When true, every path is locked unless an `open` mark says otherwise.
    pub sealed: bool,
    /// The marks, in file order.
    pub marks: Vec<PathMark>,
    /// The relations, in file order.
    pub relations: Vec<Relation>,
    /// The entities, in file order.
    pub entities: Vec<Entity>,
    /// The instances, in file order, after the entities.
    pub instances: Vec<Instance>,
}

fn bad(file: &str, path: &str, reason: &str) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &BAD_PREFAB,
        &[
            ("file", file.to_owned()),
            ("path", path.to_owned()),
            ("reason", reason.to_owned()),
        ],
    ))
}

/// The fields of a struct, or an error naming `path`.
fn fields_of<'a>(file: &str, path: &str, value: &'a Value) -> Result<&'a [(String, Value)]> {
    match value {
        Value::Struct(fields) => Ok(fields),
        _ => Err(bad(file, path, "expected a struct")),
    }
}

fn items_of<'a>(file: &str, path: &str, value: &'a Value) -> Result<&'a [Value]> {
    match value {
        Value::List(items) => Ok(items),
        _ => Err(bad(file, path, "expected a list")),
    }
}

fn text_of<'a>(file: &str, path: &str, value: &'a Value) -> Result<&'a str> {
    match value {
        Value::Str(text) => Ok(text),
        _ => Err(bad(file, path, "expected a text")),
    }
}

fn identifier(file: &str, path: &str, text: &str) -> Result<StableId> {
    StableId::parse(text).map_err(|e| bad(file, path, &format!("{e}")))
}

/// A chain of identifiers written `a/b/c`.
fn chain(file: &str, path: &str, text: &str) -> Result<Vec<StableId>> {
    text.split('/')
        .map(|part| identifier(file, path, part))
        .collect()
}

impl Prefab {
    /// The prefab as the value of a document, in the layout [`Prefab::from_value`] reads:
    /// defaults are left out, so one prefab has one text.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        if self.sealed {
            fields.push(("sealed".to_owned(), Value::Bool(true)));
        }
        if !self.entities.is_empty() {
            let items = self.entities.iter().map(write_entity).collect();
            fields.push(("entities".to_owned(), Value::List(items)));
        }
        if !self.instances.is_empty() {
            let items = self.instances.iter().map(write_instance).collect();
            fields.push(("instances".to_owned(), Value::List(items)));
        }
        if !self.relations.is_empty() {
            let items = self.relations.iter().map(write_relation).collect();
            fields.push(("relations".to_owned(), Value::List(items)));
        }
        if !self.marks.is_empty() {
            let items = self.marks.iter().map(write_mark).collect();
            fields.push(("marks".to_owned(), Value::List(items)));
        }
        Value::Struct(fields)
    }

    /// Reads a prefab from the text of a `.atl` document.
    ///
    /// # Errors
    /// The errors of reading the text (`ATL-FORMAT-0001` to `0007`; `0007` for a version newer
    /// than [`PREFAB_VERSION`]) and of [`Prefab::from_value`].
    pub fn from_text(file: &str, text: &str) -> Result<Self> {
        let document = atlas_format::parse(file, text, &atlas_format::Limits::default())?;
        document.expect_version(file, PREFAB_VERSION)?;
        Self::from_value(file, &document.value)
    }

    /// Reads a prefab from the value of a document.
    ///
    /// # Errors
    /// `ATL-SCENE-0002` naming the place and the reason; `ATL-FORMAT-0019` for an identifier
    /// used twice.
    pub fn from_value(file: &str, value: &Value) -> Result<Self> {
        let fields = fields_of(file, "(the document)", value)?;
        index_ids(file, value)?;
        let mut prefab = Self::default();
        for (name, field) in fields {
            match name.as_str() {
                "entities" => {
                    for (at, item) in items_of(file, name, field)?.iter().enumerate() {
                        prefab
                            .entities
                            .push(read_entity(file, &format!("entities[{at}]"), item)?);
                    }
                }
                "sealed" => match field {
                    Value::Bool(sealed) => prefab.sealed = *sealed,
                    _ => return Err(bad(file, name, "expected true or false")),
                },
                "marks" => {
                    for (at, item) in items_of(file, name, field)?.iter().enumerate() {
                        let mark = read_mark(file, &format!("marks[{at}]"), item)?;
                        let twice = prefab
                            .marks
                            .iter()
                            .any(|m| m.entity == mark.entity && m.path == mark.path);
                        if twice {
                            return Err(bad(
                                file,
                                &format!("marks[{at}]"),
                                "the same entity and path are marked twice",
                            ));
                        }
                        prefab.marks.push(mark);
                    }
                }
                "relations" => {
                    for (at, item) in items_of(file, name, field)?.iter().enumerate() {
                        prefab.relations.push(read_relation(
                            file,
                            &format!("relations[{at}]"),
                            item,
                        )?);
                    }
                }
                "instances" => {
                    for (at, item) in items_of(file, name, field)?.iter().enumerate() {
                        prefab.instances.push(read_instance(
                            file,
                            &format!("instances[{at}]"),
                            item,
                        )?);
                    }
                }
                other => return Err(bad(file, other, "no such field in a prefab")),
            }
        }
        Ok(prefab)
    }
}

fn split_path(file: &str, path: &str, text: &str) -> Result<Vec<String>> {
    let segments: Vec<String> = text.split('.').map(str::to_owned).collect();
    if segments.iter().any(String::is_empty) {
        return Err(bad(
            file,
            path,
            "a path is identifiers separated by `.`, none empty",
        ));
    }
    Ok(segments)
}

fn read_mark(file: &str, path: &str, value: &Value) -> Result<PathMark> {
    let (mut entity, mut field_path, mut kind) = (None, Vec::new(), None);
    for (name, field) in fields_of(file, path, value)? {
        let here = format!("{path}.{name}");
        match name.as_str() {
            "entity" => entity = Some(chain(file, &here, text_of(file, &here, field)?)?),
            "path" => field_path = split_path(file, &here, text_of(file, &here, field)?)?,
            "mark" => {
                kind = Some(match text_of(file, &here, field)? {
                    "locked" => MarkKind::Locked,
                    "open" => MarkKind::Open,
                    other => {
                        return Err(bad(
                            file,
                            &here,
                            &format!("`{other}` is not a mark (locked, open)"),
                        ));
                    }
                });
            }
            _ => return Err(bad(file, &here, "no such field in a mark")),
        }
    }
    let entity = entity.ok_or_else(|| bad(file, path, "a mark needs an `entity`"))?;
    let kind = kind.ok_or_else(|| bad(file, path, "a mark needs a `mark`"))?;
    Ok(PathMark {
        entity,
        path: field_path,
        kind,
    })
}

/// A kind is lowercase letters, digits and underscores, starting with a letter, at most 64.
fn valid_kind(kind: &str) -> bool {
    kind.len() <= KIND_MAX
        && kind.starts_with(|c: char| c.is_ascii_lowercase())
        && kind
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn read_relation(file: &str, path: &str, value: &Value) -> Result<Relation> {
    let (mut kind, mut from, mut to) = (None, None, None);
    for (name, field) in fields_of(file, path, value)? {
        let here = format!("{path}.{name}");
        match name.as_str() {
            "kind" => {
                let text = text_of(file, &here, field)?;
                if !valid_kind(text) {
                    return Err(bad(
                        file,
                        &here,
                        "a kind is lowercase letters, digits and underscores, starting with a letter",
                    ));
                }
                kind = Some(text.to_owned());
            }
            "from" => from = Some(chain(file, &here, text_of(file, &here, field)?)?),
            "to" => to = Some(chain(file, &here, text_of(file, &here, field)?)?),
            _ => return Err(bad(file, &here, "no such field in a relation")),
        }
    }
    let kind = kind.ok_or_else(|| bad(file, path, "a relation needs a `kind`"))?;
    let from = from.ok_or_else(|| bad(file, path, "a relation needs a `from`"))?;
    let to = to.ok_or_else(|| bad(file, path, "a relation needs a `to`"))?;
    Ok(Relation { kind, from, to })
}

fn read_entity(file: &str, path: &str, value: &Value) -> Result<Entity> {
    let mut id = None;
    let mut rest = Vec::new();
    for (name, field) in fields_of(file, path, value)? {
        if name == "id" {
            id = Some(identifier(
                file,
                path,
                text_of(file, &format!("{path}.id"), field)?,
            )?);
        } else {
            rest.push((name.clone(), field.clone()));
        }
    }
    let id = id.ok_or_else(|| bad(file, path, "an entity needs an `id`"))?;
    Ok(Entity { id, fields: rest })
}

fn read_instance(file: &str, path: &str, value: &Value) -> Result<Instance> {
    let (mut id, mut prefab, mut overrides) = (None, None, Vec::new());
    for (name, field) in fields_of(file, path, value)? {
        let here = format!("{path}.{name}");
        match name.as_str() {
            "id" => id = Some(identifier(file, path, text_of(file, &here, field)?)?),
            "prefab" => prefab = Some(text_of(file, &here, field)?.to_owned()),
            "overrides" => {
                for (at, item) in items_of(file, &here, field)?.iter().enumerate() {
                    overrides.push(read_override(file, &format!("{here}[{at}]"), item)?);
                }
            }
            _ => return Err(bad(file, &here, "no such field in an instance")),
        }
    }
    let id = id.ok_or_else(|| bad(file, path, "an instance needs an `id`"))?;
    let prefab = prefab.ok_or_else(|| bad(file, path, "an instance needs a `prefab`"))?;
    Ok(Instance {
        id,
        prefab,
        overrides,
    })
}

fn read_override(file: &str, path: &str, value: &Value) -> Result<Override> {
    let (mut target, mut op, mut field_path, mut payload) = (None, None, None, None);
    for (name, field) in fields_of(file, path, value)? {
        let here = format!("{path}.{name}");
        match name.as_str() {
            "target" => target = Some(chain(file, &here, text_of(file, &here, field)?)?),
            "op" => op = Some(text_of(file, &here, field)?),
            "path" => field_path = Some(split_path(file, &here, text_of(file, &here, field)?)?),
            "value" => payload = Some(field.clone()),
            _ => return Err(bad(file, &here, "no such field in an override")),
        }
    }
    let target = target.ok_or_else(|| bad(file, path, "an override needs a `target`"))?;
    let op = op.ok_or_else(|| bad(file, path, "an override needs an `op`"))?;
    let need_path = |p: Option<Vec<String>>| {
        p.ok_or_else(|| bad(file, path, &format!("`{op}` needs a `path`")))
    };
    let need_value =
        |v: Option<Value>| v.ok_or_else(|| bad(file, path, &format!("`{op}` needs a `value`")));
    let (path_out, op_out) = match op {
        "set" => (
            need_path(field_path)?,
            OverrideOp::Set(need_value(payload)?),
        ),
        "replace" => (
            need_path(field_path)?,
            OverrideOp::Replace(need_value(payload)?),
        ),
        "unset" => {
            if payload.is_some() {
                return Err(bad(file, path, "`unset` takes no `value`"));
            }
            (need_path(field_path)?, OverrideOp::Unset)
        }
        "remove" => {
            if payload.is_some() || field_path.is_some() {
                return Err(bad(file, path, "`remove` takes no `path` and no `value`"));
            }
            (Vec::new(), OverrideOp::Remove)
        }
        other => {
            return Err(bad(
                file,
                path,
                &format!("`{other}` is not an operation (set, replace, unset, remove)"),
            ));
        }
    };
    Ok(Override {
        target,
        path: path_out,
        op: op_out,
    })
}

fn text(value: &str) -> Value {
    Value::Str(value.to_owned())
}

/// `a/b/c`.
fn write_chain(chain: &[StableId]) -> Value {
    text(
        &chain
            .iter()
            .map(StableId::as_str)
            .collect::<Vec<_>>()
            .join("/"),
    )
}

fn write_entity(entity: &Entity) -> Value {
    let mut fields = vec![("id".to_owned(), text(entity.id.as_str()))];
    fields.extend(entity.fields.iter().cloned());
    Value::Struct(fields)
}

fn write_instance(instance: &Instance) -> Value {
    let mut fields = vec![
        ("id".to_owned(), text(instance.id.as_str())),
        ("prefab".to_owned(), text(&instance.prefab)),
    ];
    if !instance.overrides.is_empty() {
        let items = instance.overrides.iter().map(write_override).collect();
        fields.push(("overrides".to_owned(), Value::List(items)));
    }
    Value::Struct(fields)
}

fn write_override(ov: &Override) -> Value {
    let mut fields = vec![("target".to_owned(), write_chain(&ov.target))];
    let (op, payload) = match &ov.op {
        OverrideOp::Set(v) => ("set", Some(v)),
        OverrideOp::Replace(v) => ("replace", Some(v)),
        OverrideOp::Unset => ("unset", None),
        OverrideOp::Remove => ("remove", None),
    };
    fields.push(("op".to_owned(), text(op)));
    if !ov.path.is_empty() {
        fields.push(("path".to_owned(), text(&ov.path.join("."))));
    }
    if let Some(value) = payload {
        fields.push(("value".to_owned(), value.clone()));
    }
    Value::Struct(fields)
}

fn write_relation(relation: &Relation) -> Value {
    Value::Struct(vec![
        ("kind".to_owned(), text(&relation.kind)),
        ("from".to_owned(), write_chain(&relation.from)),
        ("to".to_owned(), write_chain(&relation.to)),
    ])
}

fn write_mark(mark: &PathMark) -> Value {
    let mut fields = vec![("entity".to_owned(), write_chain(&mark.entity))];
    if !mark.path.is_empty() {
        fields.push(("path".to_owned(), text(&mark.path.join("."))));
    }
    let kind = match mark.kind {
        MarkKind::Locked => "locked",
        MarkKind::Open => "open",
    };
    fields.push(("mark".to_owned(), text(kind)));
    Value::Struct(fields)
}
