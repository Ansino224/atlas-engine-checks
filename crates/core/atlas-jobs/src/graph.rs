//! Task graph with dependencies.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use crate::{JobSystem, Perturbation, Priority};

type Task<'a> = Box<dyn FnOnce() + Send + 'a>;

/// Identifier of a task within its graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskId(usize);

/// Set of tasks with dependencies; each task runs when its dependencies finish.
#[derive(Default)]
pub struct TaskGraph<'a> {
    tasks: Vec<Task<'a>>,
    deps: Vec<Vec<usize>>,
    ranks: Vec<usize>,
}

struct Shared<'a> {
    tasks: Vec<Mutex<Option<Task<'a>>>>,
    remaining: Vec<AtomicUsize>,
    dependents: Vec<Vec<usize>>,
    ranks: Vec<usize>,
}

impl<'a> TaskGraph<'a> {
    /// Creates an empty graph.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a task that depends on others already added (repeats count once).
    pub fn add(&mut self, task: impl FnOnce() + Send + 'a, deps: &[TaskId]) -> TaskId {
        self.add_with_priority(task, deps, Priority::Normal)
    }

    /// Adds a task at the given priority; among tasks that become ready together, a higher
    /// priority starts first (see [`Priority`]).
    pub fn add_with_priority(
        &mut self,
        task: impl FnOnce() + Send + 'a,
        deps: &[TaskId],
        priority: Priority,
    ) -> TaskId {
        let mut list: Vec<usize> = deps.iter().map(|d| d.0).collect();
        list.sort_unstable();
        list.dedup();
        self.tasks.push(Box::new(task));
        self.deps.push(list);
        self.ranks.push(priority.rank());
        TaskId(self.tasks.len() - 1)
    }

    /// Runs all tasks in the pool and waits for them to finish.
    pub fn run(self, jobs: &JobSystem) {
        let n = self.tasks.len();
        let mut dependents = vec![Vec::new(); n];
        for (i, deps) in self.deps.iter().enumerate() {
            for &d in deps {
                dependents[d].push(i);
            }
        }
        let shared = Shared {
            remaining: self
                .deps
                .iter()
                .map(|d| AtomicUsize::new(d.len()))
                .collect(),
            tasks: self
                .tasks
                .into_iter()
                .map(|t| Mutex::new(Some(t)))
                .collect(),
            dependents,
            ranks: self.ranks,
        };
        let perturbation = jobs.perturbation();
        atlas_profile::zone!("jobs.graph");
        jobs.run(|| {
            rayon::scope(|s| {
                let mut roots: Vec<usize> = (0..n)
                    .filter(|&i| shared.remaining[i].load(Ordering::Acquire) == 0)
                    .collect();
                order_ready(&mut roots, &shared.ranks, perturbation);
                spawn_ready(s, &roots, &shared, perturbation);
            });
        });
    }
}

fn spawn<'s, 'a: 's>(
    scope: &rayon::Scope<'s>,
    id: usize,
    shared: &'s Shared<'a>,
    perturbation: Perturbation,
) {
    scope.spawn(move |s| {
        perturbation.before(id as u64);
        let task = shared.tasks[id]
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(task) = task {
            atlas_profile::zone!("jobs.task", task());
        }
        let mut ready = Vec::new();
        for &next in &shared.dependents[id] {
            if shared.remaining[next].fetch_sub(1, Ordering::AcqRel) == 1 {
                ready.push(next);
            }
        }
        order_ready(&mut ready, &shared.ranks, perturbation);
        spawn_ready(s, &ready, shared, perturbation);
    });
}

/// Puts tasks that are ready together in start order: higher priority first, submission order
/// among equals, and the reverse of that under [`Perturbation::Reverse`].
fn order_ready(ready: &mut [usize], ranks: &[usize], perturbation: Perturbation) {
    ready.sort_by_key(|&i| ranks[i]);
    if perturbation.reversed() {
        ready.reverse();
    }
}

/// Spawns ready tasks so that the first in `ready` starts first where the pool runs its own
/// spawns last-in first-out (rayon does, on one thread): they are pushed in reverse. Other
/// threads then take the lowest priorities from the other end of the queue.
fn spawn_ready<'s, 'a: 's>(
    scope: &rayon::Scope<'s>,
    ready: &[usize],
    shared: &'s Shared<'a>,
    perturbation: Perturbation,
) {
    for &i in ready.iter().rev() {
        spawn(scope, i, shared, perturbation);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::TaskGraph;
    use crate::JobSystem;

    fn jobs() -> JobSystem {
        JobSystem::new(4).unwrap()
    }

    #[test]
    fn empty_graph_runs() {
        TaskGraph::new().run(&jobs());
    }

    #[test]
    fn diamond_respects_dependencies() {
        let log = Mutex::new(Vec::new());
        let mut g = TaskGraph::new();
        let a = g.add(|| log.lock().unwrap().push("a"), &[]);
        let b = g.add(|| log.lock().unwrap().push("b"), &[a]);
        let c = g.add(|| log.lock().unwrap().push("c"), &[a]);
        g.add(|| log.lock().unwrap().push("d"), &[b, c]);
        g.run(&jobs());
        let log = log.into_inner().unwrap();
        assert_eq!(log.len(), 4);
        assert_eq!(log[0], "a");
        assert_eq!(log[3], "d");
    }

    #[test]
    fn every_task_runs_exactly_once_even_with_repeated_dependencies() {
        let count = Mutex::new(0_u32);
        let mut g = TaskGraph::new();
        let root = g.add(|| *count.lock().unwrap() += 1, &[]);
        g.add(|| *count.lock().unwrap() += 1, &[root, root, root]);
        g.run(&jobs());
        assert_eq!(count.into_inner().unwrap(), 2);
    }

    #[test]
    fn wide_graph_completes() {
        let total = Mutex::new(0_usize);
        let mut g = TaskGraph::new();
        let root = g.add(|| {}, &[]);
        let leaves: Vec<_> = (0..200)
            .map(|_| g.add(|| *total.lock().unwrap() += 1, &[root]))
            .collect();
        g.add(|| *total.lock().unwrap() += 1000, &leaves);
        g.run(&jobs());
        assert_eq!(total.into_inner().unwrap(), 1200);
    }
}
