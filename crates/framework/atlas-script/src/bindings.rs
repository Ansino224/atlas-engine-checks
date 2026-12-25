//! Bindings from reflection (atlas-script-as section 5.1, script-vm-and-runtime section 12.5):
//! the reflected components of a [`TypeRegistry`] become what a script can name. No component is
//! bound by hand: each one's [`TypeInfo`](atlas_reflect::TypeInfo) is read and its fields are
//! flattened to the primitive leaves a script reads and writes (`translation.x`), going through
//! the registered struct types (the maths types, any reflected struct) on the way. A field that
//! has no script type yet is listed with the reason, never skipped silently.
//!
//! They also carry the engine calls a script finds ([`CALLS`], unless others are given) and those
//! it may make ([`Permissions`]).

use atlas_core::Result;
use atlas_lang::Type;
use atlas_math::{Color, Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use atlas_reflect::{FieldInfo, TypeRegistry};

use crate::calls::{Call, Permissions, CALLS};
use crate::value_types::ValueType;

/// How deep a field may sit inside its component (`a.b.c.d`).
pub const MAX_FIELD_DEPTH: usize = 4; // fixed: the maths types nest two levels; four leaves room

/// The name of a script's system entry: `void tick(...)`.
pub const ENTRY: &str = "tick"; // fixed: the entry the design names for a system tick

/// One primitive field of a bound component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundField {
    /// Path inside the component, segments joined by dots (`translation.x`).
    pub path: String,
    /// Script type.
    pub ty: Type,
}

/// A field of a bound component that a script reads and writes whole (`translation`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundWhole {
    /// Path inside the component.
    pub path: String,
    /// Its type.
    pub of: &'static ValueType,
    /// The place of its first number in [`BoundComponent::fields`]; the others follow it.
    pub first: usize,
}

/// A reflected component as scripts see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundComponent {
    /// Reflected name.
    pub name: String,
    /// Its primitive fields, in declaration order (depth first).
    pub fields: Vec<BoundField>,
    /// Its fields that are values of several numbers, in the same order.
    pub wholes: Vec<BoundWhole>,
}

impl BoundComponent {
    /// The field at `path`.
    #[must_use]
    pub fn field(&self, path: &str) -> Option<&BoundField> {
        self.fields.iter().find(|f| f.path == path)
    }

    /// The value of several numbers at `path`.
    #[must_use]
    pub fn whole(&self, path: &str) -> Option<&BoundWhole> {
        self.wholes.iter().find(|w| w.path == path)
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

/// What scripts can name: the bound components in name order, what was left out, and the engine
/// calls. By default the calls are [`CALLS`] and a script may make them all.
#[derive(Clone, Debug)]
pub struct Bindings {
    components: Vec<BoundComponent>,
    unbound: Vec<Unbound>,
    calls: &'static [Call],
    allowed: Permissions,
}

impl Default for Bindings {
    fn default() -> Self {
        Self {
            components: Vec::new(),
            unbound: Vec::new(),
            calls: CALLS,
            allowed: Permissions::default(),
        }
    }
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

/// Whether a struct of these fields is `of`, and not another type of its name.
fn is_value(of: &ValueType, fields: &[FieldInfo]) -> bool {
    let names = fields.iter().map(|f| f.name);
    names.eq(of.parts.iter().copied())
        && fields
            .iter()
            .all(|f| primitive(f.type_name) == Some(of.part))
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
            let mut component = BoundComponent {
                name: name.to_owned(),
                fields: Vec::new(),
                wholes: Vec::new(),
            };
            out.flatten(types, "", &registration.info.fields, 0, &mut component);
            out.components.push(component);
        }
        out
    }

    /// These bindings with the rows of `calls` as the engine calls.
    #[must_use]
    pub fn with_calls(mut self, calls: &'static [Call]) -> Self {
        self.calls = calls;
        self
    }

    /// These bindings for a script that may make the calls of `allowed` only.
    #[must_use]
    pub fn with_permissions(mut self, allowed: Permissions) -> Self {
        self.allowed = allowed;
        self
    }

    /// The engine calls.
    #[must_use]
    pub fn calls(&self) -> &'static [Call] {
        self.calls
    }

    /// The calls a script may make.
    #[must_use]
    pub fn permissions(&self) -> Permissions {
        self.allowed
    }

    fn flatten(
        &mut self,
        types: &TypeRegistry,
        prefix: &str,
        fields: &[FieldInfo],
        depth: usize,
        out: &mut BoundComponent,
    ) {
        for field in fields {
            let path = if prefix.is_empty() {
                field.name.to_owned()
            } else {
                format!("{prefix}.{}", field.name)
            };
            if let Some(ty) = primitive(field.type_name) {
                out.fields.push(BoundField { path, ty });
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
                    let first = out.fields.len();
                    self.flatten(types, &path, &inner, depth + 1, out);
                    let of = ValueType::named(field.type_name);
                    if let Some(of) = of.filter(|of| is_value(of, &inner)) {
                        out.wholes.push(BoundWhole { path, of, first });
                    }
                    continue;
                }
                None => format!("`{}` has no script type yet", field.type_name),
            };
            self.unbound.push(Unbound {
                path: format!("{}.{path}", out.name),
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

/// Registers the reflected maths types (`Vec2`, `Vec3`, `Vec4`, `Quat`, `Mat3`, `Mat4` and
/// `Color`) as plain types of `types`, so a component field of one of them binds to its number
/// fields. A project may have a type of its own called `Color`: it keeps the name.
///
/// # Errors
/// `InvalidArgument` when another type already took one of the other names.
pub fn register_math(types: &mut TypeRegistry) -> Result<()> {
    types.register::<Vec2>()?;
    types.register::<Vec3>()?;
    types.register::<Vec4>()?;
    types.register::<Quat>()?;
    types.register::<Mat3>()?;
    types.register::<Mat4>()?;
    if types.get("Color").is_none() {
        types.register::<Color>()?;
    }
    Ok(())
}
