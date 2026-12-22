//! Deterministic active entity set and wake events.

use std::collections::{BTreeMap, BTreeSet};

use atlas_ecs::{Entity, World};

/// Entities a system must process, plus the scheduled wake-ups.
///
/// Nothing is polled: an entity enters the set when something concerns it
/// (`activate`, `wake_at`) and leaves when it goes to sleep. Iteration is always in
/// entity order, so it does not depend on the order in which entities were activated.
#[derive(Debug, Default)]
pub struct ActiveSet {
    active: BTreeSet<Entity>,
    wakes: BTreeMap<u64, Vec<Entity>>,
}

impl ActiveSet {
    /// Creates an empty set.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Activates an entity; returns `false` if it was already active.
    pub fn activate(&mut self, entity: Entity) -> bool {
        self.active.insert(entity)
    }

    /// Deactivates an entity; returns `false` if it was not active.
    pub fn deactivate(&mut self, entity: Entity) -> bool {
        self.active.remove(&entity)
    }

    /// Returns whether the entity is active.
    #[must_use]
    pub fn contains(&self, entity: Entity) -> bool {
        self.active.contains(&entity)
    }

    /// Returns the number of active entities.
    #[must_use]
    pub fn len(&self) -> usize {
        self.active.len()
    }

    /// Returns whether there are no active entities.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.active.is_empty()
    }

    /// Iterates the active entities in entity order.
    pub fn iter(&self) -> impl Iterator<Item = Entity> + '_ {
        self.active.iter().copied()
    }

    /// Schedules the entity to be activated at the given tick.
    pub fn wake_at(&mut self, tick: u64, entity: Entity) {
        self.wakes.entry(tick).or_default().push(entity);
    }

    /// Deactivates the entity now and schedules its wake-up `ticks` ticks after `now`.
    pub fn sleep_for(&mut self, entity: Entity, now: u64, ticks: u64) {
        self.active.remove(&entity);
        self.wake_at(now.saturating_add(ticks), entity);
    }

    /// Returns the first tick with a pending wake-up.
    #[must_use]
    pub fn next_wake(&self) -> Option<u64> {
        self.wakes.keys().next().copied()
    }

    /// Activates the live entities with a wake-up scheduled up to and including `tick`; returns
    /// how many became active.
    pub fn advance(&mut self, tick: u64, world: &World) -> usize {
        let later = self.wakes.split_off(&tick.saturating_add(1));
        let due = std::mem::replace(&mut self.wakes, later);
        due.into_values()
            .flatten()
            .filter(|&entity| world.is_alive(entity) && self.active.insert(entity))
            .count()
    }

    /// Removes entities that no longer exist from the set; returns how many remain active.
    pub fn retain_alive(&mut self, world: &World) -> usize {
        self.active.retain(|&e| world.is_alive(e));
        self.active.len()
    }
}

#[cfg(test)]
mod tests {
    use atlas_ecs::{Entity, World};

    use super::ActiveSet;

    fn entities(n: usize) -> (World, Vec<Entity>) {
        let mut world = World::new();
        let ids = world.spawn_batch((0..n).map(|i| (i as u32,))).unwrap();
        (world, ids)
    }

    #[test]
    fn activate_and_deactivate_report_changes() {
        let (_, e) = entities(2);
        let mut set = ActiveSet::new();
        assert!(set.activate(e[0]));
        assert!(!set.activate(e[0]));
        assert!(set.contains(e[0]));
        assert_eq!(set.len(), 1);
        assert!(set.deactivate(e[0]));
        assert!(!set.deactivate(e[0]));
        assert!(set.is_empty());
    }

    #[test]
    fn iteration_is_sorted_whatever_the_insertion_order() {
        let (_, e) = entities(5);
        let mut a = ActiveSet::new();
        let mut b = ActiveSet::new();
        for id in [e[3], e[0], e[4], e[1]] {
            a.activate(id);
        }
        for id in [e[1], e[4], e[0], e[3]] {
            b.activate(id);
        }
        let order: Vec<_> = a.iter().collect();
        assert_eq!(order, b.iter().collect::<Vec<_>>());
        assert!(order.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn wake_at_activates_on_its_tick_and_not_before() {
        let (world, e) = entities(1);
        let mut set = ActiveSet::new();
        set.wake_at(5, e[0]);
        assert_eq!(set.advance(4, &world), 0);
        assert!(!set.contains(e[0]));
        assert_eq!(set.advance(5, &world), 1);
        assert!(set.contains(e[0]));
        assert_eq!(set.next_wake(), None);
    }

    #[test]
    fn advance_wakes_everything_due_up_to_that_tick() {
        let (world, e) = entities(3);
        let mut set = ActiveSet::new();
        set.wake_at(2, e[0]);
        set.wake_at(3, e[1]);
        set.wake_at(9, e[2]);
        assert_eq!(set.next_wake(), Some(2));
        assert_eq!(set.advance(3, &world), 2);
        assert_eq!(set.next_wake(), Some(9));
        assert!(set.contains(e[0]) && set.contains(e[1]) && !set.contains(e[2]));
    }

    #[test]
    fn sleep_for_deactivates_and_schedules_the_wake() {
        let (world, e) = entities(1);
        let mut set = ActiveSet::new();
        set.activate(e[0]);
        set.sleep_for(e[0], 10, 4);
        assert!(!set.contains(e[0]));
        assert_eq!(set.next_wake(), Some(14));
        set.advance(13, &world);
        assert!(!set.contains(e[0]));
        set.advance(14, &world);
        assert!(set.contains(e[0]));
    }

    #[test]
    fn dead_entities_are_never_woken_and_can_be_pruned() {
        let (mut world, e) = entities(3);
        let mut set = ActiveSet::new();
        set.activate(e[0]);
        set.activate(e[1]);
        set.wake_at(1, e[2]);
        world.despawn(e[1]);
        world.despawn(e[2]);
        assert_eq!(set.advance(1, &world), 0);
        assert_eq!(set.retain_alive(&world), 1);
        assert_eq!(set.iter().collect::<Vec<_>>(), [e[0]]);
    }

    #[test]
    fn waking_an_already_active_entity_counts_nothing() {
        let (world, e) = entities(1);
        let mut set = ActiveSet::new();
        set.activate(e[0]);
        set.wake_at(1, e[0]);
        assert_eq!(set.advance(1, &world), 0);
        assert_eq!(set.len(), 1);
    }
}
