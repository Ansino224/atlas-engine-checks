//! A chunk of a world seen without knowing the component types.
//!
//! Typed queries need the component types at compile time. Tools that work on any world (the
//! world hash, snapshots, inspectors) only have type identifiers; a [`ChunkView`] gives them the
//! entities of one chunk and, for a type identifier, the column as `&dyn Any`, which the caller
//! downcasts to `Vec<T>` when it knows `T`.

use std::any::{Any, TypeId};

use crate::component::Column;
use crate::enable::Disabled;
use crate::entity::Entity;
use crate::lod::SimLod;
use crate::world::World;

/// The place of a chunk in its world: the number of its archetype and of the chunk in it. Both
/// only grow, and an emptied chunk keeps its place, so a key names the same chunk as long as the
/// world is not replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ChunkKey {
    /// The archetype, in creation order.
    pub archetype: usize,
    /// The chunk within the archetype, in creation order.
    pub chunk: usize,
}

/// One chunk: its entities and its columns, row-aligned (row `i` of every column belongs to
/// `entities()[i]`).
#[derive(Clone, Copy)]
pub struct ChunkView<'w> {
    key: ChunkKey,
    lod: SimLod,
    changed: &'w [u64],
    entities: &'w [Entity],
    types: &'w [TypeId],
    columns: &'w [Box<dyn Column>],
    disabled: &'w Disabled,
}

impl<'w> ChunkView<'w> {
    /// The place of the chunk in the world.
    #[must_use]
    pub fn key(&self) -> ChunkKey {
        self.key
    }

    /// The level of detail of every entity of the chunk ([`World::lod_of`]).
    #[must_use]
    pub fn lod(&self) -> SimLod {
        self.lod
    }

    /// The change tick of each column, aligned with [`type_ids`](Self::type_ids): the tick of the
    /// last write through `get_mut` or a mutable query, of the last component turned on or off, or
    /// of the last entity that entered or left the chunk. Nothing marks a chunk without
    /// components, which has no column.
    #[must_use]
    pub fn change_ticks(&self) -> &'w [u64] {
        self.changed
    }

    /// The disabled components of the chunk ([`World::set_enabled`]) as type identifier and row.
    /// The cost is a look-up per row for each type that is disabled on any entity of the world.
    #[must_use]
    pub fn disabled_rows(&self) -> Vec<(TypeId, usize)> {
        let mut rows = Vec::new();
        for &id in self.types {
            if let Some(set) = self.disabled.get(&id) {
                let found = self.entities.iter().enumerate();
                rows.extend(
                    found
                        .filter(|(_, entity)| set.contains(entity))
                        .map(|(row, _)| (id, row)),
                );
            }
        }
        rows
    }

    /// The entities of the chunk, in row order.
    #[must_use]
    pub fn entities(&self) -> &'w [Entity] {
        self.entities
    }

    /// The type identifiers of the columns of this chunk, sorted (the archetype's component
    /// set). Tools use it to find components they have no registration for.
    #[must_use]
    pub fn type_ids(&self) -> &'w [TypeId] {
        self.types
    }

    /// The column that stores the component with this type identifier, as `Vec<T>` behind
    /// `&dyn Any`, or `None` if the archetype has no such component.
    #[must_use]
    pub fn column(&self, id: TypeId) -> Option<&'w dyn Any> {
        let index = self.types.binary_search(&id).ok()?;
        Some(self.columns[index].as_any())
    }

    /// Size of that column in bytes (rows times the size of one value, without what the values own
    /// elsewhere), or `None` if the archetype has no such component.
    #[must_use]
    pub fn column_bytes(&self, id: TypeId) -> Option<usize> {
        let index = self.types.binary_search(&id).ok()?;
        let column = &self.columns[index];
        Some(column.rows() * column.element_size())
    }

    /// Whether the component with this type identifier is disabled on the entity of row `row`
    /// ([`World::set_enabled`]). `false` for an enabled component, a type the chunk does not
    /// store and a row past the end.
    #[must_use]
    pub fn is_disabled(&self, id: TypeId, row: usize) -> bool {
        match (self.disabled.get(&id), self.entities.get(row)) {
            (Some(set), Some(entity)) => set.contains(entity),
            _ => false,
        }
    }
}

impl World {
    /// Calls `f` with a view of every non-empty chunk ([`chunk_views`](Self::chunk_views)).
    pub fn for_each_chunk_view(&self, f: impl FnMut(ChunkView<'_>)) {
        self.chunk_views().for_each(f);
    }

    /// A view of every non-empty chunk. The order depends on how the world is stored (archetypes
    /// in creation order, chunks in fill order), so callers that need a result independent of
    /// storage must combine rows in an order-independent way.
    pub fn chunk_views(&self) -> impl Iterator<Item = ChunkView<'_>> + '_ {
        let archetypes = self.archetypes.iter().enumerate();
        archetypes.flat_map(move |(a, archetype)| {
            let chunks = archetype.chunks.iter().enumerate();
            chunks
                .filter(|(_, chunk)| !chunk.entities.is_empty())
                .map(move |(c, chunk)| ChunkView {
                    key: ChunkKey {
                        archetype: a,
                        chunk: c,
                    },
                    lod: chunk.lod,
                    changed: &chunk.changed,
                    entities: &chunk.entities,
                    types: &archetype.types,
                    columns: &chunk.columns,
                    disabled: &self.disabled,
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::any::TypeId;

    use crate::{ChunkKey, LevelWriter, SimLod, World, CHUNK_CAPACITY};

    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Pos(f64);
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Hp(u32);

    #[test]
    fn every_entity_is_seen_once_across_archetypes_and_chunks() {
        let mut world = World::new();
        let many = 2 * CHUNK_CAPACITY + 5;
        world
            .spawn_batch((0..many).map(|i| (Pos(i as f64),)))
            .unwrap();
        world
            .spawn_batch((0..7_u32).map(|i| (Pos(f64::from(i)), Hp(i))))
            .unwrap();
        let mut seen = Vec::new();
        let mut chunks = 0;
        world.for_each_chunk_view(|view| {
            chunks += 1;
            seen.extend_from_slice(view.entities());
        });
        assert_eq!(seen.len(), many + 7);
        assert!(chunks >= 4, "{chunks} chunks");
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), many + 7, "no entity twice");
    }

    #[test]
    fn a_column_is_row_aligned_with_the_entities_and_downcasts_to_its_type() {
        let mut world = World::new();
        let ids = world
            .spawn_batch((0..10_u32).map(|i| (Pos(f64::from(i) * 1.5), Hp(i))))
            .unwrap();
        let mut checked = 0;
        world.for_each_chunk_view(|view| {
            let positions = view
                .column(TypeId::of::<Pos>())
                .and_then(|c| c.downcast_ref::<Vec<Pos>>())
                .unwrap();
            let health = view
                .column(TypeId::of::<Hp>())
                .and_then(|c| c.downcast_ref::<Vec<Hp>>())
                .unwrap();
            for (row, entity) in view.entities().iter().enumerate() {
                let index = ids.iter().position(|e| e == entity).unwrap();
                assert_eq!(positions[row], Pos(index as f64 * 1.5));
                assert_eq!(health[row], Hp(index as u32));
                assert_eq!(world.get::<Pos>(*entity), Some(&positions[row]));
                checked += 1;
            }
        });
        assert_eq!(checked, 10);
    }

    #[test]
    fn a_column_tells_its_bytes() {
        let mut world = World::new();
        world
            .spawn_batch((0..10_u32).map(|i| (Pos(0.0), Hp(i))))
            .unwrap();
        world.for_each_chunk_view(|view| {
            assert_eq!(view.column_bytes(TypeId::of::<Pos>()), Some(80));
            assert_eq!(view.column_bytes(TypeId::of::<Hp>()), Some(40));
            assert_eq!(view.column_bytes(TypeId::of::<u8>()), None);
        });
    }

    #[test]
    fn a_chunk_lists_the_type_ids_of_its_columns() {
        let mut world = World::new();
        world.spawn((Pos(1.0), Hp(2))).unwrap();
        world.for_each_chunk_view(|view| {
            let ids = view.type_ids();
            assert_eq!(ids.len(), 2);
            assert!(ids.contains(&TypeId::of::<Pos>()) && ids.contains(&TypeId::of::<Hp>()));
            assert!(ids.windows(2).all(|w| w[0] < w[1]), "sorted");
        });
    }

    #[test]
    fn a_missing_component_is_none_and_a_wrong_downcast_fails() {
        let mut world = World::new();
        world.spawn((Pos(1.0),)).unwrap();
        world.for_each_chunk_view(|view| {
            assert!(view.column(TypeId::of::<Hp>()).is_none());
            let column = view.column(TypeId::of::<Pos>()).unwrap();
            assert!(column.downcast_ref::<Vec<Hp>>().is_none());
        });
    }

    #[test]
    fn an_empty_world_and_emptied_chunks_yield_nothing() {
        let mut world = World::new();
        world.for_each_chunk_view(|_| panic!("no chunks in an empty world"));
        let e = world.spawn((Pos(1.0),)).unwrap();
        world.despawn(e);
        world.for_each_chunk_view(|_| panic!("the emptied chunk is skipped"));
    }
    #[test]
    fn chunk_view_key_and_change_ticks() {
        let mut world = World::new();
        let ids = world
            .spawn_batch((0..=CHUNK_CAPACITY).map(|i| (Pos(i as f64), Hp(1))))
            .unwrap();
        world.spawn((Pos(0.5),)).unwrap();
        world.set_tick(4);
        world.get_mut::<Hp>(ids[CHUNK_CAPACITY]).unwrap().0 = 2;
        let read = |world: &World| {
            let mut chunks = Vec::new();
            world.for_each_chunk_view(|view| {
                assert_eq!(view.change_ticks().len(), view.type_ids().len());
                let tick = |id| {
                    let column = view.type_ids().binary_search(&id).ok()?;
                    Some(view.change_ticks()[column])
                };
                let ticks = (tick(TypeId::of::<Pos>()), tick(TypeId::of::<Hp>()));
                chunks.push((view.key(), ticks));
            });
            chunks
        };
        let key = |archetype, chunk| ChunkKey { archetype, chunk };
        assert_eq!(
            read(&world),
            [
                (key(0, 0), (Some(0), Some(0))),
                (key(0, 1), (Some(0), Some(4))),
                (key(1, 0), (Some(0), None)),
            ]
        );
        // An emptied chunk is skipped and the keys of the others stay.
        for id in &ids[..CHUNK_CAPACITY] {
            world.despawn(*id);
        }
        let keys: Vec<ChunkKey> = read(&world).iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, [key(0, 1), key(1, 0)]);
    }

    #[test]
    fn a_chunk_says_the_level_of_its_entities() {
        let mut world = World::new();
        for level in SimLod::ALL {
            let entity = world.spawn((Pos(0.0),)).unwrap();
            world.set_lod(&LevelWriter::claim(), entity, level);
        }
        let mut seen = Vec::new();
        for view in world.chunk_views() {
            for entity in view.entities() {
                assert_eq!(world.lod_of(*entity), Some(view.lod()));
                seen.push(view.lod().index());
            }
        }
        seen.sort_unstable();
        assert_eq!(seen, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn a_chunk_lists_its_disabled_rows() {
        let mut world = World::new();
        let ids = world
            .spawn_batch((0..5_u32).map(|i| (Pos(0.0), Hp(i))))
            .unwrap();
        let other = world.spawn((Hp(9),)).unwrap();
        let read = |world: &World| {
            let mut chunks = Vec::new();
            world.for_each_chunk_view(|view| {
                let mut rows = view.disabled_rows();
                rows.sort_unstable();
                chunks.push(rows);
            });
            chunks
        };
        assert_eq!(read(&world), [vec![], vec![]]);
        world.set_enabled::<Hp>(ids[1], false);
        world.set_enabled::<Hp>(ids[4], false);
        world.set_enabled::<Pos>(ids[4], false);
        world.set_enabled::<Hp>(other, false);
        let (pos, hp) = (TypeId::of::<Pos>(), TypeId::of::<Hp>());
        let mut first = vec![(hp, 1), (hp, 4), (pos, 4)];
        first.sort_unstable();
        assert_eq!(read(&world), [first, vec![(hp, 0)]]);
    }
}
