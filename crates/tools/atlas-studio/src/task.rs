//! One piece of work on a thread of its own, so the interface never waits for it (SR-1, T-167): a
//! launch, a check of the project. The interface asks for the result once a frame
//! ([`Task::take`]), and the end of the work wakes the window. Who follows the work or stops it
//! shares its [`Cancel`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;

use atlas_core::Result;

use crate::wake::Wake;

/// Asks a task to end early; the work looks at it where it can stop.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// Asks for the end.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether the end was asked for.
    #[must_use]
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Work on a thread of its own.
#[derive(Debug)]
pub struct Task<T> {
    name: &'static str,
    cancel: Cancel,
    /// Taken with the result.
    result: Option<Receiver<T>>,
    thread: Option<JoinHandle<()>>,
}

/// The end of a thread, however it comes: the channel closes, then the window wakes.
struct End<T> {
    tell: Option<Sender<T>>,
    wake: Wake,
}

impl<T> Drop for End<T> {
    fn drop(&mut self) {
        self.tell = None;
        self.wake.wake();
    }
}

impl<T: Send + 'static> Task<T> {
    /// Starts `work` on a thread called `name`, which calls `wake` at its end.
    ///
    /// # Errors
    /// The system starts no thread.
    pub fn start(
        name: &'static str,
        cancel: Cancel,
        wake: Wake,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<Self> {
        let (tell, result) = mpsc::channel();
        let end = End {
            tell: Some(tell),
            wake,
        };
        let thread = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let value = work();
                if let Some(tell) = &end.tell {
                    let _ = tell.send(value);
                }
                drop(end);
            })?;
        Ok(Self {
            name,
            cancel,
            result: Some(result),
            thread: Some(thread),
        })
    }
}

impl<T> Task<T> {
    /// The result, once, when the work has ended; an error when it stopped before it had one (a
    /// defect of the work). Never waits.
    pub fn take(&mut self) -> Option<Result<T>> {
        let result = match self.result.as_ref()?.try_recv() {
            Ok(value) => Ok(value),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                let why = format!("the task `{}` stopped before its end", self.name);
                Err(std::io::Error::other(why).into())
            }
        };
        self.result = None;
        Some(result)
    }

    /// Asks the work to end early.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl<T> Drop for Task<T> {
    /// Cancels the work and waits for its end, so nothing of it happens after; a result nobody
    /// took is dropped with it.
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
#[path = "task_tests.rs"]
mod tests;
