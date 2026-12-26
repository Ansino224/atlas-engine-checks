//! The `sound` block of a settings document (AU-P5b): the text form of
//! [`atlas_audio::SoundSettings`].

use atlas_audio::{LoadType, SoundSettings, StoredAs};
use atlas_core::Result;
use atlas_reflect::Value;

use crate::settings::invalid;

/// The names of the load types.
const LOADS: [(&str, LoadType); 4] = [
    ("auto", LoadType::Auto),
    ("decoded", LoadType::Decoded),
    ("compressed", LoadType::Compressed),
    ("streamed", LoadType::Streamed),
]; // fixed: the format
/// The names of the encodings.
const ENCODINGS: [(&str, StoredAs); 4] = [
    ("auto", StoredAs::Auto),
    ("qoa", StoredAs::Qoa),
    ("pcm16", StoredAs::Pcm16),
    ("vorbis_kept", StoredAs::VorbisKept),
]; // fixed: the format
/// The `loop` of a sound that repeats whole.
const NO_LOOP: &str = "none"; // fixed: the format

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Float(n) => Some(*n),
        Value::Int(n) => Some(*n as f64),
        Value::UInt(n) => Some(*n as f64),
        _ => None,
    }
}

fn whole(value: &Value) -> Option<u64> {
    match value {
        Value::Int(n) => u64::try_from(*n).ok(),
        Value::UInt(n) => Some(*n),
        _ => None,
    }
}

fn flag(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

/// A list of two values.
fn pair<T>(value: &Value, read: fn(&Value) -> Option<T>) -> Option<[T; 2]> {
    let Value::List(items) = value else {
        return None;
    };
    let [a, b] = items.as_slice() else {
        return None;
    };
    Some([read(a)?, read(b)?])
}

fn known<T: Copy>(table: &[(&str, T)], value: &Value) -> Option<T> {
    let Value::Str(text) = value else { return None };
    table.iter().find(|(n, _)| n == text).map(|(_, v)| *v)
}

/// Reads the block: every key is optional.
pub(crate) fn parse_sound(file: &str, fields: &[(String, Value)]) -> Result<SoundSettings> {
    let mut out = SoundSettings::default();
    for (key, value) in fields {
        let read = match key.as_str() {
            "gain_db" => number(value).map(|n| out.gain_db = n),
            "trim" => pair(value, number).map(|p| out.trim = Some(p)),
            "fade_in" => number(value).map(|n| out.fade_in = n),
            "fade_out" => number(value).map(|n| out.fade_out = n),
            "loop" if *value == Value::Str(NO_LOOP.to_owned()) => Some(()),
            "loop" => pair(value, whole).map(|p| out.loop_points = Some(p)),
            "force_mono" => flag(value).map(|b| out.force_mono = b),
            "load" => known(&LOADS, value).map(|v| out.load = v),
            "encoding" => known(&ENCODINGS, value).map(|v| out.encoding = v),
            _ => return Err(invalid(file, format!("unknown key `sound.{key}`"))),
        };
        if read.is_none() {
            return Err(invalid(file, format!("`sound.{key}` has a wrong value")));
        }
    }
    match out.problem() {
        Some(reason) => Err(invalid(file, format!("in `sound`, {reason}"))),
        None => Ok(out),
    }
}

/// The block of `sound`, with the values that are not the defaults.
pub(crate) fn sound_value(sound: &SoundSettings) -> Value {
    let default = SoundSettings::default();
    let mut fields = Vec::new();
    let mut add = |key: &str, set: bool, value: Value| {
        if set {
            fields.push((key.to_owned(), value));
        }
    };
    let name = |n: Option<&str>| Value::Str(n.unwrap_or_default().to_owned());
    add("gain_db", sound.gain_db != 0.0, Value::Float(sound.gain_db));
    let trim = sound.trim.unwrap_or_default().map(Value::Float);
    add("trim", sound.trim.is_some(), Value::List(trim.to_vec()));
    add("fade_in", sound.fade_in != 0.0, Value::Float(sound.fade_in));
    add(
        "fade_out",
        sound.fade_out != 0.0,
        Value::Float(sound.fade_out),
    );
    let points = sound.loop_points.unwrap_or_default().map(Value::UInt);
    add(
        "loop",
        sound.loop_points.is_some(),
        Value::List(points.to_vec()),
    );
    add("force_mono", sound.force_mono, Value::Bool(true));
    let load = LOADS.iter().find(|(_, v)| *v == sound.load);
    add(
        "load",
        sound.load != default.load,
        name(load.map(|(n, _)| *n)),
    );
    let encoding = ENCODINGS.iter().find(|(_, v)| *v == sound.encoding);
    add(
        "encoding",
        sound.encoding != default.encoding,
        name(encoding.map(|(n, _)| *n)),
    );
    Value::Struct(fields)
}
