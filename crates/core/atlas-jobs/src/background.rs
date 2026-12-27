//! The background lane: work that may take as long as it likes and must never hold up a tick.
//!
//! Loading, compiling and saving go here, on threads of their own, so the pool that runs the
//! simulation (see [`JobSystem`](crate::JobSystem)) never waits behind them. A queued task starts
//! before every queued task of a lower [`Priority`]; equal priorities start in submission order.
//!
//! **A waiter promotes what it waits for.** [`Ticket::wait`] first tries to take the task itself:
//! if it is still queued, the waiting thread runs it right away instead of sleeping until a
//! worker gets to it. Without that, a frame that needs the result of a queued task would stall
//! behind every task submitted before it, which is the priority inversion Godot's worker pool
//! handles with `_try_promote_low_priority_task`. A task that is already running somewhere is
//! waited for, never run twice.
//!
//! A task that panics gives its waiter an error; the worker and the lane carry on.

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use atlas_core::{AtlasError, Result};

use crate::priority::RANKS;
use crate::Priority;

/// A queued piece of work; it finds out for itself whether anyone took it first.
type Job = Box<dyn FnOnce() + Send>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

enum State<T> {
    Queued(Box<dyn FnOnce() -> T + Send>),
    Running,
    Done(std::thread::Result<T>),
    Taken,
}

/// The place where a task and whoever waits for it meet.
struct Slot<T> {
    state: Mutex<State<T>>,
    ready: Condvar,
}

impl<T> Slot<T> {
    /// Runs the task here if nobody has started it; otherwise does nothing.
    fn run_if_queued(&self) {
        let job = {
            let mut state = lock(&self.state);
            match std::mem::replace(&mut *state, State::Running) {
                State::Queued(job) => Some(job),
                other => {
                    *state = other;
                    None
                }
            }
        };
        if let Some(job) = job {
            let result = catch_unwind(AssertUnwindSafe(job));
            *lock(&self.state) = State::Done(result);
            self.ready.notify_all();
        }
    }
}

/// The result of a task submitted to a [`Background`] lane.
pub struct Ticket<T> {
    slot: Arc<Slot<T>>,
}

impl<T> Ticket<T> {
    /// Returns whether the task has finished (its result can be taken without waiting).
    #[must_use]
    pub fn is_done(&self) -> bool {
        matches!(*lock(&self.slot.state), State::Done(_))
    }

    /// Waits for the task and returns its result. If the task has not started, this thread runs
    /// it now (see the module documentation).
    ///
    /// # Errors
    /// `Internal` if the task panicked.
    pub fn wait(self) -> Result<T> {
        self.slot.run_if_queued();
        let mut state = lock(&self.slot.state);
        loop {
            match std::mem::replace(&mut *state, State::Taken) {
                State::Done(Ok(value)) => return Ok(value),
                State::Done(Err(_)) => {
                    return Err(AtlasError::Internal("a background task panicked".into()));
                }
                other => {
                    *state = other;
                    state = self
                        .slot
                        .ready
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            }
        }
    }
}

struct Queue {
    /// One queue per priority, indexed by [`Priority::rank`].
    jobs: [VecDeque<Job>; RANKS],
    closing: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
}

/// A lane of worker threads for long-running work, separate from the simulation's pool.
pub struct Background {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

impl Background {
    /// Starts a lane with `threads` workers.
    ///
    /// # Errors
    /// `InvalidArgument` if `threads` is 0; `Internal` if a thread cannot be created.
    pub fn new(threads: usize) -> Result<Self> {
        if threads == 0 {
            return Err(AtlasError::InvalidArgument("threads must be > 0".into()));
        }
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue {
                jobs: std::array::from_fn(|_| VecDeque::new()),
                closing: false,
            }),
            wake: Condvar::new(),
        });
        let mut lane = Self {
            shared: Arc::clone(&shared),
            workers: Vec::with_capacity(threads),
        };
        for index in 0..threads {
            let shared = Arc::clone(&shared);
            let worker = std::thread::Builder::new()
                .name(format!("atlas-background-{index}"))
                .spawn(move || work(&shared))
                .map_err(|e| AtlasError::Internal(e.to_string()))?;
            lane.workers.push(worker);
        }
        Ok(lane)
    }

    /// Queues a task at `Priority::Normal` and returns the ticket to wait for its result.
    pub fn submit<T: Send + 'static>(
        &self,
        task: impl FnOnce() -> T + Send + 'static,
    ) -> Ticket<T> {
        self.submit_with_priority(Priority::Normal, task)
    }

    /// Queues a task at the given priority (see [`Priority`]) and returns the ticket to wait for
    /// its result.
    pub fn submit_with_priority<T: Send + 'static>(
        &self,
        priority: Priority,
        task: impl FnOnce() -> T + Send + 'static,
    ) -> Ticket<T> {
        self.submit_then(priority, task, || {})
    }

    /// [`Background::submit_with_priority`], and a worker calls `then` once the result is there
    /// ([`Ticket::is_done`]), also when the task panicked: what wakes who does not wait for it.
    pub fn submit_then<T: Send + 'static>(
        &self,
        priority: Priority,
        task: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce() + Send + 'static,
    ) -> Ticket<T> {
        let slot = Arc::new(Slot {
            state: Mutex::new(State::Queued(Box::new(task))),
            ready: Condvar::new(),
        });
        let queued = Arc::clone(&slot);
        lock(&self.shared.queue).jobs[priority.rank()].push_back(Box::new(move || {
            queued.run_if_queued();
            let _ = catch_unwind(AssertUnwindSafe(then));
        }));
        self.shared.wake.notify_one();
        Ticket { slot }
    }

    /// Number of tasks waiting for a worker. A task taken by a waiter still counts until a
    /// worker reaches its place in the queue, where it finds nothing to do.
    #[must_use]
    pub fn queued(&self) -> usize {
        lock(&self.shared.queue)
            .jobs
            .iter()
            .map(VecDeque::len)
            .sum()
    }
}

impl Background {
    /// Stops the lane without waiting for it: what is queued is dropped, and a task that runs
    /// ends on its own thread, which nobody joins. For a lane whose results nobody wants any
    /// more (a run that closes while a file is read): the process may end while it runs. A
    /// ticket of a dropped task still gives its result to a waiter, which runs it.
    pub fn let_go(mut self) {
        {
            let mut queue = lock(&self.shared.queue);
            queue.closing = true;
            queue.jobs.iter_mut().for_each(VecDeque::clear);
        }
        self.shared.wake.notify_all();
        self.workers.clear();
    }
}

impl Drop for Background {
    /// Finishes what is queued, then stops the workers.
    fn drop(&mut self) {
        lock(&self.shared.queue).closing = true;
        self.shared.wake.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn work(shared: &Shared) {
    loop {
        let job = {
            let mut queue = lock(&shared.queue);
            loop {
                if let Some(job) = queue.jobs.iter_mut().find_map(VecDeque::pop_front) {
                    break Some(job);
                }
                if queue.closing {
                    break None;
                }
                queue = shared
                    .wake
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        match job {
            Some(job) => job(),
            None => return,
        }
    }
}
