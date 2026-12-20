//! The rows of the hierarchy: the entity tree in file order under each parent, the icon of an
//! entity and its tint, and the rows a filter keeps (studio-ux-v2 CG-3).

use std::collections::{BTreeMap, BTreeSet};

use atlas_project::EntityRow;
use atlas_reflect::Value;
use atlas_ui_style::{Rgba, StudioIcon};

/// One visible row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The entity id.
    pub id: String,
    /// The shown name (the id when it has none).
    pub name: String,
    /// The depth from the root.
    pub depth: usize,
    /// Whether it has children.
    pub has_children: bool,
    /// Whether its children are shown.
    pub expanded: bool,
    /// The icon that stands for it.
    pub icon: StudioIcon,
    /// The colour of its icon when it is not the icon's own: a cube takes its look's colour.
    pub tint: Option<Rgba>,
}

/// The icon of an entity: a folder for a group (children and no field at all: it only holds
/// them), else that of its role ([`role_icon`]). A parent with a transform or a component shows
/// its own icon, its chevron saying it has children: it is not a folder.
pub(crate) fn icon_of(entity: &EntityRow, has_children: bool) -> StudioIcon {
    if has_children && entity.fields.is_empty() {
        return StudioIcon::Folder;
    }
    role_icon(&entity.fields)
}

/// What an entity is first of all, the first of the list it has a component of: what the scene
/// needs one of (a light, a camera, a character), then what is drawn (the cube, in its colour),
/// then what only collides or moves.
const ROLES: [StudioIcon; 11] = [
    StudioIcon::Light,
    StudioIcon::Environment,
    StudioIcon::Camera,
    StudioIcon::Character,
    StudioIcon::Interface,
    StudioIcon::Script,
    StudioIcon::Entity,
    StudioIcon::Audio,
    StudioIcon::RigidBody,
    StudioIcon::Collider,
    StudioIcon::Animation,
]; // fixed: what tells one row from another

/// The icon of what an entity of these fields is.
#[must_use]
pub fn role_icon(fields: &[(String, Value)]) -> StudioIcon {
    let has = |icon: StudioIcon| {
        fields
            .iter()
            .filter(|(n, v)| matches!(v, Value::Struct(_)) && n != "transform")
            .any(|(name, _)| component_icon(name) == Some(icon))
    };
    let first = ROLES.into_iter().find(|icon| has(*icon));
    first.unwrap_or(StudioIcon::Entity)
}

/// The icon of a component by its name, if it has its own.
#[must_use]
pub fn component_icon(name: &str) -> Option<StudioIcon> {
    let icon = match name {
        n if n.contains("Light") => StudioIcon::Light,
        "Environment" => StudioIcon::Environment,
        n if n.starts_with("Camera") => StudioIcon::Camera,
        "Look" | "Mesh" => StudioIcon::Entity,
        n if n.starts_with("Character") => StudioIcon::Character,
        n if n.contains("Body") => StudioIcon::RigidBody,
        n if n.contains("Collider") || n.contains("Collision") => StudioIcon::Collider,
        n if n.contains("Sound") || n.contains("Audio") => StudioIcon::Audio,
        n if n.starts_with("Ui") => StudioIcon::Interface,
        n if n.contains("Script") => StudioIcon::Script,
        n if n.contains("Anim") => StudioIcon::Animation,
        "transform" => StudioIcon::Move,
        _ => return None,
    };
    Some(icon)
}

/// The darkest channel peak a look's colour needs to tint its icon; a darker look would vanish
/// on the panel, so its cube keeps the neutral icon colour.
const TINT_FLOOR: u8 = 0x60; // fixed: about 3:1 against the Studio panel for a pure hue

/// The tint of an entity's icon: a cube takes the colour of its `Look` (linear channels shown in
/// sRGB, as the inspector's swatch), as on the approved canvas; any other icon keeps its own.
fn tint_of(entity: &EntityRow, icon: StudioIcon) -> Option<Rgba> {
    if icon != StudioIcon::Entity {
        return None;
    }
    let look = entity.fields.iter().find(|(n, _)| n == "Look")?;
    let channel = |c: &str| match look.1.field(c) {
        Some(Value::Float(v)) => Some(*v),
        _ => None,
    };
    let channels = [channel("r")?, channel("g")?, channel("b")?];
    let tint = super::super::inspector_parts::swatch_color(&channels);
    (tint.r.max(tint.g).max(tint.b) >= TINT_FLOOR).then_some(tint)
}

/// The visible rows: entities in file order under their parent, depth first, the children of a
/// collapsed entity left out. An entity whose parent is missing is a root.
#[must_use]
pub fn rows(entities: &[EntityRow], collapsed: &BTreeSet<String>) -> Vec<Row> {
    let ids: BTreeSet<&str> = entities.iter().map(|e| e.id.as_str()).collect();
    let mut children: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let mut roots = Vec::new();
    for (i, e) in entities.iter().enumerate() {
        match e.parent.as_deref().filter(|p| ids.contains(p)) {
            Some(p) => children.entry(p).or_default().push(i),
            None => roots.push(i),
        }
    }
    let mut out = Vec::with_capacity(entities.len());
    let mut stack: Vec<(usize, usize)> = roots.into_iter().rev().map(|i| (i, 0)).collect();
    while let Some((i, depth)) = stack.pop() {
        let e = &entities[i];
        let kids = children.get(e.id.as_str());
        let expanded = !collapsed.contains(&e.id);
        let icon = icon_of(e, kids.is_some());
        out.push(Row {
            id: e.id.clone(),
            name: e.name.clone().unwrap_or_else(|| e.id.clone()),
            depth,
            has_children: kids.is_some(),
            expanded,
            icon,
            tint: tint_of(e, icon),
        });
        if let (Some(kids), true) = (kids, expanded) {
            stack.extend(kids.iter().rev().map(|k| (*k, depth + 1)));
        }
    }
    out
}

/// The rows the filter `query` keeps: every entity whose name or id holds it (case does not
/// matter) and the parents above it, unfolded, in tree order. An empty query keeps every row.
#[must_use]
pub fn filtered(entities: &[EntityRow], query: &str) -> Vec<Row> {
    let all = rows(entities, &BTreeSet::new());
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return all;
    }
    let parent: BTreeMap<&str, &str> = entities
        .iter()
        .filter_map(|e| Some((e.id.as_str(), e.parent.as_deref()?)))
        .collect();
    let mut keep: BTreeSet<String> = BTreeSet::new();
    for row in &all {
        if !(row.name.to_lowercase().contains(&query) || row.id.to_lowercase().contains(&query)) {
            continue;
        }
        // The chain up to the root; a cycle stops where it repeats.
        let mut at = Some(row.id.as_str());
        while let Some(id) = at.filter(|id| keep.insert((*id).to_owned())) {
            at = parent.get(id).copied();
        }
    }
    all.into_iter().filter(|r| keep.contains(&r.id)).collect()
}
