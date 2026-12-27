//! The open project of the Studio: the `atlas-project` session behind the same command
//! dispatcher the MCP server uses, so an edit from the Studio and one from an agent are the same
//! command, the same undo stack per actor and the same change stream. The Studio person is an
//! actor of its own with the Edit tier.

use std::collections::BTreeMap;
use std::path::Path;

use atlas_command::{
    Actor, BatchMode, Dispatcher, Grants, HostKind, Registry, Request, Schema, Step, Tier,
};
use atlas_core::{AtlasError, Result};
use atlas_project::{register, ComponentTypes, ProjectHost, RevisionNotice, SceneDoc};
use atlas_reflect::Value;

/// The actor id of the person at the Studio.
pub const STUDIO_ACTOR: &str = "studio"; // fixed: the one person of a local Studio session

/// What `poll` saw in the revision notice of the project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Poll {
    /// Nothing new.
    Same,
    /// Changes were applied since the last poll (by the person or another actor).
    Changed,
}

/// The scene a project opens with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum First<'a> {
    /// Its entry scene.
    Entry,
    /// This scene of it.
    Scene(&'a str),
    /// None: the view is empty.
    None,
}

/// The reflected types of the Studio as a sink of the engine's component list.
struct Types<'a>(&'a mut ComponentTypes);

impl atlas_scene::ComponentSink for Types<'_> {
    fn component<T: atlas_reflect::Describe + Default + atlas_reflect::Reflect>(&mut self) {
        self.0.register::<T>();
    }
}

/// `components` with every engine scene component added: the one list of
/// `atlas_scene::engine_components`, which runs also register (audit AC-13).
#[must_use]
pub fn engine_components(mut components: ComponentTypes) -> ComponentTypes {
    atlas_scene::engine_components(&mut Types(&mut components));
    components
}

/// A text value.
#[must_use]
pub fn text(s: &str) -> Value {
    Value::Str(s.to_owned())
}

/// A struct value from pairs.
#[must_use]
pub fn obj(fields: &[(&str, Value)]) -> Value {
    Value::Struct(
        fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
    )
}

/// An open project.
pub struct Project {
    dispatcher: Dispatcher<ProjectHost>,
    host: ProjectHost,
    actor: Actor,
    /// The open scene; empty when none is.
    scene: String,
    /// The person's latest undo step when the open scene opened: the steps up to it are of scenes
    /// that closed.
    floor: Option<String>,
    seen: u64,
    runs: u64,
    notice: RevisionNotice,
}

impl std::fmt::Debug for Project {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Project")
            .field("scene", &self.scene)
            .field("seen", &self.seen)
            .finish_non_exhaustive()
    }
}

impl Project {
    /// Opens the project folder `dir` (it takes the session lock) and its entry scene, with the
    /// reflected component types the inspector knows.
    ///
    /// # Errors
    /// The coded error of `project.open` or `scene.open` (no manifest, locked, a bad scene).
    pub fn open(dir: &Path, components: ComponentTypes) -> Result<Self> {
        Self::open_at(dir, components, First::Entry)
    }

    /// [`Project::open`] with its `first` scene.
    ///
    /// # Errors
    /// As [`Project::open`].
    pub fn open_at(dir: &Path, components: ComponentTypes, first: First<'_>) -> Result<Self> {
        let mut registry = Registry::new();
        register(&mut registry)?;
        let mut dispatcher = Dispatcher::new(registry, HostKind::Editor);
        let actor = Actor::person(STUDIO_ACTOR)?;
        dispatcher.set_grants(&actor, Grants::read_only().with(Tier::Edit));
        let mut host = ProjectHost::default();
        host.components = components;
        // The session pushes a notice per applied change; the frame reads it without a command.
        let notice = RevisionNotice::new();
        host.subscribe(Box::new(notice.clone()));
        let mut project = Self {
            dispatcher,
            host,
            actor,
            scene: String::new(),
            floor: None,
            seen: 0,
            runs: 0,
            notice,
        };
        let path = dir.to_string_lossy().into_owned();
        project.run("project.open", obj(&[("path", text(&path))]))?;
        let args = match first {
            First::None => {
                let _ = project.notice.take();
                return Ok(project);
            }
            First::Entry => obj(&[]),
            First::Scene(path) => obj(&[("path", text(path))]),
        };
        let opened = project.run("scene.open", args)?;
        if let First::Scene(path) = first {
            path.clone_into(&mut project.scene);
        }
        if let Value::Struct(fields) = opened {
            if let Some((_, Value::Str(p))) = fields.iter().find(|(k, _)| k == "path") {
                project.scene.clone_from(p);
            }
        }
        if project.scene.is_empty() {
            project.scene = project
                .host
                .session
                .as_ref()
                .map(|s| s.manifest().entry_scene.clone())
                .unwrap_or_default();
        }
        project.seen = project.scene().map_or(0, SceneDoc::revision);
        let _ = project.notice.take();
        Ok(project)
    }

    /// Runs a command as the Studio person; the result value. A command about a scene that names
    /// none is about the open one (an agent's is about the entry scene).
    ///
    /// # Errors
    /// The coded error of the command (nothing changed).
    pub fn run(&mut self, id: &str, args: Value) -> Result<Value> {
        let actor = self.actor.clone();
        let args = self.about_open_scene(id, args);
        self.run_as(&actor, id, args)
    }

    /// Runs project commands as one atomic `cmd.batch` of the Studio person, each as
    /// [`Project::run`] would; the results of the steps, in order.
    ///
    /// # Errors
    /// The coded error of the batch (nothing changed).
    pub fn batch(&mut self, steps: &[Step]) -> Result<Vec<Value>> {
        let steps: Vec<Step> = steps
            .iter()
            .map(|s| {
                Step::new(
                    &s.command,
                    self.about_open_scene(&s.command, s.args.clone()),
                )
            })
            .collect();
        let actor = self.actor.clone();
        let report =
            self.dispatcher
                .batch(&mut self.host, &actor, &steps, BatchMode::Atomic, false)?;
        report.steps.into_iter().collect()
    }

    /// `args` naming the open scene when the command `id` takes a scene and they name none.
    fn about_open_scene(&self, id: &str, mut args: Value) -> Value {
        let takes = self.dispatcher.spec(id).is_some_and(|s| {
            matches!(&s.args, Schema::Object(fields) if fields.iter().any(|f| f.name == "scene"))
        });
        if let Value::Struct(given) = &mut args {
            if takes && !self.scene.is_empty() && given.iter().all(|(name, _)| name != "scene") {
                given.push(("scene".to_owned(), text(&self.scene)));
            }
        }
        args
    }

    /// Runs a command as another actor (an agent next to the Studio, in tests and tools).
    ///
    /// # Errors
    /// The coded error of the command.
    pub fn run_as(&mut self, actor: &Actor, id: &str, args: Value) -> Result<Value> {
        self.runs += 1;
        self.dispatcher
            .run(&mut self.host, actor, &Request::new(id, args))
            .map(|r| r.value)
    }

    /// Grants an actor (an agent) the Edit tier.
    pub fn grant_edit(&mut self, actor: &Actor) {
        self.dispatcher
            .set_grants(actor, Grants::read_only().with(Tier::Edit));
    }

    /// Keeps a short past, so a leak test fills it in its first cycles.
    #[cfg(test)]
    pub(crate) fn keep_little(&mut self) {
        self.dispatcher.set_kept(8, 8);
        if let Some(session) = self.host.session.as_mut() {
            session.set_log_limit(8);
        }
    }

    /// Whether [`Self::undo`] has a step to undo.
    #[must_use]
    pub fn has_undo(&self) -> bool {
        let latest = self.dispatcher.latest_undo(&self.actor);
        latest.is_some() && latest != self.floor
    }

    /// Undoes the latest step of the Studio person in the open scene. `Ok(false)` when there is
    /// none: the steps of a scene that closed stay as they are.
    ///
    /// # Errors
    /// The refusal of the undo (the step stays).
    pub fn undo(&mut self) -> Result<bool> {
        let Some(id) = self.dispatcher.latest_undo(&self.actor) else {
            return Ok(false);
        };
        if self.floor.as_ref() == Some(&id) {
            return Ok(false);
        }
        let actor = self.actor.clone();
        self.dispatcher.undo(&mut self.host, &actor, &id)?;
        Ok(true)
    }

    /// Redoes the latest undone step of the Studio person.
    ///
    /// # Errors
    /// `ATL-PROJECT-0020` when there is nothing to redo, or the refusal.
    pub fn redo(&mut self) -> Result<()> {
        self.run("scene.redo", obj(&[])).map(|_| ())
    }

    /// Saves every changed document through the save plan; `true` when files were written.
    ///
    /// # Errors
    /// The coded error of `project.save` (nothing half written).
    pub fn save(&mut self) -> Result<bool> {
        let value = self.run("project.save", obj(&[]))?;
        Ok(
            matches!(&value, Value::Struct(f) if f.iter().any(|(k, v)| k == "saved" && *v == Value::Bool(true))),
        )
    }

    /// Opens the scene `path` instead of the open one, which closes; `discard` drops its unsaved
    /// changes. Undo starts at the opened scene.
    ///
    /// # Errors
    /// The coded error of `scene.open` (the open scene stays), or of `scene.close` for unsaved
    /// changes without `discard`.
    pub fn change_scene(&mut self, path: &str, discard: bool) -> Result<()> {
        self.run("scene.open", obj(&[("path", text(path))]))?;
        let old = std::mem::replace(&mut self.scene, path.to_owned());
        if !old.is_empty() && old != path {
            let args = obj(&[("scene", text(&old)), ("discard", Value::Bool(discard))]);
            if let Err(e) = self.run("scene.close", args) {
                self.scene = old;
                return Err(e);
            }
        }
        self.floor = self.dispatcher.latest_undo(&self.actor);
        self.seen = self.scene().map_or(0, SceneDoc::revision);
        Ok(())
    }

    /// Writes a new scene file at `path`: the open scene's text when `copy`, else an empty scene
    /// (`atlas_project::Session::write_scene_as`). Nothing opens.
    ///
    /// # Errors
    /// The coded error of the write (a bad path, a file already there); `ATL-PROJECT-0006`
    /// without a session.
    pub fn write_scene(&self, path: &str, copy: bool) -> Result<()> {
        let session = self.host.session.as_ref();
        let session = session.ok_or_else(|| atlas_core::err!(atlas_project::errors::NOT_OPEN))?;
        let from = (copy && !self.scene.is_empty()).then_some(self.scene.as_str());
        session.write_scene_as(path, from)
    }

    /// The dispatcher (the command catalog of the menus and the palette).
    #[must_use]
    pub fn dispatcher(&self) -> &Dispatcher<ProjectHost> {
        &self.dispatcher
    }

    /// The Studio person.
    #[must_use]
    pub fn actor(&self) -> &Actor {
        &self.actor
    }

    /// The reflected component types.
    #[must_use]
    pub fn components(&self) -> &ComponentTypes {
        &self.host.components
    }

    /// Takes the behaviour scripts of the project, by the name of their component.
    pub fn set_scripts(&mut self, scripts: BTreeMap<String, atlas_project::ScriptComponent>) {
        self.host.components.set_scripts(scripts);
    }

    /// The project name.
    #[must_use]
    pub fn name(&self) -> &str {
        self.host
            .session
            .as_ref()
            .map_or("", |s| s.manifest().name.as_str())
    }

    /// The project's `render.*` settings, read from its settings file as the runtime reads them
    /// (the defaults without a file or a session).
    ///
    /// # Errors
    /// The errors of `atlas_project::render_settings` (an unreadable file, a bad key).
    pub fn render_settings(&self) -> Result<atlas_project::ProjectRender> {
        self.host.session.as_ref().map_or_else(
            || Ok(atlas_project::ProjectRender::default()),
            |s| atlas_project::render_settings(s.root(), s.manifest()),
        )
    }

    /// The project folder.
    #[must_use]
    pub fn root(&self) -> Option<&Path> {
        self.host.session.as_ref().map(atlas_project::Session::root)
    }

    /// Whether anything differs from the disk.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.host
            .session
            .as_ref()
            .is_some_and(atlas_project::Session::is_dirty)
    }

    /// The open scene (read only; every change is a command).
    #[must_use]
    pub fn scene(&self) -> Option<&SceneDoc> {
        self.host.session.as_ref()?.scene(&self.scene)
    }

    /// What the copy a run works on is made of: the project's folder (its content as saved), and
    /// the manifest and every open scene as the session holds them, unsaved edits included. The
    /// copy starts in the open scene: its manifest names it as the entry scene.
    ///
    /// # Errors
    /// `ATL-RUN-0001` when no scene is open.
    pub fn run_copy(&self) -> Result<crate::play::CopySource> {
        let none = || {
            atlas_core::err!(
                atlas_cli::errors::RUN_START,
                reason = "no project scene is open"
            )
        };
        let session = self.host.session.as_ref().ok_or_else(none)?;
        self.scene().ok_or_else(none)?;
        let mut manifest = session.manifest().clone();
        manifest.entry_scene.clone_from(&self.scene);
        let manifest = manifest.to_text()?;
        let mut documents = BTreeMap::new();
        for path in session.open_scenes() {
            if let Some(scene) = session.scene(path) {
                documents.insert(path.to_owned(), scene.text().to_owned());
            }
        }
        documents.insert(atlas_project::MANIFEST_FILE.to_owned(), manifest);
        Ok(crate::play::CopySource {
            root: session.root().to_path_buf(),
            documents,
        })
    }

    /// Whether the session holds the document at `path` (the manifest or an open scene).
    #[must_use]
    pub fn holds(&self, path: &str) -> bool {
        path == atlas_project::MANIFEST_FILE
            || self
                .host
                .session
                .as_ref()
                .is_some_and(|s| s.scene(path).is_some())
    }

    /// The commands this Studio ran on the project since it opened (reads included): an idle
    /// frame runs none.
    #[must_use]
    pub fn commands_run(&self) -> u64 {
        self.runs
    }

    /// The revision the panels last saw.
    #[must_use]
    pub fn seen(&self) -> u64 {
        self.seen
    }

    /// Takes the revision notice the session pushed (audit AP-01: no command, no hash, no file
    /// read) and moves `seen` to the scene's revision when changes were applied.
    pub fn poll(&mut self) -> Poll {
        if self.notice.take() == 0 {
            return Poll::Same;
        }
        self.seen = self.scene().map_or(0, SceneDoc::revision);
        Poll::Changed
    }
}

/// The code of an error, for a status line or a field's invalid state.
#[must_use]
pub fn code(error: &AtlasError) -> String {
    error.code().to_string()
}
