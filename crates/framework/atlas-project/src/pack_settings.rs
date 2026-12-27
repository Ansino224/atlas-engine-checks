//! The files a project declares for its exported game (L-assets-16): `pack.include` of the
//! settings lists project path globs, and an export packs every content file they match, as it
//! packs a file a document names. It is for the files code opens by a name it builds at run time,
//! which no document and no literal of a script names; a pack run that lacks such a file says so
//! with `ATL-PACK-0014`, naming this setting.
//!
//! ```text
//! //! atlas settings 1
//! { pack: { include: ["sounds/voices/*.wav", "levels/**"] } }
//! ```
//!
//! A glob is the one of the export presets: `/` between segments, `*` and `?` within one, `**`
//! for any number of segments. A model a glob matches is packed with its skeleton and every clip
//! (L-assets-18).

use atlas_core::{err, AtlasError, Result};
use atlas_reflect::Value;

use crate::errors::BAD_PACK_SETTING;
use crate::export_preset::valid_glob;
use crate::settings::parse_settings;

/// The section of the settings about the exported pack.
const SECTION: &str = "pack"; // fixed: the settings key prefix of the pack
/// The key of the list, under [`SECTION`].
const INCLUDE: &str = "include"; // fixed: the settings key of the declared globs

/// The error of the pack setting `key` of the settings `file`.
pub(crate) fn bad_pack_setting(file: &str, key: &str, reason: &str) -> AtlasError {
    err!(BAD_PACK_SETTING, key = key, file = file, reason = reason)
}

/// The globs of `pack.include` of the settings text `text` (read from `file`), in their order;
/// none when the settings declare none.
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0037` naming the key when `pack` is not
/// a struct, has a key other than `include`, or `pack.include` is not a list of distinct globs.
pub fn pack_include_of(file: &str, text: &str) -> Result<Vec<String>> {
    let bad = |key: &str, reason: &str| bad_pack_setting(file, key, reason);
    let document = parse_settings(file, text)?;
    let Some(section) = document.value.field(SECTION) else {
        return Ok(Vec::new());
    };
    let Value::Struct(keys) = section else {
        return Err(bad(SECTION, "it must be a struct of settings"));
    };
    let mut globs: Vec<String> = Vec::new();
    for (key, value) in keys {
        let place = format!("{SECTION}.{key}");
        if key != INCLUDE {
            return Err(bad(&place, "it is an unknown key; the section has include"));
        }
        let Value::List(items) = value else {
            return Err(bad(&place, "it must be a list of project path globs"));
        };
        for (i, item) in items.iter().enumerate() {
            let here = format!("{place}[{i}]");
            let glob = match item {
                Value::Str(glob) if valid_glob(glob) => glob,
                _ => {
                    return Err(bad(
                        &here,
                        "a glob is a project path with `/`, `*`, `?` and `**`, without `..`",
                    ))
                }
            };
            if globs.contains(glob) {
                return Err(bad(&here, "it lists a glob twice"));
            }
            globs.push(glob.clone());
        }
    }
    Ok(globs)
}
