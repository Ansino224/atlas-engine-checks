//! The command bridge and the shortcut dispatcher (slice UI-R6): the `when` language, key
//! chords, the layered binding table, the dispatcher with two-step chords, the route that
//! offers a key to the focused widget, then the dispatcher, then the router, and the bridge
//! from `Action::Command` to the command registry behind two narrow traits.

mod bindings;
mod bridge;
mod catalog;
mod chord;
mod route;
mod shortcuts;
mod when;

pub use bindings::{Binding, BindingTable, Conflict, ConflictKind, Layer, Resolution, SCOPE_KEY};
pub use bridge::{CommandBridge, CommandResult};
pub use catalog::{
    Availability, CommandCatalog, CommandInfo, CommandSink, CommandTable, RegistryCatalog,
    RegistrySink,
};
pub use chord::{Chord, CodeMap, Sequence, MAX_STEPS};
pub use route::route_key;
pub use shortcuts::{KeyOutcome, Shortcuts, DEFAULT_TIMEOUT_MS};
pub use when::{Context, Value as ContextValue, When};

#[cfg(test)]
mod bindings_tests;
#[cfg(test)]
mod bridge_tests;
#[cfg(test)]
mod chord_tests;
#[cfg(test)]
mod shortcuts_tests;
#[cfg(test)]
mod when_tests;
