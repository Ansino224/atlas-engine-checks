//! The fixed order of the systems, resolved once.
//!
//! Systems say what must come before or after what (`before`, `after`, and the weak forms that
//! are ignored when the other system is not registered) and which data they read
//! and write. [`build`] turns that into **one order** that does not change between runs, ticks or
//! thread counts: a topological sort in which, among the systems that are ready to run, the one
//! with the highest priority goes first and ties keep registration order. The order has a hash,
//! so a change to it is a visible event (the determinism harness compares it between runs).
//!
//! Two systems *conflict* when one writes data the other reads or writes. If nothing orders them
//! (directly or through a chain), the order between them is an accident of registration and
//! priority; [`Schedule::ambiguities`] lists those pairs so the accident can be turned into a
//! constraint. Access is declared, not verified: a system that touches data it did not declare
//! is not caught here.
//!
//! [`Schedule::stages`] groups the systems into **stages**: inside one stage no two systems
//! conflict and none is ordered before another, so a stage can run its systems in any interleaving
//! with the result of the sequential order. A system that declares no access at all is treated as
//! touching everything and gets a stage of its own.

use std::any::TypeId;
use std::collections::BTreeSet;

use atlas_core::{err, Result};
use atlas_math::fnv1a64;

use crate::errors::{GROUP_CYCLE, SCHEDULE_CYCLE, UNKNOWN_SYSTEM};
use crate::system::Name;

/// A declared piece of data a system reads or writes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Access {
    pub(crate) id: TypeId,
    pub(crate) name: &'static str,
}

/// What the scheduler needs to know about one system.
pub(crate) struct Node<'a> {
    pub(crate) name: &'a Name,
    pub(crate) priority: i32,
    pub(crate) before: &'a [Name],
    pub(crate) after: &'a [Name],
    pub(crate) before_weak: &'a [Name],
    pub(crate) after_weak: &'a [Name],
    pub(crate) reads: &'a [Access],
    pub(crate) writes: &'a [Access],
    /// Its place is meant: its conflicts are not ambiguities.
    pub(crate) placed: bool,
    /// Index of the group the system is in, if any (resolved by the caller).
    pub(crate) group: Option<usize>,
}

/// What the scheduler needs to know about one group: the indices of the groups it precedes or
/// follows (resolved by the caller).
pub(crate) struct GroupNode<'a> {
    pub(crate) name: &'a str,
    pub(crate) before: Vec<usize>,
    pub(crate) after: Vec<usize>,
}

/// Two systems that conflict on some data and have no order between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ambiguity {
    /// The one registered first.
    pub first: Name,
    /// The one registered second.
    pub second: Name,
    /// Names of the data both touch (at least one of them writes it), sorted.
    pub data: Vec<&'static str>,
}

/// The resolved order of the systems of a simulation.
#[derive(Clone, Debug)]
pub struct Schedule {
    order: Vec<Name>,
    ranks: Vec<usize>,
    stages: Vec<Vec<Name>>,
    stage_numbers: Vec<usize>,
    hash: u64,
    ambiguities: Vec<Ambiguity>,
}

impl Schedule {
    /// System names in the order they run within a tick (when due).
    #[must_use]
    pub fn order(&self) -> &[Name] {
        &self.order
    }

    /// Hash of the order: equal for equal orders, different when the order changes.
    #[must_use]
    pub fn hash(&self) -> u64 {
        self.hash
    }

    /// Pairs of conflicting systems that nothing orders.
    #[must_use]
    pub fn ambiguities(&self) -> &[Ambiguity] {
        &self.ambiguities
    }

    /// Groups of systems that may run at the same time, in the order the groups run. Inside a
    /// group the names keep their order of the sequence. See the module documentation.
    #[must_use]
    pub fn stages(&self) -> &[Vec<Name>] {
        &self.stages
    }

    /// The stage (position in [`Schedule::stages`]) of the system registered at `index`, or
    /// `usize::MAX` if there is no such system.
    #[must_use]
    pub fn stage_of(&self, index: usize) -> usize {
        self.stage_numbers.get(index).copied().unwrap_or(usize::MAX)
    }

    /// Position of the system registered at `index` in the order.
    pub(crate) fn rank(&self, index: usize) -> usize {
        self.ranks.get(index).copied().unwrap_or(usize::MAX)
    }
}

/// Resolves the systems into a schedule.
///
/// # Errors
/// `ATL-SIM-0007` if a constraint names a system that is not registered; `ATL-SIM-0008` if the
/// constraints form a cycle; `ATL-SIM-0013` if the constraints between groups form a cycle.
pub(crate) fn build(nodes: &[Node<'_>], groups: &[GroupNode<'_>]) -> Result<Schedule> {
    let count = nodes.len();
    let group_edges = group_order(groups)?;
    // edges[a] holds every system that must run after a.
    let mut edges: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); count];
    let named =
        |name: &str| -> Vec<usize> { (0..count).filter(|&i| *nodes[i].name == *name).collect() };
    for (index, node) in nodes.iter().enumerate() {
        for other in node.before {
            let targets = named(other);
            if targets.is_empty() {
                return Err(err!(UNKNOWN_SYSTEM, system = node.name, other = other));
            }
            edges[index].extend(targets.into_iter().filter(|&t| t != index));
        }
        // A weak constraint only applies when the other system exists.
        for other in node.before_weak {
            edges[index].extend(named(other).into_iter().filter(|&t| t != index));
        }
        for other in node.after_weak {
            for source in named(other).into_iter().filter(|&s| s != index) {
                edges[source].insert(index);
            }
        }
        for other in node.after {
            let sources = named(other);
            if sources.is_empty() {
                return Err(err!(UNKNOWN_SYSTEM, system = node.name, other = other));
            }
            for source in sources.into_iter().filter(|&s| s != index) {
                edges[source].insert(index);
            }
        }
    }
    // Every member of a group that precedes another group precedes each member of that group.
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); groups.len()];
    for (index, node) in nodes.iter().enumerate() {
        if let Some(group) = node.group {
            members[group].push(index);
        }
    }
    for (group, targets) in group_edges.iter().enumerate() {
        for &other in targets {
            for &a in &members[group] {
                for &b in &members[other] {
                    edges[a].insert(b);
                }
            }
        }
    }

    // Kahn's algorithm; among the ready systems, highest priority first, then registration.
    let mut waiting_on = vec![0_usize; count];
    for targets in &edges {
        for &target in targets {
            waiting_on[target] += 1;
        }
    }
    let mut ready: BTreeSet<(std::cmp::Reverse<i32>, usize)> = (0..count)
        .filter(|&i| waiting_on[i] == 0)
        .map(|i| (std::cmp::Reverse(nodes[i].priority), i))
        .collect();
    let mut sequence = Vec::with_capacity(count);
    while let Some(next) = ready.pop_first() {
        let index = next.1;
        sequence.push(index);
        for &target in &edges[index] {
            waiting_on[target] -= 1;
            if waiting_on[target] == 0 {
                ready.insert((std::cmp::Reverse(nodes[target].priority), target));
            }
        }
    }
    if sequence.len() < count {
        let stuck: Vec<&str> = (0..count)
            .filter(|i| !sequence.contains(i))
            .map(|i| nodes[i].name.as_ref())
            .collect();
        return Err(err!(SCHEDULE_CYCLE, systems = stuck.join(", ")));
    }

    let mut ranks = vec![0; count];
    for (rank, &index) in sequence.iter().enumerate() {
        ranks[index] = rank;
    }
    let order: Vec<Name> = sequence.iter().map(|&i| nodes[i].name.clone()).collect();
    let mut bytes = Vec::new();
    for name in &order {
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(0);
    }
    let reaches = reachability(&edges);
    let (stages, stage_numbers) = build_stages(nodes, &sequence, &reaches);
    Ok(Schedule {
        hash: fnv1a64(&bytes),
        ambiguities: find_ambiguities(nodes, &reaches),
        stages,
        stage_numbers,
        order,
        ranks,
    })
}

/// The edges between groups: `result[g]` holds the groups that must run after `g`. A cycle is
/// `ATL-SIM-0013`, naming the groups that could not be ordered.
fn group_order(groups: &[GroupNode<'_>]) -> Result<Vec<BTreeSet<usize>>> {
    let count = groups.len();
    let mut edges: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); count];
    for (index, group) in groups.iter().enumerate() {
        for &other in &group.before {
            if other != index {
                edges[index].insert(other);
            }
        }
        for &other in &group.after {
            if other != index {
                edges[other].insert(index);
            }
        }
    }
    let mut waiting_on = vec![0_usize; count];
    for targets in &edges {
        for &target in targets {
            waiting_on[target] += 1;
        }
    }
    let mut ready: Vec<usize> = (0..count).filter(|&g| waiting_on[g] == 0).collect();
    let mut resolved = 0;
    while let Some(group) = ready.pop() {
        resolved += 1;
        for &target in &edges[group] {
            waiting_on[target] -= 1;
            if waiting_on[target] == 0 {
                ready.push(target);
            }
        }
    }
    if resolved < count {
        let stuck: Vec<&str> = (0..count)
            .filter(|&g| waiting_on[g] > 0)
            .map(|g| groups[g].name)
            .collect();
        return Err(err!(GROUP_CYCLE, groups = stuck.join(", ")));
    }
    Ok(edges)
}

/// Names of the data two systems fight over: what one writes that the other reads or writes.
fn contested(a: &Node<'_>, b: &Node<'_>) -> Vec<&'static str> {
    let mut data = BTreeSet::new();
    for write in a.writes {
        if b.reads
            .iter()
            .chain(b.writes)
            .any(|other| other.id == write.id)
        {
            data.insert(write.name);
        }
    }
    for write in b.writes {
        if a.reads.iter().any(|other| other.id == write.id) {
            data.insert(write.name);
        }
    }
    data.into_iter().collect()
}

/// `reaches[a][b]`: a is ordered before b, directly or through a chain.
fn reachability(edges: &[BTreeSet<usize>]) -> Vec<Vec<bool>> {
    let count = edges.len();
    let mut reaches: Vec<Vec<bool>> = Vec::with_capacity(count);
    for start in 0..count {
        let mut seen = vec![false; count];
        let mut stack = vec![start];
        while let Some(index) = stack.pop() {
            for &next in &edges[index] {
                if !seen[next] {
                    seen[next] = true;
                    stack.push(next);
                }
            }
        }
        reaches.push(seen);
    }
    reaches
}

/// Level of each system: one more than the highest level among the systems before it in the
/// sequence that it must follow (ordered, conflicting, or either one touches everything).
fn build_stages(
    nodes: &[Node<'_>],
    sequence: &[usize],
    reaches: &[Vec<bool>],
) -> (Vec<Vec<Name>>, Vec<usize>) {
    let blind = |n: &Node<'_>| n.reads.is_empty() && n.writes.is_empty();
    let mut level = vec![0_usize; nodes.len()];
    let mut stages: Vec<Vec<Name>> = Vec::new();
    for (position, &index) in sequence.iter().enumerate() {
        let mut mine = 0;
        for &earlier in &sequence[..position] {
            let follows = reaches[earlier][index]
                || blind(&nodes[earlier])
                || blind(&nodes[index])
                || !contested(&nodes[earlier], &nodes[index]).is_empty();
            if follows {
                mine = mine.max(level[earlier] + 1);
            }
        }
        level[index] = mine;
        if stages.len() <= mine {
            stages.resize_with(mine + 1, Vec::new);
        }
        stages[mine].push(nodes[index].name.clone());
    }
    (stages, level)
}

fn find_ambiguities(nodes: &[Node<'_>], reaches: &[Vec<bool>]) -> Vec<Ambiguity> {
    let count = nodes.len();
    let mut found = Vec::new();
    for a in 0..count {
        for b in a + 1..count {
            if reaches[a][b] || reaches[b][a] || nodes[a].placed || nodes[b].placed {
                continue;
            }
            let data = contested(&nodes[a], &nodes[b]);
            if !data.is_empty() {
                found.push(Ambiguity {
                    first: nodes[a].name.clone(),
                    second: nodes[b].name.clone(),
                    data,
                });
            }
        }
    }
    found
}
