//! The sounds a project declares (AU-P5b): `audio.preload` of the settings lists the sound files
//! and sound assets a run loads with its scene and an export packs, for the sounds only code plays.
//!
//! ```text
//! //! atlas settings 1
//! { audio: { preload: ["sounds/steps.atl", "sounds/hit.wav"] } }
//! ```

use atlas_assets::ProjectPath;
use atlas_core::{err, AtlasError, Result};
use atlas_reflect::Value;

use crate::errors::BAD_AUDIO_SETTING;
use crate::player_settings::VOLUME;
use crate::settings::parse_settings;

/// The section of the settings about sound.
const SECTION: &str = "audio"; // fixed: the settings key prefix of sound
/// The key of the list, under [`SECTION`].
const PRELOAD: &str = "preload"; // fixed: the settings key of the sounds loaded with the scene

/// The sounds of `audio.preload` of the settings text `text` (read from `file`), in their order;
/// none when the settings list none.
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0034` naming the key when `audio` is not
/// a struct, has a key other than `preload` and `volume` ([`player_settings_of`](crate::player_settings_of)), or `audio.preload` is not a list of distinct project
/// paths.
pub fn preload_sounds_of(file: &str, text: &str) -> Result<Vec<String>> {
    let bad = |key: &str, reason: &str| -> AtlasError {
        err!(BAD_AUDIO_SETTING, key = key, file = file, reason = reason)
    };
    let document = parse_settings(file, text)?;
    let Some(section) = document.value.field(SECTION) else {
        return Ok(Vec::new());
    };
    let Value::Struct(keys) = section else {
        return Err(bad(SECTION, "it must be a struct of settings"));
    };
    let mut sounds: Vec<String> = Vec::new();
    for (key, value) in keys {
        let place = format!("{SECTION}.{key}");
        if key == VOLUME {
            continue;
        }
        if key != PRELOAD {
            let reason = "it is an unknown key; the section has preload and volume";
            return Err(bad(&place, reason));
        }
        let Value::List(items) = value else {
            return Err(bad(&place, "it must be a list of sound paths"));
        };
        for item in items {
            let Value::Str(path) = item else {
                return Err(bad(&place, "each entry must be a path in quotes"));
            };
            if ProjectPath::new(path).is_err() {
                return Err(bad(&place, "each entry must be a path inside the project"));
            }
            if sounds.contains(path) {
                return Err(bad(&place, "it lists a path twice"));
            }
            sounds.push(path.clone());
        }
    }
    Ok(sounds)
}
