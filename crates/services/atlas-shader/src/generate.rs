//! What the engine writes for a material type so its author does not (shader-system D3): the
//! parameter block, the accessors of the parameters and the texture slots, and the module that
//! joins them with the engine's template and the type's `surface` function. The checks of the
//! result against the pass and the layout are here too, with every error at a line the author
//! wrote.

use std::fmt::Write as _;

use atlas_core::{AtlasError, Result};

use crate::compose::{compose_error, skip_comment, Composed, Library, Options};
use crate::material::{MaterialType, TextureRole, BOUND, MATERIAL_BLOCK};
use crate::reflect::{contract_error, reflect, PassContract};
use crate::source_map::Origin;

/// The name of the generated module; no import names it.
const GENERATED: &str = "generated::material"; // fixed: a package no library has
/// The function a type's template must have.
const HOOK: &str = "surface"; // fixed: the hook of the surface kind

impl MaterialType {
    /// The generated module: the imports of `engine` and the type's template, the block and the
    /// accessors.
    fn module(&self, engine: &str) -> String {
        let mut out = format!("import {engine};\nimport {};\n", self.template());
        let layout = self.layout();
        if self.has_block() {
            let at = MATERIAL_BLOCK;
            out.push_str("struct MaterialBlock {\n");
            for field in layout.fields() {
                let _ = writeln!(out, "    {}: {},", field.name, field.kind.wgsl());
            }
            let _ = writeln!(
                out,
                "}};\n@group({}) @binding({}) var<uniform> material_block: MaterialBlock;",
                at.group, at.binding
            );
        }
        for param in self.params() {
            let name = &param.name;
            let _ = match param.kind {
                crate::ParamKind::Bool => writeln!(
                    out,
                    "fn params_{name}() -> bool {{ return material_block.p_{name} != 0u; }}"
                ),
                kind => writeln!(
                    out,
                    "fn params_{name}() -> {} {{ return material_block.p_{name}; }}",
                    kind.wgsl()
                ),
            };
        }
        for (index, slot) in self.textures().iter().enumerate() {
            let name = &slot.name;
            let (texture, sampler) = if self.base_slot() == Some(index) {
                // The engine's template declares the pair the texture of a draw is bound to.
                ("albedo_texture".to_owned(), "albedo_sampler".to_owned())
            } else {
                let at = self.texture_binding(index);
                let own = (format!("t_{name}_texture"), format!("t_{name}_sampler"));
                let _ = writeln!(
                    out,
                    "@group({0}) @binding({1}) var {2}: texture_2d<f32>;\n@group({0}) @binding({3}) var {4}: sampler;",
                    at.group,
                    at.binding,
                    own.0,
                    at.binding + 1,
                    own.1
                );
                own
            };
            // The pass binds white where there is no picture, which is no normal.
            let none = if slot.role == TextureRole::Normal {
                format!("\n    if (!has_{name}()) {{ return vec4<f32>(0.5, 0.5, 1.0, 1.0); }}")
            } else {
                String::new()
            };
            let _ = writeln!(
                out,
                "fn sample_{name}(uv: vec2<f32>) -> vec4<f32> {{\n    let texel = textureSample({texture}, {sampler}, uv);{none}\n    return texel;\n}}\nfn has_{name}() -> bool {{ return (material_block.{BOUND} & {}u) != 0u; }}",
                1_u32 << index
            );
        }
        out
    }
}

/// The line of `fn surface(` in `text`, outside comments.
fn hook_line(text: &str) -> Option<u32> {
    let b = text.as_bytes();
    let is_word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    // The last two words before the byte read, and where the first of them starts.
    let (mut words, mut start) = ([String::new(), String::new()], [0, 0]);
    let mut i = 0;
    while i < b.len() {
        let after = skip_comment(b, i);
        if after > i {
            i = after;
        } else if is_word(b[i]) {
            let n = b[i..].iter().take_while(|&&c| is_word(c)).count();
            words = [std::mem::take(&mut words[1]), text[i..i + n].to_owned()];
            start = [start[1], i];
            i += n;
        } else {
            if b[i] == b'(' && words[0] == "fn" && words[1] == HOOK {
                let line = text[..start[0]].matches('\n').count() + 1;
                return u32::try_from(line).ok();
            }
            if !b[i].is_ascii_whitespace() {
                words = [String::new(), String::new()];
            }
            i += 1;
        }
    }
    None
}

/// Whether `text` has the `surface` function of a material type's template: such a module is
/// whole only in the shader of its type.
#[must_use]
pub fn has_surface(text: &str) -> bool {
    hook_line(text).is_some()
}

/// Joins the engine's template `engine`, the type's own module and the declarations generated
/// for it.
///
/// # Errors
/// `ATL-SHADER-0001` at the type's document when the library has no such template, and what the
/// composer refuses; `ATL-SHADER-0003` at the template when it has no `surface` function.
pub fn compose_material(library: &Library, engine: &str, ty: &MaterialType) -> Result<Composed> {
    hook(library, ty)?;
    let mut library = library.clone();
    library.add(GENERATED, ty.file(), &ty.module(engine));
    library.compose(GENERATED, &Options::new())
}

/// Where the type's `surface` function is.
fn hook(library: &Library, ty: &MaterialType) -> Result<Origin> {
    let Some((file, text)) = library.module(ty.template()) else {
        let reason = format!("no module `{}`", ty.template());
        return Err(compose_error(ty.file(), 1, reason));
    };
    let origin = |line| Origin {
        file: file.to_owned(),
        line,
    };
    hook_line(text).map(origin).ok_or_else(|| {
        let reason =
            format!("there is no function `{HOOK}`, which the template of a material type has");
        contract_error("surface", &origin(1), reason)
    })
}

/// Composes `ty` ([`compose_material`]), validates it, and checks it against what the pass
/// calls and sets (`contract`, to which the type's own bindings are added) and against the
/// layout its values are written with.
///
/// # Errors
/// The errors of [`compose_material`]; `ATL-SHADER-0002` for a surface that does not validate;
/// `ATL-SHADER-0003` for one that reads a binding the pass does not set, or that is not the
/// function the engine's template calls (then at the line of the function, since the line in the
/// template is not the author's); `ATL-SHADER-0004` for a block that is not the type's.
pub fn compile_material(
    library: &Library,
    engine: &str,
    ty: &MaterialType,
    contract: &PassContract,
) -> Result<Composed> {
    let hook = hook(library, ty)?;
    let composed = compose_material(library, engine, ty)?;
    let package = ty.template().split("::").next().unwrap_or_default();
    let own = |error: AtlasError| {
        let diagnostic = error.to_diagnostic();
        match &diagnostic.location {
            Some(at) if !library.has_file(package, &at.file) => {
                let reason = format!(
                    "the engine's template does not take it: {}",
                    diagnostic.message
                );
                contract_error(&contract.name, &hook, reason)
            }
            _ => error,
        }
    };
    let shader = reflect(&composed).map_err(own)?;
    let mut whole = contract.clone();
    whole.bindings.extend(ty.bindings());
    shader.check_contract(&whole)?;
    if ty.has_block() {
        ty.layout().check(&shader, MATERIAL_BLOCK)?;
    }
    Ok(composed)
}
