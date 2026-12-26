// fixed-constants: sentinel value
//! Deferred structural changes.

use crate::bundle::Bundle;
use crate::component::Component;
use crate::entity::Entity;
use crate::world::World;

type Command = Box<dyn FnOnce(&mut World) + Send>;

/// A queued command and the sort key of the entity it was issued for.
struct Queued {
    origin: u64,
    command: Command,
}

/// Origin of commands issued without [`Commands::set_origin`]: they sort after every keyed one.
const NO_ORIGIN: u64 = u64::MAX;

/// Queue of structural changes (spawn, despawn, add and remove components) that are applied
/// together and in order, normally after iterating the world.
///
/// Buffers filled by parallel jobs are combined with [`Commands::merge_canonical`], which
/// orders the commands by data (origin entity, then local sequence) and never by thread
/// arrival.
pub struct Commands {
    queue: Vec<Queued>,
    origin: u64,
}

impl Default for Commands {
    fn default() -> Self {
        Self::new()
    }
}

impl Commands {
    /// Creates an empty queue.
    #[must_use]
    pub fn new() -> Self {
        Self {
            queue: Vec::new(),
            origin: NO_ORIGIN,
        }
    }

    /// Declares that the commands queued from now on are issued on behalf of `entity`: when
    /// buffers are merged they sort by the entity (index, then generation), so the result
    /// does not depend on how the entities are split into chunks or stored.
    pub fn set_origin(&mut self, entity: Entity) {
        self.origin = (u64::from(entity.index()) << 32) | u64::from(entity.generation());
    }

    fn push(&mut self, command: Command) {
        self.queue.push(Queued {
            origin: self.origin,
            command,
        });
    }

    /// Number of pending commands.
    #[must_use]
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    /// Returns whether there are no pending commands.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Spawns an entity when the queue is applied.
    pub fn spawn<B: Bundle + Send + 'static>(&mut self, bundle: B) {
        self.push(Box::new(move |world| {
            // A bundle with repeated types is a programming error that `World::spawn` reports.
            drop(world.spawn(bundle));
        }));
    }

    /// Despawns the entity when the queue is applied.
    pub fn despawn(&mut self, entity: Entity) {
        self.push(Box::new(move |world| {
            world.despawn(entity);
        }));
    }

    /// Adds or replaces a component when the queue is applied.
    pub fn insert<T: Component>(&mut self, entity: Entity, value: T) {
        self.push(Box::new(move |world| {
            world.insert(entity, value);
        }));
    }

    /// Removes a component when the queue is applied.
    pub fn remove<T: Component>(&mut self, entity: Entity) {
        self.push(Box::new(move |world| {
            world.remove::<T>(entity);
        }));
    }

    /// Appends the commands of another queue, preserving the order of both.
    pub fn append(&mut self, mut other: Self) {
        self.queue.append(&mut other.queue);
    }

    /// Combines buffers into one in a canonical order: by origin entity, then by position of
    /// the buffer in `buffers`, then by position inside the buffer. Commands without an
    /// origin sort after the keyed ones. When every command has an origin the result is
    /// independent of how the work was split into buffers; otherwise it depends on the order
    /// of `buffers`, which callers must make deterministic (for example chunk order).
    #[must_use]
    pub fn merge_canonical(buffers: Vec<Self>) -> Self {
        let mut all: Vec<(u64, usize, usize, Queued)> = Vec::new();
        for (buffer, commands) in buffers.into_iter().enumerate() {
            for (sequence, queued) in commands.queue.into_iter().enumerate() {
                all.push((queued.origin, buffer, sequence, queued));
            }
        }
        all.sort_unstable_by_key(|(origin, buffer, sequence, _)| (*origin, *buffer, *sequence));
        Self {
            queue: all.into_iter().map(|(_, _, _, queued)| queued).collect(),
            origin: NO_ORIGIN,
        }
    }

    /// Runs all commands in order; those targeting entities that no longer exist are ignored.
    pub fn apply(self, world: &mut World) {
        for queued in self.queue {
            (queued.command)(world);
        }
    }
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
