//! The `samplers` of a glTF file as texture samplers: the OpenGL filter and wrap numbers of
//! the specification (section 5.26), each checked. A minifying filter without a mipmap part
//! (`NEAREST`, `LINEAR`) keeps its texel filter and blends mips the same way, because Atlas
//! always uploads a mip chain (a texture drawn smaller than its size would alias otherwise).

use atlas_core::Result;

use super::doc::{array, opt_usize};
use super::json::Json;
use super::{damaged, within, GltfLimits};
use crate::{TextureFilter, TextureSampler, TextureWrap};

const NEAREST: usize = 9728; // fixed: glTF magFilter and minFilter NEAREST
const LINEAR: usize = 9729; // fixed: glTF magFilter and minFilter LINEAR
const NEAREST_MIPMAP_NEAREST: usize = 9984; // fixed: glTF minFilter
const LINEAR_MIPMAP_NEAREST: usize = 9985; // fixed: glTF minFilter
const NEAREST_MIPMAP_LINEAR: usize = 9986; // fixed: glTF minFilter
const LINEAR_MIPMAP_LINEAR: usize = 9987; // fixed: glTF minFilter
const CLAMP_TO_EDGE: usize = 33071; // fixed: glTF wrapS and wrapT
const MIRRORED_REPEAT: usize = 33648; // fixed: glTF wrapS and wrapT
const REPEAT: usize = 10497; // fixed: glTF wrapS and wrapT

fn wrap(item: &Json, key: &str, what: &str) -> Result<TextureWrap> {
    match opt_usize(item, key, what)? {
        None | Some(REPEAT) => Ok(TextureWrap::Repeat),
        Some(CLAMP_TO_EDGE) => Ok(TextureWrap::Clamp),
        Some(MIRRORED_REPEAT) => Ok(TextureWrap::Mirror),
        Some(other) => Err(damaged(format!(
            "`{key}` of {what} is {other}, not a wrap mode"
        ))),
    }
}

/// Reads every sampler of the file, in file order.
///
/// # Errors
/// `ATL-IMPORT-0007` for a filter or wrap number the specification does not define,
/// `ATL-IMPORT-0008` for more samplers than the texture limit.
pub(super) fn parse_samplers(root: &Json, limits: &GltfLimits) -> Result<Vec<TextureSampler>> {
    use TextureFilter::{Linear, Nearest};
    let items = array(root, "samplers")?;
    within("texture_count", items.len(), limits.texture_count)?;
    let mut samplers = Vec::with_capacity(items.len());
    for (at, item) in items.iter().enumerate() {
        let what = format!("sampler {at}");
        let mag = match opt_usize(item, "magFilter", &what)? {
            None | Some(LINEAR) => Linear,
            Some(NEAREST) => Nearest,
            Some(other) => {
                return Err(damaged(format!("`magFilter` of {what} is {other}")));
            }
        };
        let (min, mip) = match opt_usize(item, "minFilter", &what)? {
            None | Some(LINEAR | LINEAR_MIPMAP_LINEAR) => (Linear, Linear),
            Some(NEAREST | NEAREST_MIPMAP_NEAREST) => (Nearest, Nearest),
            Some(LINEAR_MIPMAP_NEAREST) => (Linear, Nearest),
            Some(NEAREST_MIPMAP_LINEAR) => (Nearest, Linear),
            Some(other) => {
                return Err(damaged(format!("`minFilter` of {what} is {other}")));
            }
        };
        samplers.push(TextureSampler {
            mag,
            min,
            mip,
            wrap_u: wrap(item, "wrapS", &what)?,
            wrap_v: wrap(item, "wrapT", &what)?,
            anisotropy: 1,
        });
    }
    Ok(samplers)
}
