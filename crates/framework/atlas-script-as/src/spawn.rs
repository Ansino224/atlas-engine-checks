//! Spawn and despawn of prefabs from scripts (SPN-4, scene-prefabs-and-overrides 11.4), the
//! same in `.as` and Lua:
//!
//! - `spawn("prefab", x, y, z)` asks for the prefab at that place and answers its handle at
//!   once: the [`entity_id`](crate::entity_id) of the first entity the spawn will make, which the
//!   run tells without making it ([`Spawner::next_id`]). An unknown prefab, one past the limit of
//!   a tick or a place that is not finite answers `-1` (the run says why for the first two).
//! - `despawn(id)` asks for the entity and everything under it to go; it answers whether the
//!   request was taken (an id that names no entity then is skipped).
//! - `preload("prefab")` asks for the models and pictures of the prefab before its first spawn,
//!   at once (it changes nothing a tick reads, so a call that fails after it changes nothing
//!   either); a prefab the run does not have is the run's warning (L-runtime-72).
//! - The requests of a call that ends well are carried out right after it, the spawns first in
//!   order, so the next call and the next script see them; a call that fails asks nothing.

use atlas_core::Result;
use atlas_ecs::World;

/// The spawn calls of both script languages.
pub const SPAWN_CALLS: [&str; 3] = ["spawn", "despawn", "preload"]; // fixed: scene-prefabs-and-overrides 11.4 and L-runtime-72

/// A spawn a call asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct SpawnCall {
    /// The prefab's name.
    pub prefab: String,
    /// Where its origin goes.
    pub position: [f64; 3],
    /// The handle the call answered: the id of the first entity the spawn makes.
    pub handle: i64,
}

/// The spawns of a run, as scripts ask for them.
pub trait Spawner {
    /// How many entities a spawn of `prefab` makes, when `queued` spawns are already asked in
    /// this call; `None` for a prefab the run does not have or a spawn past the limit of the
    /// tick, which the spawner reports itself.
    fn size(&self, prefab: &str, queued: usize) -> Option<usize>;
    /// The id the `nth` next entity of the world will have (0 is the next one).
    fn next_id(&self, nth: usize) -> i64;
    /// Carries out the requests of a call that ended well: the spawns in order, then the
    /// despawns.
    ///
    /// # Errors
    /// A spawn that fails (a prefab that does not build); what came before it stays.
    fn carry_out(
        &self,
        world: &mut World,
        spawns: Vec<SpawnCall>,
        despawns: Vec<i64>,
    ) -> Result<()>;
    /// Starts loading the models and pictures of `prefab` (`preload`); a prefab the run does
    /// not have is the run's warning. The default asks for nothing.
    fn preload(&self, prefab: &str) {
        let _ = prefab;
    }
}

/// The spawn requests of one call, sent when it ends well.
#[derive(Debug, Default)]
pub struct SpawnCalls {
    spawns: Vec<SpawnCall>,
    despawns: Vec<i64>,
    /// The entities the spawns asked so far make.
    entities: usize,
}

impl SpawnCalls {
    /// Forgets the requests of a call (one that failed sends none).
    pub fn clear(&mut self) {
        self.spawns.clear();
        self.despawns.clear();
        self.entities = 0;
    }

    /// `spawn(prefab, x, y, z)`: the handle, or `-1`.
    pub fn spawn(&mut self, spawner: Option<&dyn Spawner>, prefab: &str, at: [f64; 3]) -> i64 {
        let Some(spawner) = spawner else {
            return -1;
        };
        if !at.iter().all(|v| v.is_finite()) {
            return -1;
        }
        let Some(size) = spawner.size(prefab, self.spawns.len()) else {
            return -1;
        };
        let handle = if size == 0 {
            -1
        } else {
            spawner.next_id(self.entities)
        };
        self.entities += size;
        self.spawns.push(SpawnCall {
            prefab: prefab.to_owned(),
            position: at,
            handle,
        });
        handle
    }

    /// `despawn(id)`: whether the request was taken.
    pub fn despawn(&mut self, spawner: Option<&dyn Spawner>, id: i64) -> bool {
        if spawner.is_none() || id < 0 {
            return false;
        }
        self.despawns.push(id);
        true
    }

    /// `preload(prefab)`: asked at once (see the module documentation).
    pub fn preload(spawner: Option<&dyn Spawner>, prefab: &str) {
        if let Some(spawner) = spawner {
            spawner.preload(prefab);
        }
    }

    /// Carries out the requests of a call that ended well.
    ///
    /// # Errors
    /// The error of [`Spawner::carry_out`].
    pub fn send(&mut self, spawner: Option<&dyn Spawner>, world: &mut World) -> Result<()> {
        let spawns = std::mem::take(&mut self.spawns);
        let despawns = std::mem::take(&mut self.despawns);
        self.entities = 0;
        match spawner {
            Some(spawner) if !(spawns.is_empty() && despawns.is_empty()) => {
                spawner.carry_out(world, spawns, despawns)
            }
            _ => Ok(()),
        }
    }
}
