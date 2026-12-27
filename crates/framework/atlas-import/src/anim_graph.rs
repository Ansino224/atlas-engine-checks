//! The `anim_graph` document (AN-6): the text form of an animation graph of `atlas-anim`.
//!
//! ```text
//! //! atlas anim_graph 1
//! {
//!   parameters: [ { name: "speed", kind: "float", default: 0.0 }, { name: "jump", kind: "trigger" } ],
//!   states: [
//!     { name: "idle", clip: "Idle" },
//!     { name: "move", blend: { by: "speed", points: [ { at: 0.0, clip: "Idle" }, { at: 2.0, clip: "Walk" } ] } },
//!     { name: "jump", clip: "Jump", loop: false },
//!   ],
//!   transitions: [
//!     { from: "idle", to: "move", when: [ { param: "speed", op: ">", value: 0.1 } ], fade: 0.25 },
//!     { from: "jump", to: "idle", when: [], exit_time: 1.0, fade: 0.2 },
//!   ],
//! }
//! ```
//!
//! A parameter's `kind` is `float` (default 0), `bool` (default false) or `trigger`; a state has
//! a `clip` or a `blend` (and an optional `speed`, default 1, and `loop`, default true); a
//! condition tests a float with `op` (`<`, `<=`, `>`, `>=`) and `value`, a bool with `is`, or a
//! trigger with neither; `exit_time` and `fade` (default 0) are optional. This reader checks the
//! shape; [`atlas_anim::compile`] checks the names and numbers. Every refusal is
//! `ATL-ANIM-0010` with the file and the path of the field.

use atlas_anim::errors::BAD_GRAPH;
use atlas_anim::{
    compile, BlendPoint, Compare, CompiledGraph, Condition, GraphDesc, Motion, ParamDesc,
    ParamValue, StateDesc, Test, TransitionDesc,
};
use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, Limits};
use atlas_reflect::Value;

/// The document type in the header.
const DOC_TYPE: &str = "anim_graph"; // fixed: the format name of formats.toml
/// The version this build writes and reads.
const VERSION: u32 = 1; // fixed: the schema version of the anim_graph document
/// The largest document read; a graph is small.
const MAX_BYTES: usize = 256 << 10; // fixed: refuse more before parsing

type Fields = [(String, Value)];

/// A refusal at `path` of `file`.
fn bad(file: &str, path: &str, reason: impl Into<String>) -> AtlasError {
    let reason: String = reason.into();
    err!(BAD_GRAPH, path = format!("{file}:{path}"), reason = reason)
}

/// Reads the fields of a struct, refusing keys outside `known`.
struct Reader<'a> {
    file: &'a str,
    path: String,
    fields: &'a Fields,
}

impl<'a> Reader<'a> {
    fn new(file: &'a str, path: String, value: &'a Value, known: &[&str]) -> Result<Self> {
        let Value::Struct(fields) = value else {
            return Err(bad(file, &path, "it must be a struct `{ .. }`"));
        };
        if let Some((key, _)) = fields.iter().find(|(k, _)| !known.contains(&k.as_str())) {
            let reason = format!("unknown key `{key}`; the keys are: {}", known.join(", "));
            return Err(bad(file, &path, reason));
        }
        Ok(Self { file, path, fields })
    }

    fn at(&self, key: &str) -> String {
        if self.path.is_empty() {
            key.to_owned()
        } else {
            format!("{}.{key}", self.path)
        }
    }

    fn get(&self, key: &str) -> Option<&'a Value> {
        self.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn wrong(&self, key: &str, want: &str) -> AtlasError {
        bad(self.file, &self.at(key), format!("it must be {want}"))
    }

    fn text(&self, key: &str) -> Result<Option<&'a str>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::Str(s)) => Ok(Some(s.as_str())),
            Some(_) => Err(self.wrong(key, "a string")),
        }
    }

    fn name(&self, key: &str) -> Result<String> {
        self.text(key)?
            .map(str::to_owned)
            .ok_or_else(|| bad(self.file, &self.at(key), "it is missing"))
    }

    fn number(&self, key: &str) -> Result<Option<f32>> {
        Ok(match self.get(key) {
            None => None,
            Some(Value::Float(f)) => Some(*f as f32),
            Some(Value::Int(i)) => Some(*i as f32),
            Some(Value::UInt(u)) => Some(*u as f32),
            Some(_) => return Err(self.wrong(key, "a number")),
        })
    }

    fn flag(&self, key: &str) -> Result<Option<bool>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(_) => Err(self.wrong(key, "`true` or `false`")),
        }
    }

    fn list(&self, key: &str) -> Result<&'a [Value]> {
        match self.get(key) {
            None => Ok(&[]),
            Some(Value::List(items)) => Ok(items),
            Some(_) => Err(self.wrong(key, "a list `[ .. ]`")),
        }
    }
}

/// The names of the clips the states of `graph` play, each once, in the order they name them.
fn clip_names(graph: &GraphDesc) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for state in &graph.states {
        let used: Vec<&String> = match &state.motion {
            Motion::Clip(clip) => vec![clip],
            Motion::Blend1d { points, .. } => points.iter().map(|p| &p.clip).collect(),
        };
        for name in used {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
    }
    names
}

/// Reads an `anim_graph` document and compiles it against the clips its states name, which are
/// given back in the order it was compiled with.
///
/// # Errors
/// As [`anim_graph_of`], and `ATL-ANIM-0010` for a graph that does not compile.
pub fn compiled_graph(file: &str, text: &str) -> Result<(CompiledGraph, Vec<String>)> {
    let graph = anim_graph_of(file, text)?;
    let names = clip_names(&graph);
    let known: Vec<&str> = names.iter().map(String::as_str).collect();
    Ok((compile(&graph, &known)?, names))
}

/// Reads an `anim_graph` document.
///
/// # Errors
/// `ATL-ANIM-0010` with `file` and the path of the field for a document of another type, an
/// unknown key, a missing field or a value of the wrong kind; the errors of the format
/// (`ATL-FORMAT-*`) for text that is not a document or a version this build does not read.
pub fn anim_graph_of(file: &str, text: &str) -> Result<GraphDesc> {
    let limits = Limits {
        max_bytes: MAX_BYTES,
        ..Limits::default()
    };
    let document = parse(file, text, &limits)?;
    if document.header.doc_type != DOC_TYPE {
        let reason = format!(
            "the document type is `{}`, not `{DOC_TYPE}`",
            document.header.doc_type
        );
        return Err(bad(file, "", reason));
    }
    document.expect_version(file, VERSION)?;
    let root = Reader::new(
        file,
        String::new(),
        &document.value,
        &["parameters", "states", "transitions"],
    )?;
    let mut graph = GraphDesc::default();
    for (i, item) in root.list("parameters")?.iter().enumerate() {
        graph
            .parameters
            .push(parameter(file, format!("parameters[{i}]"), item)?);
    }
    for (i, item) in root.list("states")?.iter().enumerate() {
        graph.states.push(state(file, i, item)?);
    }
    for (i, item) in root.list("transitions")?.iter().enumerate() {
        graph.transitions.push(transition(file, i, item)?);
    }
    Ok(graph)
}

fn parameter(file: &str, path: String, item: &Value) -> Result<ParamDesc> {
    let r = Reader::new(file, path, item, &["name", "kind", "default"])?;
    let name = r.name("name")?;
    let default = match r.name("kind")?.as_str() {
        "float" => ParamValue::Float(r.number("default")?.unwrap_or(0.0)),
        "bool" => ParamValue::Bool(r.flag("default")?.unwrap_or(false)),
        "trigger" if r.get("default").is_none() => ParamValue::Trigger,
        "trigger" => return Err(bad(file, &r.at("default"), "a trigger has no default")),
        other => {
            let reason = format!("`{other}` is not `float`, `bool` or `trigger`");
            return Err(bad(file, &r.at("kind"), reason));
        }
    };
    Ok(ParamDesc { name, default })
}

fn state(file: &str, i: usize, item: &Value) -> Result<StateDesc> {
    let known = ["name", "clip", "blend", "speed", "loop"];
    let r = Reader::new(file, format!("states[{i}]"), item, &known)?;
    let name = r.name("name")?;
    let r = Reader {
        path: format!("states[{name}]"),
        ..r
    };
    let motion = match (r.text("clip")?, r.get("blend")) {
        (Some(clip), None) => Motion::Clip(clip.to_owned()),
        (None, Some(blend)) => {
            let b = Reader::new(file, r.at("blend"), blend, &["by", "points"])?;
            let param = b.name("by")?;
            let mut points = Vec::new();
            for (k, p) in b.list("points")?.iter().enumerate() {
                let p = Reader::new(file, format!("{}[{k}]", b.at("points")), p, &["at", "clip"])?;
                let at = p
                    .number("at")?
                    .ok_or_else(|| bad(file, &p.at("at"), "it is missing"))?;
                points.push(BlendPoint {
                    at,
                    clip: p.name("clip")?,
                });
            }
            Motion::Blend1d { param, points }
        }
        _ => {
            return Err(bad(
                file,
                &r.path,
                "a state has a `clip` or a `blend`, one of them",
            ))
        }
    };
    Ok(StateDesc {
        name,
        motion,
        speed: r.number("speed")?.unwrap_or(1.0),
        looping: r.flag("loop")?.unwrap_or(true),
    })
}

fn condition(file: &str, path: String, item: &Value) -> Result<Condition> {
    let r = Reader::new(file, path, item, &["param", "op", "value", "is"])?;
    let param = r.name("param")?;
    let test = match (r.text("op")?, r.number("value")?, r.flag("is")?) {
        (None, None, None) => Test::Trigger,
        (None, None, Some(is)) => Test::Bool(is),
        (Some(op), Some(value), None) => {
            let op = match op {
                "<" => Compare::Less,
                "<=" => Compare::LessEq,
                ">" => Compare::Greater,
                ">=" => Compare::GreaterEq,
                other => {
                    let reason = format!("`{other}` is not `<`, `<=`, `>` or `>=`");
                    return Err(bad(file, &r.at("op"), reason));
                }
            };
            Test::Float(op, value)
        }
        _ => {
            let reason = "a condition has `op` and `value` (a float), `is` (a bool) or neither \
                          (a trigger)";
            return Err(bad(file, &r.path, reason));
        }
    };
    Ok(Condition { param, test })
}

fn transition(file: &str, i: usize, item: &Value) -> Result<TransitionDesc> {
    let known = ["from", "to", "when", "exit_time", "fade"];
    let r = Reader::new(file, format!("transitions[{i}]"), item, &known)?;
    let mut conditions = Vec::new();
    for (j, c) in r.list("when")?.iter().enumerate() {
        conditions.push(condition(file, format!("{}[{j}]", r.at("when")), c)?);
    }
    Ok(TransitionDesc {
        from: r.name("from")?,
        to: r.name("to")?,
        conditions,
        exit_time: r.number("exit_time")?,
        fade: r.number("fade")?.unwrap_or(0.0),
    })
}
