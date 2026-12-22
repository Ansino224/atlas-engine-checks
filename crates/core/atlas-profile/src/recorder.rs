//! The recorder: a buffer per thread with no lock, one global capture at a time.
//!
//! Each thread writes its events into a `thread_local!` `RefCell` that only it touches. Outside
//! any zone it hands the buffer to the collector through a channel (sending on the standard
//! unbounded channel takes no lock) after a frame mark, when the buffer holds [`HAND_OVER_EVENTS`]
//! events, or when [`HAND_OVER_NS`] passed since its last hand-over; `drain` takes the calling
//! thread's buffer at once, and a thread that ends hands over in its thread-local destructor.
//! The collector's receiver sits behind the only mutex here, which only `start`, `drain` and
//! `stop` take. Safe code only (ADR 0040).
//!
//! So a thread other than the caller of `drain` delivers its last events late: at its next
//! zone, frame mark or end. Handing over at every outermost zone cost 200 ns a zone against
//! 85 ns batched (measured, `measure_the_cost_of_a_zone`).

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;

use atlas_core::{err, Result};

use crate::errors::ALREADY_RUNNING;
use crate::{Event, EventKind, Trace};

/// Whether events are being recorded right now.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Whether a capture exists (set from `start` to `stop`).
static RUNNING: AtomicBool = AtomicBool::new(false);
static CAPACITY: AtomicUsize = AtomicUsize::new(0);
/// Raised by every `start` and `drain`: a thread that sees a new value starts a new buffer.
static GENERATION: AtomicU64 = AtomicU64::new(0);
/// The generation of the `start` of the running capture.
static CAPTURE_START: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static NEXT_THREAD: AtomicU32 = AtomicU32::new(1);
static BASE: OnceLock<Instant> = OnceLock::new();
static CHANNEL: OnceLock<Channel> = OnceLock::new();

/// A thread hands its buffer over once it holds this many events.
const HAND_OVER_EVENTS: usize = 1024; // fixed: a batch of 40 KiB, a few microseconds of zones
/// A thread hands its buffer over when this long passed since its last hand-over.
const HAND_OVER_NS: u64 = 1_000_000; // fixed: one millisecond, so a frame's zones arrive within it

/// Where the threads hand their buffers.
pub(crate) struct Channel {
    send: Sender<Batch>,
    pub(crate) receive: Mutex<Receiver<Batch>>,
}

/// The events one thread recorded in one generation.
pub(crate) struct Batch {
    generation: u64,
    thread: u32,
    name: Arc<str>,
    events: Vec<Event>,
}

pub(crate) fn channel() -> &'static Channel {
    CHANNEL.get_or_init(|| {
        let (send, receive) = mpsc::channel();
        Channel {
            send,
            receive: Mutex::new(receive),
        }
    })
}

/// The buffer of one thread.
struct Local {
    id: u32,
    name: Arc<str>,
    generation: u64,
    /// Zones open on this thread right now.
    depth: u16,
    /// Events recorded in this generation (kept or dropped against the capacity).
    recorded: usize,
    /// When the buffer was last handed over.
    handed_ns: u64,
    /// A frame mark was kept since the last hand-over.
    frame_seen: bool,
    events: Vec<Event>,
}

impl Local {
    fn new() -> Self {
        let id = NEXT_THREAD.fetch_add(1, Ordering::Relaxed);
        let name = std::thread::current()
            .name()
            .map_or_else(|| format!("thread-{id}"), str::to_owned);
        Self {
            id,
            name: name.into(),
            generation: 0,
            depth: 0,
            recorded: 0,
            handed_ns: 0,
            frame_seen: false,
            events: Vec::new(),
        }
    }

    /// Keeps `event`; `now_ns` is its end (for the hand-over interval).
    fn push(&mut self, mut event: Event, now_ns: u64) {
        let generation = GENERATION.load(Ordering::Acquire);
        if self.generation != generation {
            self.flush();
            self.generation = generation;
            self.recorded = 0;
        }
        self.recorded += 1;
        if self.recorded <= CAPACITY.load(Ordering::Relaxed) {
            event.thread = self.id;
            self.events.push(event);
        } else {
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
        self.frame_seen |= matches!(event.kind, EventKind::Frame);
        if self.depth == 0
            && (self.frame_seen
                || self.events.len() >= HAND_OVER_EVENTS
                || now_ns.saturating_sub(self.handed_ns) >= HAND_OVER_NS)
        {
            self.handed_ns = now_ns;
            self.frame_seen = false;
            self.flush();
        }
    }

    fn flush(&mut self) {
        if self.events.is_empty() {
            return;
        }
        let batch = Batch {
            generation: self.generation,
            thread: self.id,
            name: Arc::clone(&self.name),
            events: std::mem::take(&mut self.events),
        };
        // The receiver lives as long as the process: a send cannot fail.
        let _ = channel().send.send(batch);
    }
}

impl Drop for Local {
    fn drop(&mut self) {
        self.flush();
    }
}

thread_local! {
    static LOCAL: RefCell<Local> = RefCell::new(Local::new());
}

/// Runs `f` on this thread's buffer; does nothing while the thread is ending or if the buffer
/// is already borrowed (never the case: nothing here records from inside the recorder).
fn with_local(f: impl FnOnce(&mut Local)) {
    let _ = LOCAL.try_with(|local| {
        if let Ok(mut local) = local.try_borrow_mut() {
            f(&mut local);
        }
    });
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn is_active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

pub(crate) fn now_ns() -> u64 {
    let nanos = BASE.get_or_init(Instant::now).elapsed().as_nanos();
    u64::try_from(nanos).unwrap_or(u64::MAX)
}

/// Opens a zone on this thread and returns its depth (0 for an outermost zone).
pub(crate) fn open_zone() -> u16 {
    let mut depth = 0;
    with_local(|local| {
        depth = local.depth;
        local.depth = local.depth.saturating_add(1);
    });
    depth
}

/// Closes the zone opened at `event.depth`, which ended at `end_ns`, and records it while a
/// capture runs.
pub(crate) fn close_zone(event: Event, end_ns: u64) {
    with_local(|local| {
        local.depth = event.depth;
        if is_active() {
            local.push(event, end_ns);
        }
    });
}

/// Records a counter or frame mark at the current depth of this thread.
pub(crate) fn record(mut event: Event) {
    if !is_active() {
        return;
    }
    with_local(|local| {
        event.depth = local.depth;
        local.push(event, event.start_ns);
    });
}

pub(crate) fn start(events_per_thread: usize) -> Result<()> {
    if RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err(err!(ALREADY_RUNNING));
    }
    BASE.get_or_init(Instant::now);
    let receive = lock(&channel().receive);
    while receive.try_recv().is_ok() {}
    let generation = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    CAPTURE_START.store(generation, Ordering::Release);
    DROPPED.store(0, Ordering::Relaxed);
    CAPACITY.store(events_per_thread, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Release);
    Ok(())
}

/// Everything handed over since the start or the last drain; the next events start new
/// buffers (so the capacity counts per drain).
pub(crate) fn drain() -> Trace {
    with_local(Local::flush);
    let receive = lock(&channel().receive);
    GENERATION.fetch_add(1, Ordering::AcqRel);
    let first = CAPTURE_START.load(Ordering::Acquire);
    let mut events = Vec::new();
    let mut threads: Vec<(u32, String)> = Vec::new();
    while let Ok(mut batch) = receive.try_recv() {
        if batch.generation < first {
            continue;
        }
        if !threads.iter().any(|(id, _)| *id == batch.thread) {
            threads.push((batch.thread, batch.name.to_string()));
        }
        events.append(&mut batch.events);
    }
    threads.sort_by_key(|(id, _)| *id);
    Trace::from_parts(events, DROPPED.swap(0, Ordering::Relaxed), threads)
}

pub(crate) fn stop() -> Trace {
    ACTIVE.store(false, Ordering::Release);
    let trace = drain();
    RUNNING.store(false, Ordering::Release);
    trace
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::{channel, lock};
    use crate::{Capture, EventKind};

    /// The only lock of the recorder belongs to the collector. A thread records while the test
    /// holds it: if recording waited for any lock, the thread would not finish.
    #[test]
    fn recorder_has_no_lock_on_hot_path() {
        let capture = Capture::start(4096).unwrap();
        let held = lock(&channel().receive);
        let (done, finished) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            for i in 0..500_u32 {
                crate::zone!("outer");
                crate::zone!("inner", ());
                crate::counter!("i", i);
            }
            let _ = done.send(());
        });
        let result = finished.recv_timeout(Duration::from_secs(20));
        drop(held);
        assert!(result.is_ok(), "recording waited for the collector lock");
        worker.join().unwrap();
        let trace = capture.finish();
        let zones = trace
            .events()
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Zone { .. }))
            .count();
        assert_eq!(zones, 1000);
    }
}
