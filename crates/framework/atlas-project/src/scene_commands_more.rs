//! The second batch of scene commands: `scene.group.create`, `.ungroup` and `.pivot` (folders
//! and groups, [`crate::scene_group`]), `scene.entity.duplicate` and `.move`,
//! `scene.entity.references` (who names an entity), the component commands, `scene.changes` (the change
//! stream read by revision) and `scene.redo`.

use atlas_command::{CommandSpec, Done, Field, Registry, Schema, Tier};
use atlas_core::{err, Result};
use atlas_reflect::Value;

use crate::changes::{Change, ChangeKind};
use crate::coedit::RedoEntry;
use crate::commands::{shown, ProjectHost};
use crate::errors::{BAD_SCENE_EDIT, NOTHING_TO_REDO, NOT_OPEN, NO_SUCH_ENTITY};
use crate::scene_clip::links_to;
use crate::scene_commands::{
    edit, edit_spec, example, int, one, opt_count, opt_str, read, req_str, scene_arg, step_spec,
    summary, summary_schema, text, with, Edited,
};
use crate::scene_edit::refuse;
use crate::scene_edit_more::{
    component_add, component_get, component_remove, component_set, duplicate, move_entity, Place,
};
use crate::scene_group::{self, check_rows, Kind, NewGroup};
use crate::scene_place::transform_of;
use atlas_math::Real;

const CHANGES_LIMIT: usize = 200; // fixed: default page of scene.changes
const CHANGES_LIMIT_MAX: usize = 1000; // fixed: largest page of scene.changes

pub(crate) fn strings(items: &[String]) -> Value {
    Value::List(items.iter().map(|s| text(s)).collect())
}

fn register_duplicate_move(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let duplicate_spec = edit_spec(
        "scene.entity.duplicate",
        "Copy an entity (id) or several as one copy (ids) with all under them, each right after its original and named Name (2); links and relations inside the copy join the copies",
        vec![
            Field::optional("id", Schema::Str),
            Field::optional("ids", string_list()),
        ],
        vec![
            Field::required("id", Schema::Str),
            Field::required("copied", string_list()),
            Field::required("roots", string_list()),
        ],
        example(&[("id", text("ent_floor1"))]),
    );
    registry.register(duplicate_spec.shortcut("Ctrl+D"), |host, args| {
        let sources = match (opt_str(args, "id"), args.field("ids")) {
            (Some(id), None) => vec![id.to_owned()],
            (None, Some(_)) => ids_of(args)?,
            _ => return Err(refuse("give exactly one of `id` and `ids`")),
        };
        edit(host, args, "scene.entity.duplicate", |doc, _| {
            let done = duplicate(doc, &sources)?;
            let root = done.roots.first().map_or("", String::as_str);
            Ok(Edited {
                extra: vec![
                    ("id".to_owned(), text(root)),
                    ("copied".to_owned(), strings(&done.copied)),
                    ("roots".to_owned(), strings(&done.roots)),
                ],
                text: done.text,
                ids: done.copied,
                region: done.region,
                kind: ChangeKind::Created,
            })
        })
    })?;

    let move_spec = edit_spec(
        "scene.entity.move",
        "Change the place of an entity among its siblings: give exactly one of index (its new position), before or after (a sibling)",
        vec![
            Field::required("id", Schema::Str),
            Field::optional("index", Schema::Int),
            Field::optional("before", Schema::Str),
            Field::optional("after", Schema::Str),
        ],
        Vec::new(),
        example(&[("id", text("ent_light")), ("index", Value::Int(0))]),
    );
    registry.register(move_spec, |host, args| {
        let index = opt_count(args, "index")?;
        let (before, after) = (opt_str(args, "before"), opt_str(args, "after"));
        let place = match (index, before, after) {
            (Some(n), None, None) => Place::Index(usize::try_from(n).unwrap_or(usize::MAX)),
            (None, Some(other), None) => Place::Before(other),
            (None, None, Some(other)) => Place::After(other),
            _ => {
                return Err(err!(
                    BAD_SCENE_EDIT,
                    reason = "give exactly one of `index`, `before` and `after`"
                ))
            }
        };
        edit(host, args, "scene.entity.move", |doc, _| {
            let out = move_entity(doc, req_str(args, "id"), &place)?;
            Ok(one(out, doc, args, ChangeKind::Moved, &[]))
        })
    })
}

fn register_references(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let row = Schema::Object(vec![
        Field::required("id", Schema::Str),
        Field::required("path", Schema::Str),
    ]);
    let spec = CommandSpec::new(
        "scene.entity.references",
        "Who names an entity: the entities of the scene and the path of each field that links to it, in scripts and in the engine's components; ask it before a delete",
        Tier::Read,
        Schema::Object(vec![scene_arg(), Field::required("id", Schema::Str)]),
        with(
            summary_schema(),
            vec![
                Field::required("id", Schema::Str),
                Field::required("count", Schema::Int),
                Field::required("references", Schema::List(Box::new(row))),
            ],
        ),
        example(&[("id", text("ent_floor1"))]),
    )
    .remote();
    registry.register(shown(spec), |host, args| {
        let wanted = req_str(args, "id");
        read(host, args, |doc| {
            let id = &doc
                .resolve(wanted)
                .ok_or_else(|| err!(NO_SUCH_ENTITY, id = wanted))?
                .id;
            let mut rows = Vec::new();
            for row in doc.entities() {
                for path in links_to(row, id) {
                    rows.push(example(&[("id", text(&row.id)), ("path", text(&path))]));
                }
            }
            let mut fields = summary(doc);
            fields.push(("id".into(), text(id)));
            fields.push(("count".into(), int(rows.len())));
            fields.push(("references".into(), Value::List(rows)));
            Ok(Done::new(Value::Struct(fields)))
        })
    })
}

fn component_args(more: Vec<Field>) -> Vec<Field> {
    let mut fields = vec![
        Field::required("id", Schema::Str),
        Field::required("component", Schema::Str),
    ];
    fields.extend(more);
    fields
}

fn register_components(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let add = edit_spec(
        "scene.component.add",
        "Add a component of a registered type to an entity; value is checked against the type's fields",
        component_args(vec![Field::optional("value", Schema::Any)]),
        Vec::new(),
        example(&[("id", text("ent_light")), ("component", text("Health"))]),
    );
    registry.register(add, |host, args| {
        let value = args.field("value").cloned();
        edit(host, args, "scene.component.add", |doc, types| {
            let (id, component) = (req_str(args, "id"), req_str(args, "component"));
            let out = component_add(doc, types, id, component, value.as_ref())?;
            check_rows(doc, &out, &[(id, component)])?;
            Ok(one(out, doc, args, ChangeKind::ComponentChanged, &[]))
        })
    })?;

    let remove = edit_spec(
        "scene.component.remove",
        "Remove a component from an entity, or with field only that stored value, so the field has its default",
        component_args(vec![Field::optional("field", Schema::Str)]),
        Vec::new(),
        example(&[("id", text("ent_light")), ("component", text("Health"))]),
    );
    registry.register(remove, |host, args| {
        edit(host, args, "scene.component.remove", |doc, types| {
            let (id, component) = (req_str(args, "id"), req_str(args, "component"));
            let out = component_remove(doc, types, id, component, opt_str(args, "field"))?;
            check_rows(doc, &out, &[(id, component)])?;
            Ok(one(out, doc, args, ChangeKind::ComponentChanged, &[]))
        })
    })?;

    let set = edit_spec(
        "scene.component.set",
        "Set one field of a component of an entity (the field may be a path such as pos.x); the value is checked against the type",
        component_args(vec![
            Field::required("field", Schema::Str),
            Field::required("value", Schema::Any),
        ]),
        Vec::new(),
        example(&[
            ("id", text("ent_light")),
            ("component", text("Health")),
            ("field", text("hp")),
            ("value", Value::Int(5)),
        ]),
    );
    registry.register(set, |host, args| {
        let value = args.field("value").cloned().unwrap_or(Value::Null);
        edit(host, args, "scene.component.set", |doc, types| {
            let (id, component) = (req_str(args, "id"), req_str(args, "component"));
            let out = component_set(doc, types, id, component, req_str(args, "field"), &value)?;
            check_rows(doc, &out, &[(id, component)])?;
            Ok(one(out, doc, args, ChangeKind::ComponentChanged, &[]))
        })
    })?;

    let get = CommandSpec::new(
        "scene.component.get",
        "Read one component of an entity",
        Tier::Read,
        Schema::Object({
            let mut fields = vec![scene_arg()];
            fields.extend(component_args(Vec::new()));
            fields
        }),
        with(
            summary_schema(),
            vec![Field::required("value", Schema::Any)],
        ),
        example(&[("id", text("ent_light")), ("component", text("Health"))]),
    )
    .remote();
    registry.register(shown(get), |host, args| {
        let types = host.components.clone();
        read(host, args, |doc| {
            let value =
                component_get(doc, &types, req_str(args, "id"), req_str(args, "component"))?;
            let mut fields = summary(doc);
            fields.push(("value".into(), value));
            Ok(Done::new(Value::Struct(fields)))
        })
    })
}

fn change_value(change: &Change) -> Value {
    let mut fields = vec![
        (
            "rev".to_owned(),
            Value::Int(i64::try_from(change.revision).unwrap_or(i64::MAX)),
        ),
        ("actor".to_owned(), text(&change.actor)),
        ("command".to_owned(), text(&change.command)),
        ("kind".to_owned(), text(change.kind.name())),
        ("ids".to_owned(), strings(&change.ids)),
    ];
    if !change.added.is_empty() {
        fields.push(("added".to_owned(), strings(&change.added)));
    }
    if !change.removed.is_empty() {
        fields.push(("removed".to_owned(), strings(&change.removed)));
    }
    Value::Struct(fields)
}

fn string_list() -> Schema {
    Schema::List(Box::new(Schema::Str))
}

fn register_changes(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let record = Schema::Object(vec![
        Field::required("rev", Schema::Int),
        Field::required("actor", Schema::Str),
        Field::required("command", Schema::Str),
        Field::required("kind", Schema::Str),
        Field::required("ids", string_list()),
        Field::optional("added", string_list()),
        Field::optional("removed", string_list()),
    ]);
    let changes = CommandSpec::new(
        "scene.changes",
        "The change records of a scene after a revision (who, which command, what kind, which entities); a revision older than the log is refused with the oldest available",
        Tier::Read,
        Schema::Object(vec![
            scene_arg(),
            Field::required("since", Schema::Int),
            Field::optional("limit", Schema::Int),
        ]),
        with(
            summary_schema(),
            vec![
                Field::required("count", Schema::Int),
                Field::required("truncated", Schema::Bool),
                Field::required("changes", Schema::List(Box::new(record))),
            ],
        ),
        example(&[("since", Value::Int(0))]),
    )
    .remote();
    registry.register(shown(changes), |host, args| {
        let since = opt_count(args, "since")?.unwrap_or(0);
        let limit = usize::try_from(opt_count(args, "limit")?.unwrap_or(CHANGES_LIMIT as u64))
            .unwrap_or(usize::MAX);
        if limit == 0 || limit > CHANGES_LIMIT_MAX {
            return Err(refuse(format!("`limit` is 1 to {CHANGES_LIMIT_MAX}")));
        }
        read(host, args, |doc| {
            let all = doc.changes_since(since)?;
            let mut fields = summary(doc);
            fields.push(("count".into(), int(all.len())));
            fields.push(("truncated".into(), Value::Bool(all.len() > limit)));
            fields.push((
                "changes".into(),
                Value::List(all.iter().take(limit).map(|c| change_value(c)).collect()),
            ));
            Ok(Done::new(Value::Struct(fields)))
        })
    })
}

fn register_redo(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let redo = step_spec(
        "scene.redo",
        "Apply again the latest step you undid; a new edit of yours clears what can be redone",
        Vec::new(),
        Vec::new(),
        Value::Struct(Vec::new()),
    );
    registry.register(redo.shortcut("Ctrl+Shift+Z"), |host, _| {
        let actor = host.co.caller()?;
        // The steps undone by one call are redone together, the latest undone first.
        let stack = host.co.redo.get(&actor).map_or(&[][..], Vec::as_slice);
        let top = stack.last().map(|e| e.call);
        let group: Vec<RedoEntry> = stack
            .iter()
            .rev()
            .take_while(|e| Some(e.call) == top)
            .cloned()
            .collect();
        if group.is_empty() {
            return Err(err!(NOTHING_TO_REDO));
        }
        // Every refusal is found on a trial copy first, so a refused redo keeps its steps.
        host.co.trial.clear();
        for entry in &group {
            host.probe_splice(&entry.scene, &entry.splice, &entry.touched)?;
        }
        if let Some(stack) = host.co.redo.get_mut(&actor) {
            stack.truncate(stack.len() - group.len());
        }
        let mut applied = Vec::new();
        for entry in group {
            let way_back =
                host.apply_splice(&entry.scene, &entry.splice, &entry, ChangeKind::Redone)?;
            applied.push((entry.scene.clone(), way_back, entry));
        }
        let last = applied
            .last()
            .map(|(scene, _, _)| scene.clone())
            .unwrap_or_default();
        let session = host.session.as_ref().ok_or_else(|| err!(NOT_OPEN))?;
        let doc = session.scene(&last).ok_or_else(|| err!(NOT_OPEN))?;
        let value = Value::Struct(summary(doc));
        let probed = applied.clone();
        Ok(Done::with_checked_inverse(
            value,
            move |host: &mut ProjectHost| {
                probed.iter().rev().try_for_each(|(scene, way_back, step)| {
                    host.probe_splice(scene, way_back, &step.touched)
                })
            },
            move |host: &mut ProjectHost| {
                applied
                    .into_iter()
                    .rev()
                    .try_for_each(|(scene, way_back, step)| host.undo_edit(&scene, &way_back, step))
            },
        ))
    })
}

fn ids_of(args: &Value) -> Result<Vec<String>> {
    let bad = || refuse("`ids` is a list of entity ids");
    let Some(Value::List(items)) = args.field("ids") else {
        return Err(bad());
    };
    items
        .iter()
        .map(|item| match item {
            Value::Str(id) => Ok(id.clone()),
            _ => Err(bad()),
        })
        .collect()
}

/// `[x, y, z]` read as the position of a transform.
fn pivot_of(args: &Value) -> Result<Option<[Real; 3]>> {
    let Some(given) = args.field("pivot") else {
        return Ok(None);
    };
    let place = Value::Struct(vec![("position".to_owned(), given.clone())]);
    Ok(Some(transform_of("pivot", &place)?.translation.to_array()))
}

fn transform_schema() -> Schema {
    let numbers = || Schema::List(Box::new(Schema::Float));
    Schema::Object(vec![
        Field::optional("position", numbers()),
        Field::optional("rotation", numbers()),
        Field::optional("scale", numbers()),
    ])
}

fn register_group_create(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let create = edit_spec(
        "scene.group.create",
        "Group entities of one parent into a Group (kind group) or a Folder (kind folder); parts keep their world place; pivot (world) defaults to their bottom centre; empty ids: under parent",
        vec![
            Field::required("ids", Schema::List(Box::new(Schema::Str))),
            Field::optional("kind", Schema::Str),
            Field::optional("name", Schema::Str),
            Field::optional("id", Schema::Str),
            Field::optional("parent", Schema::Str),
            Field::optional("pivot", Schema::List(Box::new(Schema::Float))),
        ],
        vec![
            Field::required("id", Schema::Str),
            Field::required("name", Schema::Str),
        ],
        example(&[(
            "ids",
            Value::List(vec![text("ent_floor1"), text("ent_light")]),
        )]),
    );
    registry.register(create, |host, args| {
        let new = NewGroup {
            ids: ids_of(args)?,
            kind: Kind::parse(opt_str(args, "kind"))?,
            name: opt_str(args, "name"),
            id: opt_str(args, "id"),
            parent: opt_str(args, "parent"),
            pivot: pivot_of(args)?,
        };
        edit(host, args, "scene.group.create", |doc, _| {
            let made = scene_group::create(doc, &new)?;
            let mut ids = vec![made.id.clone()];
            ids.extend(new.ids.iter().cloned());
            let mut region = ids.clone();
            region.extend(made.parent);
            Ok(Edited {
                text: made.text,
                extra: vec![
                    ("id".to_owned(), text(&made.id)),
                    ("name".to_owned(), text(&made.name)),
                ],
                ids,
                region,
                kind: ChangeKind::Created,
            })
        })
    })
}

fn register_group_edits(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let ungroup = edit_spec(
        "scene.group.ungroup",
        "Remove a Group or a Folder: its children go to its parent at its place and keep their world place",
        vec![Field::required("id", Schema::Str)],
        vec![Field::required(
            "children",
            Schema::List(Box::new(Schema::Str)),
        )],
        example(&[("id", text("ent_crate"))]),
    );
    registry.register(ungroup, |host, args| {
        edit(host, args, "scene.group.ungroup", |doc, _| {
            let id = req_str(args, "id");
            let (out, children) = scene_group::ungroup(doc, id)?;
            let mut ids = vec![id.to_owned()];
            ids.extend(children.iter().cloned());
            let mut region = ids.clone();
            region.extend(doc.entity(id).and_then(|e| e.parent.clone()));
            Ok(Edited {
                text: out,
                extra: vec![("children".to_owned(), strings(&children))],
                ids,
                region,
                kind: ChangeKind::Reparented,
            })
        })
    })?;

    let pivot = edit_spec(
        "scene.group.pivot",
        "Give a Group a new transform (a part left out is the identity) in its parent's space, or in the world with space world; its children keep their world place",
        vec![
            Field::required("id", Schema::Str),
            Field::required("transform", transform_schema()),
            Field::optional("space", Schema::Str),
        ],
        Vec::new(),
        example(&[
            ("id", text("ent_crate")),
            (
                "transform",
                example(&[(
                    "position",
                    Value::List(vec![Value::Float(0.0), Value::Float(0.0), Value::Float(0.0)]),
                )]),
            ),
        ]),
    );
    registry.register(pivot, |host, args| {
        let world = match opt_str(args, "space") {
            None | Some("local") => false,
            Some("world") => true,
            Some(other) => return Err(refuse(format!("`space` is local or world, not `{other}`"))),
        };
        let place = args.field("transform").cloned().unwrap_or(Value::Null);
        edit(host, args, "scene.group.pivot", |doc, _| {
            let id = req_str(args, "id");
            let out = scene_group::pivot(doc, id, &place, world)?;
            let mut ids = vec![id.to_owned()];
            ids.extend(scene_group::under(doc, id)?.iter().map(|r| r.id.clone()));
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

/// Registers the second batch of scene commands.
///
/// # Errors
/// A registry error (a duplicate id when registered twice).
pub(crate) fn register(registry: &mut Registry<ProjectHost>) -> Result<()> {
    register_group_create(registry)?;
    register_group_edits(registry)?;
    register_duplicate_move(registry)?;
    register_references(registry)?;
    crate::scene_clip::register(registry)?;
    register_components(registry)?;
    register_changes(registry)?;
    register_redo(registry)
}
