//! Conversions between the JSON of the wire and the values of the command registry.

use atlas_command::{Hit, Tier};
use atlas_reflect::Value;

use crate::json_util::{obj, text};
use crate::Json;

/// A JSON argument as a registry value.
pub fn to_value(json: &Json) -> Value {
    match json {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Bool(*b),
        Json::Int(n) => Value::Int(*n),
        Json::Float(f) => Value::Float(*f),
        Json::Str(s) => Value::Str(s.clone()),
        Json::Array(items) => Value::List(items.iter().map(to_value).collect()),
        Json::Object(fields) => Value::Struct(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), to_value(v)))
                .collect(),
        ),
    }
}

/// A registry value as JSON (an integer too large for `i64` becomes text, never a lossy number).
pub fn to_json(value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Bool(b) => Json::Bool(*b),
        Value::Int(n) => Json::Int(*n),
        Value::UInt(n) => i64::try_from(*n).map_or_else(|_| Json::Str(n.to_string()), Json::Int),
        Value::Float(f) => Json::Float(*f),
        Value::Str(s) => Json::Str(s.clone()),
        Value::List(items) => Json::Array(items.iter().map(to_json).collect()),
        Value::Struct(fields) => Json::Object(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), to_json(v)))
                .collect(),
        ),
    }
}

/// The short tier name used in tool arguments and results.
pub fn tier_key(tier: Tier) -> &'static str {
    match tier {
        Tier::Read => "read",
        Tier::Edit => "edit",
        Tier::Run => "run",
        Tier::Dangerous => "dangerous",
    }
}

/// The tier named by a short name.
pub fn parse_tier(name: &str) -> Option<Tier> {
    [Tier::Read, Tier::Edit, Tier::Run, Tier::Dangerous]
        .into_iter()
        .find(|t| tier_key(*t) == name)
}

/// One `cmd.find` hit; with `shown`, also the presentation fields the command declares.
pub fn hit_json(hit: &Hit, shown: bool) -> Json {
    let mut fields = vec![("id", text(hit.id.clone()))];
    if let Some(summary) = &hit.summary {
        fields.push(("summary", text(summary.clone())));
    }
    fields.push(("tier", text(tier_key(hit.tier))));
    fields.push(("available", Json::Bool(hit.available)));
    if let Some(reason) = hit.reason {
        fields.push(("reason", text(reason)));
    }
    if let Some(args) = &hit.args {
        fields.push(("args", text(args.clone())));
    }
    if let Some(result) = &hit.result {
        fields.push(("result", text(result.clone())));
    }
    if shown {
        let p = &hit.presentation;
        let declared = [
            ("title_key", &p.title_key),
            ("icon", &p.icon),
            ("shortcut", &p.default_shortcut),
            ("when", &p.when),
            ("category", &p.category),
        ];
        for (name, value) in declared {
            if let Some(value) = value {
                fields.push((name, text(value.clone())));
            }
        }
    }
    obj(fields)
}
