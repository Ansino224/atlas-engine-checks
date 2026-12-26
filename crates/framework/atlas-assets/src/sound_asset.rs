//! The `sound_asset` document (AU-P5a, feature `audio`): the text form of a
//! [`SoundAsset`](atlas_audio::SoundAsset).
//!
//! ```text
//! //! atlas sound_asset 1
//! {
//!   clips: [
//!     { sound: "sounds/step_a.wav", weight: 2.0 },
//!     { sound: "sounds/step_b.wav", gain: 0.8, pitch: 1.1, delay_ms: 10.0 },
//!   ],
//!   mode: "random", avoid_repeat: true,
//!   volume: [0.8, 1.0], pitch: [0.95, 1.05], delay_ms: [0.0, 20.0],
//!   cooldown_ms: 50.0, max_instances: 4, steal: "oldest", bus: "effects",
//! }
//! ```
//!
//! Only `clips` (and the `sound` of each) is needed. A key that the chosen mode does not read
//! (`weight` and `avoid_repeat` outside `random`) is refused, as an unknown key is. Every refusal
//! is `ATL-AUDIO-0013` with the file and the path of the field.

use atlas_audio::{bad_asset, Bus, PickMode, SoundAsset, SoundClip, Span, StealRule};
use atlas_core::{AtlasError, Result};
use atlas_format::{parse, Limits};
use atlas_reflect::Value;

/// The document type in the header.
pub const SOUND_ASSET_TYPE: &str = "sound_asset"; // fixed: the format name of formats.toml
/// The version this build reads.
pub const SOUND_ASSET_VERSION: u32 = 1; // fixed: the schema version of the sound_asset document
/// The largest document read: 64 clips take a tenth of it.
const MAX_BYTES: usize = 64 << 10; // fixed: refuse more before parsing

const KEYS: [&str; 10] = [
    "clips",
    "mode",
    "avoid_repeat",
    "volume",
    "pitch",
    "delay_ms",
    "cooldown_ms",
    "max_instances",
    "steal",
    "bus",
]; // fixed: the format
const CLIP_KEYS: [&str; 5] = ["sound", "gain", "pitch", "delay_ms", "weight"]; // fixed: the format

/// The fields of a struct, at `path` of `file`.
struct Reader<'a> {
    file: &'a str,
    path: String,
    fields: &'a [(String, Value)],
}

impl<'a> Reader<'a> {
    fn new(file: &'a str, path: &str, value: &'a Value, known: &[&str]) -> Result<Self> {
        let Value::Struct(fields) = value else {
            return Err(bad_asset(file, path, "it must be a struct `{ .. }`"));
        };
        let reader = Self {
            file,
            path: path.to_owned(),
            fields,
        };
        if let Some((key, _)) = fields.iter().find(|(k, _)| !known.contains(&k.as_str())) {
            let reason = format!("it is not a key; the keys are: {}", known.join(", "));
            return Err(reader.bad(key, &reason));
        }
        Ok(reader)
    }

    fn bad(&self, key: &str, reason: &str) -> AtlasError {
        let field = if self.path.is_empty() {
            key.to_owned()
        } else {
            format!("{}.{key}", self.path)
        };
        bad_asset(self.file, &field, reason)
    }

    fn get(&self, key: &str) -> Option<&'a Value> {
        self.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn text(&self, key: &str) -> Result<Option<&'a str>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::Str(s)) => Ok(Some(s)),
            Some(_) => Err(self.bad(key, "it must be a string")),
        }
    }

    /// One of the named values, or `default` without the key.
    fn choice<T: Copy>(&self, key: &str, default: T, names: &[(&str, T)]) -> Result<T> {
        let Some(text) = self.text(key)? else {
            return Ok(default);
        };
        names
            .iter()
            .find(|(name, _)| *name == text)
            .map(|(_, value)| *value)
            .ok_or_else(|| {
                let known: Vec<&str> = names.iter().map(|(name, _)| *name).collect();
                self.bad(key, &format!("it is one of: {}", known.join(", ")))
            })
    }

    fn number(&self, key: &str, default: f32) -> Result<f32> {
        match self.get(key) {
            None => Ok(default),
            Some(value) => number(value).ok_or_else(|| self.bad(key, "it must be a number")),
        }
    }

    fn span(&self, key: &str, default: Span) -> Result<Span> {
        let Some(value) = self.get(key) else {
            return Ok(default);
        };
        let pair = match value {
            Value::List(items) => match items.as_slice() {
                [min, max] => number(min).zip(number(max)),
                _ => None,
            },
            _ => None,
        };
        pair.map(|(min, max)| Span { min, max })
            .ok_or_else(|| self.bad(key, "it must be two numbers `[min, max]`"))
    }
}

fn number(value: &Value) -> Option<f32> {
    Some(match value {
        Value::Float(f) => *f as f32,
        Value::Int(i) => *i as f32,
        Value::UInt(u) => *u as f32,
        _ => return None,
    })
}

fn clip(file: &str, i: usize, value: &Value) -> Result<SoundClip> {
    let r = Reader::new(file, &format!("clips[{i}]"), value, &CLIP_KEYS)?;
    let sound = r
        .text("sound")?
        .ok_or_else(|| r.bad("sound", "it is missing"))?;
    let whole = SoundClip::new(sound);
    Ok(SoundClip {
        gain: r.number("gain", whole.gain)?,
        pitch: r.number("pitch", whole.pitch)?,
        delay_ms: r.number("delay_ms", whole.delay_ms)?,
        weight: r.number("weight", whole.weight)?,
        ..whole
    })
}

/// Reads and checks a `sound_asset` document.
///
/// # Errors
/// `ATL-AUDIO-0013` with `file` and the field for a document of another type, an unknown key, a
/// missing field, a value of the wrong kind or out of range; the errors of the format
/// (`ATL-FORMAT-*`) for text that is not a document or a version this build does not read.
pub fn sound_asset_of(file: &str, text: &str) -> Result<SoundAsset> {
    let limits = Limits {
        max_bytes: MAX_BYTES,
        ..Limits::default()
    };
    let document = parse(file, text, &limits)?;
    if document.header.doc_type != SOUND_ASSET_TYPE {
        let reason = format!(
            "the document type is `{}`, not `{SOUND_ASSET_TYPE}`",
            document.header.doc_type
        );
        return Err(bad_asset(file, "the header", &reason));
    }
    document.expect_version(file, SOUND_ASSET_VERSION)?;
    let r = Reader::new(file, "", &document.value, &KEYS)?;
    let clips = match r.get("clips") {
        Some(Value::List(items)) => items
            .iter()
            .enumerate()
            .map(|(i, item)| clip(file, i, item))
            .collect::<Result<Vec<_>>>()?,
        Some(_) => return Err(r.bad("clips", "it must be a list `[ .. ]`")),
        None => return Err(r.bad("clips", "it is missing")),
    };
    let whole = SoundAsset::new(clips);
    let modes = [
        ("random", PickMode::Random),
        ("shuffle", PickMode::Shuffle),
        ("sequence", PickMode::Sequence),
        ("layer", PickMode::Layer),
    ];
    let rules = [
        ("oldest", StealRule::Oldest),
        ("quietest", StealRule::Quietest),
        ("furthest", StealRule::Furthest),
        ("none", StealRule::None),
    ];
    let buses = [
        ("effects", Some(Bus::Effects)),
        ("music", Some(Bus::Music)),
        ("master", Some(Bus::Master)),
    ];
    let mode = r.choice("mode", whole.mode, &modes)?;
    let avoid_repeat = match r.get("avoid_repeat") {
        None => whole.avoid_repeat,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(r.bad("avoid_repeat", "it must be `true` or `false`")),
    };
    if mode != PickMode::Random {
        let only = "only mode `random` reads it";
        if r.get("avoid_repeat").is_some() {
            return Err(r.bad("avoid_repeat", only));
        }
        let Some(Value::List(items)) = r.get("clips") else {
            return Err(r.bad("clips", "it is missing"));
        };
        if let Some(i) = items.iter().position(|c| c.field("weight").is_some()) {
            return Err(r.bad(&format!("clips[{i}].weight"), only));
        }
    }
    let limit = "it must be a whole number from 1 to 4096";
    let max_instances = match r.get("max_instances") {
        None => None,
        Some(Value::Int(n)) => Some(u32::try_from(*n).map_err(|_| r.bad("max_instances", limit))?),
        Some(Value::UInt(n)) => Some(u32::try_from(*n).map_err(|_| r.bad("max_instances", limit))?),
        Some(_) => return Err(r.bad("max_instances", limit)),
    };
    let asset = SoundAsset {
        mode,
        avoid_repeat,
        volume: r.span("volume", whole.volume)?,
        pitch: r.span("pitch", whole.pitch)?,
        delay_ms: r.span("delay_ms", whole.delay_ms)?,
        cooldown_ms: r.number("cooldown_ms", whole.cooldown_ms)?,
        max_instances,
        steal: r.choice("steal", whole.steal, &rules)?,
        bus: r.choice("bus", None, &buses)?,
        ..whole
    };
    asset.check(file)?;
    Ok(asset)
}

#[cfg(test)]
#[path = "sound_asset_tests.rs"]
mod tests;
