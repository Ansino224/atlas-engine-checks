//! Flattening: a prefab and everything it instances become one table of entities.
//!
//! Overrides are recorded operations addressed by identifiers, never computed by comparing
//! objects, so the result is a pure function of the documents.
//!
//! # Strength order
//!
//! When several levels write one field, the strongest wins, strongest first:
//!
//! 1. the overrides the document being flattened writes on the instances it holds;
//! 2. the overrides of the instances inside those, each outer one over the ones inside it;
//! 3. the entries of the prefab that holds the entity.
//!
//! The level decides, not how narrow a path is; inside one instance the later override wins.
//! A `set` of a struct merges, so a field it does not name shows from the next weaker level.
//! `unset` cancels what its own instance wrote, so the next weaker level shows.

use std::collections::{BTreeMap, BTreeSet};
use std::collections::{HashMap, HashSet}; // api-style: allow(hash) lookups by key only, never iterated

use atlas_core::{AtlasError, Diagnostic, ErrorInfo, Result, Span};
use atlas_format::{apply_edit, Edit, Op, StableId};
use atlas_reflect::Value;

use crate::engine::{field_meaning, FieldMeaning};
use crate::errors::{
    BAD_MARK, BAD_OVERRIDE, DUPLICATE_FLAT_ID, FLATTEN_LIMIT, OVERRIDE_LOCKED, OVERRIDE_TARGET,
    PREFAB_CYCLE, RELATION_ENDPOINT, UNKNOWN_PREFAB,
};
use crate::prefab::{Entity, Instance, MarkKind, Override, OverrideOp, PathMark, Prefab, Relation};

/// The name shown for the document being flattened.
const ROOT_NAME: &str = "(document)";

/// The prefabs an instance can name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrefabLibrary {
    prefabs: BTreeMap<String, Prefab>,
}

impl PrefabLibrary {
    /// An empty library.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a prefab under a name, returning the one it replaces.
    pub fn insert(&mut self, name: &str, prefab: Prefab) -> Option<Prefab> {
        self.prefabs.insert(name.to_owned(), prefab)
    }

    /// The prefab of a name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Prefab> {
        self.prefabs.get(name)
    }
}

/// Limits of flattening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlattenLimits {
    /// Entities created in total, removed ones included.
    pub max_entities: usize,
    /// Nesting of instances.
    pub max_depth: usize,
}

impl Default for FlattenLimits {
    fn default() -> Self {
        Self {
            max_entities: 1 << 20,
            max_depth: 32,
        }
    }
}

/// An entity of the flattened table.
#[derive(Clone, Debug, PartialEq)]
pub struct FlatEntity {
    /// The identifier in the flattened table.
    pub id: StableId,
    /// The instances that introduced it, outermost first (empty for the document's own).
    pub origin: Vec<StableId>,
    /// The fields in order.
    pub fields: Vec<(String, Value)>,
}

/// A relation of the flattened table.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FlatRelation {
    /// The source entity.
    pub from: StableId,
    /// The kind.
    pub kind: String,
    /// The target entity.
    pub to: StableId,
}

/// The result of flattening.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flat {
    /// The entities in file order: those of the document, then those of each instance in turn.
    pub entities: Vec<FlatEntity>,
    /// The relations, sorted by source, kind and target, without repeats.
    pub relations: Vec<FlatRelation>,
    /// Relations dropped because an override removed one of their entities, sorted the same way.
    pub dropped_relations: Vec<FlatRelation>,
}

impl Flat {
    /// The relations that leave `from`, of `kind` if given, in order.
    #[must_use]
    pub fn outgoing(&self, from: &StableId, kind: Option<&str>) -> Vec<&FlatRelation> {
        let start = self.relations.partition_point(|r| r.from < *from);
        self.relations[start..]
            .iter()
            .take_while(|r| r.from == *from)
            .filter(|r| kind.is_none_or(|k| r.kind == k))
            .collect()
    }

    /// The relations that arrive at `to`, of `kind` if given, in order.
    #[must_use]
    pub fn incoming(&self, to: &StableId, kind: Option<&str>) -> Vec<&FlatRelation> {
        self.relations
            .iter()
            .filter(|r| r.to == *to && kind.is_none_or(|k| r.kind == k))
            .collect()
    }

    /// The entities that came from the instance reached by `chain` (nested instances, outermost
    /// first), however deep.
    #[must_use]
    pub fn from_instance(&self, chain: &[StableId]) -> Vec<&FlatEntity> {
        self.entities
            .iter()
            .filter(|e| e.origin.starts_with(chain))
            .collect()
    }
}

impl Flat {
    /// The table as a prefab without instances (flattening it again changes nothing).
    #[must_use]
    pub fn to_prefab(&self) -> Prefab {
        Prefab {
            entities: self
                .entities
                .iter()
                .map(|e| Entity {
                    id: e.id.clone(),
                    fields: e.fields.clone(),
                })
                .collect(),
            instances: Vec::new(),
            relations: self
                .relations
                .iter()
                .map(|r| Relation {
                    kind: r.kind.clone(),
                    from: vec![r.from.clone()],
                    to: vec![r.to.clone()],
                })
                .collect(),
            ..Prefab::default()
        }
    }
}

/// A prefab an entity passed through on its way to the document, and the chain that reaches it
/// from there.
struct Level<'a> {
    prefab: &'a Prefab,
    name: &'a str,
    /// Nested instances first, the entity last.
    key: Vec<StableId>,
}

/// An entity while the table is built.
struct Row<'a> {
    flat: StableId,
    fields: Vec<(String, Value)>,
    /// Innermost prefab first; the last level is the prefab being expanded.
    levels: Vec<Level<'a>>,
}

impl Row<'_> {
    /// The chain that reaches the row from the prefab being expanded.
    fn key(&self) -> &[StableId] {
        self.levels.last().map_or(&[], |l| l.key.as_slice())
    }
}

/// The positions of `rows` sorted by key, file order among equal keys: a key, or every key
/// under a prefix, is then a binary search (AP-21: a search per endpoint, mark or override made
/// flattening quadratic).
fn key_order(rows: &[Row<'_>]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by(|&a, &b| rows[a].key().cmp(rows[b].key()));
    order
}

/// The part of `order` whose rows have a key that starts with `prefix` (equal to it when
/// `exact`), in key order.
fn matching<'o>(
    rows: &[Row<'_>],
    order: &'o [usize],
    prefix: &[StableId],
    exact: bool,
) -> &'o [usize] {
    let start = order.partition_point(|&i| rows[i].key() < prefix);
    let rest = &order[start..];
    let len = rest.partition_point(|&i| {
        let key = rows[i].key();
        if exact {
            key == prefix
        } else {
            key.starts_with(prefix)
        }
    });
    &rest[..len]
}

/// The first row, in file order, of each key: an exact key in one hash lookup, for the relation
/// endpoints and the marks of a prefab.
fn key_index<'r>(rows: &'r [Row<'_>]) -> HashMap<&'r [StableId], usize> {
    let mut index = HashMap::with_capacity(rows.len());
    for (at, row) in rows.iter().enumerate() {
        index.entry(row.key()).or_insert(at);
    }
    index
}

/// The first row, in file order, whose key is `key`.
fn first_with(rows: &[Row<'_>], order: &[usize], key: &[StableId]) -> Option<usize> {
    matching(rows, order, key, true).first().copied()
}

/// The entities and relations an expansion produced.
struct Part<'a> {
    rows: Vec<Row<'a>>,
    relations: Vec<FlatRelation>,
    /// Relations dropped because an override removed one of their entities.
    dropped: Vec<FlatRelation>,
}

struct Context<'a> {
    library: &'a PrefabLibrary,
    limits: &'a FlattenLimits,
    created: usize,
    /// The names of the prefabs being expanded, outermost first.
    stack: Vec<&'a str>,
}

fn refuse(code: &'static ErrorInfo, args: &[(&str, String)]) -> AtlasError {
    AtlasError::coded(Diagnostic::new(code, args))
}

fn show(chain: &[StableId]) -> String {
    chain
        .iter()
        .map(StableId::as_str)
        .collect::<Vec<_>>()
        .join("/")
}

/// The identifier of the entity reached by `chain` from the document: the entity's own for a
/// chain of one, a derived one (nothing random) for an entity inside instances.
fn flat_id(chain: &[StableId]) -> Result<StableId> {
    match chain {
        [only] => Ok(only.clone()),
        [.., last] => StableId::derive(last.prefix(), show(chain).as_bytes()),
        [] => Err(refuse(
            &BAD_OVERRIDE,
            &[
                ("instance", ROOT_NAME.to_owned()),
                ("target", String::new()),
                ("reason", "an empty chain".to_owned()),
            ],
        )),
    }
}

/// Points `{ ref: id }` structs at the flattened identifiers of `scope`. Walks without
/// recursion.
fn remap_value(value: &mut Value, scope: &BTreeMap<StableId, StableId>) {
    let mut stack = vec![value];
    while let Some(current) = stack.pop() {
        match current {
            Value::Struct(fields) => {
                if let [(name, Value::Str(text))] = fields.as_mut_slice() {
                    if name == "ref" {
                        rename(text, scope);
                        continue;
                    }
                }
                stack.extend(fields.iter_mut().map(|(_, v)| v));
            }
            Value::List(items) => stack.extend(items.iter_mut()),
            _ => {}
        }
    }
}

/// Puts the identifier `scope` gives for the one in `text`; another text stays.
fn rename(text: &mut String, scope: &BTreeMap<StableId, StableId>) {
    if let Some(to) = StableId::parse(text).ok().and_then(|id| scope.get(&id)) {
        to.as_str().clone_into(text);
    }
}

/// Follows `scope` in the value of a field that names an entity by its identifier.
fn remap_name(value: &mut Value, scope: &BTreeMap<StableId, StableId>) {
    if let Value::Str(text) = value {
        rename(text, scope);
    }
}

/// Points what the value of the field `field` of an entity names at the identifiers of `scope`:
/// every `{ ref: id }` in it, and the fields of an engine component that hold the identifier of
/// an entity ([`field_meaning`], such as `Joint.other`).
pub(crate) fn remap_refs(field: &str, value: &mut Value, scope: &BTreeMap<StableId, StableId>) {
    remap_value(value, scope);
    if let Value::Struct(parts) = value {
        for (name, part) in parts {
            if field_meaning(field, name) == Some(FieldMeaning::Entity) {
                remap_name(part, scope);
            }
        }
    }
}

fn show_path(path: &[String]) -> String {
    if path.is_empty() {
        "(the entity)".to_owned()
    } else {
        path.join(".")
    }
}

fn describe(mark: &PathMark) -> String {
    let word = match mark.kind {
        MarkKind::Locked => "locked",
        MarkKind::Open => "open",
    };
    if mark.path.is_empty() {
        format!("{word} {}", show(&mark.entity))
    } else {
        format!("{word} {}.{}", show(&mark.entity), mark.path.join("."))
    }
}

/// Why the prefab of `level` refuses an override of `path` on the entity of the level, if it
/// does. The most specific mark above the path decides; without one the prefab decides (open,
/// or locked when sealed). Either way an override that covers a locked path (it sits above it)
/// is refused too, since it would change what is locked.
fn locked_by(level: &Level<'_>, path: &[String]) -> Option<String> {
    let here = || level.prefab.marks.iter().filter(|m| m.entity == level.key);
    let decisive = here()
        .filter(|m| path.starts_with(&m.path))
        .max_by_key(|m| m.path.len());
    match decisive {
        Some(m) if m.kind == MarkKind::Locked => {
            return Some(format!(
                "the path is locked by the mark `{}` of `{}`",
                describe(m),
                level.name
            ));
        }
        None if level.prefab.sealed => {
            return Some(format!(
                "`{}` is sealed and does not open the path",
                level.name
            ));
        }
        _ => {}
    }
    here()
        .find(|m| {
            m.kind == MarkKind::Locked && m.path.len() > path.len() && m.path.starts_with(path)
        })
        .map(|m| {
            format!(
                "it would change `{}`, which `{}` locks",
                describe(m),
                level.name
            )
        })
}

/// The name of a path segment without its list key (`parts[p1]` is `parts`).
fn segment_name(segment: &str) -> &str {
    segment.split('[').next().unwrap_or(segment)
}

/// The rows of the entities a prefab holds itself, and the map from their identifiers in the
/// prefab to the ones they get in the flattened table.
fn own_rows<'a>(
    ctx: &mut Context<'a>,
    prefab: &'a Prefab,
    name: &'a str,
    prefix: &[StableId],
) -> Result<(Vec<Row<'a>>, BTreeMap<StableId, StableId>)> {
    let mut scope = BTreeMap::new();
    let mut rows = Vec::new();
    for Entity { id, fields } in &prefab.entities {
        ctx.created += 1;
        if ctx.created > ctx.limits.max_entities {
            return Err(refuse(
                &FLATTEN_LIMIT,
                &[
                    ("host", name.to_owned()),
                    ("limit", format!("{} entities", ctx.limits.max_entities)),
                    ("detail", "the instances bring more entities".to_owned()),
                ],
            ));
        }
        let mut chain = prefix.to_vec();
        chain.push(id.clone());
        let flat = flat_id(&chain)?;
        scope.insert(id.clone(), flat.clone());
        rows.push(Row {
            flat,
            fields: fields.clone(),
            levels: vec![Level {
                prefab,
                name,
                key: vec![id.clone()],
            }],
        });
    }
    if !prefix.is_empty() {
        for row in &mut rows {
            for (field, value) in &mut row.fields {
                remap_refs(field, value, &scope);
            }
        }
    }
    Ok((rows, scope))
}

/// Expands one instance of `host`: the prefab it names, with the overrides applied, its rows
/// keyed from `host`.
fn expand_instance<'a>(
    ctx: &mut Context<'a>,
    host: (&'a Prefab, &'a str),
    prefix: &[StableId],
    instance: &'a Instance,
    scope: &BTreeMap<StableId, StableId>,
) -> Result<Part<'a>> {
    let (prefab, name) = host;
    let target = ctx.library.get(&instance.prefab).ok_or_else(|| {
        refuse(
            &UNKNOWN_PREFAB,
            &[
                ("instance", instance.id.as_str().to_owned()),
                ("host", name.to_owned()),
                ("prefab", instance.prefab.clone()),
            ],
        )
    })?;
    if let Some(at) = ctx.stack.iter().position(|n| *n == instance.prefab) {
        let mut cycle: Vec<&str> = ctx.stack[at..].to_vec();
        cycle.push(&instance.prefab);
        return Err(refuse(&PREFAB_CYCLE, &[("cycle", cycle.join(" -> "))]));
    }
    if ctx.stack.len() >= ctx.limits.max_depth {
        return Err(refuse(
            &FLATTEN_LIMIT,
            &[
                ("host", name.to_owned()),
                (
                    "limit",
                    format!("{} levels of instances", ctx.limits.max_depth),
                ),
                (
                    "detail",
                    format!("`{}` nests one more level", instance.prefab),
                ),
            ],
        ));
    }
    let mut inner_prefix = prefix.to_vec();
    inner_prefix.push(instance.id.clone());
    ctx.stack.push(&instance.prefab);
    let mut part = expand(ctx, target, &instance.prefab, &inner_prefix)?;
    ctx.stack.pop();
    apply_overrides(
        &instance.id,
        &instance.prefab,
        &instance.overrides,
        &mut part,
        scope,
    )?;
    for row in &mut part.rows {
        let mut key = vec![instance.id.clone()];
        key.extend_from_slice(row.key());
        row.levels.push(Level { prefab, name, key });
    }
    Ok(part)
}

/// Every mark must name an entity the prefab has (after its instances were expanded).
fn check_marks(prefab: &Prefab, name: &str, index: &HashMap<&[StableId], usize>) -> Result<()> {
    for mark in &prefab.marks {
        if !index.contains_key(mark.entity.as_slice()) {
            return Err(refuse(
                &BAD_MARK,
                &[
                    ("mark", describe(mark)),
                    ("host", name.to_owned()),
                    ("entity", show(&mark.entity)),
                ],
            ));
        }
    }
    Ok(())
}

/// The relations the prefab writes itself, with their endpoints turned into flattened
/// identifiers.
fn own_relations(
    prefab: &Prefab,
    name: &str,
    rows: &[Row<'_>],
    index: &HashMap<&[StableId], usize>,
) -> Result<Vec<FlatRelation>> {
    let find = |endpoint: &[StableId]| index.get(endpoint).map(|&at| rows[at].flat.clone());
    let mut out = Vec::new();
    for relation in &prefab.relations {
        let (Some(from), Some(to)) = (find(&relation.from), find(&relation.to)) else {
            let missing = if find(&relation.from).is_none() {
                &relation.from
            } else {
                &relation.to
            };
            return Err(refuse(
                &RELATION_ENDPOINT,
                &[
                    ("kind", relation.kind.clone()),
                    ("host", name.to_owned()),
                    ("endpoint", show(missing)),
                ],
            ));
        };
        out.push(FlatRelation {
            from,
            kind: relation.kind.clone(),
            to,
        });
    }
    Ok(out)
}

fn expand<'a>(
    ctx: &mut Context<'a>,
    prefab: &'a Prefab,
    name: &'a str,
    prefix: &[StableId],
) -> Result<Part<'a>> {
    let (mut rows, scope) = own_rows(ctx, prefab, name, prefix)?;
    let mut relations = Vec::new();
    let mut dropped = Vec::new();
    for instance in &prefab.instances {
        let part = expand_instance(ctx, (prefab, name), prefix, instance, &scope)?;
        rows.extend(part.rows);
        relations.extend(part.relations);
        dropped.extend(part.dropped);
    }
    if !prefab.marks.is_empty() || !prefab.relations.is_empty() {
        let index = key_index(&rows);
        check_marks(prefab, name, &index)?;
        relations.extend(own_relations(prefab, name, &rows, &index)?);
    }
    Ok(Part {
        rows,
        relations,
        dropped,
    })
}

/// Checks every override against the rows, then applies them: the plan is made first so that an
/// `unset` can cancel what it reverts and so that every error is found before anything changes.
fn apply_overrides(
    instance: &StableId,
    prefab: &str,
    overrides: &[Override],
    part: &mut Part<'_>,
    scope: &BTreeMap<StableId, StableId>,
) -> Result<()> {
    if overrides.is_empty() {
        return Ok(());
    }
    let order = key_order(&part.rows);
    let mut kept: Vec<&Override> = Vec::new();
    // Rows an earlier `remove` took out, by position.
    let mut gone = vec![false; part.rows.len()];
    for ov in overrides {
        let exact = !matches!(ov.op, OverrideOp::Remove);
        let mut hits: Vec<usize> = matching(&part.rows, &order, &ov.target, exact)
            .iter()
            .copied()
            .filter(|&at| !gone[at])
            .collect();
        if hits.is_empty() {
            return Err(refuse(
                &OVERRIDE_TARGET,
                &[
                    ("instance", instance.as_str().to_owned()),
                    ("target", show(&ov.target)),
                    ("prefab", prefab.to_owned()),
                ],
            ));
        }
        if ov.path.first().is_some_and(|s| segment_name(s) == "id") {
            return Err(refuse(
                &BAD_OVERRIDE,
                &[
                    ("instance", instance.as_str().to_owned()),
                    ("target", show(&ov.target)),
                    (
                        "reason",
                        "the identity of an entity cannot change".to_owned(),
                    ),
                ],
            ));
        }
        hits.sort_unstable();
        for row in hits.iter().map(|&at| &part.rows[at]) {
            for level in &row.levels {
                if let Some(why) = locked_by(level, &ov.path) {
                    return Err(refuse(
                        &OVERRIDE_LOCKED,
                        &[
                            ("instance", instance.as_str().to_owned()),
                            ("path", show_path(&ov.path)),
                            ("target", show(&ov.target)),
                            ("why", why),
                            ("prefab", level.name.to_owned()),
                        ],
                    ));
                }
            }
        }
        match &ov.op {
            OverrideOp::Unset => {
                kept.retain(|k| !(k.target == ov.target && k.path.starts_with(&ov.path)));
            }
            OverrideOp::Remove => {
                for at in hits {
                    gone[at] = true;
                }
            }
            OverrideOp::Set(_) | OverrideOp::Replace(_) => kept.push(ov),
        }
    }
    for ov in kept {
        let (value, merge) = match &ov.op {
            OverrideOp::Set(v) => (v, true),
            OverrideOp::Replace(v) => (v, false),
            OverrideOp::Unset | OverrideOp::Remove => continue,
        };
        let Some(row) =
            first_with(&part.rows, &order, &ov.target).and_then(|at| part.rows.get_mut(at))
        else {
            continue;
        };
        let mut value = value.clone();
        match ov.path.as_slice() {
            [field] => remap_refs(field, &mut value, scope),
            [field, name] if field_meaning(field, name) == Some(FieldMeaning::Entity) => {
                remap_name(&mut value, scope);
            }
            _ => remap_value(&mut value, scope),
        }
        let edit = Edit {
            path: ov.path.clone(),
            op: if merge {
                Op::Set(value)
            } else {
                Op::Replace(value)
            },
            span: Span::new(instance.as_str(), 0, 0),
        };
        apply_edit(&mut row.fields, instance.as_str(), &edit)?;
    }
    drop_removed(part, &gone);
    Ok(())
}

/// Takes the rows marked `gone` out of the part, in order, and moves the relations that touch
/// them to the dropped ones.
fn drop_removed(part: &mut Part<'_>, gone: &[bool]) {
    let mut removed = Vec::new();
    let mut kept_rows = Vec::with_capacity(part.rows.len());
    for (row, out) in std::mem::take(&mut part.rows).into_iter().zip(gone) {
        if *out {
            removed.push(row);
        } else {
            kept_rows.push(row);
        }
    }
    part.rows = kept_rows;
    let gone: BTreeSet<&StableId> = removed.iter().map(|row| &row.flat).collect();
    let (lost, left): (Vec<FlatRelation>, Vec<FlatRelation>) = std::mem::take(&mut part.relations)
        .into_iter()
        .partition(|r| gone.contains(&r.from) || gone.contains(&r.to));
    part.relations = left;
    part.dropped.extend(lost);
}

/// Flattens `root` with the prefabs of `library`: every instance is replaced by the entities of
/// its prefab (recursively) with the overrides applied.
///
/// Entities inside an instance get identifiers derived from the chain of instance identifiers
/// and their own, so two instances of one prefab never collide and regenerating gives the same
/// identifiers. `{ ref: id }` references and the fields of engine components that name an entity
/// ([`field_meaning`]) of the same prefab follow them.
///
/// # Errors
/// `ATL-SCENE-0003` (unknown prefab), `0004` (cycle), `0005` (limits), `0006` (an override
/// names an entity the base does not have), `0009` (two entities with one identifier) and
/// `0011` (an override of the identity), and the errors of applying a path
/// (`ATL-FORMAT-0012`).
pub fn flatten(root: &Prefab, library: &PrefabLibrary, limits: &FlattenLimits) -> Result<Flat> {
    atlas_profile::zone!("scene.flatten");
    let mut ctx = Context {
        library,
        limits,
        created: 0,
        stack: Vec::new(),
    };
    let part = expand(&mut ctx, root, ROOT_NAME, &[])?;
    let mut seen = HashSet::with_capacity(part.rows.len());
    if let Some(twice) = part.rows.iter().find(|row| !seen.insert(&row.flat)) {
        return Err(refuse(
            &DUPLICATE_FLAT_ID,
            &[
                ("host", ROOT_NAME.to_owned()),
                ("id", twice.flat.as_str().to_owned()),
            ],
        ));
    }
    drop(seen);
    let mut entities = Vec::with_capacity(part.rows.len());
    for row in part.rows {
        let key = row.key();
        let origin = key[..key.len().saturating_sub(1)].to_vec();
        entities.push(FlatEntity {
            id: row.flat,
            origin,
            fields: row.fields,
        });
    }
    let sorted = |mut list: Vec<FlatRelation>| {
        list.sort();
        list.dedup();
        list
    };
    Ok(Flat {
        entities,
        relations: sorted(part.relations),
        dropped_relations: sorted(part.dropped),
    })
}
