//! What every panel shares: the document model of the session (the open project, the
//! selection, the language and its strings, the recent diagnostics) and the one way to run a
//! command from a panel.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use atlas_command::Step;
use atlas_core::{err, AtlasError, LogLine, Result, Severity};
use atlas_reflect::Value;
use atlas_ui_host::Watched;

use crate::errors::EDIT_DURING_RUN;
use crate::history::versions::VersionRow;
use crate::history::{History, Recovery};
use crate::kept::{first_line, write_kept};
use crate::layouts::{person_layout, reads_person, split_person, HierarchyLook};
use crate::panels::hierarchy::view::Sort;
use crate::play::{words, Play, PlayOutput};
use crate::project::{obj, Project};
use crate::selection::Selection;
use crate::shell::LAYOUT_FILE;
use crate::strings::{Lang, Strings};
use crate::viewport::state::ViewState;

/// One diagnostic of the session: a refused command or a problem of the project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// The error code (`ATL-PROJECT-0013`).
    pub code: String,
    /// The message.
    pub message: String,
    /// The fix line, when the code has one.
    pub fix: Option<String>,
    /// The entity it names, if any.
    pub entity: Option<String>,
    /// How bad it is.
    pub level: Severity,
    /// Its log category (`project`, `phys`, `game.ai`), or empty for a line of the run's
    /// protocol.
    pub category: String,
    /// Where it came from when it names no entity: `studio` or `run`.
    pub origin: &'static str,
    /// The host clock when it was recorded, seconds since the Unix epoch (set by
    /// [`Shared::report`]).
    pub time_s: u64,
    /// How many equal lines it stands for (set by [`Shared::report`]).
    pub count: u32,
    /// What names the line while it is kept (set by [`Shared::report`]; a place in the list does
    /// not: lines come and go).
    pub id: u64,
}

impl Diagnostic {
    /// The diagnostic of an error, naming `entity` when the command was about one.
    #[must_use]
    pub fn of(error: &AtlasError, entity: Option<&str>) -> Self {
        let d = error.to_diagnostic();
        Self {
            code: d.code.to_string(),
            message: d.message.clone(),
            fix: d.hints.first().cloned(),
            entity: entity.map(str::to_owned),
            level: d.severity,
            category: d.code.category(),
            origin: "studio",
            time_s: 0,
            count: 1,
            id: 0,
        }
    }

    /// A line of the run's output, at the level and in the category its prefix says
    /// (`warning[project]: ...`; an old line by its level word and code).
    #[must_use]
    pub fn run_line(code: String, message: String) -> Self {
        let LogLine {
            level, category, ..
        } = LogLine::run_line(0, &message);
        Self {
            code,
            message,
            fix: None,
            entity: None,
            level,
            category,
            origin: "run",
            time_s: 0,
            count: 1,
            id: 0,
        }
    }

    /// Whether it is an issue: an error or a warning.
    #[must_use]
    pub fn is_issue(&self) -> bool {
        self.level >= Severity::Warning
    }

    /// Whether `other` says the same.
    fn same(&self, other: &Self) -> bool {
        (self.level, self.origin, &self.code, &self.message)
            == (other.level, other.origin, &other.code, &other.message)
            && (&self.fix, &self.entity) == (&other.fix, &other.entity)
    }

    /// The line as plain text, `time level code message source` (the console copies it): the
    /// time is `HH:MM:SS` of the host clock (UTC), the source the entity or the origin.
    #[must_use]
    pub fn plain(&self) -> String {
        let s = self.time_s % 86_400;
        let time = format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
        let level = self.level.name();
        let source = self.entity.as_deref().unwrap_or(self.origin);
        [time.as_str(), level, &self.code, &self.message, source]
            .iter()
            .filter(|p| !p.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// The words of a reflected name: split at `_` and where a lower-case letter or digit meets a
/// capital (`move_speed`, `moveSpeed` and `MoveSpeed` are `Move` and `Speed`).
fn words(name: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut prev: Option<char> = None;
    for c in name.chars() {
        if c == '_' {
            prev = None;
            continue;
        }
        let boundary =
            c.is_uppercase() && prev.is_some_and(|p| p.is_lowercase() || p.is_ascii_digit());
        match words.last_mut() {
            Some(word) if prev.is_some() && !boundary => word.push(c),
            _ => words.push(c.to_string()),
        }
        prev = Some(c);
    }
    words
}

/// A reflected name in title case, the name shown when no string table has one: its words,
/// each starting with a capital (`move_speed` is `Move Speed`).
#[must_use]
pub fn title_case(name: &str) -> String {
    let capital = |w: &String| {
        let mut chars = w.chars();
        chars.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(chars).collect()
        })
    };
    words(name)
        .iter()
        .map(capital)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The part of a string key for a reflected name (keys are lower case, ADR 0018): its words in
/// lower case joined by `_` (`RigidBody` is `rigid_body`).
#[must_use]
pub fn name_key(name: &str) -> String {
    words(name).join("_").to_lowercase()
}

/// The file of the entities the person hid in the viewport (the person's layer of the project
/// folder, like the camera and the layout; never in the scene).
pub const HIDDEN_FILE: &str = ".atlas/studio-hidden.atl"; // fixed: the person's layer of the project folder

/// The file of the entities the person locked in the hierarchy, like [`HIDDEN_FILE`].
pub const LOCKED_FILE: &str = ".atlas/studio-locked.atl"; // fixed: the person's layer of the project folder
/// The version of the locked file.
pub const LOCKED_VERSION: u32 = 1; // fixed: a change is a format upgrade

/// Most diagnostics kept.
const DIAGNOSTICS_KEPT: usize = 200; // fixed: the console shows the recent ones
/// Most lines of a run read into the console in one frame; of more, the newest are.
const LINES_A_FRAME: usize = 1000; // fixed: five times what is kept, so a flood costs no more than this

#[path = "shared_model.rs"]
mod model;

/// What every panel may read and change: the document model of the session. What a declaration
/// may show is in cells ([`Watched`]), so a root that reads one is declared again when it changes.
pub struct Shared {
    /// The open project.
    pub project: Watched<Option<Project>>,
    /// The selected entities.
    pub selection: Watched<Selection>,
    /// The files selected in the Files panel, by project path (FB-2).
    pub files: Watched<Selection>,
    /// Where a delete in Files moves the files: the system's Recycle Bin, given by the window;
    /// none offers no Delete (a script, a test without its double).
    pub bin: Watched<Option<Box<dyn crate::panels::files::edit::RecycleBin>>>,
    /// The interface language.
    pub lang: Watched<Lang>,
    /// The recent diagnostics, newest last.
    pub diagnostics: Watched<Vec<Diagnostic>>,
    /// The scene changed since the panels last declared (a command or another actor).
    pub changed: bool,
    /// The viewport model: draw items, meshes, camera and the dirty flag of the 3D pass.
    pub view: ViewState,
    /// The run of the project (play and stop).
    pub play: Watched<Play>,
    /// The check of the project's files.
    pub check: Watched<crate::check::ProjectCheck>,
    /// The edit journal and autosave of the open project (none while recovered work waits).
    pub history: Option<History>,
    /// Work found at open that waits for Recover or Discard.
    pub recovery: Watched<Option<Recovery>>,
    /// The versions of the open project, newest first.
    pub versions: Watched<Vec<VersionRow>>,
    /// The version a first Restore armed (the second Restore of it restores).
    pub armed_restore: Watched<Option<String>>,
    /// Seconds since the Unix epoch, as the host gave them (the time of a saved version).
    pub clock_s: Watched<u64>,
    /// The watcher of the open project's folder (live reload).
    pub live: Watched<Option<crate::live::LiveFiles>>,
    /// The builds of the project's shaders and the preview of the inspected one (SH-7).
    pub shaders: crate::shaders::Shaders,
    /// The reads of the project's behaviour scripts (IN-2).
    pub scripts: crate::scripts::Scripts,
    /// Opens a file of the project at a line in the person's code editor; none (a script, a test)
    /// shows the file in Files.
    pub editor: Option<crate::editor::Editor>,
    /// Wakes the window from a thread; without one (a script) the folder is walked on the frame.
    pub wake: Option<crate::wake::Wake>,
    /// The open scene changed on disk under unsaved edits: the bar asks Reload or Keep mine.
    pub disk_changed: Watched<Option<String>>,
    /// The last entity picked in the viewport, with a count that moves on every pick: the
    /// hierarchy unfolds its parents and scrolls to its row once per pick.
    pub reveal: Watched<Option<(u64, String)>>,
    /// The file a console line opened, with a count that moves on every request: the Files panel
    /// shows its row once per request.
    pub reveal_file: Watched<Option<(u64, String)>>,
    /// The console line to select ([`Diagnostic::id`]), with a count that moves on
    /// every request: the console selects it once per request (*Pause on error*).
    pub console_focus: Watched<Option<(u64, u64)>>,
    /// The editor's own frame rate, set by the window each frame (none without a window); the
    /// status bar shows it.
    pub frame: Watched<Option<crate::chrome::FrameRate>>,
    /// What the viewport's last 3D pass drew, set by the window after a pass (none without a
    /// window); the stats plate shows it.
    pub scene_stats: Watched<Option<atlas_render::FrameStats>>,
    /// The short coded line of the status bar about a refused drop, with the input time it came.
    pub notice: Watched<Option<(u64, String)>>,
    /// The system dialogs are there (Choose, Show in folder).
    pub dialogs: Watched<bool>,
    /// The order of siblings in the hierarchy, saved with the layout.
    look: Watched<HierarchyLook>,
    /// How many times a project opened.
    opens: Watched<u64>,
    strings: Watched<Option<Strings>>,
    intents: Vec<(String, Value)>,
    /// The newest diagnostic is a build progress line (the next one replaces it).
    progress: bool,
    lines_taken: usize,
    /// The id of the next diagnostic.
    next_id: u64,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("project", &self.project)
            .field("selection", &self.selection)
            .finish_non_exhaustive()
    }
}

impl Shared {
    /// No project, in this language.
    #[must_use]
    pub fn new(lang: Lang) -> Self {
        Self {
            project: Watched::default(),
            selection: Watched::default(),
            files: Watched::default(),
            bin: Watched::default(),
            lang: Watched::new(lang),
            diagnostics: Watched::default(),
            changed: true,
            view: ViewState::default(),
            play: Watched::default(),
            check: Watched::default(),
            history: None,
            recovery: Watched::default(),
            versions: Watched::default(),
            armed_restore: Watched::default(),
            clock_s: Watched::default(),
            live: Watched::default(),
            shaders: crate::shaders::Shaders::default(),
            scripts: crate::scripts::Scripts::default(),
            editor: None,
            wake: None,
            disk_changed: Watched::default(),
            reveal: Watched::default(),
            reveal_file: Watched::default(),
            console_focus: Watched::default(),
            frame: Watched::default(),
            scene_stats: Watched::default(),
            notice: Watched::default(),
            look: Watched::default(),
            opens: Watched::default(),
            dialogs: Watched::default(),
            strings: Watched::new(Strings::new().ok()),
            intents: Vec::new(),
            progress: false,
            lines_taken: 0,
            next_id: 1,
        }
    }

    /// The text of a key in the interface language (the key itself when it has none).
    #[must_use]
    pub fn text(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.strings
            .as_ref()
            .map_or_else(|| key.to_owned(), |s| s.get(*self.lang, key, args))
    }

    /// Whether the catalogue has a key.
    #[must_use]
    pub fn has_text(&self, key: &str) -> bool {
        self.strings
            .as_ref()
            .is_some_and(|s| s.has(*self.lang, key))
    }

    /// The shown name of the reflected component `name`: the string `component.<key>` (the key
    /// of [`name_key`]) of the interface language, or of English, its fallback; else the name in
    /// title case.
    #[must_use]
    pub fn component_name(&self, name: &str) -> String {
        self.name_text("component", name)
    }

    /// The shown name of the reflected field `name`: the string `field.<key>`, else the name in
    /// title case.
    #[must_use]
    pub fn field_name(&self, name: &str) -> String {
        self.name_text("field", name)
    }

    /// The shown name of `value`, one of the names a field takes: the string `choice.<key>`,
    /// else the value in title case.
    #[must_use]
    pub fn choice_name(&self, value: &str) -> String {
        self.name_text("choice", value)
    }

    fn name_text(&self, kind: &str, name: &str) -> String {
        let key = format!("{kind}.{}", name_key(name));
        if self.has_text(&key) {
            self.text(&key, &[])
        } else {
            title_case(name)
        }
    }

    /// The text of a key with the plural form of `count`, which it may show as `{count}`.
    #[must_use]
    pub fn count_text(&self, key: &str, count: u64) -> String {
        self.strings
            .as_ref()
            .map_or_else(|| key.to_owned(), |s| s.count(*self.lang, key, count))
    }

    /// Records a diagnostic at the host clock. One that says what a kept one says moves that line
    /// to the end and counts in it; past the most that are kept the oldest information goes,
    /// then the oldest line.
    pub fn report(&mut self, mut diagnostic: Diagnostic) {
        self.progress = false;
        diagnostic.time_s = *self.clock_s;
        let kept = self.diagnostics.iter().rposition(|d| d.same(&diagnostic));
        if let Some(at) = kept {
            let mut line = self.diagnostics.remove(at);
            line.count = line.count.saturating_add(diagnostic.count);
            line.time_s = diagnostic.time_s;
            self.diagnostics.push(line);
            return;
        }
        diagnostic.id = self.next_id;
        self.next_id += 1;
        self.diagnostics.push(diagnostic);
        if self.diagnostics.len() > DIAGNOSTICS_KEPT {
            let older = &self.diagnostics[..DIAGNOSTICS_KEPT];
            let info = older.iter().position(|d| !d.is_issue());
            self.diagnostics.remove(info.unwrap_or(0));
        }
    }

    /// How many errors and warnings the session has.
    #[must_use]
    pub fn issues(&self) -> u64 {
        let issues = self.diagnostics.iter().filter(|d| d.is_issue());
        issues.map(|d| u64::from(d.count)).sum()
    }

    /// Asks the console to select the line `id`.
    pub fn focus_line(&mut self, id: u64) {
        let next = self.console_focus.as_ref().map_or(1, |(n, _)| n + 1);
        *self.console_focus = Some((next, id));
    }

    /// Runs a command: a project command through the project's dispatcher, a Studio command
    /// queued for the shell. A refusal is recorded as a diagnostic and returned.
    ///
    /// # Errors
    /// The coded error of the command.
    pub fn run(&mut self, id: &str, args: Value) -> Result<Value> {
        let project_command = self
            .project
            .as_ref()
            .is_some_and(|p| p.dispatcher().spec(id).is_some());
        if !project_command {
            self.intents.push((id.to_owned(), args));
            return Ok(obj(&[]));
        }
        let entity = arg_text(&args, "id");
        let result = match self.project.as_mut() {
            Some(p) => p.run(id, args),
            None => Ok(obj(&[])),
        };
        match result {
            Ok(value) => {
                self.changed = true;
                Ok(value)
            }
            Err(e) => {
                self.report(Diagnostic::of(&e, entity.as_deref()));
                Err(e)
            }
        }
    }

    /// Runs project commands as one atomic `cmd.batch` of the person: one undo step, nothing
    /// written when one step is refused. One step runs as [`Self::run`] does. The results of the
    /// steps, in order; a refusal is recorded as a diagnostic and returned.
    ///
    /// # Errors
    /// The coded error of the batch (`ATL-CMD-0010` naming the refused step).
    pub fn run_batch(&mut self, steps: &[Step]) -> Result<Vec<Value>> {
        if let [one] = steps {
            return self.run(&one.command, one.args.clone()).map(|v| vec![v]);
        }
        let Some(project) = self.project.as_mut() else {
            return Ok(Vec::new());
        };
        if steps.is_empty() {
            return Ok(Vec::new());
        }
        match project.batch(steps) {
            Ok(results) => {
                self.changed = true;
                Ok(results)
            }
            Err(e) => {
                self.report(Diagnostic::of(&e, None));
                Err(e)
            }
        }
    }

    /// `ATL-STUDIO-0001` for `command` while a run is live. No path of the Studio refuses an
    /// edit with it since the Game panel (studio-ux-v2 PT-3, section 3.4): the person's edits
    /// during a run go to the edit state, as agents' do, and nothing reaches the running copy.
    /// Kept for live edit (PT-6), which applies an edit to the running world instead.
    #[must_use]
    pub fn run_refusal(&self, command: &str) -> Option<AtlasError> {
        self.play
            .state()
            .is_live()
            .then(|| err!(EDIT_DURING_RUN, command = command))
    }

    /// Adds the output of a frame of the run to the console: a line keeps the code it starts
    /// with (`error: ATL-RUN-0004: ...`), a build progress line replaces the one before it, a
    /// problem is a diagnostic with its fix line. Of a flood the newest lines are read and one
    /// line says how many were not.
    pub fn report_play(&mut self, out: Vec<PlayOutput>) {
        let lines = out.iter().filter(|o| matches!(o, PlayOutput::Line(_)));
        let skipped = lines.count().saturating_sub(LINES_A_FRAME);
        let mut skip = skipped;
        for o in out {
            match o {
                PlayOutput::Line(_) if skip > 0 => skip -= 1,
                PlayOutput::Line(line) => {
                    self.lines_taken += 1;
                    let code = line_code(&line).unwrap_or_default();
                    let (line, times) = crate::gpu_errors::counted(&code, line);
                    let line = Diagnostic::run_line(code, line);
                    let Some(times) = times else {
                        self.report(line);
                        continue;
                    };
                    // The line says how many in all, so it does not add to the row's count.
                    self.report(Diagnostic { count: 0, ..line });
                    if let Some(last) = self.diagnostics.last_mut() {
                        last.count = last.count.max(times);
                    }
                }
                PlayOutput::Progress(line) => match self.diagnostics.last_mut() {
                    Some(last) if self.progress => last.message = line,
                    _ => {
                        self.report(Diagnostic::run_line(String::new(), line));
                        self.progress = true;
                    }
                },
                PlayOutput::Problem(e) => {
                    let line = words::told(&e, self, words::installed());
                    self.report(line);
                }
                PlayOutput::PausedOnError(code) => self.focus_run_error(&code),
            }
        }
        if skipped > 0 {
            let said = self.count_text("console.skipped", skipped as u64);
            self.report(Diagnostic {
                level: Severity::Warning,
                ..Diagnostic::run_line(String::new(), said)
            });
        }
    }

    /// The run paused on the error `code`: its newest line from the run is an error, and the
    /// console selects it.
    fn focus_run_error(&mut self, code: &str) {
        let line = self
            .diagnostics
            .iter()
            .rposition(|d| d.origin == "run" && d.code == code);
        if let Some(index) = line {
            self.diagnostics[index].level = Severity::Error;
            self.focus_line(self.diagnostics[index].id);
        }
    }

    /// Hides the entity `id` of the open scene in the viewport, or shows it again (the eye of
    /// its hierarchy row): an editor state of the person, saved at once in the person's layer
    /// ([`HIDDEN_FILE`]) and never in the scene. A failed write is a diagnostic; the view still
    /// follows the eye.
    pub fn toggle_hidden(&mut self, id: &str) {
        let Some(project) = self.project.as_ref() else {
            return;
        };
        let Some(scene) = project.scene() else {
            return;
        };
        let hidden = !self.view.draw.is_hidden(id);
        self.view.draw.set_hidden(scene, id, hidden);
        self.view.touch();
        let text = person_text(HIDDEN_HEADER, self.view.draw.hidden());
        self.save_person(HIDDEN_FILE, &text, Some(id), first_line(HIDDEN_HEADER));
    }

    /// Whether the person locked the entity `id` of the open scene.
    #[must_use]
    pub fn is_locked(&self, id: &str) -> bool {
        self.view.draw.is_locked(id)
    }

    /// Locks the entity `id` of the open scene, or frees it (the lock of its hierarchy row): a
    /// state of the person, saved at once in [`LOCKED_FILE`] and never in the scene.
    pub fn toggle_locked(&mut self, id: &str) {
        let Some(scene) = self.project.as_ref().and_then(|p| p.scene()) else {
            return;
        };
        let locked = !self.view.draw.is_locked(id);
        self.view.draw.set_locked(scene, id, locked);
        let header = locked_header();
        let text = person_text(&header, self.view.draw.locked());
        self.save_person(LOCKED_FILE, &text, Some(id), first_line(&header));
    }

    /// The order of siblings in the hierarchy.
    #[must_use]
    pub fn sort(&self) -> Sort {
        self.look.sort
    }

    /// How the person sees the hierarchy.
    #[must_use]
    pub fn hierarchy_look(&self) -> HierarchyLook {
        *self.look
    }

    /// Takes the look of the hierarchy the layout of an opened project says.
    pub fn load_look(&mut self, look: HierarchyLook) {
        self.look.assign(look);
    }

    /// Sets the order of siblings in the hierarchy and saves it in the person's layout of the
    /// project, whose panels stay as they are in the file: never in the scene.
    pub fn set_sort(&mut self, sort: Sort) {
        self.set_look(HierarchyLook { sort, ..*self.look });
    }

    /// Shows the component marks of the hierarchy's rows, or hides them, and saves it like the
    /// order.
    pub fn toggle_marks(&mut self) {
        let marks = !self.look.marks;
        self.set_look(HierarchyLook {
            marks,
            ..*self.look
        });
    }

    fn set_look(&mut self, look: HierarchyLook) {
        let root = self.project.as_ref().and_then(|p| p.root());
        let Some(file) = root.map(|r| r.join(LAYOUT_FILE)) else {
            return;
        };
        if std::mem::replace(&mut *self.look, look) != look {
            let text = std::fs::read_to_string(file).unwrap_or_default();
            // A dock that does not read is kept aside by the write, not carried into the new file.
            let (dock, _) = split_person(&text);
            let dock = if reads_person(&text) {
                dock
            } else {
                String::new()
            };
            let text = person_layout(&dock, look);
            self.save_person(LAYOUT_FILE, &text, None, reads_person);
        }
    }

    /// How many times a project opened: the panels read their files of the person again when it
    /// moves.
    #[must_use]
    pub fn opens(&self) -> u64 {
        *self.opens
    }

    /// Writes `text` as the person's file `file` of the project, a file there that `reads`
    /// refuses kept aside first ([`crate::kept`]); a failed write is a diagnostic about the
    /// entity `id`, if it is of one.
    fn save_person(
        &mut self,
        file: &str,
        text: &str,
        id: Option<&str>,
        reads: impl Fn(&str) -> bool,
    ) {
        let Some(root) = self.project.as_ref().and_then(|p| p.root()) else {
            return;
        };
        if let Err(e) = write_kept(&root.join(file), text, reads) {
            self.report(Diagnostic::of(&e, id));
        }
    }

    /// Reads what the person hid and locked in the project at `root` ([`HIDDEN_FILE`],
    /// [`LOCKED_FILE`]); nothing is when the file is missing, damaged or of another version. They
    /// apply from the next full read of the scene (opening the project resets the view).
    pub fn load_hidden(&mut self, root: &std::path::Path) {
        let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap_or_default();
        let hidden = parse_person(HIDDEN_HEADER, &read(HIDDEN_FILE));
        let locked = parse_person(&locked_header(), &read(LOCKED_FILE));
        self.view.draw.load_person(hidden, locked);
        *self.opens += 1;
    }

    /// Asks the Files panel to show the row of `path`.
    pub fn reveal_file(&mut self, path: &str) {
        let next = self.reveal_file.as_ref().map_or(1, |(n, _)| n + 1);
        *self.reveal_file = Some((next, path.to_owned()));
    }

    /// Asks the hierarchy to show the row of `id` (a pick in the viewport).
    pub fn reveal(&mut self, id: &str) {
        let next = self.reveal.as_ref().map_or(1, |(n, _)| n + 1);
        *self.reveal = Some((next, id.to_owned()));
    }

    /// How many lines of runs were read into the console, in all.
    #[must_use]
    pub fn lines_taken(&self) -> usize {
        self.lines_taken
    }

    /// The Studio commands queued since the last call.
    pub fn take_intents(&mut self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.intents)
    }
}

/// The first line of the person's hidden file, with its version.
const HIDDEN_HEADER: &str = "atlas-hidden 1"; // fixed: the version of the hidden file

/// The first line of the person's locked file, with its version.
fn locked_header() -> String {
    format!("atlas-locked {LOCKED_VERSION}")
}

/// Entity ids by scene path.
type PersonSets = BTreeMap<String, BTreeSet<String>>;

/// The person's hidden or locked file: the header, then one `<entity id> <scene path>` line per
/// entity (an id has no space; the path is the rest of the line).
fn person_text(header: &str, sets: &PersonSets) -> String {
    let mut text = format!("{header}\n");
    for (scene, ids) in sets {
        for id in ids {
            let _ = writeln!(text, "{id} {scene}");
        }
    }
    text
}

/// What a file with `header` holds; nothing for a file of another version or none.
fn parse_person(header: &str, text: &str) -> PersonSets {
    let mut lines = text.lines();
    let mut sets = PersonSets::new();
    if lines.next() != Some(header) {
        return sets;
    }
    for (id, scene) in lines.filter_map(|l| l.split_once(' ')) {
        if !id.is_empty() && !scene.is_empty() {
            sets.entry(scene.to_owned())
                .or_default()
                .insert(id.to_owned());
        }
    }
    sets
}

/// The first `ATL-DOMAIN-NNNN` code in a line of output.
#[must_use]
pub fn line_code(line: &str) -> Option<String> {
    let start = line.find("ATL-")?;
    let rest = &line[start..];
    let end = rest
        .find(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-'))
        .unwrap_or(rest.len());
    let code = rest[..end].trim_end_matches('-');
    let digits = code.rsplit('-').next().unwrap_or("");
    (digits.len() == 4 && digits.chars().all(|c| c.is_ascii_digit())).then(|| code.to_owned())
}

/// The text argument `name` of a struct value.
#[must_use]
pub fn arg_text(args: &Value, name: &str) -> Option<String> {
    match args {
        Value::Struct(fields) => fields.iter().find_map(|(k, v)| match v {
            Value::Str(s) if k == name => Some(s.clone()),
            _ => None,
        }),
        _ => None,
    }
}
