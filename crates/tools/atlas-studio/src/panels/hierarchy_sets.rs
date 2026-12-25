//! The component sets of an index: entities with the same fields share one set, so what follows
//! from the names of the fields (the kind, the icon, whether a `c:` term matches) is worked out
//! once per set and not once per entity.

use std::collections::BTreeMap;

use atlas_project::EntityRow;
use atlas_reflect::Value;
use atlas_scene::{Kind, Kinds};
use atlas_ui_style::StudioIcon;

use super::super::row_list::{component_icon, kind_and_icon};
use super::{fnv, small, FNV_START};

/// What a field of an entity is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// Not a component.
    Plain,
    /// A component with no fields.
    Tag,
    /// A component with fields.
    Component,
}

impl Shape {
    fn of(value: &Value) -> Self {
        match value {
            Value::Struct(fields) if fields.is_empty() => Self::Tag,
            Value::Struct(_) => Self::Component,
            _ => Self::Plain,
        }
    }
}

/// The names of the fields of an entity, in file order, and what each is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentSet {
    fields: Vec<(String, Shape)>,
    /// The kind and the icon of an entity of the set with no children; none when the values of its
    /// components decide them too (a light).
    look: Option<(Kind, StudioIcon)>,
    /// How many entities of the scene have it, those in no tree too.
    count: usize,
}

impl ComponentSet {
    fn new(entity: &EntityRow, kinds: &Kinds) -> Self {
        let shape = |(name, value): &(String, Value)| (name.clone(), Shape::of(value));
        let fields: Vec<_> = entity.fields.iter().map(shape).collect();
        let light = |name: &str| component_icon(name) == Some(StudioIcon::Light);
        let by_value = fields.iter().any(|(name, _)| light(name));
        Self {
            look: (!by_value).then(|| kind_and_icon(entity, false, kinds)),
            fields,
            count: 0,
        }
    }

    fn is_of(&self, entity: &EntityRow) -> bool {
        let same = |((name, shape), (n, v)): (&(String, Shape), &(String, Value))| {
            name == n && *shape == Shape::of(v)
        };
        self.fields.len() == entity.fields.len() && self.fields.iter().zip(&entity.fields).all(same)
    }

    /// Whether its entities have no field at all.
    pub(super) fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// The kind and the icon of `entity`, one of the set, as if it had no children.
    pub(super) fn look(&self, entity: &EntityRow, kinds: &Kinds) -> (Kind, StudioIcon) {
        self.look
            .unwrap_or_else(|| kind_and_icon(entity, false, kinds))
    }

    /// How many entities of the scene have it.
    #[must_use]
    pub fn count(&self) -> usize {
        self.count
    }

    /// Its components, each with whether it has no fields.
    pub fn components(&self) -> impl Iterator<Item = (&str, bool)> {
        let fields = self.fields.iter().filter(|(_, s)| *s != Shape::Plain);
        fields.map(|(name, shape)| (name.as_str(), *shape == Shape::Tag))
    }
}

/// Collects the sets of a run of entities, numbered as they first come.
#[derive(Debug, Default)]
pub(super) struct Sets {
    pub(super) list: Vec<ComponentSet>,
    /// The set of each key, at the key of its fields or the next free one.
    by_key: BTreeMap<u64, u32>,
    /// The set of the last entity: the next one often has the same.
    last: usize,
}

/// The key of a set: its names and shapes, hashed.
fn key<'a>(fields: impl Iterator<Item = (&'a str, Shape)>) -> u64 {
    fields.fold(FNV_START, |h, (name, shape)| {
        fnv(fnv(h, name.as_bytes()), &[0xFF, shape as u8])
    })
}

impl Sets {
    pub(super) fn clear(&mut self) {
        self.list.clear();
        self.by_key.clear();
        self.last = 0;
    }

    /// The set at `key` or after it that passes `is`, else the one `make` gives, added.
    fn at(
        &mut self,
        mut key: u64,
        is: impl Fn(&ComponentSet) -> bool,
        make: impl FnOnce() -> ComponentSet,
    ) -> usize {
        while let Some(held) = self.by_key.get(&key) {
            if self.list.get(*held as usize).is_some_and(&is) {
                return *held as usize;
            }
            key = key.wrapping_add(1);
        }
        self.by_key.insert(key, small(self.list.len()));
        self.list.push(make());
        self.list.len() - 1
    }

    /// Counts one more entity and gives its set.
    pub(super) fn add(&mut self, entity: &EntityRow, kinds: &Kinds) -> usize {
        if !self.list.get(self.last).is_some_and(|s| s.is_of(entity)) {
            let key = key((entity.fields.iter()).map(|(n, v)| (n.as_str(), Shape::of(v))));
            let is = |s: &ComponentSet| s.is_of(entity);
            self.last = self.at(key, is, || ComponentSet::new(entity, kinds));
        }
        self.list[self.last].count += 1;
        self.last
    }

    /// Adds the sets of the entities that follow; gives the number each has here.
    pub(super) fn join(&mut self, other: &mut Self) -> Vec<u32> {
        other.by_key.clear();
        let mut numbers = Vec::with_capacity(other.list.len());
        for set in other.list.drain(..) {
            let key = key(set.fields.iter().map(|(n, s)| (n.as_str(), *s)));
            let count = set.count;
            let is = |s: &ComponentSet| s.fields == set.fields;
            // The names are asked for again only when the set is new here.
            let at = self.at(key, is, || ComponentSet {
                count: 0,
                ..set.clone()
            });
            self.list[at].count += count;
            numbers.push(small(at));
        }
        numbers
    }
}
