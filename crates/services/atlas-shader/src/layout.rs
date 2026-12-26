//! The layout of a material's parameters, computed here from their types with the WGSL rules of
//! a uniform block, and the check that a shader declares the same block. The engine writes the
//! bytes with this layout, so a shader with another one would read wrong values in silence.

use atlas_core::{AtlasError, Diagnostic, Location, Result};

use crate::errors;
use crate::reflect::{Binding, Block, Reflection, ValueKind};
use crate::source_map::Origin;

/// The type of a material parameter that lives in the block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind {
    /// `f32`.
    F32,
    /// `i32`.
    I32,
    /// `u32`.
    U32,
    /// A flag, a `u32` of 0 or 1 in the block (WGSL has no `bool` there).
    Bool,
    /// `vec2<f32>`.
    Vec2,
    /// `vec3<f32>`.
    Vec3,
    /// `vec4<f32>`.
    Vec4,
}

impl ParamKind {
    /// The bytes and the alignment.
    const fn extent(self) -> (u32, u32) {
        match self {
            Self::F32 | Self::I32 | Self::U32 | Self::Bool => (4, 4),
            Self::Vec2 => (8, 8),
            Self::Vec3 => (12, 16),
            Self::Vec4 => (16, 16),
        }
    }

    /// How many numbers a value has.
    #[must_use]
    pub const fn numbers(self) -> usize {
        match self {
            Self::F32 | Self::I32 | Self::U32 | Self::Bool => 1,
            Self::Vec2 => 2,
            Self::Vec3 => 3,
            Self::Vec4 => 4,
        }
    }

    /// Its type in the block, in WGSL.
    pub(crate) const fn wgsl(self) -> &'static str {
        self.declared().name()
    }

    /// What the shader declares for it.
    const fn declared(self) -> ValueKind {
        match self {
            Self::F32 => ValueKind::F32,
            Self::I32 => ValueKind::I32,
            Self::U32 | Self::Bool => ValueKind::U32,
            Self::Vec2 => ValueKind::Vec2,
            Self::Vec3 => ValueKind::Vec3,
            Self::Vec4 => ValueKind::Vec4,
        }
    }
}

/// One parameter in the block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamField {
    /// The name, also the member's name in the shader.
    pub name: String,
    /// The type.
    pub kind: ParamKind,
    /// Bytes from the start of the block.
    pub offset: u32,
}

/// Where each parameter of a type is in its block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParamLayout {
    fields: Vec<ParamField>,
    size: u32,
}

impl ParamLayout {
    /// The layout of `params` in their order: each at the next multiple of its alignment, the
    /// block rounded up to its largest alignment.
    #[must_use]
    pub fn new(params: &[(String, ParamKind)]) -> Self {
        let (mut end, mut align) = (0_u32, 1);
        let fields = params
            .iter()
            .map(|(name, kind)| {
                let (size, own) = kind.extent();
                let offset = end.next_multiple_of(own);
                (end, align) = (offset + size, align.max(own));
                ParamField {
                    name: name.clone(),
                    kind: *kind,
                    offset,
                }
            })
            .collect();
        Self {
            fields,
            size: end.next_multiple_of(align),
        }
    }

    /// The parameters in order.
    #[must_use]
    pub fn fields(&self) -> &[ParamField] {
        &self.fields
    }

    /// The bytes of one block, also the stride of an array of them.
    #[must_use]
    pub const fn size(&self) -> u32 {
        self.size
    }

    /// Checks that the block at `at` (or the element of its array) is this layout: the same
    /// members in the same order, with the same types, offsets and size.
    ///
    /// # Errors
    /// `ATL-SHADER-0004` for the first difference, at the line that declares the buffer, or at
    /// the start of the root module when nothing is bound there.
    pub fn check(&self, reflection: &Reflection, at: Binding) -> Result<()> {
        let Some(resource) = reflection.bindings().iter().find(|b| b.at == at) else {
            let reason = "the shader binds nothing there".to_owned();
            return Err(layout_error(at, reflection.start(), reason));
        };
        let difference = match &resource.block {
            None => Some(format!("`{}` is not a buffer of a struct", resource.name)),
            Some(block) => self.difference(block),
        };
        difference.map_or(Ok(()), |reason| {
            Err(layout_error(at, &resource.origin, reason))
        })
    }

    /// The first difference between this layout and `block`.
    fn difference(&self, block: &Block) -> Option<String> {
        for (index, field) in self.fields.iter().enumerate() {
            let Some(member) = block.members.get(index) else {
                return Some(format!(
                    "`{}` has no member for the parameter `{}`",
                    block.name, field.name
                ));
            };
            if member.name != field.name {
                return Some(format!(
                    "member {} of `{}` is `{}`, and the parameter there is `{}`",
                    index + 1,
                    block.name,
                    member.name,
                    field.name
                ));
            }
            let declared = field.kind.declared();
            if member.kind != declared {
                return Some(format!(
                    "`{}` is declared as {}, and the parameter is {}",
                    field.name,
                    member.kind.name(),
                    declared.name()
                ));
            }
            if member.offset != field.offset {
                return Some(format!(
                    "`{}` is at byte {} in the shader and at byte {} in the parameters",
                    field.name, member.offset, field.offset
                ));
            }
        }
        if let Some(extra) = block.members.get(self.fields.len()) {
            return Some(format!(
                "the member `{}` of `{}` is no parameter",
                extra.name, block.name
            ));
        }
        (block.size != self.size).then(|| {
            format!(
                "`{}` is {} bytes in the shader and {} in the parameters",
                block.name, block.size, self.size
            )
        })
    }
}

/// `ATL-SHADER-0004` at `origin`.
fn layout_error(at: Binding, origin: &Origin, reason: String) -> AtlasError {
    let params = [
        ("binding", at.to_string()),
        ("file", origin.file.clone()),
        ("line", origin.line.to_string()),
        ("reason", reason),
    ];
    AtlasError::coded(Diagnostic::new(&errors::LAYOUT, &params).at(Location::new(
        &origin.file,
        origin.line,
        1,
    )))
}
