//! The row icon reads the entity kind of `atlas-scene` (HO-1): on the feature lab every row keeps
//! the icon it had before the role order moved, and that icon is one of its kind's.

use std::collections::{BTreeMap, BTreeSet};

use atlas_project::EntityRow;
use atlas_reflect::Value;
use atlas_scene::{entity_kind, Kind, Kinds};
use atlas_ui_style::StudioIcon;

use super::{component_icon, light_kind, rows};

/// The scene of the feature lab, one zone per engine feature.
const LAB: &str = include_str!("../../../../../samples/feature-lab/scenes/lab.atl");

/// The entity rows of a scene text: id, name, parent and the other fields, as the project reads
/// them.
pub(crate) fn entity_rows(text: &str) -> Vec<EntityRow> {
    let doc = atlas_format::parse("scenes/lab.atl", text, &atlas_format::Limits::default())
        .expect("the lab scene parses");
    let words = |v: &Value, f: &str| match v.field(f) {
        Some(Value::Str(s)) => Some(s.clone()),
        _ => None,
    };
    let mut parents: BTreeMap<String, String> = BTreeMap::new();
    if let Some(Value::List(relations)) = doc.value.field("relations") {
        for r in relations {
            if let (Some(from), Some(to), Some(kind)) =
                (words(r, "from"), words(r, "to"), words(r, "kind"))
            {
                if kind == "parent" {
                    parents.insert(from, to);
                }
            }
        }
    }
    let Some(Value::List(entities)) = doc.value.field("entities") else {
        panic!("no entities")
    };
    entities
        .iter()
        .map(|e| {
            let Value::Struct(fields) = e else {
                panic!("{e:?}")
            };
            let id = words(e, "id").expect("an id");
            EntityRow {
                parent: parents.get(&id).cloned(),
                name: words(e, "name"),
                fields: fields
                    .iter()
                    .filter(|(n, _)| n != "id" && n != "name")
                    .cloned()
                    .collect(),
                id,
            }
        })
        .collect()
}

/// The icon a row had before HO-1: the first of this order the entity has a component of. A Folder
/// and a Group, which came later, have their own.
fn icon_before(entity: &EntityRow, has_children: bool) -> StudioIcon {
    const BEFORE: [StudioIcon; 16] = [
        StudioIcon::Sun,
        StudioIcon::Spot,
        StudioIcon::Light,
        StudioIcon::Environment,
        StudioIcon::Camera,
        StudioIcon::Character,
        StudioIcon::Interface,
        StudioIcon::Script,
        StudioIcon::Entity,
        StudioIcon::Sprite,
        StudioIcon::Tilemap,
        StudioIcon::Particles,
        StudioIcon::Audio,
        StudioIcon::RigidBody,
        StudioIcon::Collider,
        StudioIcon::Animation,
    ];
    let marked = |component: &str| entity.fields.iter().any(|(n, _)| n == component);
    if marked("Folder") || has_children && entity.fields.is_empty() {
        return StudioIcon::Folder;
    }
    if marked("Group") {
        return StudioIcon::Group;
    }
    let has = |icon: StudioIcon| {
        entity
            .fields
            .iter()
            .filter(|(n, v)| matches!(v, Value::Struct(_)) && n != "transform")
            .any(|(name, value)| light_kind(component_icon(name), value) == Some(icon))
    };
    BEFORE
        .into_iter()
        .find(|i| has(*i))
        .unwrap_or(StudioIcon::Entity)
}

/// The icons a row of each kind may show.
fn icons_of(kind: Kind) -> &'static [StudioIcon] {
    match kind {
        Kind::Light => &[StudioIcon::Sun, StudioIcon::Spot, StudioIcon::Light],
        Kind::Environment => &[StudioIcon::Environment],
        Kind::Camera => &[StudioIcon::Camera],
        Kind::Character => &[StudioIcon::Character],
        Kind::Interface => &[StudioIcon::Interface],
        Kind::Script => &[StudioIcon::Script],
        Kind::Drawn => &[StudioIcon::Entity, StudioIcon::Sprite, StudioIcon::Tilemap],
        Kind::Effect => &[StudioIcon::Particles],
        Kind::Audio => &[StudioIcon::Audio],
        Kind::Physics => &[StudioIcon::RigidBody, StudioIcon::Collider],
        Kind::Folder => &[StudioIcon::Folder],
        Kind::Group => &[StudioIcon::Group],
        Kind::Empty => &[
            StudioIcon::Folder,
            StudioIcon::Entity,
            StudioIcon::Animation,
        ],
    }
}

#[test]
fn row_icon_and_kind_agree_on_the_feature_lab() {
    let entities = entity_rows(LAB);
    assert!(entities.len() >= 55, "{}", entities.len());
    let by_id: BTreeMap<&str, &EntityRow> = entities.iter().map(|e| (e.id.as_str(), e)).collect();
    let shown = rows(&entities, &BTreeSet::new());
    assert_eq!(shown.len(), entities.len(), "every row is shown");
    // The lab opens as its five sections (HO-8).
    let roots: Vec<&str> = shown
        .iter()
        .filter(|r| r.depth == 0)
        .map(|r| r.id.as_str())
        .collect();
    let sections = ["world1", "lighting1", "cameras1", "interface1", "audio1"];
    assert_eq!(roots, sections.map(|s| format!("ent_{s}")));
    let mut seen = BTreeSet::new();
    for row in &shown {
        let entity = by_id[row.id.as_str()];
        let components = entity
            .fields
            .iter()
            .filter(|(_, v)| matches!(v, Value::Struct(_)))
            .map(|(n, _)| n.as_str());
        let kind = entity_kind(components, &Kinds::new());
        assert_eq!(
            row.icon,
            icon_before(entity, row.has_children),
            "{}: the icon of today",
            row.id
        );
        assert!(
            icons_of(kind).contains(&row.icon),
            "{}: icon {:?}, kind {kind:?}",
            row.id,
            row.icon
        );
        seen.insert(kind);
    }
    // The lab's kinds today: its sun is the Environment's, and every collider is drawn.
    let lab = [
        Kind::Environment,
        Kind::Camera,
        Kind::Character,
        Kind::Interface,
        Kind::Drawn,
        Kind::Folder,
        Kind::Group,
    ];
    assert_eq!(seen, BTreeSet::from(lab));
}

#[test]
fn row_icon_follows_the_kind_before_the_icon_order() {
    let one = |names: &[&str]| {
        let fields: Vec<(String, Value)> = names
            .iter()
            .map(|n| ((*n).to_owned(), Value::Struct(Vec::new())))
            .collect();
        super::role_icon(&fields)
    };
    // The kind decides first; inside one kind the icon order of the panel decides.
    assert_eq!(one(&["RigidBody", "Look", "Light"]), StudioIcon::Light);
    assert_eq!(one(&["Collider", "RigidBody"]), StudioIcon::RigidBody);
    assert_eq!(one(&["TileMap", "Sprite"]), StudioIcon::Sprite);
    assert_eq!(one(&["Animator", "AudioSource"]), StudioIcon::Audio);
    assert_eq!(one(&["Animator"]), StudioIcon::Animation);
    assert_eq!(one(&["Wobble"]), StudioIcon::Entity);
    assert_eq!(one(&[]), StudioIcon::Entity);
    // A Folder keeps the entity icon until the folder row has its own (GR-3).
    assert_eq!(one(&["Folder"]), StudioIcon::Entity);
}
