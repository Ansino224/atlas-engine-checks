//! Reflection of a composed shader: its bindings, the layout of its buffer blocks, its entry
//! points with the bindings each one uses and its `override` constants, read from `naga`'s
//! module, and the check of a shader against the contract of the pass it draws in.

use std::fmt;

use atlas_core::{AtlasError, Diagnostic, Location, Result};
use naga::{
    AddressSpace, ArraySize, Handle, ImageClass, Module, Scalar, ScalarKind, ShaderStage, Span,
    StorageAccess, Type, TypeInner, VectorSize,
};

use crate::compose::Composed;
use crate::errors;
use crate::source_map::Origin;
use crate::validate::checked;

/// A binding point: `@group(group) @binding(binding)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Binding {
    /// The bind group.
    pub group: u32,
    /// The number in the group.
    pub binding: u32,
}

impl Binding {
    /// `@group(group) @binding(binding)`.
    #[must_use]
    pub const fn new(group: u32, binding: u32) -> Self {
        Self { group, binding }
    }
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "group {} binding {}", self.group, self.binding)
    }
}

/// What a binding holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingKind {
    /// A uniform block.
    Uniform,
    /// A storage buffer the shader only reads.
    Storage,
    /// A storage buffer the shader may write.
    StorageWritable,
    /// A sampled or depth texture.
    Texture,
    /// A texture read or written by texel without a sampler (`texture_storage_*`).
    StorageTexture,
    /// A sampler.
    Sampler,
    /// Anything else (an acceleration structure, an external texture).
    Other,
}

impl BindingKind {
    const fn name(self) -> &'static str {
        match self {
            Self::Uniform => "uniform block",
            Self::Storage => "read-only storage buffer",
            Self::StorageWritable => "writable storage buffer",
            Self::Texture => "texture",
            Self::StorageTexture => "storage texture",
            Self::Sampler => "sampler",
            Self::Other => "resource of another kind",
        }
    }
}

/// The type of a block member or of an `override`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    /// `bool` (an `override` only; a block cannot hold one).
    Bool,
    /// `f32`.
    F32,
    /// `i32`.
    I32,
    /// `u32`.
    U32,
    /// `vec2<f32>`.
    Vec2,
    /// `vec3<f32>`.
    Vec3,
    /// `vec4<f32>`.
    Vec4,
    /// Any other type (a matrix, an array, a struct, an integer vector).
    Other,
}

impl ValueKind {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::F32 => "f32",
            Self::I32 => "i32",
            Self::U32 => "u32",
            Self::Vec2 => "vec2<f32>",
            Self::Vec3 => "vec3<f32>",
            Self::Vec4 => "vec4<f32>",
            Self::Other => "another type",
        }
    }
}

/// One member of a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// The name in the shader.
    pub name: String,
    /// The type.
    pub kind: ValueKind,
    /// Bytes from the start of the block.
    pub offset: u32,
}

/// The struct of a uniform block or storage buffer; for an array of a struct, its element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// The name of the struct.
    pub name: String,
    /// The bytes of one struct.
    pub size: u32,
    /// The members in order.
    pub members: Vec<Member>,
}

/// A resource the shader declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundResource {
    /// Its binding point.
    pub at: Binding,
    /// The name of the variable.
    pub name: String,
    /// What it holds.
    pub kind: BindingKind,
    /// The struct of a buffer; `None` for a texture or sampler and a buffer of another type.
    pub block: Option<Block>,
    /// Where it is declared.
    pub origin: Origin,
}

/// The stage of an entry point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// `@vertex`.
    Vertex,
    /// `@fragment`.
    Fragment,
    /// `@compute`.
    Compute,
    /// A stage the engine does not use (mesh, task, ray tracing).
    Other,
}

impl Stage {
    const fn name(self) -> &'static str {
        match self {
            Self::Vertex => "vertex",
            Self::Fragment => "fragment",
            Self::Compute => "compute",
            Self::Other => "other",
        }
    }
}

/// An entry point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryPoint {
    /// The stage.
    pub stage: Stage,
    /// The name of the function.
    pub name: String,
    /// The bindings it uses, itself or through the functions it calls, in order.
    pub uses: Vec<Binding>,
}

/// An `override` constant: a value given when the pipeline is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Override {
    /// The name.
    pub name: String,
    /// Its `@id(n)`; without one the pipeline names it by `name`.
    pub id: Option<u16>,
    /// The type.
    pub kind: ValueKind,
    /// Whether the shader gives a value; without one the pipeline must.
    pub has_default: bool,
    /// Where it is declared.
    pub origin: Origin,
}

/// What a shader declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reflection {
    start: Origin,
    bindings: Vec<BoundResource>,
    entry_points: Vec<EntryPoint>,
    overrides: Vec<Override>,
}

/// What a pass gives a shader and asks of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassContract {
    /// The name of the pass, for the message.
    pub name: String,
    /// The entry points the pass calls.
    pub entry_points: Vec<(Stage, String)>,
    /// The bindings the pass sets; a shader may use fewer.
    pub bindings: Vec<(Binding, BindingKind)>,
}

impl Reflection {
    /// The resources, by group and binding.
    #[must_use]
    pub fn bindings(&self) -> &[BoundResource] {
        &self.bindings
    }

    /// The entry points, in the order of the text.
    #[must_use]
    pub fn entry_points(&self) -> &[EntryPoint] {
        &self.entry_points
    }

    /// The `override` constants, in the order of the text.
    #[must_use]
    pub fn overrides(&self) -> &[Override] {
        &self.overrides
    }

    /// The start of the root module, the place of a problem that is something missing.
    pub(crate) fn start(&self) -> &Origin {
        &self.start
    }

    /// Checks that the shader has every entry point of `contract` and that those entry points
    /// use only bindings the pass sets, each of the kind the pass sets.
    ///
    /// # Errors
    /// `ATL-SHADER-0003` for the first difference, at the line that declares the binding, or at
    /// the start of the root module for a missing entry point.
    pub fn check_contract(&self, contract: &PassContract) -> Result<()> {
        for (stage, name) in &contract.entry_points {
            let entry = self
                .entry_points
                .iter()
                .find(|e| e.stage == *stage && e.name == *name);
            let Some(entry) = entry else {
                let reason = format!("there is no {} entry point `{name}`", stage.name());
                return Err(contract_error(&contract.name, &self.start, reason));
            };
            for used in self.bindings.iter().filter(|b| entry.uses.contains(&b.at)) {
                let offered = contract.bindings.iter().find(|(at, _)| *at == used.at);
                let reason = match offered {
                    None => format!(
                        "`{}` uses {}, which the pass does not set",
                        used.name, used.at
                    ),
                    Some((_, kind)) if *kind != used.kind => format!(
                        "`{}` at {} is a {}, and the pass sets a {}",
                        used.name,
                        used.at,
                        used.kind.name(),
                        kind.name()
                    ),
                    Some(_) => continue,
                };
                return Err(contract_error(&contract.name, &used.origin, reason));
            }
        }
        Ok(())
    }
}

/// `ATL-SHADER-0003` at `at`.
pub(crate) fn contract_error(pass: &str, at: &Origin, reason: String) -> AtlasError {
    let params = [
        ("pass", pass.to_owned()),
        ("file", at.file.clone()),
        ("line", at.line.to_string()),
        ("reason", reason),
    ];
    AtlasError::coded(
        Diagnostic::new(&errors::CONTRACT, &params).at(Location::new(&at.file, at.line, 1)),
    )
}

/// Reflects a composed shader (validated first, so a broken one is never half read).
///
/// # Errors
/// `ATL-SHADER-0002` when it does not validate.
pub fn reflect(composed: &Composed) -> Result<Reflection> {
    let (module, info) = checked(composed)?;
    let map = composed.source_map();
    // The root module is composed last, so the last line is always one of its file.
    let last = u32::try_from(map.len()).unwrap_or(u32::MAX);
    let start = Origin {
        file: map.origin(last).map(|o| o.file).unwrap_or_default(),
        line: 1,
    };
    let origin = |span: Span| {
        map.origin(span.location(composed.text()).line_number)
            .unwrap_or_else(|| start.clone())
    };
    let mut bindings: Vec<BoundResource> = module
        .global_variables
        .iter()
        .filter_map(|(handle, variable)| {
            let at = variable.binding?;
            Some(BoundResource {
                at: Binding::new(at.group, at.binding),
                name: variable.name.clone().unwrap_or_default(),
                kind: binding_kind(&module, variable.space, variable.ty),
                block: block(&module, variable.ty),
                origin: origin(module.global_variables.get_span(handle)),
            })
        })
        .collect();
    bindings.sort_by_key(|b| b.at);
    let entry_points = module
        .entry_points
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let analysis = info.get_entry_point(index);
            let mut uses: Vec<Binding> = module
                .global_variables
                .iter()
                .filter(|(handle, _)| !analysis[*handle].is_empty())
                .filter_map(|(_, variable)| variable.binding)
                .map(|at| Binding::new(at.group, at.binding))
                .collect();
            uses.sort();
            EntryPoint {
                stage: match entry.stage {
                    ShaderStage::Vertex => Stage::Vertex,
                    ShaderStage::Fragment => Stage::Fragment,
                    ShaderStage::Compute => Stage::Compute,
                    _ => Stage::Other,
                },
                name: entry.name.clone(),
                uses,
            }
        })
        .collect();
    let overrides = module
        .overrides
        .iter()
        .map(|(handle, constant)| Override {
            name: constant.name.clone().unwrap_or_default(),
            id: constant.id,
            kind: value_kind(&module, constant.ty),
            has_default: constant.init.is_some(),
            origin: origin(module.overrides.get_span(handle)),
        })
        .collect();
    Ok(Reflection {
        start,
        bindings,
        entry_points,
        overrides,
    })
}

fn binding_kind(module: &Module, space: AddressSpace, ty: Handle<Type>) -> BindingKind {
    match space {
        AddressSpace::Uniform => BindingKind::Uniform,
        AddressSpace::Storage { access } if access.contains(StorageAccess::STORE) => {
            BindingKind::StorageWritable
        }
        AddressSpace::Storage { .. } => BindingKind::Storage,
        _ => match &module.types[ty].inner {
            TypeInner::Image {
                class: ImageClass::Sampled { .. } | ImageClass::Depth { .. },
                ..
            } => BindingKind::Texture,
            TypeInner::Image {
                class: ImageClass::Storage { .. },
                ..
            } => BindingKind::StorageTexture,
            TypeInner::Sampler { .. } => BindingKind::Sampler,
            _ => BindingKind::Other,
        },
    }
}

/// The struct `ty` is, or the struct it is an unbounded array of.
fn block(module: &Module, ty: Handle<Type>) -> Option<Block> {
    let ty = match module.types[ty].inner {
        TypeInner::Array {
            base,
            size: ArraySize::Dynamic,
            ..
        } => base,
        _ => ty,
    };
    let TypeInner::Struct { members, span } = &module.types[ty].inner else {
        return None;
    };
    Some(Block {
        name: module.types[ty].name.clone().unwrap_or_default(),
        size: *span,
        members: members
            .iter()
            .map(|member| Member {
                name: member.name.clone().unwrap_or_default(),
                kind: value_kind(module, member.ty),
                offset: member.offset,
            })
            .collect(),
    })
}

fn value_kind(module: &Module, ty: Handle<Type>) -> ValueKind {
    match module.types[ty].inner {
        TypeInner::Scalar(Scalar::F32) => ValueKind::F32,
        TypeInner::Scalar(Scalar::I32) => ValueKind::I32,
        TypeInner::Scalar(Scalar::U32) => ValueKind::U32,
        TypeInner::Scalar(scalar) if scalar.kind == ScalarKind::Bool => ValueKind::Bool,
        TypeInner::Vector {
            size,
            scalar: Scalar::F32,
        } => match size {
            VectorSize::Bi => ValueKind::Vec2,
            VectorSize::Tri => ValueKind::Vec3,
            VectorSize::Quad => ValueKind::Vec4,
        },
        _ => ValueKind::Other,
    }
}
