//! The composed shaders of a project kept between its runs (SH-6): composing and validating a
//! variant is done once for the same inputs. Where they are kept is the host's: a folder per
//! project outside the project (`atlas run`), nowhere by default.

use std::fmt::Write as _;

use atlas_core::Result;

use crate::compose::Library;
use crate::generate::compile_variant;
use crate::key::COMPILER;
use crate::material::MaterialType;
use crate::options::OptionMode;
use crate::reflect::PassContract;

/// Keeps the text of composed shaders. `made_of` is everything a shader was made from, whole, so
/// a store that finds it (by a strong hash of it) never gives the shader of something else.
pub trait ShaderCache: std::fmt::Debug + Send + Sync {
    /// What was put for `made_of`; `None` when it is not there or is damaged.
    fn get(&self, made_of: &str) -> Option<String>;

    /// Keeps `text` for `made_of`. A store that cannot is no error: it is composed again.
    fn put(&self, made_of: &str, text: &str);
}

/// A composed and checked variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compiled {
    /// The WGSL.
    pub text: String,
    /// The ids of the options no module reads ([`MaterialType::unread_options`]); of use for the
    /// root variant.
    pub unread: Vec<String>,
}

impl Compiled {
    /// As it is kept: the ids in the first line, then the WGSL.
    fn kept(&self) -> String {
        format!("{}\n{}", self.unread.join(" "), self.text)
    }

    fn read(kept: &str) -> Option<Self> {
        let (unread, text) = kept.split_once('\n')?;
        Some(Self {
            text: text.to_owned(),
            unread: unread.split_whitespace().map(str::to_owned).collect(),
        })
    }
}

/// Everything [`compile_variant`] makes a shader from, with its own version. Each part says its
/// length, so two parts never read as one.
fn made_of(
    library: &Library,
    engine: &str,
    ty: &MaterialType,
    contract: &PassContract,
    (modes, bits): (&[OptionMode], u32),
) -> String {
    let mut out = format!("{COMPILER}\n");
    let mut part = |text: &str| {
        let _ = write!(out, "{}:{text}", text.len());
    };
    part(engine);
    part(&ty.module(engine, modes, bits));
    part(&format!("{modes:?} {bits} {:?}", ty.options()));
    part(&format!("{contract:?}"));
    for (name, file, text) in library.modules() {
        part(name);
        part(file);
        part(text);
    }
    out
}

/// [`compile_variant`], or what `cache` kept of it from the same inputs. A shader with an error
/// is not kept.
///
/// # Errors
/// As [`compile_variant`].
pub fn compile_kept(
    library: &Library,
    engine: &str,
    ty: &MaterialType,
    contract: &PassContract,
    variant: (&[OptionMode], u32),
    cache: Option<&dyn ShaderCache>,
) -> Result<Compiled> {
    let cache = cache.map(|c| (c, made_of(library, engine, ty, contract, variant)));
    let kept = cache.as_ref().and_then(|(c, made_of)| c.get(made_of));
    if let Some(compiled) = kept.as_deref().and_then(Compiled::read) {
        return Ok(compiled);
    }
    let composed = compile_variant(library, engine, ty, contract, variant)?;
    let compiled = Compiled {
        unread: ty.unread_options(&composed),
        text: composed.text().to_owned(),
    };
    if let Some((cache, made_of)) = cache {
        cache.put(&made_of, &compiled.kept());
    }
    Ok(compiled)
}
