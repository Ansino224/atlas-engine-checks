//! The scene commands: `scene.open`, `scene.close`, `scene.find`, `scene.get` and the entity edits
//! `scene.entity.create`, `.delete`, `.rename`, `.reparent` (keeping the world place by default),
//! `.set` and `.set_many` (several fields of several entities as one step); the writes keep the
//! grouping rules ([`crate::scene_group::check_rows`]). Every edit changes the text
//! of the open document through [`crate::scene_edit`], is undoable by its actor (the inverse is a
//! text splice found again by its surroundings) and answers `{scene, revision, hash, ...}`. Every
//! edit takes `expect_rev`, the scene revision the caller read: a target changed after it refuses
//! the write with `ATL-COLLAB-0002` (design co-editing-with-agents 7.2 rule 3).

use atlas_command::{CommandSpec, Done, Field, Registry, Schema, Tier};
use atlas_core::{err, Result};
use atlas_reflect::Value;

use crate::changes::{ChangeKind, Note};
use crate::coedit::RedoEntry;
use crate::commands::{shown, ProjectHost};
use crate::components::ComponentTypes;
use crate::errors::{BAD_SCENE_EDIT, NOT_OPEN, NO_SUCH_ENTITY};
use crate::scene::{EntityRow, SceneDoc};
use crate::scene_edit::{self, NewEntity};
use crate::scene_group;
use crate::scene_organise::{self, Names, Placement};
use crate::session::Session;
use crate::splice::Splice;

const FIND_LIMIT: usize = 200; // fixed: default page of scene.find
const FIND_LIMIT_MAX: usize = 1000; // fixed: largest page of scene.find
/// The argument of every scene write: the scene revision the caller read (design 7.2 rule 3).
const EXPECT_REV: &str = "expect_rev"; // fixed: the name of the design and the MCP skill

pub(crate) fn text(s: &str) -> Value {
    Value::Str(s.to_owned())
}

pub(crate) fn int(n: usize) -> Value {
    Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

pub(crate) fn opt_str<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    match args.field(name) {
        Some(Value::Str(s)) => Some(s),
        _ => None,
    }
}

pub(crate) fn req_str<'a>(args: &'a Value, name: &str) -> &'a str {
    opt_str(args, name).unwrap_or_default()
}

pub(crate) fn opt_count(args: &Value, name: &str) -> Result<Option<u64>> {
    match args.field(name) {
        Some(Value::Int(n)) => u64::try_from(*n)
            .map(Some)
            .map_err(|_| err!(BAD_SCENE_EDIT, reason = format!("`{name}` is not negative"))),
        Some(Value::UInt(n)) => Ok(Some(*n)),
        _ => Ok(None),
    }
}

fn session(host: &mut ProjectHost) -> Result<&mut Session> {
    host.session.as_mut().ok_or_else(|| err!(NOT_OPEN))
}

/// The scene the call is about: the `scene` argument, else the entry scene.
pub(crate) fn scene_path(host: &ProjectHost, args: &Value) -> Result<String> {
    let session = host.session.as_ref().ok_or_else(|| err!(NOT_OPEN))?;
    Ok(
        opt_str(args, "scene")
            .map_or_else(|| session.manifest().entry_scene.clone(), str::to_owned),
    )
}

pub(crate) fn summary(doc: &SceneDoc) -> Vec<(String, Value)> {
    vec![
        ("scene".into(), text(doc.path())),
        (
            "revision".into(),
            Value::Int(i64::try_from(doc.revision()).unwrap_or(i64::MAX)),
        ),
        ("hash".into(), text(&doc.content_hash().to_string())),
    ]
}

pub(crate) fn summary_schema() -> Vec<Field> {
    vec![
        Field::required("scene", Schema::Str),
        Field::required("revision", Schema::Int),
        Field::required("hash", Schema::Str),
    ]
}

pub(crate) fn scene_arg() -> Field {
    Field::optional("scene", Schema::Str)
}

pub(crate) fn with(mut fields: Vec<Field>, more: Vec<Field>) -> Schema {
    fields.extend(more);
    Schema::Object(fields)
}

pub(crate) fn example(fields: &[(&str, Value)]) -> Value {
    Value::Struct(
        fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
    )
}

fn row_value(row: &EntityRow, doc: &SceneDoc) -> Value {
    let mut fields = vec![("id".to_owned(), text(&row.id))];
    if let Some(name) = &row.name {
        fields.push(("name".into(), text(name)));
    }
    if let Some(parent) = &row.parent {
        fields.push(("parent".into(), text(parent)));
    }
    fields.push((
        "revision".into(),
        Value::Int(i64::try_from(doc.changed_in(&row.id)).unwrap_or(i64::MAX)),
    ));
    Value::Struct(fields)
}

fn row_schema() -> Schema {
    Schema::Object(vec![
        Field::required("id", Schema::Str),
        Field::optional("name", Schema::Str),
        Field::optional("parent", Schema::Str),
        Field::required("revision", Schema::Int),
    ])
}

/// What an edit function gives back: the new text and what the command reports.
pub(crate) struct Edited {
    pub(crate) text: String,
    pub(crate) extra: Vec<(String, Value)>,
    /// The entities the change is about (the record of the change stream).
    pub(crate) ids: Vec<String>,
    /// The places that a claim of another actor must not cover.
    pub(crate) region: Vec<String>,
    pub(crate) kind: ChangeKind,
}

fn step(command: &str, ids: Vec<String>, touched: Vec<String>) -> RedoEntry {
    RedoEntry {
        call: 0,
        scene: String::new(),
        splice: Splice::empty(),
        command: command.to_owned(),
        ids,
        touched,
    }
}

/// Runs one edit: `make` gives the new text; the document keeps it only if it reads as a valid
/// scene and no other actor claims the place; the change is recorded and published, and the
/// inverse puts the old text back (as the actor that undoes it).
pub(crate) fn edit(
    host: &mut ProjectHost,
    args: &Value,
    command: &'static str,
    make: impl FnOnce(&SceneDoc, &ComponentTypes) -> Result<Edited>,
) -> Result<Done<ProjectHost>> {
    let path = scene_path(host, args)?;
    let open = host.session.as_mut().ok_or_else(|| err!(NOT_OPEN))?;
    let doc = open.scene_checked(&path)?;
    let expect = opt_count(args, EXPECT_REV)?;
    let edited = make(doc, &host.components)?;
    let co = &mut host.co;
    let actor = co.caller()?;
    co.claims
        .check(&actor, co.now, (&path, &doc.index), &edited.region)?;
    let mut targets = edited.region;
    targets.extend(edited.ids.iter().cloned());
    co.check_revision(&actor, doc, expect, &targets)?;
    let note = Note {
        actor: actor.to_string(),
        command: command.to_owned(),
        kind: edited.kind,
        ids: edited.ids.clone(),
    };
    let (splice, change) = doc.commit(edited.text, note)?;
    if change.is_some() {
        co.redo.remove(&actor);
        co.edit_call = co.call;
    }
    co.publish(change);
    if let Some(rev) = expect {
        co.saw(&path, rev);
    }
    let mut fields = summary(doc);
    fields.extend(edited.extra);
    let touched = targets;
    let undo = step(command, edited.ids, touched.clone());
    let probed = (path.clone(), splice.clone());
    Ok(Done::with_checked_inverse(
        Value::Struct(fields),
        move |host: &mut ProjectHost| host.probe_splice(&probed.0, &probed.1, &touched),
        move |host: &mut ProjectHost| host.undo_edit(&path, &splice, undo),
    ))
}

/// An edit about the one entity the `id` argument names (resolved), with extra places to protect.
pub(crate) fn one(
    text: String,
    doc: &SceneDoc,
    args: &Value,
    kind: ChangeKind,
    also: &[&str],
) -> Edited {
    let wanted = req_str(args, "id");
    let id = doc
        .resolve(wanted)
        .map_or_else(|| wanted.to_owned(), |r| r.id.clone());
    let mut region = vec![id.clone()];
    region.extend(also.iter().map(|s| (*s).to_owned()));
    Edited {
        text,
        extra: Vec::new(),
        ids: vec![id],
        region,
        kind,
    }
}

/// A read: the open scene, checked against the file.
pub(crate) fn read<R>(
    host: &mut ProjectHost,
    args: &Value,
    make: impl FnOnce(&SceneDoc) -> Result<R>,
) -> Result<R> {
    let path = scene_path(host, args)?;
    let doc = host
        .session
        .as_mut()
        .ok_or_else(|| err!(NOT_OPEN))?
        .scene_checked(&path)?;
    let revision = doc.revision();
    let out = make(doc)?;
    host.co.saw(&path, revision);
    Ok(out)
}

fn register_open(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let open = CommandSpec::new(
        "scene.open",
        "Open a scene of the project (the entry scene by default) and keep its text for editing",
        Tier::Read,
        Schema::Object(vec![Field::optional("path", Schema::Str)]),
        with(
            summary_schema(),
            vec![
                Field::required("path", Schema::Str),
                Field::required("entities", Schema::Int),
                Field::required("dirty", Schema::Bool),
            ],
        ),
        example(&[("path", text("scenes/main.atl"))]),
    )
    .remote();
    registry.register(shown(open), |host, args| {
        let path = match opt_str(args, "path") {
            Some(path) => path.to_owned(),
            None => scene_path(host, args)?,
        };
        let session = session(host)?;
        session.open_scene(&path)?;
        let doc = session.scene_checked(&path)?;
        let mut fields = summary(doc);
        fields.push(("path".into(), text(doc.path())));
        fields.push(("entities".into(), int(doc.entities().len())));
        fields.push(("dirty".into(), Value::Bool(doc.is_dirty())));
        let revision = doc.revision();
        host.co.saw(&path, revision);
        Ok(Done::new(Value::Struct(fields)))
    })?;

    Ok(())
}

fn register_find(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let find = CommandSpec::new(
        "scene.find",
        "List the entities of an open scene, by name words, parent, under (every descendant of an entity, in tree order) or changed since a revision",
        Tier::Read,
        Schema::Object(vec![
            scene_arg(),
            Field::optional("name", Schema::Str),
            Field::optional("parent", Schema::Str),
            Field::optional("under", Schema::Str),
            Field::optional("since", Schema::Int),
            Field::optional("limit", Schema::Int),
        ]),
        with(
            summary_schema(),
            vec![
                Field::required("count", Schema::Int),
                Field::required("truncated", Schema::Bool),
                Field::required("entities", Schema::List(Box::new(row_schema()))),
                Field::required("removed", Schema::List(Box::new(Schema::Str))),
            ],
        ),
        example(&[("name", text("lamp"))]),
    )
    .remote();
    registry.register(shown(find), |host, args| {
        let since = opt_count(args, "since")?;
        let limit = usize::try_from(opt_count(args, "limit")?.unwrap_or(FIND_LIMIT as u64))
            .unwrap_or(usize::MAX);
        if limit == 0 || limit > FIND_LIMIT_MAX {
            return Err(err!(
                BAD_SCENE_EDIT,
                reason = format!("`limit` is 1 to {FIND_LIMIT_MAX}")
            ));
        }
        let words: Vec<String> = opt_str(args, "name")
            .map(|n| n.split_whitespace().map(str::to_lowercase).collect())
            .unwrap_or_default();
        let parent = opt_str(args, "parent");
        let below = opt_str(args, "under");
        read(host, args, |doc| {
            // `under`: the descendants of an entity, depth first in tree order.
            let rows: Vec<&EntityRow> = match below {
                Some(root) => scene_group::under(doc, root)?,
                None => doc.entities().iter().collect(),
            };
            let hits: Vec<&EntityRow> = rows
                .into_iter()
                .filter(|e| parent.is_none_or(|p| e.parent.as_deref() == Some(p)))
                .filter(|e| since.is_none_or(|s| doc.changed_in(&e.id) > s))
                .filter(|e| {
                    let name = e.name.as_deref().unwrap_or_default().to_lowercase();
                    words.iter().all(|w| name.contains(w.as_str()))
                })
                .collect();
            let removed = since
                .map(|s| doc.removed_since(s).into_iter().map(text).collect())
                .unwrap_or_default();
            let mut fields = summary(doc);
            fields.push(("count".into(), int(hits.len())));
            fields.push(("truncated".into(), Value::Bool(hits.len() > limit)));
            fields.push((
                "entities".into(),
                Value::List(hits.iter().take(limit).map(|r| row_value(r, doc)).collect()),
            ));
            fields.push(("removed".into(), Value::List(removed)));
            Ok(Done::new(Value::Struct(fields)))
        })
    })?;

    Ok(())
}

fn register_get(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let get = CommandSpec::new(
        "scene.get",
        "Read one entity by id or exact name; with since, only if it changed after that revision",
        Tier::Read,
        Schema::Object(vec![
            scene_arg(),
            Field::required("id", Schema::Str),
            Field::optional("since", Schema::Int),
        ]),
        with(
            summary_schema(),
            vec![
                Field::required("id", Schema::Str),
                Field::required("changed", Schema::Bool),
                Field::optional("name", Schema::Str),
                Field::optional("parent", Schema::Str),
                Field::required("children", Schema::List(Box::new(Schema::Str))),
                Field::required("entity_revision", Schema::Int),
                Field::optional("fields", Schema::Any),
            ],
        ),
        example(&[("id", text("ent_floor1"))]),
    )
    .remote();
    registry.register(shown(get), |host, args| {
        let since = opt_count(args, "since")?;
        let wanted = req_str(args, "id");
        read(host, args, |doc| {
            let row = doc
                .resolve(wanted)
                .ok_or_else(|| err!(NO_SUCH_ENTITY, id = wanted))?;
            let revision = doc.changed_in(&row.id);
            let changed = since.is_none_or(|s| revision > s);
            let mut fields = summary(doc);
            fields.push(("id".into(), text(&row.id)));
            fields.push(("changed".into(), Value::Bool(changed)));
            if let (true, Some(name)) = (changed, &row.name) {
                fields.push(("name".into(), text(name)));
            }
            if let (true, Some(parent)) = (changed, &row.parent) {
                fields.push(("parent".into(), text(parent)));
            }
            let children = doc
                .entities()
                .iter()
                .filter(|e| e.parent.as_deref() == Some(row.id.as_str()))
                .map(|e| text(&e.id))
                .collect();
            fields.push(("children".into(), Value::List(children)));
            fields.push((
                "entity_revision".into(),
                Value::Int(i64::try_from(revision).unwrap_or(i64::MAX)),
            ));
            if changed {
                fields.push(("fields".into(), Value::Struct(row.fields.clone())));
            }
            Ok(Done::new(Value::Struct(fields)))
        })
    })?;
    Ok(())
}

fn register_reads(registry: &mut Registry<ProjectHost>) -> Result<()> {
    register_open(registry)?;
    register_find(registry)?;
    register_get(registry)
}

fn register_close(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let close = CommandSpec::new(
        "scene.close",
        "Close an open scene; unsaved changes need discard (and the scene can then be opened again to take the file as it is)",
        Tier::Edit,
        Schema::Object(vec![scene_arg(), Field::optional("discard", Schema::Bool)]),
        Schema::Object(vec![Field::required("scene", Schema::Str)]),
        example(&[("discard", Value::Bool(false))]),
    )
    .remote();
    registry.register(shown(close), |host, args| {
        let path = scene_path(host, args)?;
        let discard = matches!(args.field("discard"), Some(Value::Bool(true)));
        session(host)?.close_scene(&path, discard)?;
        host.co.forget(&path);
        Ok(Done::new(example(&[("scene", text(&path))])))
    })?;
    let rebase = CommandSpec::new(
        "scene.rebase",
        "Keep this session's text of a scene whose file changed outside: the file as it is now becomes the base, and the next save writes the session's text over it",
        Tier::Edit,
        Schema::Object(vec![scene_arg()]),
        Schema::Object(vec![Field::required("scene", Schema::Str)]),
        example(&[]),
    )
    .remote();
    registry.register(shown(rebase), |host, args| {
        let path = scene_path(host, args)?;
        session(host)?.rebase_scene(&path)?;
        Ok(Done::new(example(&[("scene", text(&path))])))
    })
}

/// The declaration of a scene write: the `scene` argument, the command's own, and `expect_rev`.
pub(crate) fn edit_spec(
    id: &str,
    summary: &str,
    mut args: Vec<Field>,
    extra: Vec<Field>,
    sample: Value,
) -> CommandSpec {
    args.push(Field::optional(EXPECT_REV, Schema::Int));
    step_spec(id, summary, args, extra, sample)
}

/// Like [`edit_spec`] without `expect_rev` (redo, which is refused when its place changed).
pub(crate) fn step_spec(
    id: &str,
    summary: &str,
    args: Vec<Field>,
    extra: Vec<Field>,
    sample: Value,
) -> CommandSpec {
    let mut fields = vec![scene_arg()];
    fields.extend(args);
    shown(
        CommandSpec::new(
            id,
            summary,
            Tier::Edit,
            Schema::Object(fields),
            with(summary_schema(), extra),
            sample,
        )
        .remote()
        .undoable(),
    )
}

fn register_create_delete(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let create = edit_spec(
        "scene.entity.create",
        "Add an entity with a name, optional id, parent and fields; without a parent, place puts it in the section of its kind: existing (default), create (makes it, named by names) or none",
        vec![
            Field::required("name", Schema::Str),
            Field::optional("id", Schema::Str),
            Field::optional("parent", Schema::Str),
            Field::optional("fields", Schema::Any),
            Field::optional("place", Schema::Str),
            Field::optional("names", Schema::Any),
        ],
        vec![
            Field::required("id", Schema::Str),
            Field::optional("section", Schema::Str),
        ],
        example(&[("name", text("Door"))]),
    );
    registry.register(create, |host, args| {
        let fields = match args.field("fields") {
            Some(Value::Struct(fields)) => fields.clone(),
            Some(Value::Null) | None => Vec::new(),
            Some(_) => {
                return Err(err!(BAD_SCENE_EDIT, reason = "`fields` must be an object"));
            }
        };
        let new = NewEntity {
            id: opt_str(args, "id"),
            parent: opt_str(args, "parent"),
            name: req_str(args, "name"),
            fields,
        };
        let placement = Placement::of(args)?;
        let names = Names::of(args)?;
        edit(host, args, "scene.entity.create", |doc, types| {
            let placed = scene_organise::create(doc, types, &new, placement, &names)?;
            let id = placed.id;
            let touched: Vec<(&str, &str)> = new
                .fields
                .iter()
                .map(|(name, _)| (id.as_str(), name.as_str()))
                .collect();
            scene_group::check_rows(doc, &placed.text, &touched)?;
            let mut extra = vec![("id".to_owned(), text(&id))];
            let mut ids = vec![id];
            // The parent is protected when it was there before (a made section is new).
            let mut region: Vec<String> = placed.parent.into_iter().collect();
            if let Some(section) = placed.section {
                extra.push(("section".to_owned(), text(&section)));
                ids.push(section);
                region.clear();
            }
            Ok(Edited {
                text: placed.text,
                extra,
                ids,
                region,
                kind: ChangeKind::Created,
            })
        })
    })?;

    let delete = edit_spec(
        "scene.entity.delete",
        "Remove an entity, everything under it and the relations that touch them",
        vec![Field::required("id", Schema::Str)],
        vec![Field::required(
            "removed",
            Schema::List(Box::new(Schema::Str)),
        )],
        example(&[("id", text("ent_floor1"))]),
    );
    registry.register(delete.shortcut("Delete"), |host, args| {
        edit(host, args, "scene.entity.delete", |doc, _| {
            let (out, removed) = scene_edit::delete(doc, req_str(args, "id"))?;
            let list = removed.iter().map(|id| text(id)).collect();
            Ok(Edited {
                text: out,
                extra: vec![("removed".to_owned(), Value::List(list))],
                ids: removed.clone(),
                region: removed,
                kind: ChangeKind::Deleted,
            })
        })
    })?;

    Ok(())
}

fn register_other_edits(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let rename = edit_spec(
        "scene.entity.rename",
        "Change the name of an entity",
        vec![
            Field::required("id", Schema::Str),
            Field::required("name", Schema::Str),
        ],
        Vec::new(),
        example(&[("id", text("ent_floor1")), ("name", text("Ground"))]),
    );
    registry.register(rename.shortcut("F2"), |host, args| {
        edit(host, args, "scene.entity.rename", |doc, _| {
            let out = scene_edit::rename(doc, req_str(args, "id"), req_str(args, "name"))?;
            Ok(one(out, doc, args, ChangeKind::Renamed, &[]))
        })
    })?;

    let reparent = edit_spec(
        "scene.entity.reparent",
        "Move an entity under another, or to the root without parent; keep is world (default: it stays in place) or local (keeps its local transform); index places it among the siblings; a cycle is refused",
        vec![
            Field::required("id", Schema::Str),
            Field::optional("parent", Schema::Str),
            Field::optional("keep", Schema::Str),
            Field::optional("index", Schema::Int),
        ],
        Vec::new(),
        example(&[("id", text("ent_light")), ("parent", text("ent_floor1"))]),
    );
    registry.register(reparent, |host, args| {
        let world = match opt_str(args, "keep") {
            None | Some("world") => true,
            Some("local") => false,
            Some(other) => {
                return Err(err!(
                    BAD_SCENE_EDIT,
                    reason = format!("`keep` is world or local, not `{other}`")
                ))
            }
        };
        let index = opt_count(args, "index")?
            .map(|n| usize::try_from(n).map_err(|_| scene_edit::refuse("`index` is too large")))
            .transpose()?;
        edit(host, args, "scene.entity.reparent", |doc, _| {
            let (id, parent) = (req_str(args, "id"), opt_str(args, "parent"));
            let mut out = if world {
                scene_group::reparent_keep_world(doc, id, parent)?
            } else {
                scene_edit::reparent(doc, id, parent)?
            };
            if let Some(index) = index {
                out = scene_organise::place_among(doc, &out, id, parent, index)?;
            }
            let parent = opt_str(args, "parent").into_iter().collect::<Vec<_>>();
            Ok(one(out, doc, args, ChangeKind::Reparented, &parent))
        })
    })?;

    let set = edit_spec(
        "scene.entity.set",
        "Set one field of an entity by property path such as hp, stats.armor or parts[1].power",
        vec![
            Field::required("id", Schema::Str),
            Field::required("path", Schema::Str),
            Field::required("value", Schema::Any),
        ],
        Vec::new(),
        example(&[
            ("id", text("ent_floor1")),
            ("path", text("hp")),
            ("value", Value::Int(10)),
        ]),
    );
    registry.register(set, |host, args| {
        let value = args.field("value").cloned().unwrap_or(Value::Null);
        edit(host, args, "scene.entity.set", |doc, types| {
            let (id, path) = (req_str(args, "id"), req_str(args, "path"));
            let out = scene_edit::set(doc, types, id, path, &value)?;
            scene_group::check_rows(doc, &out, &[(id, first_field(path))])?;
            Ok(one(out, doc, args, ChangeKind::ComponentChanged, &[]))
        })
    })?;
    register_set_many(registry)
}

/// The first field of a property path (`transform` of `transform.position`), the component a
/// write is about.
pub(crate) fn first_field(path: &str) -> &str {
    path.split(['.', '[']).next().unwrap_or_default()
}

/// The `sets` argument of `scene.entity.set_many`: `(id, path, value)` each.
fn sets_of(args: &Value) -> Result<Vec<(String, String, Value)>> {
    let bad = |reason: &str| err!(BAD_SCENE_EDIT, reason = reason);
    let Some(Value::List(items)) = args.field("sets") else {
        return Err(bad("`sets` must be a list of { id, path, value }"));
    };
    items
        .iter()
        .map(
            |item| match (item.field("id"), item.field("path"), item.field("value")) {
                (Some(Value::Str(id)), Some(Value::Str(path)), Some(value)) => {
                    Ok((id.clone(), path.clone(), value.clone()))
                }
                _ => Err(bad("each of `sets` is { id, path, value }")),
            },
        )
        .collect()
}

fn register_set_many(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let set_many = edit_spec(
        "scene.entity.set_many",
        "Set fields of several entities as one step: sets is a list of { id, path, value }, each checked like scene.entity.set",
        vec![Field::required("sets", Schema::List(Box::new(Schema::Any)))],
        Vec::new(),
        example(&[(
            "sets",
            Value::List(vec![
                example(&[("id", text("ent_floor1")), ("path", text("hp")), ("value", Value::Int(10))]),
                example(&[("id", text("ent_light")), ("path", text("hp")), ("value", Value::Int(10))]),
            ]),
        )]),
    );
    registry.register(set_many, |host, args| {
        let sets = sets_of(args)?;
        edit(host, args, "scene.entity.set_many", |doc, types| {
            let out = scene_edit::set_many(doc, types, &sets)?;
            let touched: Vec<(&str, &str)> = sets
                .iter()
                .map(|(id, path, _)| (id.as_str(), first_field(path)))
                .collect();
            scene_group::check_rows(doc, &out, &touched)?;
            let mut ids: Vec<String> = sets
                .iter()
                .map(|(id, _, _)| doc.resolve(id).map_or_else(|| id.clone(), |r| r.id.clone()))
                .collect();
            ids.sort();
            ids.dedup();
            Ok(Edited {
                text: out,
                extra: Vec::new(),
                ids: ids.clone(),
                region: ids,
                kind: ChangeKind::ComponentChanged,
            })
        })
    })
}

/// Registers the scene commands.
///
/// # Errors
/// A registry error (a duplicate id when registered twice).
pub fn register(registry: &mut Registry<ProjectHost>) -> Result<()> {
    register_reads(registry)?;
    register_close(registry)?;
    register_create_delete(registry)?;
    register_other_edits(registry)?;
    scene_organise::register(registry)
}
