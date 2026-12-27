//! Placement by kind, Organise by Kind and the sibling order
//! ([design](../../../../docs/design/studio/hierarchy-organisation.md) sections 3.1, 3.3, 3.4
//! and 7), as scene text edits.
//!
//! A **section** is a root Folder whose `place` lists the kinds it receives; the kind of an entity
//! is [`atlas_scene::entity_kind`] of its fields. `scene.entity.create { place }` puts a new entity
//! into the section of its kind (`existing`, the default: only when one exists; `create`: making
//! the missing default section in the same edit; `none`: at the root); an explicit `parent` wins.
//! `scene.organise` moves every root entity that is not a Folder into the section of its kind,
//! making the missing sections, in one edit. A made section places the kinds of its default
//! section that no root Folder places yet, so no kind gets a second section. A Folder's transform
//! is the identity, so a root moved into a root section keeps its local transform text and its
//! world place bit for bit. `scene.entity.reparent { index }` places the entity among its new
//! siblings (the sibling order is the file order). Each is one new text, so its command is one
//! undo step that restores the text exactly.

use atlas_command::{Field, Registry, Schema};
use atlas_core::{err, AtlasError, Result};
use atlas_format::Editor;
use atlas_reflect::Value;
use atlas_scene::{entity_kind, Kind as EntityKind, Kinds};

use crate::changes::ChangeKind;
use crate::commands::ProjectHost;
use crate::components::ComponentTypes;
use crate::errors::{INDEX_OUT_OF_RANGE, KIND_PLACED_TWICE, NO_SUCH_ENTITY};
use crate::scene::{EntityRow, SceneDoc};
use crate::scene_commands::{edit, edit_spec, example, Edited};
use crate::scene_commands_more::strings;
use crate::scene_edit::{
    add_relations, add_rows, check_name, create_after, field, fresh_id_except, parent_relation,
    refuse, text, Ahead, NewEntity, ENTITIES,
};
use crate::scene_group::FOLDER;

const PLACE: &str = "place"; // fixed: the field of a Folder that lists the kinds it receives
const ROOT: &str = "the scene root"; // fixed: names the root in an error

/// A default section: its key (in the `names` argument), its English name and its kinds.
pub(crate) struct Section {
    pub(crate) key: &'static str,
    pub(crate) name: &'static str,
    pub(crate) kinds: &'static [EntityKind],
}

/// The default sections, in the order they are made.
pub(crate) const SECTIONS: [Section; 5] = [
    Section {
        key: "world",
        name: "World",
        kinds: &[
            EntityKind::Character,
            EntityKind::Drawn,
            EntityKind::Physics,
            EntityKind::Effect,
            EntityKind::Script,
            EntityKind::Group,
            EntityKind::Empty,
        ],
    },
    Section {
        key: "lighting",
        name: "Lighting",
        kinds: &[EntityKind::Light, EntityKind::Environment],
    },
    Section {
        key: "cameras",
        name: "Cameras",
        kinds: &[EntityKind::Camera],
    },
    Section {
        key: "interface",
        name: "Interface",
        kinds: &[EntityKind::Interface],
    },
    Section {
        key: "audio",
        name: "Audio",
        kinds: &[EntityKind::Audio],
    },
]; // fixed: the default sections of the design, section 3.1

/// The default section of `kind` (none for a folder).
fn section_of(kind: EntityKind) -> Option<usize> {
    SECTIONS.iter().position(|s| s.kinds.contains(&kind))
}

/// The kind of an entity with these fields. Only the engine's components and the name rules are
/// known here: the kinds packages declare live in the scene registry of a run.
fn kind_of(row_fields: &[(String, Value)]) -> EntityKind {
    entity_kind(
        row_fields.iter().map(|(name, _)| name.as_str()),
        &Kinds::new(),
    )
}

fn is_folder(row: &EntityRow) -> bool {
    row.fields.iter().any(|(name, _)| name == FOLDER)
}

/// Whether the row is a root Folder whose `place` holds `kind`.
fn places(row: &EntityRow, kind: EntityKind) -> bool {
    let holds = |folder: &Value| match folder.field(PLACE) {
        Some(Value::List(items)) => items
            .iter()
            .any(|i| matches!(i, Value::Str(s) if s == kind.name())),
        _ => false,
    };
    row.parent.is_none()
        && row
            .fields
            .iter()
            .any(|(name, folder)| name == FOLDER && holds(folder))
}

/// The section of `kind`: the first root Folder in file order whose `place` holds it.
fn section_id(doc: &SceneDoc, kind: EntityKind) -> Option<&str> {
    doc.entities()
        .iter()
        .find(|row| places(row, kind))
        .map(|row| row.id.as_str())
}

/// The kinds that two root Folders of the scene place, as coded warnings (`ATL-PROJECT-0045`),
/// one per kind, in the role order. The first Folder in file order wins.
#[must_use]
pub fn section_problems(doc: &SceneDoc) -> Vec<AtlasError> {
    EntityKind::ALL
        .iter()
        .filter_map(|kind| {
            let mut placing = doc.entities().iter().filter(|row| places(row, *kind));
            let (first, second) = (placing.next()?, placing.next()?);
            Some(err!(
                KIND_PLACED_TWICE,
                kind = kind.name(),
                first = first.id,
                second = second.id
            ))
        })
        .collect()
}

/// The names of the sections a call makes: its `names` argument (`{ world: "...", ... }`, in the
/// person's language), else the English ones.
pub(crate) struct Names(Vec<(usize, String)>);

impl Names {
    /// Reads `names` from the arguments.
    pub(crate) fn of(args: &Value) -> Result<Self> {
        let fields = match args.field("names") {
            None | Some(Value::Null) => return Ok(Self(Vec::new())),
            Some(Value::Struct(fields)) => fields,
            Some(_) => return Err(refuse("`names` must be an object")),
        };
        let mut out = Vec::new();
        for (key, name) in fields {
            let Some(at) = SECTIONS.iter().position(|s| s.key == key) else {
                let keys: Vec<&str> = SECTIONS.iter().map(|s| s.key).collect();
                return Err(refuse(format!(
                    "`{key}` is not a section; the sections are {}",
                    keys.join(", ")
                )));
            };
            let Value::Str(name) = name else {
                return Err(refuse(format!("`names.{key}` must be a text")));
            };
            check_name(name)?;
            out.push((at, name.clone()));
        }
        Ok(Self(out))
    }

    fn get(&self, at: usize) -> &str {
        self.0
            .iter()
            .find(|(k, _)| *k == at)
            .map_or(SECTIONS[at].name, |(_, name)| name)
    }
}

/// A new default section `at` (its id and its row), that is none of the ids in `also`; it places
/// the kinds of the default section that no root Folder places yet.
fn new_section(doc: &SceneDoc, at: usize, names: &Names, also: &[&str]) -> Result<(String, Value)> {
    let name = names.get(at);
    let id = fresh_id_except(doc, name, also)?;
    let kinds = SECTIONS[at]
        .kinds
        .iter()
        .filter(|k| section_id(doc, **k).is_none())
        .map(|k| text(k.name()))
        .collect();
    let row = Value::Struct(vec![
        ("id".to_owned(), text(&id)),
        ("name".to_owned(), text(name)),
        (
            FOLDER.to_owned(),
            Value::Struct(vec![(PLACE.to_owned(), Value::List(kinds))]),
        ),
    ]);
    Ok((id, row))
}

/// Where `scene.entity.create` puts an entity without a `parent`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Placement {
    /// At the root.
    None,
    /// In the section of its kind, if one exists (the default).
    Existing,
    /// In the section of its kind, made first when missing.
    Create,
}

impl Placement {
    /// Reads `place` from the arguments.
    pub(crate) fn of(args: &Value) -> Result<Self> {
        match args.field(PLACE) {
            None | Some(Value::Null) => Ok(Self::Existing),
            Some(Value::Str(word)) => match word.as_str() {
                "none" => Ok(Self::None),
                "existing" => Ok(Self::Existing),
                "create" => Ok(Self::Create),
                other => Err(refuse(format!(
                    "`place` is none, existing or create, not `{other}`"
                ))),
            },
            Some(_) => Err(refuse("`place` must be a text")),
        }
    }
}

/// What a placed create made.
pub(crate) struct Placed {
    pub(crate) text: String,
    pub(crate) id: String,
    pub(crate) parent: Option<String>,
    /// The section made for it, if any.
    pub(crate) section: Option<String>,
}

/// Adds the entity where the placement rules put it (design section 3.3): an explicit parent,
/// else the section of its kind, else the root. A section made for it is added first, in the
/// same edit.
pub(crate) fn create(
    doc: &SceneDoc,
    types: &ComponentTypes,
    new: &NewEntity<'_>,
    placement: Placement,
    names: &Names,
) -> Result<Placed> {
    let kind = kind_of(&new.fields);
    let mut made = None;
    let parent = match (new.parent, placement) {
        (Some(parent), _) => Some(parent.to_owned()),
        (None, Placement::None) => None,
        (None, _) => match (section_id(doc, kind), section_of(kind)) {
            (Some(section), _) => Some(section.to_owned()),
            (None, Some(at)) if placement == Placement::Create => {
                let (id, row) = new_section(doc, at, names, &[])?;
                made = Some((id.clone(), row));
                Some(id)
            }
            _ => None,
        },
    };
    let placed = NewEntity {
        parent: parent.as_deref(),
        ..new.clone()
    };
    let ahead = made.as_ref().map(|(id, row)| Ahead {
        id,
        row: row.clone(),
    });
    let (text, id) = create_after(doc, types, &placed, ahead)?;
    Ok(Placed {
        text,
        id,
        parent,
        section: made.map(|(id, _)| id),
    })
}

/// What `scene.organise` did.
pub(crate) struct Organised {
    pub(crate) text: String,
    /// The root entities it moved, in file order.
    pub(crate) moved: Vec<String>,
    /// The sections it made, in the order of [`SECTIONS`].
    pub(crate) sections: Vec<String>,
}

/// Moves every root entity that is not a Folder into the section of its kind, making the
/// missing sections at the end of the root list (design section 3.4). Children travel with their
/// parent; no transform is written.
pub(crate) fn organise(doc: &SceneDoc, names: &Names) -> Result<Organised> {
    let loose: Vec<(&EntityRow, EntityKind)> = doc
        .entities()
        .iter()
        .filter(|row| row.parent.is_none() && !is_folder(row))
        .map(|row| (row, kind_of(&row.fields)))
        .collect();
    let mut made: Vec<(usize, String, Value)> = Vec::new();
    for at in 0..SECTIONS.len() {
        let needed = loose
            .iter()
            .any(|(_, kind)| section_of(*kind) == Some(at) && section_id(doc, *kind).is_none());
        if needed {
            let also: Vec<&str> = made.iter().map(|(_, id, _)| id.as_str()).collect();
            let (id, row) = new_section(doc, at, names, &also)?;
            made.push((at, id, row));
        }
    }
    let mut moved = Vec::new();
    let mut relations = Vec::new();
    for (row, kind) in &loose {
        let made_for = |at: usize| made.iter().find(|(s, _, _)| *s == at);
        let target = match section_id(doc, *kind) {
            Some(id) => id,
            None => match section_of(*kind).and_then(made_for) {
                Some((_, id, _)) => id.as_str(),
                None => continue,
            },
        };
        relations.push(parent_relation(&row.id, target));
        moved.push(row.id.clone());
    }
    let editor = Editor::new(doc.path());
    let sections = made.iter().map(|(_, id, _)| id.clone()).collect();
    let rows = made.into_iter().map(|(_, _, row)| row).collect();
    let out = add_rows(doc, &editor, doc.text(), rows)?;
    let out = add_relations(doc, &editor, &out, relations)?;
    Ok(Organised {
        text: out,
        moved,
        sections,
    })
}

/// Moves the row of `id` in `source` (a text of `doc` with the entity list of `doc`) so that it
/// is child `index` of `parent` (the roots for `None`) among its other children, moving it as
/// little as it can: a place that already has it there leaves the text as it is.
///
/// # Errors
/// `ATL-PROJECT-0044` when `index` is past the number of other children; `ATL-PROJECT-0012`.
pub(crate) fn place_among(
    doc: &SceneDoc,
    source: &str,
    id: &str,
    parent: Option<&str>,
    index: usize,
) -> Result<String> {
    let entities = doc.entities();
    let from = entities
        .iter()
        .position(|e| e.id == id)
        .ok_or_else(|| err!(NO_SUCH_ENTITY, id = id))?;
    // Places in the list without the moved row, which is also where it goes back in.
    let siblings: Vec<usize> = entities
        .iter()
        .filter(|e| e.id != id)
        .enumerate()
        .filter(|(_, e)| e.parent.as_deref() == parent)
        .map(|(at, _)| at)
        .collect();
    if index > siblings.len() {
        return Err(err!(
            INDEX_OUT_OF_RANGE,
            id = id,
            index = index,
            parent = parent.unwrap_or(ROOT),
            count = siblings.len()
        ));
    }
    let after = index
        .checked_sub(1)
        .and_then(|k| siblings.get(k))
        .map_or(0, |at| at + 1);
    // At most the place of the sibling it goes before (none past the last one), at least the
    // place after the sibling it follows.
    let to = siblings
        .get(index)
        .map_or(from, |next| from.min(*next))
        .max(after);
    Editor::new(doc.path()).move_element(source, &[field(ENTITIES)], from, to)
}

/// Registers `scene.organise`.
///
/// # Errors
/// A registry error (a duplicate id when registered twice).
pub(crate) fn register(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let organise_spec = edit_spec(
        "scene.organise",
        "Organise by Kind: move every root entity that is not a folder into the section of its kind (World, Lighting, Cameras, Interface, Audio), making the missing ones, named by names",
        vec![Field::optional("names", Schema::Any)],
        vec![
            Field::required("moved", Schema::List(Box::new(Schema::Str))),
            Field::required("sections", Schema::List(Box::new(Schema::Str))),
        ],
        example(&[]),
    );
    registry.register(organise_spec, |host, args| {
        let names = Names::of(args)?;
        edit(host, args, "scene.organise", |doc, _| {
            let done = organise(doc, &names)?;
            let mut ids = done.moved.clone();
            ids.extend(done.sections.iter().cloned());
            Ok(Edited {
                text: done.text,
                extra: vec![
                    ("moved".to_owned(), strings(&done.moved)),
                    ("sections".to_owned(), strings(&done.sections)),
                ],
                ids,
                region: done.moved,
                kind: ChangeKind::Reparented,
            })
        })
    })
}
