//! Input actions: what the user means, separate from the device that said it.
//!
//! Game code asks "is `jump` pressed?" or "what is the value of `look_x`?", never "is the space
//! bar down?". An [`ActionMap`] binds actions to keys, mouse buttons, key pairs (an axis made of
//! two keys), mouse motion and scrolling; **contexts** stack (gameplay under a menu) and a
//! context can block the ones below it. [`Input`] turns the raw [`atlas_platform::InputState`]
//! of each frame into per-action values and edges.
//!
//! For a simulation, [`Input::sample_tick`] turns the frames since the previous fixed tick into a
//! [`TickInput`]: plain data the systems of the tick read, the same on every machine, and what a
//! recording stores so a replay sees the same input. An [`InputMap`] is the project's setup as
//! data, its bindings written as text ([`binding_text`]); [`Input::rebind`] remaps at run time.
//!
//! Two properties make it safe to use from both loops of an engine:
//!
//! - **Edges are not lost.** An action is *down* while any of its bindings is active, so
//!   releasing one of two keys bound to it does not release it; a key pressed and released inside
//!   one frame still produces one press and one release; focus loss releases everything.
//! - **`just_pressed` is right in either loop.** The render-frame view ([`Input::just_pressed`])
//!   is valid for the frame; the fixed-step view ([`Input::fixed_just_pressed`]) shows an edge
//!   on the first fixed tick after it happened and on no other, whether the frame ran no tick,
//!   one tick or several. Edges that fall between two ticks collapse into "a press happened"
//!   and "a release happened"; none is lost.
//!
//! ```
//! use atlas_input::{ActionMap, Binding, InputBuilder};
//! use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};
//!
//! let map = ActionMap::new()
//!     .bind("jump", Binding::Key(Key::Space))
//!     .bind("jump", Binding::Key(Key::Char('W')));
//! let mut input = InputBuilder::new().context("gameplay", map, false).build().unwrap();
//! input.activate("gameplay").unwrap();
//! let jump = input.id("jump").unwrap();
//!
//! let mut raw = InputState::default();
//! raw.begin_frame();
//! raw.apply(&PlatformEvent::Key { key: Key::Space, state: ButtonState::Pressed, repeat: false });
//! input.update(&raw);
//! assert!(input.down(jump) && input.just_pressed(jump));
//! ```

mod action;
pub mod binding_text;
pub mod deadzone;
pub mod errors;
mod input;
mod map;
mod sampling;
mod tick;

pub use action::{ActionDef, ActionId, ActionMap, Axis, Binding};
pub use input::{Input, InputBuilder};
pub use map::{ContextDef, InputMap, VectorDef};
pub use tick::{ActionSample, TickInput};

#[cfg(test)]
mod game_tests;
