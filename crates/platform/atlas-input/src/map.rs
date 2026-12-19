//! An input map: the contexts, actions, bindings and two-axis values of a project, as data
//! (a project keeps it in an `.atl` document; `atlas-project` reads it). [`InputMap::defaults`]
//! is what a project without one gets.

use atlas_core::Result;
use atlas_platform::{GamepadAxis, GamepadButton, Key};

use crate::action::{ActionMap, Binding};
use crate::input::{Input, InputBuilder};

/// One context of an input map.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextDef {
    /// Its name.
    pub name: String,
    /// Whether it hides the actions it does not define from the contexts below it.
    pub blocks_lower: bool,
    /// Whether it is active when the input is built (active contexts stack in map order).
    pub active: bool,
    /// Its actions and their bindings.
    pub actions: ActionMap,
}

/// A two-axis value made of two actions (`x` and `y`), limited to the unit circle with a
/// circular dead zone (see [`crate::deadzone::circular`]).
#[derive(Clone, Debug, PartialEq)]
pub struct VectorDef {
    /// Its name.
    pub name: String,
    /// The action of the horizontal axis.
    pub x: String,
    /// The action of the vertical axis.
    pub y: String,
    /// The circular dead zone.
    pub deadzone: f64,
}

/// The input setup of a project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputMap {
    /// The contexts, bottom first.
    pub contexts: Vec<ContextDef>,
    /// The two-axis values.
    pub vectors: Vec<VectorDef>,
}

/// The dead zone of the default stick bindings.
const STICK_DEADZONE: f64 = 0.15; // fixed: the usual rest noise of a controller stick

impl InputMap {
    /// The map of a project that has none: one active context `gameplay` with `move_x`
    /// (A and D, the left stick), `move_y` (S and W, the left stick), `jump` (Space, the bottom
    /// face button) and the vector `move` of `move_x` and `move_y`.
    #[must_use]
    pub fn defaults() -> Self {
        let actions = ActionMap::new()
            .bind(
                "move_x",
                Binding::KeyPair {
                    negative: Key::Char('A'),
                    positive: Key::Char('D'),
                },
            )
            .bind(
                "move_x",
                Binding::GamepadAxis {
                    axis: GamepadAxis::LeftX,
                    scale: 1.0,
                },
            )
            .deadzone("move_x", STICK_DEADZONE)
            .bind(
                "move_y",
                Binding::KeyPair {
                    negative: Key::Char('S'),
                    positive: Key::Char('W'),
                },
            )
            .bind(
                "move_y",
                Binding::GamepadAxis {
                    axis: GamepadAxis::LeftY,
                    scale: 1.0,
                },
            )
            .deadzone("move_y", STICK_DEADZONE)
            .bind("jump", Binding::Key(Key::Space))
            .bind("jump", Binding::GamepadButton(GamepadButton::South));
        Self {
            contexts: vec![ContextDef {
                name: "gameplay".into(),
                blocks_lower: false,
                active: true,
                actions,
            }],
            vectors: vec![VectorDef {
                name: "move".into(),
                x: "move_x".into(),
                y: "move_y".into(),
                deadzone: 0.0,
            }],
        }
    }

    /// The input of this map, with its active contexts activated in map order.
    ///
    /// # Errors
    /// `ATL-INPUT-0001` when two contexts share a name; `ATL-INPUT-0005` when a vector names an
    /// action no context defines.
    pub fn build(&self) -> Result<Input> {
        let mut builder = InputBuilder::new();
        for context in &self.contexts {
            builder = builder.context(&context.name, context.actions.clone(), context.blocks_lower);
        }
        for vector in &self.vectors {
            builder = builder.vector(&vector.name, &vector.x, &vector.y, vector.deadzone);
        }
        let mut input = builder.build()?;
        for context in self.contexts.iter().filter(|c| c.active) {
            input.activate(&context.name)?;
        }
        Ok(input)
    }
}
