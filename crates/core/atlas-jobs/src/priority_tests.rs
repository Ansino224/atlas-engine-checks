//! Priorities of queued tasks: order of starting, promotion by the waiter, results and graphs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use proptest::prelude::*;

use crate::{Background, JobSystem, Perturbation, Priority, TaskGraph, Ticket};

/// Holds the only worker of a one-thread lane until the sender fires.
fn hold_worker(lane: &Background) -> (Ticket<()>, mpsc::Sender<()>) {
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let blocker = lane.submit(move || {
        started_tx.send(()).unwrap();
        release_rx.recv().unwrap();
    });
    started_rx.recv().unwrap();
    (blocker, release_tx)
}

/// How long a test spins for the tasks before it calls the lane hung: a guard against a hang
/// only, never a speed claim (three agents' builds stretched short guards past, 2026-12-06).
const HANG: Duration = Duration::from_mins(5);

/// Nobody waits for the tickets, so the worker alone decides the order (waiting would promote).
fn wait_until_done<T>(tickets: &[Ticket<T>]) {
    let started = Instant::now();
    while !tickets.iter().all(Ticket::is_done) {
        assert!(started.elapsed() < HANG, "stuck");
        thread::yield_now();
    }
}

/// With the worker held, submits each `(priority, label)` in turn, releases the worker and
/// returns the labels in the order the tasks started.
fn start_order(items: &[(Priority, u32)]) -> Vec<u32> {
    let lane = Background::new(1).unwrap();
    let (blocker, release) = hold_worker(&lane);
    let log = Arc::new(Mutex::new(Vec::new()));
    let tickets: Vec<_> = items
        .iter()
        .map(|&(priority, label)| {
            let log = Arc::clone(&log);
            lane.submit_with_priority(priority, move || log.lock().unwrap().push(label))
        })
        .collect();
    release.send(()).unwrap();
    wait_until_done(&tickets);
    blocker.wait().unwrap();
    let order = log.lock().unwrap().clone();
    order
}

fn rank(priority: Priority) -> u8 {
    match priority {
        Priority::High => 0,
        Priority::Normal => 1,
        Priority::Low => 2,
    }
}

fn priority_of(pick: u8) -> Priority {
    match pick % 3 {
        0 => Priority::High,
        1 => Priority::Normal,
        _ => Priority::Low,
    }
}

#[test]
fn higher_priority_starts_before_lower_when_queued() {
    assert_eq!(
        start_order(&[
            (Priority::Low, 1),
            (Priority::Normal, 2),
            (Priority::High, 3)
        ]),
        [3, 2, 1]
    );
}

#[test]
fn equal_priority_keeps_submission_order() {
    let items = [
        (Priority::Normal, 1),
        (Priority::High, 2),
        (Priority::Low, 3),
        (Priority::High, 4),
        (Priority::Normal, 5),
        (Priority::Low, 6),
        (Priority::High, 7),
    ];
    assert_eq!(start_order(&items), [2, 4, 7, 1, 5, 3, 6]);
}

#[test]
fn default_priority_is_normal_and_old_calls_behave_as_before() {
    assert_eq!(Priority::default(), Priority::Normal);
    let lane = Background::new(1).unwrap();
    let (blocker, release) = hold_worker(&lane);
    let log = Arc::new(Mutex::new(Vec::new()));
    let push = |label: u32| {
        let log = Arc::clone(&log);
        move || log.lock().unwrap().push(label)
    };
    // A plain `submit` is Normal: it queues behind a High and in front of a Low.
    let tickets = [
        lane.submit(push(1)),
        lane.submit_with_priority(Priority::High, push(2)),
        lane.submit(push(3)),
        lane.submit_with_priority(Priority::Low, push(4)),
        lane.submit_with_priority(Priority::Normal, push(5)),
    ];
    release.send(()).unwrap();
    wait_until_done(&tickets);
    blocker.wait().unwrap();
    assert_eq!(*log.lock().unwrap(), [2, 1, 3, 5, 4]);
}

#[test]
fn a_waiter_promotes_a_low_priority_task_it_waits_for() {
    let lane = Background::new(1).unwrap();
    let (blocker, release) = hold_worker(&lane);
    let high_started = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&high_started);
    let high = lane.submit_with_priority(Priority::High, move || {
        flag.store(true, Ordering::SeqCst);
    });
    let here = thread::current().id();
    let low = lane.submit_with_priority(Priority::Low, move || thread::current().id());
    let ran_on = low.wait().unwrap();
    assert_eq!(ran_on, here, "promoted: the waiter ran its own task");
    assert!(
        !high_started.load(Ordering::SeqCst),
        "the waiter takes only what it waits for"
    );
    release.send(()).unwrap();
    blocker.wait().unwrap();
    high.wait().unwrap();
}

/// A deterministic hash of one chunk of work, the same on every run.
fn chunk_hash(chunk: u64) -> u64 {
    (chunk * 1000..(chunk + 1) * 1000).fold(0xcbf2_9ce4_8422_2325_u64, |h, x| {
        (h ^ x).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Folds the chunk hashes in chunk order, so the result is defined however they were computed.
fn fold_in_order(hashes: impl Iterator<Item = u64>) -> u64 {
    hashes.fold(0_u64, |acc, h| acc.rotate_left(7) ^ h)
}

/// The same chunks run on a lane with each task at the priority `assign` gives it, every task
/// paused by a perturbation before its work.
fn lane_hash(assign: impl Fn(u64) -> Priority) -> u64 {
    let lane = Background::new(4).unwrap();
    let pause = Perturbation::Delays(11);
    let tickets: Vec<_> = (0..64_u64)
        .map(|chunk| {
            lane.submit_with_priority(assign(chunk), move || {
                thread::sleep(Duration::from_micros(pause.pause_micros(chunk)));
                chunk_hash(chunk)
            })
        })
        .collect();
    fold_in_order(tickets.into_iter().map(|t| t.wait().unwrap()))
}

/// The same chunks run as a task graph with each task at the priority `assign` gives it.
fn graph_hash(assign: impl Fn(u64) -> Priority, perturbation: Perturbation) -> u64 {
    let jobs = JobSystem::with_perturbation(4, perturbation).unwrap();
    let slots: Vec<Mutex<u64>> = (0..64).map(|_| Mutex::new(0)).collect();
    let mut graph = TaskGraph::new();
    for chunk in 0..64_u64 {
        let slot = &slots[chunk as usize];
        graph.add_with_priority(
            move || *slot.lock().unwrap() = chunk_hash(chunk),
            &[],
            assign(chunk),
        );
    }
    graph.run(&jobs);
    fold_in_order(slots.iter().map(|s| *s.lock().unwrap()))
}

#[test]
fn priority_does_not_change_the_result_hash() {
    let reference = lane_hash(|_| Priority::Normal);
    let assignments: [fn(u64) -> Priority; 3] = [
        |_| Priority::High,
        |_| Priority::Low,
        |c| priority_of(Perturbation::Delays(3).pause_micros(c) as u8),
    ];
    for assign in assignments {
        assert_eq!(lane_hash(assign), reference, "lane");
        assert_eq!(
            graph_hash(assign, Perturbation::None),
            graph_hash(|_| Priority::Normal, Perturbation::None),
            "graph"
        );
        assert_eq!(
            graph_hash(assign, Perturbation::Reverse),
            graph_hash(|_| Priority::Normal, Perturbation::None),
            "graph, reversed"
        );
    }
}

#[test]
fn priorities_with_one_worker_run_in_priority_order() {
    let items: Vec<(Priority, u32)> = [1_u8, 0, 2, 2, 1, 0, 0, 2]
        .iter()
        .enumerate()
        .map(|(i, &p)| (priority_of(p), i as u32))
        .collect();
    assert_eq!(start_order(&items), [1, 5, 6, 0, 4, 2, 3, 7]);
}

#[test]
fn on_one_thread_ready_graph_tasks_start_in_priority_order() {
    let jobs = JobSystem::new(1).unwrap();
    let log = Mutex::new(Vec::new());
    let mut g = TaskGraph::new();
    let priorities = [
        Priority::Low,
        Priority::Normal,
        Priority::High,
        Priority::Low,
        Priority::High,
    ];
    for (i, priority) in priorities.into_iter().enumerate() {
        let log = &log;
        g.add_with_priority(move || log.lock().unwrap().push(i), &[], priority);
    }
    g.run(&jobs);
    assert_eq!(log.into_inner().unwrap(), [2, 4, 1, 0, 3]);
}

#[test]
fn a_graph_respects_dependencies_whatever_the_priorities() {
    for perturbation in [Perturbation::None, Perturbation::Reverse] {
        let jobs = JobSystem::with_perturbation(4, perturbation).unwrap();
        let log = Mutex::new(Vec::new());
        let mut g = TaskGraph::new();
        let a = g.add_with_priority(|| log.lock().unwrap().push("a"), &[], Priority::Low);
        let b = g.add_with_priority(|| log.lock().unwrap().push("b"), &[a], Priority::High);
        let c = g.add_with_priority(|| log.lock().unwrap().push("c"), &[a], Priority::Low);
        g.add_with_priority(|| log.lock().unwrap().push("d"), &[b, c], Priority::High);
        g.run(&jobs);
        let log = log.into_inner().unwrap();
        assert_eq!((log.len(), log[0], log[3]), (4, "a", "d"));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// For any submissions with any priorities, one worker starts them in the stable sort by
    /// priority: higher first, submission order among equals.
    #[test]
    fn one_worker_starts_queued_tasks_in_the_stable_sort_by_priority(
        picks in proptest::collection::vec(0_u8..3, 0..40),
    ) {
        let items: Vec<(Priority, u32)> = picks
            .iter()
            .enumerate()
            .map(|(i, &p)| (priority_of(p), i as u32))
            .collect();
        let mut expected = items.clone();
        expected.sort_by_key(|&(priority, _)| rank(priority));
        let expected: Vec<u32> = expected.into_iter().map(|(_, label)| label).collect();
        prop_assert_eq!(start_order(&items), expected);
    }
}
