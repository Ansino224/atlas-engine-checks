//! A task gives its result once, wakes the interface when it ends, says so when its work stopped,
//! and is over when it is dropped.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Instant;

use super::{Cancel, Task};
use crate::play::fakes::HANG;
use crate::wake::Wake;

/// A wake the test can wait for.
fn bell() -> (Wake, mpsc::Receiver<()>) {
    let (ring, rung) = mpsc::channel();
    let wake = Wake::new(move || {
        let _ = ring.send(());
    });
    (wake, rung)
}

#[test]
fn a_task_gives_its_result_once_and_wakes_after_it() {
    let (wake, rung) = bell();
    let (go, wait) = mpsc::channel::<()>();
    let here = std::thread::current().id();
    let work = move || {
        wait.recv().unwrap();
        std::thread::current().id()
    };
    let mut task = Task::start("test task", Cancel::default(), wake, work).unwrap();
    assert!(task.take().is_none(), "still at work");
    assert!(rung.try_recv().is_err(), "nothing to show yet");
    go.send(()).unwrap();
    rung.recv_timeout(HANG).unwrap();
    // The wake came after the result: one look is enough.
    assert_ne!(task.take().unwrap().unwrap(), here);
    assert!(task.take().is_none(), "given once");
}

#[test]
fn a_task_whose_work_stops_is_an_error_and_wakes() {
    let (wake, rung) = bell();
    let stop = || -> u32 { std::panic::resume_unwind(Box::new("stopped")) };
    let mut task = Task::start("test stop", Cancel::default(), wake, stop).unwrap();
    rung.recv_timeout(HANG).unwrap();
    let e = task.take().unwrap().unwrap_err().to_string();
    assert!(e.contains("test stop"), "{e}");
    assert!(task.take().is_none());
}

#[test]
fn a_dropped_task_is_cancelled_and_over() {
    let over = Arc::new(AtomicBool::new(false));
    let (cancel, done) = (Cancel::default(), Arc::clone(&over));
    let seen = cancel.clone();
    let deadline = Instant::now() + HANG;
    let work = move || {
        while !seen.cancelled() && Instant::now() < deadline {
            std::thread::yield_now();
        }
        done.store(seen.cancelled(), Ordering::SeqCst);
    };
    let task = Task::start("test drop", cancel, Wake::default(), work).unwrap();
    drop(task);
    assert!(
        over.load(Ordering::SeqCst),
        "its thread ended before the drop did"
    );
}

/// What a result holds (a process) ends with a task whose result nobody took.
#[test]
fn a_result_nobody_takes_is_dropped_with_its_task() {
    struct Held(Arc<AtomicUsize>);
    impl Drop for Held {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    let drops = Arc::new(AtomicUsize::new(0));
    let (wake, rung) = bell();
    let held = Held(Arc::clone(&drops));
    let task = Task::start("test result", Cancel::default(), wake, move || held).unwrap();
    rung.recv_timeout(HANG).unwrap();
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(task);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}
