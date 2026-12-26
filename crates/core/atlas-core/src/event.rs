//! Typed event queue.

/// Queue of events of one type: sent during a step and consumed afterwards.
#[derive(Debug)]
pub struct EventQueue<T> {
    events: Vec<T>,
}

impl<T> Default for EventQueue<T> {
    fn default() -> Self {
        Self { events: Vec::new() }
    }
}

impl<T> EventQueue<T> {
    /// Creates an empty queue.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends an event.
    pub fn send(&mut self, event: T) {
        self.events.push(event);
    }

    /// Iterates over the events without consuming them.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.events.iter()
    }

    /// Consumes and returns all events in send order.
    pub fn drain(&mut self) -> impl Iterator<Item = T> + '_ {
        self.events.drain(..)
    }

    /// Returns the number of pending events.
    #[must_use]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Returns whether there are no pending events.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Discards all events.
    pub fn clear(&mut self) {
        self.events.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::EventQueue;

    #[test]
    fn send_iter_drain_clear() {
        let mut q = EventQueue::new();
        assert!(q.is_empty());
        q.send(1);
        q.send(2);
        assert_eq!(q.len(), 2);
        assert_eq!(q.iter().copied().collect::<Vec<_>>(), [1, 2]);
        assert_eq!(q.drain().collect::<Vec<_>>(), [1, 2]);
        assert!(q.is_empty());
        q.send(3);
        q.clear();
        assert!(q.is_empty());
    }
}
