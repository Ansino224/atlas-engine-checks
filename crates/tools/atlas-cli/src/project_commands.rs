//! The project commands of the registry: `project.create` (edit tier), `project.check` (read),
//! `project.build` and `project.export` (run), next to `project.open`, `project.state` and
//! `project.save` of `atlas-project`. `project.capture` (run tier) is in
//! `project_capture`. Each is a thin call to one library entry that `atlas new`,
//! `atlas check`, `atlas build` and `atlas export` call too, so the command line, the MCP server
//! (`atlas mcp serve`) and a host such as the Studio console get the same results:
//!
//! - [`create_from_template`]: a project from a template (`data`, `native`) in a new folder;
//! - [`check_folder`]: the `check` or `build` task over the project's documents, with the
//!   project's own document limits;
//! - [`problems`]: the failures of a run as coded diagnostics (code, path, message, hint).
//!
//! `project.check` and `project.build` act on the open project's files on disk (a host saves
//! first); their result is `ok`, the counts, the `diagnostics` list and the `notes`.

use std::path::{Path, PathBuf};

use atlas_assets::{Project, ProjectLimits};
use atlas_command::{CommandSpec, Done, Field, Registry, Schema, Tier};
use atlas_core::{err, Result};
use atlas_project::errors::NOT_OPEN;
use atlas_project::ProjectHost;
use atlas_reflect::Value;

use crate::errors::{NO_ENGINE_SOURCE, UNKNOWN_TEMPLATE};
use crate::export::{export_project_checked, export_value, Engine, ExportOptions};
use crate::tasks::{run_limited, Mode, Summary};

/// The project templates, the default first.
pub const TEMPLATES: [&str; 2] = ["data", "native"]; // fixed: the two kinds of project of ADR 0041

/// One coded problem of a check: what `atlas check` prints as `error: <path>: <message>` and,
/// under it, `  fix: <hint>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The code (`ATL-FORMAT-0012`); empty for a failure without one.
    pub code: String,
    /// The document (`scenes/main.atl`), or `(project)`.
    pub path: String,
    /// The message, starting with the code.
    pub message: String,
    /// The fix; empty when the code has none.
    pub hint: String,
}

/// The failures of `summary` as coded problems, in the order `atlas check` prints them.
#[must_use]
pub fn problems(summary: &Summary) -> Vec<Problem> {
    summary
        .failures
        .iter()
        .map(|(path, message)| Problem {
            code: message
                .split_once(": ")
                .map(|(code, _)| code)
                .filter(|code| code.starts_with("ATL-"))
                .unwrap_or_default()
                .to_owned(),
            path: path.clone(),
            message: message.clone(),
            hint: summary.hint(path, message).unwrap_or_default().to_owned(),
        })
        .collect()
}

/// The folder of this crate when it was compiled; `None` in a release, whose program names no
/// folder of the machine that built it (the compiler drops the text with the branch).
pub(crate) const fn built_from(release: bool) -> Option<&'static str> {
    if release {
        None
    } else {
        Some(env!("CARGO_MANIFEST_DIR"))
    }
}

/// [`built_from`] of this build.
pub(crate) const BUILT_FROM: Option<&str> =
    built_from(option_env!("ATLAS_RELEASE_CHANNEL").is_some()); // fixed: `shipped::RELEASE_VARIABLE`, set at compile time by the release step

/// The engine source this `atlas` was `built` from, the default engine of a native project.
///
/// # Errors
/// `ATL-CLI-0009` when it is a release or its source is gone.
pub(crate) fn engine_source(built: Option<&str>) -> Result<PathBuf> {
    // crates/tools/atlas-cli: the engine root is three folders up.
    built
        .and_then(|crate_dir| Path::new(crate_dir).ancestors().nth(3))
        .filter(|root| root.join(crate::native::CARGO_TOML).is_file())
        .map(Path::to_path_buf)
        .ok_or_else(|| err!(NO_ENGINE_SOURCE))
}

/// Creates a project from `template` in `dir` (made if missing) and returns its name; a
/// native project uses the engine source at `engine` (by default the one this `atlas` was
/// built from). `id` is the project's id; `None` draws a new one.
///
/// # Errors
/// `ATL-CLI-0009` for a native project without `engine` when this `atlas` has no source (an
/// installed engine; nothing is written); `ATL-CLI-0004` for a template that is not one of [`TEMPLATES`] (nothing is written);
/// `ATL-PROJECT-0001` for an id the manifest refuses (nothing is written); `ATL-PROJECT-0008` if
/// `dir` already holds a project; `ATL-PROJECT-0005` on I/O errors.
pub fn create_from_template(
    dir: &Path,
    template: &str,
    engine: Option<&Path>,
    id: Option<&str>,
) -> Result<String> {
    match template {
        "data" => atlas_project::create_project_with_id(dir, id),
        "native" => {
            let engine = match engine {
                Some(engine) => engine.to_path_buf(),
                None => engine_source(BUILT_FROM)?,
            };
            atlas_project::create_native_project_with_id(dir, &engine, id)
        }
        other => Err(err!(
            UNKNOWN_TEMPLATE,
            template = other,
            known = TEMPLATES.join(", ")
        )),
    }
}

/// The document limits `check` and `build` read a project with: the project's own
/// (`atlas_project::format_limits`) when the folder holds a readable manifest, the strict engine
/// default otherwise (the check then reports the manifest itself).
///
/// # Errors
/// The errors of `format_limits`: an unreadable settings file or a bad `format.max_values`.
pub(crate) fn project_limits(dir: &Path) -> Result<atlas_format::Limits> {
    let manifest = std::fs::read_to_string(dir.join(atlas_project::MANIFEST_FILE))
        .ok()
        .and_then(|text| atlas_project::Manifest::parse(atlas_project::MANIFEST_FILE, &text).ok());
    match manifest {
        Some(manifest) => atlas_project::format_limits(dir, &manifest),
        None => Ok(atlas_format::Limits::default()),
    }
}

/// Runs `mode` (`check` or `build`) over the project in `dir` with its own document limits:
/// what `atlas check` and `atlas build` run. When the documents pass, the scripts of a data
/// project are compiled as a run loads them (`script_check`).
///
/// # Errors
/// The folder cannot be opened, its limits cannot be read, or the cache cannot be written;
/// problems of the documents and scripts are in [`Summary::failures`] (see [`problems`]).
pub fn check_folder(dir: &Path, mode: Mode) -> Result<Summary> {
    let project = Project::open(dir)?;
    let limits = project_limits(project.root())?;
    let project = project.with_limits(ProjectLimits {
        max_file_bytes: u64::try_from(limits.max_bytes).unwrap_or(u64::MAX),
        ..ProjectLimits::default()
    });
    let mut summary = run_limited(&project, mode, &limits)?;
    crate::script_check::check_scripts(project.root(), &mut summary);
    Ok(summary)
}

pub(crate) fn text(s: impl Into<String>) -> Value {
    Value::Str(s.into())
}

fn count(n: usize) -> Value {
    Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

/// The result of `project.check` or `project.build`.
fn summary_value(summary: &Summary, mode: Mode) -> Value {
    let diagnostics = problems(summary)
        .into_iter()
        .map(|p| {
            Value::Struct(vec![
                ("code".into(), text(p.code)),
                ("path".into(), text(p.path)),
                ("message".into(), text(p.message)),
                ("hint".into(), text(p.hint)),
            ])
        })
        .collect();
    let mut fields = vec![
        ("ok".into(), Value::Bool(summary.ok())),
        ("documents".into(), count(summary.documents)),
        ("ran".into(), count(summary.ran)),
        ("cached".into(), count(summary.cached)),
        ("diagnostics".into(), Value::List(diagnostics)),
        (
            "notes".into(),
            Value::List(summary.notes.iter().map(|n| text(n.clone())).collect()),
        ),
    ];
    if mode == Mode::Build {
        fields.push(("built".into(), count(summary.outputs.len())));
    }
    Value::Struct(fields)
}

fn summary_schema(mode: Mode) -> Schema {
    let diagnostic = Schema::Object(vec![
        Field::required("code", Schema::Str),
        Field::required("path", Schema::Str),
        Field::required("message", Schema::Str),
        Field::required("hint", Schema::Str),
    ]);
    let mut fields = vec![
        Field::required("ok", Schema::Bool),
        Field::required("documents", Schema::Int),
        Field::required("ran", Schema::Int),
        Field::required("cached", Schema::Int),
        Field::required("diagnostics", Schema::List(Box::new(diagnostic))),
        Field::required("notes", Schema::List(Box::new(Schema::Str))),
    ];
    if mode == Mode::Build {
        fields.push(Field::required("built", Schema::Int));
    }
    Schema::Object(fields)
}

/// The title key `cmd.<id>` and the category `project`, as the other project commands.
pub(crate) fn shown(spec: CommandSpec) -> CommandSpec {
    let key = format!("cmd.{}", spec.id);
    spec.title(&key).category("project")
}

/// Runs `mode` over the open project of `host`.
fn run_open(host: &ProjectHost, mode: Mode) -> Result<Done<ProjectHost>> {
    let session = host.session.as_ref().ok_or_else(|| err!(NOT_OPEN))?;
    let summary = check_folder(session.root(), mode)?;
    Ok(Done::new(summary_value(&summary, mode)))
}

/// Registers `project.create`, `project.check`, `project.build`, `project.capture` and
/// `project.export` (call
/// `atlas_project::register` too for the commands they sit next to); `project.export` uses the
/// installed engine ([`Engine::installed`]).
///
/// # Errors
/// A registry error (a duplicate id when registered twice).
pub fn register_project_commands(registry: &mut Registry<ProjectHost>) -> Result<()> {
    register_project_commands_with(registry, None)
}

/// The result of `project.export`: [`export_value`].
fn export_schema() -> Schema {
    let file = Schema::Object(vec![
        Field::required("name", Schema::Str),
        Field::required("size", Schema::Int),
    ]);
    let entry = Schema::Object(vec![
        Field::required("path", Schema::Str),
        Field::required("kind", Schema::Str),
        Field::required("size", Schema::Int),
    ]);
    let product = Schema::Object(vec![
        Field::required("path", Schema::Str),
        Field::required("reason", Schema::Str),
    ]);
    Schema::Object(vec![
        Field::required("preset", Schema::Str),
        Field::required("target", Schema::Str),
        Field::required("profile", Schema::Str),
        Field::required("preset_profile", Schema::Str),
        Field::required("notices", Schema::Bool),
        Field::required("notes", Schema::List(Box::new(Schema::Str))),
        Field::required("method", Schema::Str),
        Field::required("out", Schema::Str),
        Field::required("files", Schema::List(Box::new(file))),
        Field::required("pack", Schema::List(Box::new(entry))),
        Field::required("products", Schema::List(Box::new(product))),
        Field::required("unused", Schema::List(Box::new(Schema::Str))),
        Field::required("total", Schema::Int),
    ])
}

/// Exports the open project of `host` with the preset and folder of `args`.
fn export_open(
    host: &ProjectHost,
    args: &Value,
    engine: Option<&Engine>,
) -> Result<Done<ProjectHost>> {
    let session = host.session.as_ref().ok_or_else(|| err!(NOT_OPEN))?;
    let root = session.root();
    let field = |name: &str| match args.field(name) {
        Some(Value::Str(text)) => Some(text.clone()),
        _ => None,
    };
    let mut preset = atlas_project::export_preset(root, field("preset").as_deref())?;
    preset.out = field("out");
    if let Some(Value::Bool(notices)) = args.field("notices") {
        preset.notices = *notices;
    }
    let options = export_options_of(args);
    let report = match engine {
        Some(engine) => export_project_checked(root, &preset, engine, &options)?,
        None => export_project_checked(root, &preset, &Engine::installed()?, &options)?,
    };
    Ok(Done::new(export_value(&report)))
}

/// The checks of `project.export`: `strict` and `verify` as `--strict` and `--verify` (off when
/// not given).
pub(crate) fn export_options_of(args: &Value) -> ExportOptions {
    let on = |name: &str| matches!(args.field(name), Some(Value::Bool(true)));
    ExportOptions {
        strict: on("strict"),
        verify: on("verify"),
    }
}

/// [`register_project_commands`] with the engine `project.export` uses (`None`: the installed
/// one).
///
/// # Errors
/// A registry error (a duplicate id when registered twice).
pub fn register_project_commands_with(
    registry: &mut Registry<ProjectHost>,
    engine: Option<Engine>,
) -> Result<()> {
    let export = CommandSpec::new(
        "project.export",
        "Export the open project with a preset of export.atl; notices adds the licence notices, strict refuses what the game cannot show, verify runs the game and compares it",
        Tier::Run,
        Schema::Object(vec![
            Field::optional("preset", Schema::Str),
            Field::required("out", Schema::Str),
            Field::optional("notices", Schema::Bool),
            Field::optional("strict", Schema::Bool),
            Field::optional("verify", Schema::Bool),
        ]),
        export_schema(),
        Value::Struct(vec![("out".into(), text("dist"))]),
    )
    .remote();
    registry.register(shown(export), move |host, args| {
        export_open(host, args, engine.as_ref())
    })?;

    crate::project_capture::register(registry)?;

    let create = CommandSpec::new(
        "project.create",
        "Create a project from a template (data or native) in a new folder; the answer has its id, and the same id makes the same project again",
        Tier::Edit,
        Schema::Object(vec![
            Field::required("path", Schema::Str),
            Field::optional("template", Schema::Str),
            Field::optional("id", Schema::Str),
        ]),
        Schema::Object(vec![
            Field::required("name", Schema::Str),
            Field::required("path", Schema::Str),
            Field::required("template", Schema::Str),
            Field::required("id", Schema::Str),
        ]),
        Value::Struct(vec![
            ("path".into(), text("new-project")),
            ("template".into(), text(TEMPLATES[0])),
        ]),
    )
    .remote();
    registry.register(shown(create), |_, args| {
        let path = match args.field("path") {
            Some(Value::Str(path)) => path.clone(),
            _ => String::new(),
        };
        let template = match args.field("template") {
            Some(Value::Str(template)) => template.clone(),
            _ => TEMPLATES[0].to_owned(),
        };
        let given = match args.field("id") {
            Some(Value::Str(id)) => Some(id.as_str()),
            _ => None,
        };
        let dir = Path::new(&path);
        let name = create_from_template(dir, &template, None, given)?;
        // The one drawn when none was given: a recorded command has it from here.
        let id = match given {
            Some(id) => id.to_owned(),
            None => crate::export::read_manifest(dir)?.id.unwrap_or_default(),
        };
        Ok(Done::new(Value::Struct(vec![
            ("name".into(), text(name)),
            ("path".into(), text(path)),
            ("template".into(), text(template)),
            ("id".into(), text(id)),
        ])))
    })?;

    let check = CommandSpec::new(
        "project.check",
        "Check every document of the open project and list the coded diagnostics",
        Tier::Read,
        Schema::Object(Vec::new()),
        summary_schema(Mode::Check),
        Value::Struct(Vec::new()),
    )
    .remote();
    registry.register(shown(check), |host, _| run_open(host, Mode::Check))?;

    let build = CommandSpec::new(
        "project.build",
        "Check the open project, then store its resolved documents and write the build manifest",
        Tier::Run,
        Schema::Object(Vec::new()),
        summary_schema(Mode::Build),
        Value::Struct(Vec::new()),
    )
    .remote();
    registry.register(shown(build), |host, _| run_open(host, Mode::Build))
}
