//! The input router (slice UI-R5): hit testing, pointer events with capture and bubble, focus
//! scopes and keyboard navigation, and the interaction-script harness. No window, no GPU, no
//! closures: the router turns [`InputEvent`]s into [`Action`]s and the host applies them.

mod event;
mod focus;
pub mod harness;
mod hit;
mod keys;
mod pointer;
mod props;
mod router;
pub mod script;

pub use event::{
    Action, Button, Dispatch, EventKind, FocusReason, ImeEvent, InputEvent, Key, KeyEvent,
    Modifiers, Phase, PointerEvent, PointerKind,
};
pub use props::{HitMode, NodeProps};
pub use router::{Hit, InputConfig, InputRouter, NavDir};

#[cfg(test)]
mod focus_tests;
#[cfg(test)]
mod hit_tests;
#[cfg(test)]
mod pointer_tests;
#[cfg(test)]
mod property_tests;
#[cfg(test)]
mod script_tests;
#[cfg(test)]
pub(crate) mod test_support;
