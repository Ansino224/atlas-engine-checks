//! Bindings from reflection (atlas-script-as section 5.1, script-vm-and-runtime section 12.5):
//! the reflected components of a [`TypeRegistry`] become what a script can name. No component is
//! bound by hand: each one's [`TypeInfo`](atlas_reflect::TypeInfo) is read and its fields are
//! flattened to the primitive leaves a script reads and writes (`translation.x`), going through
//! the registered struct types (the maths types, any reflected struct) on the way. A field that
//! has no script type yet is listed with the reason, never skipped silently.
//!
//! The host functions every script has are fixed: [`HOST_FUNCTIONS`].

use atlas_core::Result;
use atlas_lang::Type;
use atlas_math::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use atlas_reflect::{FieldInfo, TypeRegistry};

/// How deep a field may sit inside its component (`a.b.c.d`).
pub const MAX_FIELD_DEPTH: usize = 4; // fixed: the maths types nest two levels; four leaves room

/// The name of a script's system entry: `void tick(...)`.
pub const ENTRY: &str = "tick"; // fixed: the entry the design names for a system tick

/// One argument of a host function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    /// A name in a string literal (an input action, a screen, a sound file, a bus): part of the
    /// call's link, not a value.
    Name,
    /// Collision layers in a string literal, separated by commas, empty for every layer: part of
    /// the call's link, as a name is.
    Layers,
    /// Free text in a string literal (a log line): part of the call's link, after a NUL.
    Text,
    /// A value of this type (implicitly converted).
    Value(Type),
}

/// One host function a script can call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostFn {
    /// Name in script.
    pub name: &'static str,
    /// Its arguments, in order.
    pub params: &'static [Param],
    /// Result type (`None` for `void`).
    pub ret: Option<Type>,
}

const NAME: &[Param] = &[Param::Name]; // fixed: the one-name argument list
const HANDLE: Param = Param::Value(Type::U64); // fixed: a sound's handle
const NUMBER: Param = Param::Value(Type::F64); // fixed: a volume, pitch, coordinate or angle
const INDEX: Param = Param::Value(Type::I32); // fixed: a contact's index or an axis

/// The host functions of every script: the length of the tick, the input actions of the tick
/// (the project's input map names them), the events of the game interface's buttons and the
/// showing and hiding of its screens (by the name the interface document gives them; `true`
/// when there is such a screen), and the sounds played from code (`sound_play` and
/// `sound_play_at` give a handle, 0 when the run has no sound; the others change the sound with
/// that handle; `sound_playing` says whether it has not ended, by the simulated rule of the run,
/// and `sound_clip` which clip of its sound asset it chose, -1 when none is known), and the save
/// slots (`save_slot`, `save_slot_as("slot", "kind")`, `load_slot` and `delete_slot` ask for the
/// request at the end of the tick and say whether the run took it, `false` for a load of a slot
/// with no save and for a kind the project does not have; `slot_exists` says whether the
/// slot has a save, and `run_from_save` whether the run, as it stands, began from a load), the parameters of the entity's animation graph (`anim_set_float`,
/// `anim_set_bool`, `anim_trigger`, by the name the graph document gives them; sent to the run
/// when the call ends well), and the sine and cosine of an angle in radians (the deterministic
/// functions of `atlas_math::det`, the same bits on every machine), and the teleport of the
/// entity's physics body (`teleport(x, y, z)`, `teleport_rotated(x, y, z, qx, qy, qz, qw)`:
/// `true` when the request was taken, see [`crate::Teleport`]), and the mouse pointer
/// (`pointer_hold(hold)`, `pointer_held()`, see [`crate::Pointer`]), whether a screen is shown
/// (`ui_shown("screen")`) and the game values of the run (`value_set_number("name", n)`,
/// `value_set_bool("name", b)`, `value_number("name")`, `value_bool("name")`, see
/// [`crate::GameValues`]) and the settings of the person who plays
/// (`setting_set_number("name", n)`, `setting_set_text("name", "text")`, `setting_number("name")`,
/// `setting_is("name", "text")`, see [`crate::RunSettings`]), and the game pause (`pause_game(pause)`, `game_paused()`, see
/// [`crate::GamePause`]) and the quit (`quit_game()`), the spawn and despawn of prefabs
/// (`spawn("prefab", x, y, z)`, `despawn(id)`, see [`crate::Spawner`]), and the contacts of the entity's body
/// (`contact_count()`, `contact_began(i)`, ..., `contact_point(i, axis)`, see
/// [`crate::Contacts`]), and the pushes, velocities, casts and hits of the physics
/// ([`crate::PHYSICS_CALLS`]), and the log lines (`log_info("text")`,
/// `log_info("category", "text")`, the other levels alike, and `log_enabled("level")`, see
/// [`crate::ScriptLog`]).
pub const HOST_FUNCTIONS: [HostFn; 82] = [
    HostFn {
        name: "dt",
        params: &[],
        ret: Some(Type::F64),
    },
    HostFn {
        name: "action_value",
        params: NAME,
        ret: Some(Type::F64),
    },
    HostFn {
        name: "action_down",
        params: NAME,
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "action_pressed",
        params: NAME,
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "action_released",
        params: NAME,
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "ui_event",
        params: NAME,
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "ui_show",
        params: NAME,
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "ui_hide",
        params: NAME,
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "sound_play",
        params: NAME,
        ret: Some(Type::U64),
    },
    HostFn {
        name: "sound_play_at",
        params: &[Param::Name, NUMBER, NUMBER, NUMBER],
        ret: Some(Type::U64),
    },
    HostFn {
        name: "sound_stop",
        params: &[HANDLE],
        ret: None,
    },
    HostFn {
        name: "sound_volume",
        params: &[HANDLE, NUMBER],
        ret: None,
    },
    HostFn {
        name: "sound_pitch",
        params: &[HANDLE, NUMBER],
        ret: None,
    },
    HostFn {
        name: "sound_position",
        params: &[HANDLE, NUMBER, NUMBER, NUMBER],
        ret: None,
    },
    HostFn {
        name: "sound_bus",
        params: &[HANDLE, Param::Name],
        ret: None,
    },
    HostFn {
        name: "sound_playing",
        params: &[HANDLE],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "sound_clip",
        params: &[HANDLE],
        ret: Some(Type::I32),
    },
    HostFn {
        name: "save_slot",
        params: NAME,
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "save_slot_as",
        params: &[Param::Name, Param::Name],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "run_from_save",
        params: &[],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "load_slot",
        params: NAME,
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "delete_slot",
        params: NAME,
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "slot_exists",
        params: NAME,
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "anim_set_float",
        params: &[Param::Name, NUMBER],
        ret: None,
    },
    HostFn {
        name: "anim_set_bool",
        params: &[Param::Name, Param::Value(Type::Bool)],
        ret: None,
    },
    HostFn {
        name: "anim_trigger",
        params: NAME,
        ret: None,
    },
    HostFn {
        name: "sin",
        params: &[NUMBER],
        ret: Some(Type::F64),
    },
    HostFn {
        name: "cos",
        params: &[NUMBER],
        ret: Some(Type::F64),
    },
    HostFn {
        name: "teleport",
        params: &[NUMBER, NUMBER, NUMBER],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "teleport_rotated",
        params: &[NUMBER, NUMBER, NUMBER, NUMBER, NUMBER, NUMBER, NUMBER],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "pointer_hold",
        params: &[Param::Value(Type::Bool)],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "pointer_held",
        params: &[],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "ui_shown",
        params: NAME,
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "value_set_number",
        params: &[Param::Name, NUMBER],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "value_set_bool",
        params: &[Param::Name, Param::Value(Type::Bool)],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "value_number",
        params: NAME,
        ret: Some(Type::F64),
    },
    HostFn {
        name: "value_bool",
        params: NAME,
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "setting_set_number",
        params: &[Param::Name, NUMBER],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "setting_set_text",
        params: &[Param::Name, Param::Name],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "setting_number",
        params: NAME,
        ret: Some(Type::F64),
    },
    HostFn {
        name: "setting_is",
        params: &[Param::Name, Param::Name],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "pause_game",
        params: &[Param::Value(Type::Bool)],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "game_paused",
        params: &[],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "quit_game",
        params: &[],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "spawn",
        params: &[Param::Name, NUMBER, NUMBER, NUMBER],
        ret: Some(Type::I64),
    },
    HostFn {
        name: "despawn",
        params: &[Param::Value(Type::I64)],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "preload",
        params: NAME,
        ret: None,
    },
    HostFn {
        name: "contact_count",
        params: &[],
        ret: Some(Type::I32),
    },
    HostFn {
        name: "contact_began",
        params: &[INDEX],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "contact_ended",
        params: &[INDEX],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "contact_sensor",
        params: &[INDEX],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "contact_other",
        params: &[INDEX],
        ret: Some(Type::I64),
    },
    HostFn {
        name: "contact_other_on",
        params: &[INDEX, Param::Name],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "contact_point",
        params: &[INDEX, INDEX],
        ret: Some(Type::F64),
    },
    HostFn {
        name: "contact_normal",
        params: &[INDEX, INDEX],
        ret: Some(Type::F64),
    },
    HostFn {
        name: "contact_impulse",
        params: &[INDEX],
        ret: Some(Type::F64),
    },
    HostFn {
        name: "set_velocity",
        params: &[NUMBER, NUMBER, NUMBER],
        ret: None,
    },
    HostFn {
        name: "set_angular_velocity",
        params: &[NUMBER, NUMBER, NUMBER],
        ret: None,
    },
    HostFn {
        name: "add_impulse",
        params: &[NUMBER, NUMBER, NUMBER],
        ret: None,
    },
    HostFn {
        name: "add_force",
        params: &[NUMBER, NUMBER, NUMBER],
        ret: None,
    },
    HostFn {
        name: "body_velocity",
        params: &[INDEX],
        ret: Some(Type::F64),
    },
    HostFn {
        name: "body_angular_velocity",
        params: &[INDEX],
        ret: Some(Type::F64),
    },
    HostFn {
        name: "ray_cast",
        params: &[
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            Param::Layers,
        ],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "sphere_cast",
        params: &[
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            Param::Layers,
        ],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "box_cast",
        params: &[
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            Param::Layers,
        ],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "capsule_cast",
        params: &[
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            NUMBER,
            Param::Layers,
        ],
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "hit_entity",
        params: &[],
        ret: Some(Type::I64),
    },
    HostFn {
        name: "hit_distance",
        params: &[],
        ret: Some(Type::F64),
    },
    HostFn {
        name: "hit_point",
        params: &[INDEX],
        ret: Some(Type::F64),
    },
    HostFn {
        name: "hit_normal",
        params: &[INDEX],
        ret: Some(Type::F64),
    },
    HostFn {
        name: "log_trace",
        params: &[Param::Text],
        ret: None,
    },
    HostFn {
        name: "log_trace",
        params: &[Param::Name, Param::Text],
        ret: None,
    },
    HostFn {
        name: "log_debug",
        params: &[Param::Text],
        ret: None,
    },
    HostFn {
        name: "log_debug",
        params: &[Param::Name, Param::Text],
        ret: None,
    },
    HostFn {
        name: "log_info",
        params: &[Param::Text],
        ret: None,
    },
    HostFn {
        name: "log_info",
        params: &[Param::Name, Param::Text],
        ret: None,
    },
    HostFn {
        name: "log_warning",
        params: &[Param::Text],
        ret: None,
    },
    HostFn {
        name: "log_warning",
        params: &[Param::Name, Param::Text],
        ret: None,
    },
    HostFn {
        name: "log_error",
        params: &[Param::Text],
        ret: None,
    },
    HostFn {
        name: "log_error",
        params: &[Param::Name, Param::Text],
        ret: None,
    },
    HostFn {
        name: "log_enabled",
        params: NAME,
        ret: Some(Type::Bool),
    },
    HostFn {
        name: "log_enabled",
        params: &[Param::Name, Param::Name],
        ret: Some(Type::Bool),
    },
]; // fixed: the host calls of slice S4 (the tick input and the tick length), of the game interface v0, of sound from code, of the save slots and the save kinds (SV-5), of the animation parameters (AN-6), the deterministic sine and cosine, the body teleport (L-runtime-42), the mouse pointer, the screen and value calls of GS-1a, the pause calls of GS-2a, the quit call of GS-2b, the contact calls of GS-3b, the physics calls of PH-15, the log calls of LOG-6, and the preload call of L-runtime-72

/// The host function called `name` (the first, when it has several forms).
#[must_use]
pub fn host_function(name: &str) -> Option<HostFn> {
    HOST_FUNCTIONS.iter().find(|h| h.name == name).copied()
}

/// The form of the host function `name` that takes `count` arguments, else its first form
/// (`log_info(text)` and `log_info(category, text)` are two forms).
#[must_use]
pub fn host_function_of(name: &str, count: usize) -> Option<HostFn> {
    HOST_FUNCTIONS
        .iter()
        .find(|h| h.name == name && h.params.len() == count)
        .copied()
        .or_else(|| host_function(name))
}

/// One primitive field of a bound component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundField {
    /// Path inside the component, segments joined by dots (`translation.x`).
    pub path: String,
    /// Script type.
    pub ty: Type,
}

/// A reflected component as scripts see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundComponent {
    /// Reflected name.
    pub name: String,
    /// Its primitive fields, in declaration order (depth first).
    pub fields: Vec<BoundField>,
}

impl BoundComponent {
    /// The field at `path`.
    #[must_use]
    pub fn field(&self, path: &str) -> Option<&BoundField> {
        self.fields.iter().find(|f| f.path == path)
    }

    /// Whether `path` names a struct holding bound fields (`translation`).
    #[must_use]
    pub fn is_struct(&self, path: &str) -> bool {
        self.fields.iter().any(|f| {
            f.path
                .strip_prefix(path)
                .is_some_and(|r| r.starts_with('.'))
        })
    }
}

/// A field that is not bound, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unbound {
    /// `Component.path`.
    pub path: String,
    /// Why it is not bound.
    pub reason: String,
}

/// What scripts can name: the bound components in name order, and what was left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bindings {
    components: Vec<BoundComponent>,
    unbound: Vec<Unbound>,
}

/// The script type of a reflected primitive type name (`Real` is the engine's real number,
/// `f64` by default; with `precision-f32` a script still sees `double` and the value narrows when
/// written).
fn primitive(type_name: &str) -> Option<Type> {
    Some(match type_name {
        "bool" => Type::Bool,
        "i32" => Type::I32,
        "i64" => Type::I64,
        "u32" => Type::U32,
        "u64" => Type::U64,
        "f32" => Type::F32,
        "f64" | "Real" => Type::F64,
        _ => return None,
    })
}

impl Bindings {
    /// The bindings of every component of `types`, generated from their type information.
    #[must_use]
    pub fn from_registry(types: &TypeRegistry) -> Self {
        let mut out = Self::default();
        for name in types.names() {
            let Some(registration) = types.get(name) else {
                continue;
            };
            if !registration.is_component() {
                continue;
            }
            let mut fields = Vec::new();
            out.flatten(types, name, "", &registration.info.fields, 0, &mut fields);
            out.components.push(BoundComponent {
                name: name.to_owned(),
                fields,
            });
        }
        out
    }

    fn flatten(
        &mut self,
        types: &TypeRegistry,
        component: &str,
        prefix: &str,
        fields: &[FieldInfo],
        depth: usize,
        out: &mut Vec<BoundField>,
    ) {
        for field in fields {
            let path = if prefix.is_empty() {
                field.name.to_owned()
            } else {
                format!("{prefix}.{}", field.name)
            };
            if let Some(ty) = primitive(field.type_name) {
                out.push(BoundField { path, ty });
                continue;
            }
            let nested = types
                .get(field.type_name)
                .filter(|r| r.info.variants.is_empty() && !r.info.fields.is_empty());
            let reason = match nested {
                Some(_) if depth + 1 >= MAX_FIELD_DEPTH => {
                    format!("it is nested deeper than {MAX_FIELD_DEPTH} levels")
                }
                Some(registration) => {
                    let inner = registration.info.fields.clone();
                    self.flatten(types, component, &path, &inner, depth + 1, out);
                    continue;
                }
                None => format!("`{}` has no script type yet", field.type_name),
            };
            self.unbound.push(Unbound {
                path: format!("{component}.{path}"),
                reason,
            });
        }
    }

    /// The bound component called `name`.
    #[must_use]
    pub fn component(&self, name: &str) -> Option<&BoundComponent> {
        self.components.iter().find(|c| c.name == name)
    }

    /// Every bound component, in name order.
    #[must_use]
    pub fn components(&self) -> &[BoundComponent] {
        &self.components
    }

    /// The fields left out, with the reason.
    #[must_use]
    pub fn unbound(&self) -> &[Unbound] {
        &self.unbound
    }
}

/// Registers the reflected maths types (`Vec2`, `Vec3`, `Vec4`, `Quat`, `Mat3`, `Mat4`) as plain
/// types of `types`, so a component field of one of them binds to its number fields.
///
/// # Errors
/// `InvalidArgument` when another type already took one of their names.
pub fn register_math(types: &mut TypeRegistry) -> Result<()> {
    types.register::<Vec2>()?;
    types.register::<Vec3>()?;
    types.register::<Vec4>()?;
    types.register::<Quat>()?;
    types.register::<Mat3>()?;
    types.register::<Mat4>()
}
