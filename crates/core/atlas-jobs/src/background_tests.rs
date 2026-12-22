//! Tests of the background lane: order, promotion by the waiter, exactly-once, panics, shutdown.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use crate::{Background, Priority, Ticket};

/// How long a test spins for a task before it calls the lane hung: a guard against a hang only,
/// never a speed claim (three agents' builds stretched 20 s and 30 s guards past, 2026-12-06).
const HANG: Duration = Duration::from_mins(5);

fn lane(threads: usize) -> Background {
    Background::new(threads).unwrap()
}

/// Yields until `done` without waiting on a ticket (waiting would promote); fails after [`HANG`].
#[track_caller]
fn spin_until(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < HANG, "{what}");
        thread::yield_now();
    }
}

#[test]
fn a_task_runs_on_a_background_thread_and_its_result_comes_back() {
    let lane = lane(1);
    let here = thread::current().id();
    let ticket = lane.submit(|| (thread::current().id(), 6 * 7));
    // Nobody waits until a worker has finished it, so a worker is who ran it.
    spin_until("the task never finished", || ticket.is_done());
    let (ran_on, value) = ticket.wait().unwrap();
    assert_eq!(value, 42);
    assert_ne!(ran_on, here, "a worker ran it");
}

#[test]
fn tasks_start_in_the_order_they_were_submitted() {
    let lane = lane(1);
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let blocker = lane.submit(move || {
        started_tx.send(()).unwrap();
        release_rx.recv().unwrap();
    });
    started_rx.recv().unwrap(); // the worker is busy: everything below queues up
    let log = Arc::new(Mutex::new(Vec::new()));
    let tickets: Vec<_> = (0..20)
        .map(|i| {
            let log = Arc::clone(&log);
            lane.submit(move || log.lock().unwrap().push(i))
        })
        .collect();
    release_tx.send(()).unwrap();
    // Nobody waits for the tasks, so the worker alone decides the order.
    spin_until("stuck", || tickets.iter().all(Ticket::is_done));
    blocker.wait().unwrap();
    assert_eq!(*log.lock().unwrap(), (0..20).collect::<Vec<_>>());
}

/// The one worker is held by a task that waits for a signal; `wait` on a queued task must not
/// wait behind it.
#[test]
fn waiting_on_a_queued_task_runs_it_on_the_waiting_thread() {
    let lane = lane(1);
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let blocker = lane.submit(move || {
        started_tx.send(()).unwrap();
        release_rx.recv().unwrap();
        "blocker done"
    });
    started_rx.recv().unwrap(); // the worker is now busy
    let here = thread::current().id();
    let queued = lane.submit(move || thread::current().id());
    assert_eq!(lane.queued(), 1);
    let ran_on: ThreadId = queued.wait().unwrap();
    assert_eq!(
        ran_on, here,
        "promoted: the waiter did the work instead of blocking"
    );
    assert_eq!(
        lane.queued(),
        1,
        "its place in the queue stays until the worker reaches it and finds nothing to do"
    );
    release_tx.send(()).unwrap();
    assert_eq!(blocker.wait().unwrap(), "blocker done");
}

#[test]
fn a_task_that_is_already_running_is_waited_for_not_run_twice() {
    let lane = lane(1);
    let runs = Arc::new(AtomicUsize::new(0));
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let counter = Arc::clone(&runs);
    let ticket = lane.submit(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        started_tx.send(()).unwrap();
        release_rx.recv().unwrap();
        5
    });
    started_rx.recv().unwrap();
    let releaser = thread::spawn(move || release_tx.send(()).unwrap());
    assert_eq!(ticket.wait().unwrap(), 5);
    releaser.join().unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[test]
fn every_task_runs_exactly_once_whoever_waits_for_it() {
    let lane = Arc::new(lane(3));
    let runs = Arc::new(AtomicUsize::new(0));
    let tickets: Vec<_> = (0..1000)
        .map(|_| {
            let runs = Arc::clone(&runs);
            lane.submit(move || runs.fetch_add(1, Ordering::SeqCst))
        })
        .collect();
    let mut front = tickets;
    let mut back = front.split_off(500);
    back.reverse();
    let waiters = [front, back].map(|mine| {
        thread::spawn(move || {
            for ticket in mine {
                ticket.wait().unwrap();
            }
        })
    });
    for waiter in waiters {
        waiter.join().unwrap();
    }
    assert_eq!(runs.load(Ordering::SeqCst), 1000);
}

#[test]
fn a_panic_is_an_error_for_the_waiter_and_the_lane_keeps_working() {
    let lane = lane(1);
    let bad = lane.submit(|| -> u32 { panic!("boom") });
    let message = bad.wait().unwrap_err().to_string();
    assert!(message.contains("panicked"), "{message}");
    assert_eq!(lane.submit(|| 7).wait().unwrap(), 7);
}

#[test]
fn dropping_the_lane_finishes_what_was_queued() {
    let done = Arc::new(AtomicUsize::new(0));
    {
        let lane = lane(2);
        for _ in 0..50 {
            let done = Arc::clone(&done);
            let _ = lane.submit(move || done.fetch_add(1, Ordering::SeqCst));
        }
    }
    assert_eq!(done.load(Ordering::SeqCst), 50);
}

#[test]
fn a_lane_needs_at_least_one_thread() {
    assert!(Background::new(0).is_err());
}

#[test]
fn a_ticket_says_when_the_task_is_done() {
    let lane = lane(1);
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let ticket = lane.submit(move || release_rx.recv().unwrap());
    assert!(!ticket.is_done());
    release_tx.send(()).unwrap();
    spin_until("the task never finished", || ticket.is_done());
    ticket.wait().unwrap();
}

#[test]
fn an_idle_worker_wakes_up_for_a_new_task_without_anyone_waiting() {
    let lane = lane(1);
    let finish = |ticket: &crate::Ticket<u32>| {
        spin_until("the worker never woke up", || ticket.is_done());
    };
    let first = lane.submit(|| 1);
    finish(&first); // the worker is idle again after this
    let mut results = vec![first.wait().unwrap()];
    // The worker may be asleep or still on its way to sleep: every round lets it fall further
    // behind or catch up, so the wake-up is met at many points of its way down, and no round
    // waits for a time.
    for round in 0..200_u32 {
        for _ in 0..round {
            thread::yield_now();
        }
        let next = lane.submit(move || round + 2);
        finish(&next);
        results.push(next.wait().unwrap());
    }
    assert_eq!(results[..3], [1, 2, 3]);
    assert_eq!(results.len(), 201);
}

#[test]
fn what_follows_a_task_finds_its_result_there() {
    let lane = lane(1);
    for fails in [false, true] {
        let (told, tells) = mpsc::channel();
        let task = move || assert!(!fails, "a task that fails");
        let by = move || told.send(thread::current().id()).unwrap();
        let ticket = lane.submit_then(Priority::Normal, task, by);
        assert_ne!(tells.recv_timeout(HANG).unwrap(), thread::current().id());
        assert!(ticket.is_done(), "told before the result was there");
        assert_eq!(ticket.wait().is_err(), fails);
    }
    // One that panics takes no worker with it.
    let ticket = lane.submit_then(Priority::Normal, || 1, || panic!("a hook that fails"));
    assert_eq!(ticket.wait().unwrap(), 1);
    spin_until("the worker went", {
        let next = lane.submit(|| 2);
        move || next.is_done()
    });
}

#[test]
fn a_lane_let_go_does_not_wait_for_its_running_task_nor_run_the_queued_ones() {
    let lane = lane(1);
    let (started, running) = mpsc::channel();
    let (go, gate) = mpsc::channel::<()>();
    let running_task = lane.submit(move || {
        let _ = started.send(());
        let _ = gate.recv();
    });
    let queued = Arc::new(AtomicUsize::new(0));
    let ran = Arc::clone(&queued);
    let mark = Arc::new(());
    let held = Arc::clone(&mark);
    let _later = lane.submit_then(
        Priority::Normal,
        move || ran.fetch_add(1, Ordering::SeqCst),
        move || drop(held),
    );
    running.recv_timeout(HANG).expect("the task started");
    let (let_go, gone) = mpsc::channel();
    thread::spawn(move || {
        lane.let_go();
        let _ = let_go.send(());
    });
    gone.recv_timeout(HANG)
        .expect("let go returned while its task still ran");
    // The queued job was dropped when the lane was let go: only this test holds its mark.
    assert_eq!(Arc::strong_count(&mark), 1, "the queued job is let go");
    go.send(()).unwrap();
    running_task.wait().unwrap();
    assert_eq!(
        queued.load(Ordering::SeqCst),
        0,
        "what was queued is dropped"
    );
}
