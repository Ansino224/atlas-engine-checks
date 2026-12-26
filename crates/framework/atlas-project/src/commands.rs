//! The first registry commands: `project.open`, `project.state` (read tier) and `project.save`
//! (edit tier). None is undoable: the undo stack is untouched.

use std::path::Path;

use atlas_command::{CommandSpec, Done, Field, Registry, Schema, Tier};
use atlas_core::{err, Result};
use atlas_reflect::Value;

use crate::coedit::{begin_call, Coedit};
use crate::components::ComponentTypes;
use crate::errors::{ALREADY_OPEN, NOT_OPEN};
use crate::session::Session;

/// The state the commands act on: at most one open project.
#[derive(Default)]
pub struct ProjectHost {
    /// The open project.
    pub session: Option<Session>,
    /// The reflected component types `scene.entity.set` checks values against.
    pub components: ComponentTypes,
    pub(crate) co: Coedit,
}

impl ProjectHost {
    /// The autosave of a headless session (design mcp-headless-and-editor 3.3): writes the
    /// project files when the open project differs from them, as `project.save` does. `Ok(false)`
    /// when nothing is open or nothing changed.
    ///
    /// # Errors
    /// The errors of `project.save` (`ATL-PROJECT-0009` for a file changed outside, `0005` on I/O).
    pub fn save_if_dirty(&mut self) -> Result<bool> {
        self.session.as_mut().map_or(Ok(false), Session::save)
    }

    /// The actor of the command being run, as the dispatcher announced it (an anonymous agent
    /// before any call), so a command can sign what it writes without an `actor` argument.
    ///
    /// # Errors
    /// None in practice: the anonymous agent's name is valid.
    pub fn caller(&self) -> Result<atlas_command::Actor> {
        self.co.caller()
    }
}

/// `path` as a person reads it: without the `\\?\` (or `\\?\UNC\`) prefix a canonical Windows
/// path carries.
pub(crate) fn shown_path(path: &Path) -> String {
    let text = path.display().to_string();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}");
    }
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}

fn text(s: impl Into<String>) -> Value {
    Value::Str(s.into())
}

fn int(n: u64) -> Value {
    Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

fn open_session(host: &ProjectHost) -> Result<&Session> {
    host.session.as_ref().ok_or_else(|| err!(NOT_OPEN))
}

fn summary_fields(session: &Session) -> Vec<(String, Value)> {
    vec![
        ("name".into(), text(session.manifest().name.clone())),
        ("revision".into(), int(session.revision())),
        ("hash".into(), text(session.content_hash().to_string())),
    ]
}

fn summary_schema() -> Vec<Field> {
    vec![
        Field::required("name", Schema::Str),
        Field::required("revision", Schema::Int),
        Field::required("hash", Schema::Str),
    ]
}

/// The presentation every command of this crate declares: the title key `cmd.<id>` and the
/// first part of the id as its category.
pub(crate) fn shown(spec: CommandSpec) -> CommandSpec {
    let key = format!("cmd.{}", spec.id);
    let category = spec.id.split('.').next().unwrap_or_default().to_owned();
    spec.title(&key).category(&category)
}

fn no_args() -> Schema {
    Schema::Object(Vec::new())
}

/// Registers the project commands, the settings commands and the scene commands.
///
/// # Errors
/// A registry error (a duplicate id when registered twice).
pub fn register(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let open = CommandSpec::new(
        "project.open",
        "Open a project folder and lock it for this session",
        Tier::Read,
        Schema::Object(vec![Field::required("path", Schema::Str)]),
        Schema::Object(summary_schema()),
        Value::Struct(vec![("path".into(), text("."))]),
    )
    .remote();
    registry.register(shown(open), |host, args| {
        if let Some(session) = &host.session {
            return Err(err!(ALREADY_OPEN, path = shown_path(session.root())));
        }
        let path = match args.field("path") {
            Some(Value::Str(path)) => path.clone(),
            _ => String::new(),
        };
        let session = Session::open(Path::new(&path))?;
        let value = Value::Struct(summary_fields(&session));
        host.session = Some(session);
        Ok(Done::new(value))
    })?;

    let state = CommandSpec::new(
        "project.state",
        "Show the open project: name, revision, content hash and unsaved state",
        Tier::Read,
        no_args(),
        Schema::Object(vec![
            Field::required("open", Schema::Bool),
            Field::required("path", Schema::Str),
            Field::required("name", Schema::Str),
            Field::required("revision", Schema::Int),
            Field::required("hash", Schema::Str),
            Field::required("dirty", Schema::Bool),
        ]),
        Value::Struct(Vec::new()),
    )
    .remote();
    registry.register(shown(state), |host, _| {
        let value = match &host.session {
            Some(session) => {
                let mut fields = vec![
                    ("open".into(), Value::Bool(true)),
                    ("path".into(), text(shown_path(session.root()))),
                ];
                fields.extend(summary_fields(session));
                fields.push(("dirty".into(), Value::Bool(session.is_dirty())));
                Value::Struct(fields)
            }
            None => Value::Struct(vec![
                ("open".into(), Value::Bool(false)),
                ("path".into(), text("")),
                ("name".into(), text("")),
                ("revision".into(), Value::Int(0)),
                ("hash".into(), text("")),
                ("dirty".into(), Value::Bool(false)),
            ]),
        };
        Ok(Done::new(value))
    })?;

    let save = CommandSpec::new(
        "project.save",
        "Write the project files canonically and atomically",
        Tier::Edit,
        no_args(),
        Schema::Object({
            let mut fields = vec![Field::required("saved", Schema::Bool)];
            fields.extend(summary_schema());
            fields
        }),
        Value::Struct(Vec::new()),
    )
    .remote();
    registry.register(shown(save), |host, _| {
        let session = host.session.as_mut().ok_or_else(|| err!(NOT_OPEN))?;
        let saved = session.save()?;
        let mut fields = vec![("saved".into(), Value::Bool(saved))];
        fields.extend(summary_fields(open_session(host)?));
        Ok(Done::new(Value::Struct(fields)))
    })?;
    registry.on_actor(begin_call);
    registry.on_dry_run(|host, spec, args| {
        if spec.id.starts_with("settings.") {
            return crate::settings_commands::check(host, spec, args);
        }
        crate::dry_run::check(host, spec, args)
    });
    crate::claims::register(registry)?;
    crate::settings_commands::register(registry)?;
    crate::scene_commands_more::register(registry)?;
    crate::scene_commands::register(registry)
}
