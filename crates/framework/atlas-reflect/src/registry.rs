//! Registry of reflected types.

use std::any::TypeId;
use std::collections::BTreeMap;

use atlas_core::{AtlasError, Result};

use atlas_ecs::{Entity, World};

use crate::columns::{fill_bits, store_bits, RowSet};
use crate::reflect::write_bits;
use crate::{Describe, Persistence, Reflect, TypeInfo, WordDigest};

/// The components of one column (a `Vec` of one type, as a chunk stores them) by row, once its type
/// is known ([`TypeRegistration::rows`]). `fill_leaf` and `store_leaf` of the trait object move a
/// number of many rows to and from a dense slice ([`RowSet`]).
pub trait ComponentRows {
    /// How many rows there are.
    fn count(&self) -> usize;

    /// [`Reflect::bits`] of the component in row `row`; `None` also for a row past the end.
    fn bits(&self, row: usize, path: &[usize]) -> Option<u64>;

    /// Writes what [`bits`](Self::bits) reads and says whether the bits stored are others now
    /// (the bits, so minus zero is not zero and a number that is none equals itself); `None`, with
    /// nothing changed, where `bits` gives `None`.
    fn write_bits(&mut self, row: usize, path: &[usize], bits: u64) -> Option<bool>;

    /// The component in row `row`.
    fn row(&self, row: usize) -> Option<&dyn Reflect>;

    /// The component in row `row`, to write to.
    fn row_mut(&mut self, row: usize) -> Option<&mut dyn Reflect>;

    /// [`bits`](Self::bits) of each of `rows`, in order, into `out`; `false` when a row or its
    /// number is missing, whose place is then 0.
    fn fill_bits(&self, rows: &RowSet<'_>, path: &[usize], out: &mut [u64]) -> bool {
        let mut all = true;
        for (slot, row) in out.iter_mut().zip(rows.iter()) {
            let bits = self.bits(row, path);
            all &= bits.is_some();
            *slot = bits.unwrap_or_default();
        }
        all
    }

    /// [`write_bits`](Self::write_bits) of each of `rows`, in order, with those of `bits`:
    /// whether one changed; `None` when a row or its number is missing, with the others written.
    fn store_bits(&mut self, rows: &RowSet<'_>, path: &[usize], bits: &[u64]) -> Option<bool> {
        let (mut all, mut changed) = (true, false);
        for (row, bits) in rows.iter().zip(bits) {
            let said = self.write_bits(row, path, *bits);
            all &= said.is_some();
            changed |= said == Some(true);
        }
        all.then_some(changed)
    }
}

impl<T: Reflect> ComponentRows for Vec<T> {
    fn count(&self) -> usize {
        self.len()
    }

    #[inline]
    fn bits(&self, row: usize, path: &[usize]) -> Option<u64> {
        self.get(row)?.bits(path)
    }

    #[inline]
    fn write_bits(&mut self, row: usize, path: &[usize], bits: u64) -> Option<bool> {
        write_bits(self.get_mut(row)?, path, bits)
    }

    fn row(&self, row: usize) -> Option<&dyn Reflect> {
        self.get(row).map(|c| c as &dyn Reflect)
    }

    fn row_mut(&mut self, row: usize) -> Option<&mut dyn Reflect> {
        self.get_mut(row).map(|c| c as &mut dyn Reflect)
    }

    fn fill_bits(&self, rows: &RowSet<'_>, path: &[usize], out: &mut [u64]) -> bool {
        fill_bits(self, rows, path, out)
    }

    fn store_bits(&mut self, rows: &RowSet<'_>, path: &[usize], bits: &[u64]) -> Option<bool> {
        store_bits(self, rows, path, bits)
    }
}

/// An edit of a component that says whether it changed it.
pub(crate) type Edit<'e> = dyn FnMut(&mut dyn Reflect) -> bool + 'e;

/// Functions to treat a type as a `World` component without knowing it at compile time.
pub(crate) struct ComponentAccess {
    pub row: for<'a> fn(&'a dyn std::any::Any, usize) -> Option<&'a dyn Reflect>,
    /// Appends the [`WordDigest`] of every row of the column, started from the seed.
    pub digests: fn(&dyn std::any::Any, u64, &mut Vec<u64>),
    pub get: fn(&World, Entity) -> Option<&dyn Reflect>,
    pub get_mut: fn(&mut World, Entity) -> Option<&mut dyn Reflect>,
    /// [`Reflect::bits`] and [`Reflect::set_bits`] of the entity's component, in one call that
    /// knows the type.
    pub bits: fn(&World, Entity, &[usize]) -> Option<u64>,
    pub set_bits: fn(&mut World, Entity, &[usize], u64) -> bool,
    pub write_bits: fn(&mut World, Entity, &[usize], u64) -> Option<bool>,
    pub modify: fn(&mut World, Entity, &mut Edit<'_>) -> Option<bool>,
    /// A column as rows of the type; `None` for a column of another one.
    pub rows: fn(&dyn std::any::Any) -> Option<&dyn ComponentRows>,
    pub rows_mut: fn(&mut dyn std::any::Any) -> Option<&mut dyn ComponentRows>,
    pub insert_default: fn(&mut World, Entity) -> bool,
    pub remove: fn(&mut World, Entity) -> bool,
}

/// A registered type.
pub struct TypeRegistration {
    /// Description of the type.
    pub info: TypeInfo,
    /// Rust type identifier.
    pub type_id: TypeId,
    /// What a save does with values of the type ([`Describe::PERSISTENCE`]).
    pub persistence: Persistence,
    pub(crate) default: fn() -> Box<dyn Reflect>,
    pub(crate) component: Option<ComponentAccess>,
}

/// Catalog of the reflected types an application knows about.
#[derive(Default)]
pub struct TypeRegistry {
    pub(crate) by_name: BTreeMap<&'static str, TypeRegistration>,
    by_type: BTreeMap<TypeId, &'static str>,
}

impl TypeRegistration {
    /// Returns whether the type was registered as a component of a `World`.
    #[must_use]
    pub fn is_component(&self) -> bool {
        self.component.is_some()
    }
}

impl TypeRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a type. Registering the same type twice does nothing.
    ///
    /// # Errors
    /// `InvalidArgument` if another type already uses that name.
    pub fn register<T: Describe + Default>(&mut self) -> Result<()> {
        let info = T::type_info();
        let type_id = TypeId::of::<T>();
        if let Some(existing) = self.by_name.get(info.name) {
            return if existing.type_id == type_id {
                Ok(())
            } else {
                Err(AtlasError::InvalidArgument(format!(
                    "type name `{}` is already registered for a different type",
                    info.name
                )))
            };
        }
        self.by_type.insert(type_id, info.name);
        self.by_name.insert(
            info.name,
            TypeRegistration {
                info,
                type_id,
                persistence: T::PERSISTENCE,
                default: || Box::new(T::default()),
                component: None,
            },
        );
        Ok(())
    }

    /// Registers a type and enables it as a `World` component (read, edit, add and remove by
    /// name).
    ///
    /// # Errors
    /// `InvalidArgument` if another type already uses that name.
    pub fn register_component<T: Describe + Default>(&mut self) -> Result<()> {
        self.register::<T>()?;
        if let Some(registration) = self.by_name.get_mut(T::type_info().name) {
            registration.component = Some(ComponentAccess {
                row: |column, row| {
                    column
                        .downcast_ref::<Vec<T>>()?
                        .get(row)
                        .map(|c| c as &dyn Reflect)
                },
                digests: |column, seed, out| {
                    if let Some(rows) = column.downcast_ref::<Vec<T>>() {
                        out.extend(rows.iter().map(|row| {
                            let mut digest = WordDigest::new(seed);
                            row.visit(&mut digest);
                            digest.finish()
                        }));
                    }
                },
                get: |world, entity| world.get::<T>(entity).map(|c| c as &dyn Reflect),
                get_mut: |world, entity| world.get_mut::<T>(entity).map(|c| c as &mut dyn Reflect),
                bits: |world, entity, path| world.get::<T>(entity)?.bits(path),
                set_bits: |world, entity, path, bits| {
                    let component = world.get_mut::<T>(entity);
                    component.is_some_and(|c| c.set_bits(path, bits))
                },
                write_bits: |world, entity, path, bits| {
                    let mut said = None;
                    world.modify::<T>(entity, |c| {
                        said = write_bits(c, path, bits);
                        said == Some(true)
                    });
                    said
                },
                modify: |world, entity, edit| world.modify::<T>(entity, |c| edit(c)),
                rows: |column| {
                    let rows = column.downcast_ref::<Vec<T>>()?;
                    Some(rows as &dyn ComponentRows)
                },
                rows_mut: |column| {
                    let rows = column.downcast_mut::<Vec<T>>()?;
                    Some(rows as &mut dyn ComponentRows)
                },
                insert_default: |world, entity| world.insert(entity, T::default()),
                remove: |world, entity| world.remove::<T>(entity),
            });
        }
        Ok(())
    }

    /// Registered type with that name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&TypeRegistration> {
        self.by_name.get(name)
    }

    /// Registered type with that Rust identifier.
    #[must_use]
    pub fn get_by_type_id(&self, id: TypeId) -> Option<&TypeRegistration> {
        self.by_type
            .get(&id)
            .and_then(|name| self.by_name.get(name))
    }

    /// Names of the registered types, sorted by name (independent of registration order).
    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.by_name.keys().copied()
    }

    /// Number of registered types.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    /// Returns whether there are no registered types.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    /// Creates a default instance of the type with that name.
    #[must_use]
    pub fn create_default(&self, name: &str) -> Option<Box<dyn Reflect>> {
        self.by_name.get(name).map(|r| (r.default)())
    }
}

#[cfg(test)]
mod tests {
    use std::any::TypeId;

    use super::TypeRegistry;
    use crate::{reflect, Value};

    #[derive(Debug, Default)]
    struct Tower {
        height: f64,
    }
    reflect!(Tower { height: f64 });

    #[derive(Debug, Default)]
    struct Wall {
        largo: f64,
    }
    reflect!(Wall { largo: f64 });

    mod otro {
        use crate::reflect;

        #[derive(Debug, Default)]
        pub struct Tower {
            pub x: u8,
        }
        reflect!(Tower { x: u8 });
    }

    #[test]
    fn only_types_registered_as_components_say_so() {
        let mut r = TypeRegistry::new();
        r.register::<Tower>().unwrap();
        r.register_component::<Wall>().unwrap();
        assert!(!r.get("Tower").unwrap().is_component());
        assert!(r.get("Wall").unwrap().is_component());
    }

    #[test]
    fn registered_types_are_found_by_name_and_by_type_id() {
        let mut r = TypeRegistry::new();
        r.register::<Tower>().unwrap();
        r.register::<Wall>().unwrap();
        assert_eq!(r.get("Tower").unwrap().info.name, "Tower");
        assert_eq!(
            r.get_by_type_id(TypeId::of::<Wall>()).unwrap().info.fields[0].name,
            "largo"
        );
        assert!(r.get("Nada").is_none());
        assert_eq!(r.len(), 2);
        let mut names: Vec<_> = r.names().collect();
        names.sort_unstable();
        assert_eq!(names, ["Tower", "Wall"]);
    }

    mod many {
        use crate::reflect;

        macro_rules! unit_types {
            ($($name:ident),*) => {$(
                #[derive(Debug, Default)]
                pub struct $name {
                    pub x: u8,
                }
                reflect!($name { x: u8 });
            )*};
        }
        unit_types!(Alpha, Bravo, Charlie, Delta, Echo, Foxtrot);
    }

    #[test]
    fn names_come_out_sorted_whatever_the_registration_order() {
        use many::{Alpha, Bravo, Charlie, Delta, Echo, Foxtrot};
        let mut forward = TypeRegistry::new();
        forward.register::<Echo>().unwrap();
        forward.register::<Alpha>().unwrap();
        forward.register::<Delta>().unwrap();
        forward.register::<Bravo>().unwrap();
        forward.register::<Foxtrot>().unwrap();
        forward.register::<Charlie>().unwrap();
        let mut backward = TypeRegistry::new();
        backward.register::<Charlie>().unwrap();
        backward.register::<Foxtrot>().unwrap();
        backward.register::<Bravo>().unwrap();
        backward.register::<Delta>().unwrap();
        backward.register::<Alpha>().unwrap();
        backward.register::<Echo>().unwrap();
        let expected = ["Alpha", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot"];
        assert_eq!(forward.names().collect::<Vec<_>>(), expected);
        assert_eq!(backward.names().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn registering_twice_is_idempotent_but_a_name_clash_is_an_error() {
        let mut r = TypeRegistry::new();
        r.register::<Tower>().unwrap();
        r.register::<Tower>().unwrap();
        assert_eq!(r.len(), 1);
        assert!(r.register::<otro::Tower>().is_err());
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn default_instances_can_be_created_by_name() {
        let mut r = TypeRegistry::new();
        r.register::<Tower>().unwrap();
        let mut t = r.create_default("Tower").unwrap();
        t.apply(&Value::Struct(vec![("height".into(), Value::Float(5.0))]))
            .unwrap();
        assert_eq!(t.to_value().field("height"), Some(&Value::Float(5.0)));
        assert!(r.create_default("Nada").is_none());
    }

    mod marked {
        use crate::reflect;

        #[derive(Debug, Default)]
        pub struct Kept {
            pub x: u8,
        }
        reflect!(Kept: Persisted { x: u8 });

        #[derive(Debug, Default)]
        pub struct Cache {
            pub x: u8,
        }
        reflect!(Cache: Derived { x: u8 });
    }

    #[test]
    fn a_persist_marker_reaches_the_registry() {
        use crate::{Describe, Persistence};
        assert_eq!(marked::Kept::PERSISTENCE, Persistence::Persisted);
        assert_eq!(marked::Cache::PERSISTENCE, Persistence::Derived);
        assert_eq!(Tower::PERSISTENCE, Persistence::Unclassified);
        let mut r = TypeRegistry::new();
        r.register_component::<marked::Kept>().unwrap();
        r.register_component::<marked::Cache>().unwrap();
        r.register::<Tower>().unwrap();
        assert_eq!(r.get("Kept").unwrap().persistence, Persistence::Persisted);
        assert_eq!(r.get("Cache").unwrap().persistence, Persistence::Derived);
        assert_eq!(
            r.get("Tower").unwrap().persistence,
            Persistence::Unclassified
        );
        assert!(Persistence::Persisted.is_saved() && Persistence::Unclassified.is_saved());
        assert!(!Persistence::Derived.is_saved());
    }
}
