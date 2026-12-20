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

/// The host functions of every script: the length of the tick, the input actions of the tick
/// (the project's input map names them), the events of the game interface's buttons and the
/// showing and hiding of its screens (by the name the interface document gives them; `true`
/// when there is such a screen), and the sounds played from code (`sound_play` and
/// `sound_play_at` give a handle, 0 when the run has no sound; the others change the sound with
/// that handle; `sound_playing` says whether it has not ended, by the simulated rule of the run,
/// and `sound_clip` which clip of its sound asset it chose, -1 when none is known), and the save
/// slots (`save_slot`, `load_slot` and `delete_slot` ask for the
/// request at the end of the tick and say whether the run took it; `slot_exists` says whether the
/// slot has a save), the parameters of the entity's animation graph (`anim_set_float`,
/// `anim_set_bool`, `anim_trigger`, by the name the graph document gives them; sent to the run
/// when the call ends well), and the sine and cosine of an angle in radians (the deterministic
/// functions of `atlas_math::det`, the same bits on every machine).
pub const HOST_FUNCTIONS: [HostFn; 26] = [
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
]; // fixed: the host calls of slice S4 (the tick input and the tick length), of the game interface v0, of sound from code, of the save slots, of the animation parameters (AN-6) and the deterministic sine and cosine

/// The host function called `name`.
#[must_use]
pub fn host_function(name: &str) -> Option<HostFn> {
    HOST_FUNCTIONS.iter().find(|h| h.name == name).copied()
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
