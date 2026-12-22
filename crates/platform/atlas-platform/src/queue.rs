//! Event queue with coalescing of high-rate events.

use crate::PlatformEvent;

/// Events waiting for the next frame.
///
/// Pointer motion arrives far faster than frames, so consecutive pointer positions collapse to
/// the last one and consecutive raw deltas and scrolls add up. **Discrete events (keys, text,
/// buttons, focus, resize, close) are never dropped or merged**, and relative order is kept: a
/// move before a click stays before the click.
#[derive(Debug, Default)]
pub struct EventQueue {
    events: Vec<PlatformEvent>,
}

impl EventQueue {
    /// Adds an event, merging it with the previous one when they are of the same high-rate kind.
    pub fn push(&mut self, event: PlatformEvent) {
        match (self.events.last_mut(), &event) {
            (
                Some(PlatformEvent::MouseMove { x, y }),
                PlatformEvent::MouseMove { x: nx, y: ny },
            ) => {
                *x = *nx;
                *y = *ny;
            }
            (
                Some(PlatformEvent::MouseDelta { dx, dy }),
                PlatformEvent::MouseDelta { dx: ndx, dy: ndy },
            )
            | (
                Some(PlatformEvent::Scroll { dx, dy }),
                PlatformEvent::Scroll { dx: ndx, dy: ndy },
            ) => {
                *dx += ndx;
                *dy += ndy;
            }
            _ => self.events.push(event),
        }
    }

    /// Removes and returns every queued event in order.
    pub fn take(&mut self) -> Vec<PlatformEvent> {
        std::mem::take(&mut self.events)
    }

    /// Returns the number of queued events.
    #[must_use]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Returns whether no event is queued.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}
