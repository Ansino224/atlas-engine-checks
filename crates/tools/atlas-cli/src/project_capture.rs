//! `project.capture` (run tier): the picture of the open project at a tick, written as a PNG file,
//! what `atlas run --capture` writes; so an agent looks at any frame of a run without a window.
//! It runs the project's files on disk (a host saves first), on the input of a recording or a
//! scenario when one is given. Over MCP both files are held to the served folder.

use std::path::Path;
use std::sync::Arc;

use atlas_command::{CommandSpec, Done, Field, Registry, Schema, Tier};
use atlas_core::{err, Result};
use atlas_project::errors::NOT_OPEN;
use atlas_project::ProjectHost;
use atlas_reflect::Value;
use atlas_runtime::capture::{adapter_key, is_png, write_png, Adapter, Capturer, DEFAULT_SIZE};
use atlas_test::MAX_TICKS;

use crate::errors::USAGE;
use crate::native::is_native;
use crate::project_commands::{shown, text};

/// A refused argument.
fn bad(reason: impl Into<String>) -> atlas_core::AtlasError {
    err!(USAGE, reason = reason.into())
}

/// The whole number `name` of `args`, or `default`.
fn whole(args: &Value, name: &str, default: u64) -> Result<u64> {
    match args.field(name) {
        None => Ok(default),
        Some(Value::UInt(n)) => Ok(*n),
        Some(Value::Int(n)) => {
            u64::try_from(*n).map_err(|_| bad(format!("`{name}` is at least 0")))
        }
        Some(_) => Err(bad(format!("`{name}` is a whole number"))),
    }
}

/// The text `name` of `args`.
fn word<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    match args.field(name) {
        Some(Value::Str(s)) => Some(s),
        _ => None,
    }
}

/// Runs the open project of `host` to the tick of `args` and writes its picture.
fn capture_open(host: &ProjectHost, args: &Value) -> Result<Done<ProjectHost>> {
    let session = host.session.as_ref().ok_or_else(|| err!(NOT_OPEN))?;
    let root = session.root();
    if is_native(root) {
        return Err(bad(
            "a project with its own crate is captured by its binary: `atlas run <folder> --capture`",
        ));
    }
    let tick = whole(args, "tick", 0)?;
    if tick > MAX_TICKS {
        return Err(bad(format!("`tick` is at most {MAX_TICKS}")));
    }
    let pixels = |name: &str, default: u32| {
        u32::try_from(whole(args, name, default.into())?)
            .map_err(|_| bad(format!("`{name}` is too large")))
    };
    let size = (
        pixels("width", DEFAULT_SIZE.0)?,
        pixels("height", DEFAULT_SIZE.1)?,
    );
    let adapter = Adapter::parse(word(args, "adapter").unwrap_or(Adapter::default().word()))
        .map_err(|e| bad(e.to_string()))?;
    let out = root.join(word(args, "out").unwrap_or_default());
    if !is_png(&out) {
        return Err(bad("`out` is a PNG file (`shots/jump.png`)"));
    }
    let input = word(args, "input").map(|input| root.join(input));
    let (seed, rate_hz) = match &input {
        Some(input) => crate::cli_run::asked_at(input)?,
        None => (None, None),
    };
    let mut run = crate::run::load(root, |project| {
        project.run_at(seed, rate_hz);
    })?;
    if let Some(input) = &input {
        crate::cli_run::replay(&mut run, input)?;
    }
    for _ in 0..tick {
        run.step()?;
    }
    let gpu = Arc::new(adapter.open()?);
    let key = adapter_key(&gpu);
    let image = Capturer::new(&run, gpu)?.picture(&run, size)?;
    write_png(Path::new(&out), &image)?;
    let count = |n: u32| Value::Int(n.into());
    Ok(Done::new(Value::Struct(vec![
        ("path".into(), text(out.display().to_string())),
        (
            "tick".into(),
            Value::Int(i64::try_from(tick).unwrap_or(i64::MAX)),
        ),
        ("width".into(), count(image.width())),
        ("height".into(), count(image.height())),
        ("adapter".into(), text(key)),
    ])))
}

/// Registers `project.capture`.
///
/// # Errors
/// A registry error.
pub(crate) fn register(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let spec = CommandSpec::new(
        "project.capture",
        "Run the open project headless to a tick and write the picture of that tick as a PNG file, on the input of a recording or a scenario",
        Tier::Run,
        Schema::Object(vec![
            Field::required("tick", Schema::Int),
            Field::required("out", Schema::Str),
            Field::optional("input", Schema::Str),
            Field::optional("width", Schema::Int),
            Field::optional("height", Schema::Int),
            Field::optional("adapter", Schema::Str),
        ]),
        Schema::Object(vec![
            Field::required("path", Schema::Str),
            Field::required("tick", Schema::Int),
            Field::required("width", Schema::Int),
            Field::required("height", Schema::Int),
            Field::required("adapter", Schema::Str),
        ]),
        Value::Struct(vec![
            ("tick".into(), Value::Int(60)),
            ("out".into(), text("capture.png")),
        ]),
    )
    .remote();
    registry.register(shown(spec), |host, args| capture_open(host, args))
}
