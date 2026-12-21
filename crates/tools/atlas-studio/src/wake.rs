//! Ends the rest of the interface's loop from another thread: a frame of a run arrived, a
//! background task has something to show. With no window nothing is woken (a script runs every
//! frame).

use std::sync::Arc;

/// Asks for a frame soon, from any thread. Cheap to clone; the default asks nobody.
#[derive(Clone, Default)]
pub struct Wake(Option<Arc<dyn Fn() + Send + Sync>>);

impl Wake {
    /// A wake that calls `ask`.
    #[must_use]
    pub fn new(ask: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(ask)))
    }

    /// Asks for a frame.
    pub fn wake(&self) {
        if let Some(ask) = &self.0 {
            ask();
        }
    }
}

impl std::fmt::Debug for Wake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Wake").field(&self.0.is_some()).finish()
    }
}
