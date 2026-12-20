//! The kind of an entity and the sections of a scene
//! ([design](../../../../docs/design/studio/hierarchy-organisation.md) sections 3.1 and 3.2).
//!
//! The **kind** of an entity is one word from its components, the first of [`Kind::ALL`] that
//! applies: what a scene needs one of (a light, a camera, a character), then what is drawn, then
//! what only collides, then a folder, a group, and an entity with none of these. The Studio's row
//! icon, the placement commands, the filter and an agent all read [`entity_kind`], so they agree.
//!
//! The kind of one component is, in this order: the kind a package declared when it registered
//! the component ([`Kinds::declare`], [`crate::Registry::register_kind`]), the kind of an engine
//! component, then the name rules ([`kind_by_name`]); a component none of them knows has no kind.
//!
//! A **section** is a root [`Folder`] whose `place` lists the kinds it receives;
//! [`section_for`] finds it.

use std::any::Any;
use std::collections::BTreeMap;

use atlas_core::{AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_reflect::{Reflect, Value};

use crate::grouping::Folder;
use crate::hierarchy::Parent;

/// What an entity is, from its components. The order of the variants is the role order: an
/// entity's kind is the first that applies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A light.
    Light,
    /// The sky, the sun and the exposure of the scene.
    Environment,
    /// A camera or what drives one.
    Camera,
    /// A moving body driven by a controller.
    Character,
    /// The game's own interface.
    Interface,
    /// A script on an entity.
    Script,
    /// A model, a mesh, a sprite or a tile map.
    Drawn,
    /// Particles and other effects.
    Effect,
    /// A sound or a listener.
    Audio,
    /// A body or a collider that is not drawn.
    Physics,
    /// A folder.
    Folder,
    /// A group.
    Group,
    /// None of the others.
    #[default]
    Empty,
}

impl Kind {
    /// Every kind, in the role order.
    pub const ALL: [Kind; 13] = [
        Kind::Light,
        Kind::Environment,
        Kind::Camera,
        Kind::Character,
        Kind::Interface,
        Kind::Script,
        Kind::Drawn,
        Kind::Effect,
        Kind::Audio,
        Kind::Physics,
        Kind::Folder,
        Kind::Group,
        Kind::Empty,
    ]; // fixed: the role order of the design, section 3.2

    /// The word of the kind as a scene writes it (`"light"`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Kind::Light => "light",
            Kind::Environment => "environment",
            Kind::Camera => "camera",
            Kind::Character => "character",
            Kind::Interface => "interface",
            Kind::Script => "script",
            Kind::Drawn => "drawn",
            Kind::Effect => "effect",
            Kind::Audio => "audio",
            Kind::Physics => "physics",
            Kind::Folder => "folder",
            Kind::Group => "group",
            Kind::Empty => "empty",
        }
    }

    /// The kind of a word, if it names one.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }
}

impl Reflect for Kind {
    fn to_value(&self) -> Value {
        Value::Str(self.name().to_owned())
    }

    fn apply(&mut self, value: &Value) -> Result<()> {
        let kind = match value {
            Value::Str(name) => Kind::from_name(name),
            _ => None,
        };
        *self = kind.ok_or_else(|| {
            let names: Vec<&str> = Kind::ALL.iter().map(|k| k.name()).collect();
            AtlasError::InvalidArgument(format!(
                "expected a kind, one of {}, got {value:?}",
                names.join(", ")
            ))
        })?;
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// The kinds that packages declared for their components, by component name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kinds {
    declared: BTreeMap<String, Kind>,
}

impl Kinds {
    /// No declared kind: engine components and the name rules only.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Declares the kind of the component `component`; a second call replaces the first.
    pub fn declare(&mut self, component: &str, kind: Kind) -> &mut Self {
        self.declared.insert(component.to_owned(), kind);
        self
    }

    /// The kind of the component `component`: declared, else by its name, else none.
    #[must_use]
    pub fn of(&self, component: &str) -> Option<Kind> {
        match self.declared.get(component) {
            Some(kind) => Some(*kind),
            None => kind_by_name(component),
        }
    }
}

/// The kind of a component from its name alone: the engine's components, then the rules a
/// package component that declares no kind falls back to (the Studio's icon rules, in their
/// order, so a name two rules match takes the first). `Animator`, `RootMotion`,
/// `NavArea`, `PathFollower`, `Joint` and `transform` have none.
#[must_use]
pub fn kind_by_name(component: &str) -> Option<Kind> {
    let kind = match component {
        "Folder" => Kind::Folder,
        "Group" => Kind::Group,
        "Environment" => Kind::Environment,
        "Look" | "Mesh" => Kind::Drawn,
        n if n.contains("Directional")
            || n.starts_with("Sun")
            || n.starts_with("Spot")
            || n.contains("Light") =>
        {
            Kind::Light
        }
        n if n.contains("Particle") => Kind::Effect,
        n if n.starts_with("Sprite") || n.starts_with("TileMap") || n.starts_with("Tilemap") => {
            Kind::Drawn
        }
        n if n.starts_with("Camera") => Kind::Camera,
        n if n.starts_with("Character") => Kind::Character,
        n if n.contains("Body") || n.contains("Collider") || n.contains("Collision") => {
            Kind::Physics
        }
        n if n.contains("Sound") || n.contains("Audio") => Kind::Audio,
        n if n.starts_with("Ui") => Kind::Interface,
        n if n.contains("Script") => Kind::Script,
        _ => return None,
    };
    Some(kind)
}

/// The kind of an entity with the components `components` (field names that are not components,
/// such as `transform`, have no kind): the first of [`Kind::ALL`] one of them has, else
/// [`Kind::Empty`].
pub fn entity_kind<'a>(components: impl IntoIterator<Item = &'a str>, kinds: &Kinds) -> Kind {
    let found = components.into_iter().filter_map(|name| kinds.of(name));
    found.min().unwrap_or(Kind::Empty)
}

/// The section of `kind`: the first root [`Folder`] in tree order whose `place` holds it, or none.
/// A root is an entity without a living parent, as the hierarchy places it.
///
/// # Errors
/// The error of the query (none for a well-formed world).
pub fn section_for(world: &mut World, kind: Kind) -> Result<Option<Entity>> {
    let mut placing = Vec::new();
    world.for_each::<(&Folder,)>(|entity, (folder,)| {
        if folder.place.contains(&kind) {
            placing.push(entity);
        }
    })?;
    placing.sort_unstable();
    let is_root = |e: &Entity| {
        world
            .get::<Parent>(*e)
            .is_none_or(|parent| !world.is_alive(parent.0))
    };
    Ok(placing.into_iter().find(is_root))
}
