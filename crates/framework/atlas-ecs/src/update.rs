//! A parallel query over the changed chunks that marks only the chunks it wrote.
//!
//! The other queries mark a column as soon as they lend it with `&mut`, so a system that looks
//! at a chunk and finds nothing to write still tells every reader of the change marks that it
//! changed. Here the closure says whether it wrote.

use std::any::TypeId;

use atlas_core::Result;
use atlas_jobs::JobSystem;

use crate::component::Component;
use crate::enable::{for_each_run, masks};
use crate::entity::Entity;
use crate::query::{check_distinct, Query};
use crate::world::World;

impl World {
    /// Runs `f` across the threads of `jobs` on the chunks whose `C` column changed at tick
    /// `since` or later (0: every chunk that has it), and marks the columns asked for with
    /// `&mut` as modified only in the chunks where `f` said that it wrote. `f` gives that and an
    /// output; the outputs come back in chunk order, whatever the threads. A chunk with disabled
    /// components is given as one call per run of enabled rows, and is marked when any of them
    /// wrote. A write that `f` does not tell is seen by no reader of the marks.
    ///
    /// # Errors
    /// If the query requests the same component more than once.
    pub fn par_update_chunks_changed<Q: Query, C: Component, T: Send>(
        &mut self,
        jobs: &JobSystem,
        since: u64,
        f: impl Fn(&[Entity], Q::Slices<'_>) -> (bool, T) + Sync,
    ) -> Result<Vec<T>> {
        let wanted = Q::component_ids();
        check_distinct(&wanted, &Q::component_names())?;
        let mutable = Q::mutability();
        let masks = masks(&self.disabled, &wanted);
        let tick = self.tick;
        // The columns `f` may write, by archetype, and the marks of each chunk visited with the
        // place of its archetype in that list.
        let mut written: Vec<Vec<usize>> = Vec::new();
        let mut marks: Vec<(usize, &mut [u64])> = Vec::new();
        let mut work = Vec::new();
        for arch in &mut self.archetypes {
            let Some(indices) = wanted
                .iter()
                .map(|id| arch.column_index(*id))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let Some(watched) = arch.column_index(TypeId::of::<C>()) else {
                continue;
            };
            let columns = indices.iter().zip(&mutable);
            written.push(columns.filter(|(_, m)| **m).map(|(c, _)| *c).collect());
            for chunk in &mut arch.chunks {
                if chunk.entities.is_empty() || chunk.changed[watched] < since {
                    continue;
                }
                let Some(slices) = Q::fetch(&mut chunk.columns, &indices) else {
                    continue;
                };
                let place = marks.len();
                marks.push((written.len() - 1, chunk.changed.as_mut_slice()));
                for_each_run::<Q>(&chunk.entities, slices, &masks, &mut |entities, slices| {
                    work.push((place, Some((entities, slices)), None));
                });
            }
        }
        jobs.parallel_for_each_mut(&mut work, |(_, item, output)| {
            if let Some((entities, slices)) = item.take() {
                *output = Some(f(entities, slices));
            }
        });
        let mut outputs = Vec::with_capacity(work.len());
        for (place, _, output) in work {
            let Some((wrote, output)) = output else {
                continue;
            };
            if wrote {
                let (columns, changed) = &mut marks[place];
                for &column in &written[*columns] {
                    changed[column] = tick;
                }
            }
            outputs.push(output);
        }
        Ok(outputs)
    }
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
