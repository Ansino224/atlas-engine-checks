//! Per-type store of global resources.

use std::any::{Any, TypeId};
use std::collections::HashMap; // api-style: allow(hash) key lookups only, never iterated

/// Store of global resources, one per type.
#[derive(Default)]
pub struct Resources {
    map: HashMap<TypeId, Box<dyn Any + Send + Sync>>,
}

impl Resources {
    /// Stores a resource and returns the previous one of the same type, if any.
    pub fn insert<T: Any + Send + Sync>(&mut self, value: T) -> Option<T> {
        self.map
            .insert(TypeId::of::<T>(), Box::new(value))
            .and_then(|old| old.downcast().ok().map(|b| *b))
    }

    /// Returns a reference to the resource of type `T`.
    #[must_use]
    pub fn get<T: Any + Send + Sync>(&self) -> Option<&T> {
        self.map
            .get(&TypeId::of::<T>())
            .and_then(|b| b.downcast_ref())
    }

    /// Returns a mutable reference to the resource of type `T`.
    pub fn get_mut<T: Any + Send + Sync>(&mut self) -> Option<&mut T> {
        self.map
            .get_mut(&TypeId::of::<T>())
            .and_then(|b| b.downcast_mut())
    }

    /// Removes and returns the resource of type `T`.
    pub fn remove<T: Any + Send + Sync>(&mut self) -> Option<T> {
        self.map
            .remove(&TypeId::of::<T>())
            .and_then(|b| b.downcast().ok().map(|b| *b))
    }
}

#[cfg(test)]
mod tests {
    use super::Resources;

    #[derive(Debug, PartialEq)]
    struct Gravity(f64);

    #[test]
    fn insert_get_mutate_remove() {
        let mut r = Resources::default();
        assert!(r.get::<Gravity>().is_none());
        r.insert(Gravity(9.8));
        assert_eq!(r.get::<Gravity>(), Some(&Gravity(9.8)));
        r.get_mut::<Gravity>().unwrap().0 = 1.6;
        assert_eq!(r.get::<Gravity>(), Some(&Gravity(1.6)));
        assert_eq!(r.remove::<Gravity>(), Some(Gravity(1.6)));
        assert!(r.get::<Gravity>().is_none());
    }

    #[test]
    fn insert_replaces_and_returns_previous() {
        let mut r = Resources::default();
        assert!(r.insert(5_u32).is_none());
        assert_eq!(r.insert(7_u32), Some(5));
    }
}
