//! Entities as text: `scene.entity.copy` gives the entities, what is under them and the relations
//! among them as an `.atl` document (`//! atlas entities 1`), and `scene.entity.paste` puts such a
//! text into a scene with fresh ids. The text is the clipboard's, so it is untrusted: it is read
//! within the project's document limits and every entity is checked as `scene.entity.create`
//! checks one before anything changes.

use std::collections::{BTreeMap, BTreeSet};

use atlas_command::{CommandSpec, Done, Field, Registry, Schema, Tier};
use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, to_text, Document, Editor, ElementEdit};
use atlas_reflect::Value;
use atlas_scene::{field_meaning, FieldMeaning};

use crate::changes::ChangeKind;
use crate::commands::{shown, ProjectHost};
use crate::components::ComponentTypes;
use crate::errors::BAD_ENTITY_TEXT;
use crate::scene::{EntityRow, Index, SceneDoc};
use crate::scene_commands::{
    edit, edit_spec, example, int, opt_str, read, req_str, scene_arg, summary, summary_schema,
    text, with, Edited,
};
use crate::scene_commands_more::strings;
use crate::scene_edit::{
    check_name, check_value, field, parent_relation, position_of, refuse, ENTITIES, RELATIONS,
};
use crate::scene_edit_more::{free_name, fresh_ids, names_under, row_value};

/// The document type of copied entities.
const CLIP_TYPE: &str = "entities"; // fixed: the header word of the clipboard text
/// The version of copied entities.
const CLIP_VERSION: u32 = 1; // fixed: the first and only version of the clipboard text
/// The name the reader's messages give the pasted text.
const CLIP_FILE: &str = "clipboard"; // fixed: what a person pastes from

pub(crate) fn relation_value(kind: &str, from: &str, to: &str) -> Value {
    Value::Struct(vec![
        ("kind".to_owned(), text(kind)),
        ("from".to_owned(), text(from)),
        ("to".to_owned(), text(to)),
    ])
}

/// The text of the entities `ids`, everything under them and the relations among them, in file
/// order, and how many entities it holds.
fn copy(doc: &SceneDoc, ids: &[&str]) -> Result<(String, usize)> {
    let mut set: BTreeSet<&str> = BTreeSet::new();
    for id in ids {
        position_of(doc, id)?;
        set.extend(doc.subtree(id));
    }
    if set.is_empty() {
        return Err(refuse("`ids` names no entity"));
    }
    let entities = doc
        .entities()
        .iter()
        .filter(|e| set.contains(e.id.as_str()))
        .map(|e| row_value(e, &e.id, e.name.as_deref()))
        .collect();
    let relations: Vec<Value> = doc
        .index
        .relations
        .iter()
        .filter(|r| set.contains(r.from.as_str()) && set.contains(r.to.as_str()))
        .map(|r| relation_value(&r.kind, &r.from, &r.to))
        .collect();
    let mut top = vec![(ENTITIES.to_owned(), Value::List(entities))];
    if !relations.is_empty() {
        top.push((RELATIONS.to_owned(), Value::List(relations)));
    }
    let out = to_text(&Document::new(CLIP_TYPE, CLIP_VERSION, Value::Struct(top)))?;
    Ok((out, set.len()))
}

fn bad(reason: impl std::fmt::Display) -> AtlasError {
    err!(BAD_ENTITY_TEXT, reason = reason)
}

/// Reads `clip` as copied entities, each checked as a new entity is.
fn read_clip(doc: &SceneDoc, types: &ComponentTypes, clip: &str) -> Result<Index> {
    let coded = |e: AtlasError| {
        let d = e.to_diagnostic();
        bad(format!("{} {}", d.code, d.message))
    };
    let document = parse(CLIP_FILE, clip, &doc.limits).map_err(coded)?;
    let header = &document.header;
    if header.doc_type != CLIP_TYPE || header.version != CLIP_VERSION {
        return Err(bad(format!(
            "it is a `{} {}` document, not `{CLIP_TYPE} {CLIP_VERSION}`",
            header.doc_type, header.version
        )));
    }
    if let Value::Struct(top) = &document.value {
        let known = |name: &str| name == ENTITIES || name == RELATIONS;
        if let Some((name, _)) = top.iter().find(|(n, _)| !known(n)) {
            return Err(bad(format!("copied entities have no field `{name}`")));
        }
    }
    let index = Index::of(CLIP_FILE, &document.value).map_err(coded)?;
    if index.entities.is_empty() {
        return Err(bad("it holds no entity"));
    }
    let ids: BTreeSet<&str> = index.entities.iter().map(|e| e.id.as_str()).collect();
    for r in &index.relations {
        let outside = [&r.from, &r.to]
            .into_iter()
            .find(|i| !ids.contains(i.as_str()));
        if let Some(id) = outside {
            return Err(bad(format!(
                "a relation names `{id}`, which it does not hold"
            )));
        }
    }
    for e in &index.entities {
        if let Some(name) = &e.name {
            check_name(name).map_err(coded)?;
        }
        for (name, value) in &e.fields {
            check_value(value).map_err(coded)?;
            types.check(&[name.as_str()], value).map_err(bad)?;
        }
    }
    Ok(index)
}

/// Puts the copy's id where `id` names a copied entity.
fn follow(id: &mut String, map: &BTreeMap<String, String>) {
    if let Some(copy) = map.get(id) {
        id.clone_from(copy);
    }
}

fn follow_refs(value: &mut Value, map: &BTreeMap<String, String>) {
    match value {
        Value::Struct(fields) => {
            if let [(name, Value::Str(id))] = fields.as_mut_slice() {
                if name == "ref" {
                    return follow(id, map);
                }
            }
            for (_, v) in fields {
                follow_refs(v, map);
            }
        }
        Value::List(items) => items.iter_mut().for_each(|i| follow_refs(i, map)),
        _ => {}
    }
}

/// Points the links of the entity struct `entity` at the copies `map` gives: every `{ ref: id }`
/// at any depth, and the engine's fields that hold an entity's id ([`field_meaning`]). It is the
/// rule of a prefab's copies (`flatten` of `atlas-scene`): a plain text that happens to equal an
/// id stays.
pub(crate) fn follow_links(entity: &mut Value, map: &BTreeMap<String, String>) {
    let Value::Struct(components) = entity else {
        return;
    };
    for (component, value) in components {
        follow_refs(value, map);
        let Value::Struct(fields) = value else {
            continue;
        };
        for (name, held) in fields {
            if let (Some(FieldMeaning::Entity), Value::Str(id)) =
                (field_meaning(component, name), held)
            {
                follow(id, map);
            }
        }
    }
}

fn refs_to(value: &Value, path: &str, id: &str, out: &mut Vec<String>) {
    match value {
        Value::Struct(fields) => {
            if let [(name, Value::Str(to))] = fields.as_slice() {
                if name == "ref" {
                    if to == id {
                        out.push(path.to_owned());
                    }
                    return;
                }
            }
            for (name, v) in fields {
                refs_to(v, &format!("{path}.{name}"), id, out);
            }
        }
        Value::List(items) => {
            for (at, item) in items.iter().enumerate() {
                refs_to(item, &format!("{path}[{at}]"), id, out);
            }
        }
        _ => {}
    }
}

/// The paths of the fields of `row` that name the entity `id`: the links [`follow_links`] follows.
pub(crate) fn links_to(row: &EntityRow, id: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (component, value) in &row.fields {
        if let Value::Struct(fields) = value {
            for (name, held) in fields {
                let entity = field_meaning(component, name) == Some(FieldMeaning::Entity);
                if entity && matches!(held, Value::Str(to) if to == id) {
                    out.push(format!("{component}.{name}"));
                }
            }
        }
        refs_to(value, component, id, &mut out);
    }
    out
}

/// What a paste made.
struct Pasted {
    text: String,
    /// Every new id, in the copied order.
    copied: Vec<String>,
    /// The new ids with no pasted entity above them.
    roots: Vec<String>,
}

/// Puts the copied entities of `clip` into the scene with fresh ids: right after `beside` and
/// under its parent, or as the last roots.
fn paste(
    doc: &SceneDoc,
    types: &ComponentTypes,
    clip: &str,
    beside: Option<&str>,
) -> Result<Pasted> {
    let (at, parent) = match beside {
        Some(id) => {
            let at = position_of(doc, id)?;
            (at + 1, doc.entities()[at].parent.as_deref())
        }
        None => (doc.entities().len(), None),
    };
    let index = read_clip(doc, types, clip)?;
    let rows: Vec<&EntityRow> = index.entities.iter().collect();
    let map = fresh_ids(doc, &rows)?;
    let new = |id: &str| map.get(id).map_or("", String::as_str);
    let mut used = names_under(doc, parent);
    let mut values = Vec::new();
    let mut roots = Vec::new();
    let mut relations: Vec<Value> = index
        .relations
        .iter()
        .map(|r| relation_value(&r.kind, new(&r.from), new(&r.to)))
        .collect();
    for row in &rows {
        let mut name = row.name.clone();
        if row.parent.is_none() {
            if let Some(n) = name.as_mut().filter(|n| used.contains(n.as_str())) {
                *n = free_name(n, &used)?;
            }
            used.extend(name.clone());
            roots.push(new(&row.id).to_owned());
            relations.extend(parent.map(|p| parent_relation(new(&row.id), p)));
        }
        let mut value = row_value(row, new(&row.id), name.as_deref());
        follow_links(&mut value, &map);
        values.push(value);
    }
    let copied = rows.iter().map(|r| new(&r.id).to_owned()).collect();
    // The lists the scene has are added to in one batch; a list it does not have is added whole.
    let lists = [
        (ENTITIES, doc.index.has_entities, at, values),
        (
            RELATIONS,
            doc.index.has_relations,
            doc.index.relations.len(),
            relations,
        ),
    ];
    let mut edits = Vec::new();
    let mut whole = Vec::new();
    for (name, has, at, values) in lists {
        if has {
            edits.extend(
                (at..)
                    .zip(values)
                    .map(|(index, value)| ElementEdit::Insert {
                        list: vec![field(name)],
                        index,
                        value,
                    }),
            );
        } else if !values.is_empty() {
            whole.push((name, Value::List(values)));
        }
    }
    let editor = Editor::new(doc.path());
    let mut out = editor.edit_elements(doc.text(), &edits)?;
    for (name, value) in whole {
        out = editor.insert_field(&out, &[], name, &value)?;
    }
    Ok(Pasted {
        text: out,
        copied,
        roots,
    })
}

/// Registers `scene.entity.copy` and `scene.entity.paste`.
///
/// # Errors
/// A registry error (a duplicate id when registered twice).
pub(crate) fn register(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let ids = || Schema::List(Box::new(Schema::Str));
    let copy_spec = CommandSpec::new(
        "scene.entity.copy",
        "The text of entities, everything under them and the relations among them, for scene.entity.paste in any scene",
        Tier::Read,
        Schema::Object(vec![scene_arg(), Field::required("ids", ids())]),
        with(
            summary_schema(),
            vec![
                Field::required("count", Schema::Int),
                Field::required("text", Schema::Str),
            ],
        ),
        example(&[("ids", Value::List(vec![text("ent_floor1")]))]),
    )
    .remote();
    registry.register(shown(copy_spec).shortcut("Ctrl+C"), |host, args| {
        let ids: Vec<&str> = match args.field("ids") {
            Some(Value::List(items)) => items
                .iter()
                .filter_map(|i| match i {
                    Value::Str(s) => Some(s.as_str()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        read(host, args, |doc| {
            let (out, count) = copy(doc, &ids)?;
            let mut fields = summary(doc);
            fields.push(("count".into(), int(count)));
            fields.push(("text".into(), text(&out)));
            Ok(Done::new(Value::Struct(fields)))
        })
    })?;

    let paste_spec = edit_spec(
        "scene.entity.paste",
        "Put the entities of a scene.entity.copy text into the scene with fresh ids, keeping the relations among them: right after the entity `beside` and under its parent, or as the last roots",
        vec![
            Field::required("text", Schema::Str),
            Field::optional("beside", Schema::Str),
        ],
        vec![
            Field::required("copied", ids()),
            Field::required("roots", ids()),
        ],
        example(&[(
            "text",
            text("//! atlas entities 1\n{ entities: [ { id: \"ent_floor1\", name: \"Floor\" } ] }\n"),
        )]),
    );
    registry.register(paste_spec.shortcut("Ctrl+V"), |host, args| {
        let beside = opt_str(args, "beside");
        edit(host, args, "scene.entity.paste", |doc, types| {
            let done = paste(doc, types, req_str(args, "text"), beside)?;
            let parent = beside.and_then(|id| doc.entity(id)?.parent.clone());
            Ok(Edited {
                text: done.text,
                extra: vec![
                    ("copied".to_owned(), strings(&done.copied)),
                    ("roots".to_owned(), strings(&done.roots)),
                ],
                ids: done.copied,
                region: beside
                    .map(str::to_owned)
                    .into_iter()
                    .chain(parent)
                    .collect(),
                kind: ChangeKind::Created,
            })
        })
    })
}
