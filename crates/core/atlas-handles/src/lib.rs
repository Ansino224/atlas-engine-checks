//! Generational handles and the table that owns what they point to.
//!
//! A [`Handle`] is a small `Copy` value (32-bit slot index plus 32-bit generation) typed by what
//! it refers to. A [`HandleTable`] hands them out in O(1), frees them in O(1) and **bumps the
//! slot's generation on free**, so a handle kept after its object was released is rejected
//! instead of silently reaching whatever reuses the slot. Generations are per slot (not a global
//! counter), so the result depends only on the sequence of operations, never on thread timing.
//!
//! Slots have two states before they hold a value: *reserved* (the handle exists, the value does
//! not yet) and *occupied*. That lets an id be given out before its object is built, which is how
//! commands that create resources can return a handle immediately.
//!
//! ```
//! use atlas_handles::HandleTable;
//!
//! let mut table = HandleTable::new("textures");
//! let a = table.create("sky");
//! assert_eq!(table.get(a), Some(&"sky"));
//! table.remove(a).unwrap();
//! assert_eq!(table.get(a), None); // stale handle: rejected, not reused
//! let b = table.create("grass"); // the slot is reused with a new generation
//! assert_eq!(a.index(), b.index());
//! assert_ne!(a, b);
//! table.remove(b).unwrap();
//! table.finish().unwrap(); // nothing leaked
//! ```

mod concurrent;
pub mod errors;
mod handle;
mod table;

pub use concurrent::ConcurrentHandleTable;
pub use handle::Handle;
pub use table::{HandleTable, LeakReport};
