//! The settings a person may change in an exported game (runtime robustness RR-2): how its window
//! opens (`display.mode`, `display.monitor`, `display.width`, `display.height`, `display.vsync`,
//! `display.fps_cap`) and how loud it is (`audio.volume.*`). A project sets what the game starts
//! with. Only when its developer asks (`player_settings.enabled`, off by default) is what the
//! person chooses kept in a file of their own, and then only the settings of
//! `player_settings.keep` (`atlas-runtime`).
//!
//! ```text
//! //! atlas settings 1
//! {
//!   display: { mode: "borderless" },
//!   audio: { volume: { music: 0.6 } },
//!   player_settings: { enabled: true, keep: ["audio.volume.music", "display.mode"] },
//! }
//! ```

use atlas_config::{Apply, Config, Layer, Scope, Spec, Value as Param};
use atlas_core::{err, AtlasError, Result};
use atlas_reflect::Value;

use crate::errors::{BAD_AUDIO_SETTING, BAD_PLAYER_SETTING, BAD_VIEW_SETTING};
use crate::render_settings::{number, section};
use crate::settings::parse_settings;

/// The section of the settings about sound.
const AUDIO: &str = "audio"; // fixed: the settings key prefix of sound
/// The table of the volumes, under [`AUDIO`].
pub(crate) const VOLUME: &str = "volume"; // fixed: the settings key of the volumes
/// The section of the settings about the window.
const DISPLAY: &str = "display"; // fixed: the settings key prefix of the window of a game

/// The section that says what a game keeps of them.
const KEPT: &str = "player_settings"; // fixed: the settings key prefix of the kept settings
/// Whether it keeps any, under [`KEPT`].
const ENABLED: &str = "enabled"; // fixed: the settings key of the switch
/// The list of those it keeps, under [`KEPT`].
const KEEP: &str = "keep"; // fixed: the settings key of the list

/// How a wrong value of a section is refused: from its key and the reason.
type Refusal<'a> = &'a dyn Fn(&str, &str) -> AtlasError;

/// The settings a person may change, with their defaults. Those of the window are stated here
/// because this crate runs without a window; a test holds them equal to `atlas-platform`'s.
#[must_use]
pub(crate) fn player_specs() -> Vec<Spec> {
    let live = |spec: Spec| spec.scope(Scope::Presentation).apply(Apply::Live);
    let volume = |name: &str, doc| {
        live(Spec::new(format!("{AUDIO}.{VOLUME}.{name}"), 1.0_f64).range(0.0, 1.0)).doc(doc)
    };
    vec![
        volume("effects", "Loudness of the effects, from 0 to 1"),
        volume("master", "Loudness of the whole game, from 0 to 1"),
        volume("music", "Loudness of the music, from 0 to 1"),
        live(Spec::new("display.mode", "windowed"))
            .choices(&["windowed", "maximized", "borderless", "exclusive"])
            .doc("How the window occupies the screen"),
        live(Spec::new("display.monitor", "current"))
            .doc("Monitor for fullscreen: current, primary or the name of a monitor (DISPLAY2); primary while that monitor is gone"),
        live(Spec::new("display.width", 1280_i64))
            .range(1.0, 16384.0)
            .unit("px")
            .doc("Window width, or the width of the exclusive mode"),
        live(Spec::new("display.height", 720_i64))
            .range(1.0, 16384.0)
            .unit("px")
            .doc("Window height, or the height of the exclusive mode"),
        live(Spec::new("display.vsync", "on"))
            .choices(&["off", "on", "mailbox", "adaptive"])
            .doc("Vertical sync, resolved against what the surface supports"),
        live(Spec::new("display.fps_cap", 0_i64))
            .range(0.0, 10000.0)
            .unit("fps")
            .doc("Frame rate cap; 0 means none"),
    ]
}

/// The settings a person may change, as the settings text `text` of the project (read from
/// `file`) sets them: its values are the layer [`Layer::Project`], over which the person's
/// choices go as [`Layer::User`]. `None` is a project without settings.
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0051` (the window) or
/// `ATL-PROJECT-0034` (sound) naming the key when a section is not a struct, a volume has no such
/// name, or a value is not one the setting takes.
pub fn player_settings_of(file: &str, text: Option<&str>) -> Result<Config> {
    let mut config = Config::new(player_specs())?;
    let Some(text) = text else {
        return Ok(config);
    };
    let document = parse_settings(file, text)?.value;
    let window = |key: &str, reason: &str| -> AtlasError {
        err!(BAD_VIEW_SETTING, key = key, file = file, reason = reason)
    };
    let sound = |key: &str, reason: &str| -> AtlasError {
        err!(BAD_AUDIO_SETTING, key = key, file = file, reason = reason)
    };
    let display = section(&document, DISPLAY, DISPLAY, &window)?;
    let audio = section(&document, AUDIO, AUDIO, &sound)?;
    let table = format!("{AUDIO}.{VOLUME}");
    let volume = match audio {
        Some(audio) => section(audio, VOLUME, &table, &sound)?,
        None => None,
    };
    if let Some(Value::Struct(names)) = volume {
        for (name, _) in names {
            let key = format!("{table}.{name}");
            if config.spec(&key).is_none() {
                let reason = "it is an unknown key; the volumes are master, music and effects";
                return Err(sound(&key, reason));
            }
        }
    }
    for spec in player_specs() {
        let key = spec.key();
        let name = key.rsplit('.').next().unwrap_or_default();
        let (from, bad): (_, Refusal<'_>) = if key.starts_with(DISPLAY) {
            (display, &window)
        } else {
            (volume, &sound)
        };
        let Some(value) = from.and_then(|section| section.field(name)) else {
            continue;
        };
        let value = param(&spec, value).ok_or_else(|| bad(key, &reason(&spec)))?;
        config
            .set(Layer::Project, key, value)
            .map_err(|_| bad(key, &reason(&spec)))?;
    }
    Ok(config)
}

/// The keys of the settings an exported game keeps for the person between its runs, as the
/// settings text `text` of the project (read from `file`) asks: none unless
/// `player_settings.enabled` is `true`, else those of `player_settings.keep`, else every one of
/// [`player_settings_of`]. A game that keeps none has no such file.
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0053` naming the key when
/// `player_settings` is not a struct or has another key, `enabled` is not `true` or `false`, or
/// `keep` is not a list of those keys, each once.
pub fn kept_player_settings_of(file: &str, text: Option<&str>) -> Result<Vec<String>> {
    let Some(text) = text else {
        return Ok(Vec::new());
    };
    let bad = |key: &str, reason: &str| -> AtlasError {
        err!(BAD_PLAYER_SETTING, key = key, file = file, reason = reason)
    };
    let document = parse_settings(file, text)?.value;
    let Some(Value::Struct(fields)) = section(&document, KEPT, KEPT, &bad)? else {
        return Ok(Vec::new());
    };
    let every: Vec<String> = player_specs().iter().map(|s| s.key().to_owned()).collect();
    let (mut enabled, mut keep) = (false, None);
    for (name, value) in fields {
        let place = format!("{KEPT}.{name}");
        match (name.as_str(), value) {
            (ENABLED, Value::Bool(on)) => enabled = *on,
            (ENABLED, _) => return Err(bad(&place, "it must be true or false")),
            (KEEP, Value::List(items)) => keep = Some(kept_keys(items, &every, &place, &bad)?),
            (KEEP, _) => return Err(bad(&place, "it must be a list of settings")),
            _ => {
                let reason = "it is an unknown key; the section has enabled and keep";
                return Err(bad(&place, reason));
            }
        }
    }
    Ok(if enabled {
        keep.unwrap_or(every)
    } else {
        Vec::new()
    })
}

/// The keys `items` of the list at `place` name, each one of `every` and once.
fn kept_keys(
    items: &[Value],
    every: &[String],
    place: &str,
    bad: &dyn Fn(&str, &str) -> AtlasError,
) -> Result<Vec<String>> {
    let mut keys: Vec<String> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let here = format!("{place}[{i}]");
        let key = match item {
            Value::Str(key) if every.contains(key) => key,
            _ => {
                let reason = format!("it must be one of `{}`", every.join("`, `"));
                return Err(bad(&here, &reason));
            }
        };
        if keys.contains(key) {
            return Err(bad(&here, "it lists a setting twice"));
        }
        keys.push(key.clone());
    }
    Ok(keys)
}

/// `value` as `spec` holds it; `None` for another kind.
fn param(spec: &Spec, value: &Value) -> Option<Param> {
    match (spec.default_value(), value) {
        (Param::Float(_), value) => number(value).map(Param::Float),
        (Param::Int(_), Value::UInt(n)) => i64::try_from(*n).ok().map(Param::Int),
        (Param::Text(_), Value::Str(text)) => Some(Param::Text(text.clone())),
        _ => None,
    }
}

/// What a value of `spec` must be.
fn reason(spec: &Spec) -> String {
    let whole = matches!(spec.default_value(), Param::Int(_));
    match spec.range_of() {
        Some((low, high)) => {
            let kind = if whole { "whole number" } else { "number" };
            format!("it must be a {kind} from {low} to {high}")
        }
        None if spec.choices_of().is_empty() => "it must be text".to_owned(),
        None => format!("it must be one of `{}`", spec.choices_of().join("`, `")),
    }
}
