//! The Studio's commands: its own (palette, undo, panels, theme) are registry commands of a
//! second dispatcher whose state is the queue of what to do, so menus, shortcuts, the palette and
//! `cmd.find` treat them like the project's. [`Catalog`] answers for both registries (a snapshot
//! taken when the project changes, so the catalog never borrows the dispatcher a command runs
//! on); [`Sink`] runs a command where it belongs; [`bindings`] loads the default shortcuts of
//! both into the default layer of a binding table.

use std::collections::{BTreeMap, BTreeSet};

use atlas_command::{
    Actor, CommandSpec, Detail, Dispatcher, Done, Grants, HostKind, Registry, Request, Schema, Tier,
};
use atlas_core::Result;
use atlas_reflect::Value;
use atlas_ui::commands::{
    Availability, BindingTable, CommandCatalog, CommandInfo, CommandSink, CommandTable, Context,
    Layer, RegistryCatalog, Sequence, When,
};

use crate::panel::{PanelHost, Shared};
use crate::panels::files;
use crate::panels::hierarchy::{filter, several};

#[path = "commands_find.rs"]
mod find_list;
pub use find_list::{find, result_call, shortcut_rows, ShortcutRow, HUB};

/// The queue a Studio command handler writes.
pub type Intents = Vec<(String, Value)>;

/// Opens the command palette.
pub const PALETTE: &str = "studio.palette";
/// Undoes the person's latest step.
pub const UNDO: &str = "studio.undo";
/// Redoes the person's latest undone step (a second shortcut for `scene.redo`).
pub const REDO: &str = "studio.redo";
/// Opens the project-open field.
pub const OPEN: &str = "studio.open";
/// Saves the project (`Ctrl+S` runs `project.save` through this, with the layout).
pub const SAVE: &str = "studio.save";
/// Ends the session.
pub const QUIT: &str = "studio.quit";
/// Opens the scene `{path}` of the project instead of the open one (asked first over unsaved
/// work). Run by the panels that show scenes; it has no menu entry of its own.
pub const SCENE_OPEN: &str = "studio.scene.open";
/// Makes an empty scene beside the open one and opens it (asked first over unsaved work).
pub const SCENE_NEW: &str = "studio.scene.new";
/// Writes the open scene to a new file of the project, `{path}` or the one picked in the save
/// dialog, and opens that copy.
pub const SCENE_SAVE_AS: &str = "studio.scene.save_as";
/// Save, the answer of the question of unsaved work that keeps it.
pub const LEAVE_SAVE: &str = "studio.leave.save";
/// Discard, the answer that drops it.
pub const LEAVE_DISCARD: &str = "studio.leave.discard";
/// Cancel, the answer that goes on with the work.
pub const LEAVE_CANCEL: &str = "studio.leave.cancel";
/// The context key that is set while the shell asks a question (unsaved work, a confirmation).
pub const LEAVE_PENDING: &str = "leave.pending";
/// Asks once before `{then}` with `{with}`, an action the Studio cannot undo (`{action}`: delete,
/// discard, overwrite or revert; `{names}` and `{referrers}` lists); an undoable command runs at
/// once (studio-ux 9.1, FB-3). Run by panels and agents; it has no menu entry of its own.
pub const CONFIRM: &str = "studio.confirm";
/// The action, the answer of a confirmation that runs what it asked about.
pub const CONFIRM_ACCEPT: &str = "studio.confirm.accept";
/// Closes the open menus (a choice made in a menu with the keyboard, for the shell).
pub const MENUS_CLOSE: &str = "studio.menus.close";
/// Switches the theme.
pub const THEME: &str = "studio.theme";
/// Switches the language.
pub const LANG: &str = "studio.lang";
/// Chooses the accent (`{accent}`: `blue`, `violet`, `teal` or `orange`; none takes the next),
/// saved in the person's preferences.
pub const ACCENT: &str = "studio.accent";
/// Makes the interface one step larger (View > Zoom), saved in the person's preferences.
pub const ZOOM_IN: &str = "studio.zoom.in";
/// Makes the interface one step smaller.
pub const ZOOM_OUT: &str = "studio.zoom.out";
/// Puts the interface back to 100 percent.
pub const ZOOM_RESET: &str = "studio.zoom.reset";
/// Shows or hides a panel (`{panel}`).
pub const TOGGLE_PANEL: &str = "studio.panel.toggle";
/// Moves a panel (`{panel}`, none the focused one; `{to}`: `left`, `right`, `up`, `down` or `tab`;
/// `{target}`: the panel it goes beside, none the window's side or the next stack of tabs). With
/// the word of `{to}` after it (`studio.panel.move.left`) it needs no arguments.
pub const PANEL_MOVE: &str = "studio.panel.move";
/// Brings a shown panel (`{panel}`) to the front of its tabs.
pub const PANEL_ACTIVATE: &str = "studio.panel.activate";
/// Fills the dock with a panel (`{panel}`, none the focused one), or gives the layout back.
pub const PANEL_MAXIMISE: &str = "studio.panel.maximise";
/// Shows the Scene preset of the layout.
pub const LAYOUT_SCENE: &str = "studio.layout.scene";
/// Shows the Script preset of the layout.
pub const LAYOUT_SCRIPT: &str = "studio.layout.script";
/// Shows the Animation preset of the layout.
pub const LAYOUT_ANIMATION: &str = "studio.layout.animation";
/// Back to the project's layout, or the built-in one.
pub const LAYOUT_RESET: &str = "studio.layout.reset";
/// Saves the layout under a name (`{name}`; none asks for it), for this person and project.
pub const LAYOUT_SAVE: &str = "studio.layout.save";
/// Saves the layout as the project's own, for everyone who opens it.
pub const LAYOUT_SAVE_PROJECT: &str = "studio.layout.save_project";
/// Shows the layout saved under `{name}`.
pub const LAYOUT_APPLY: &str = "studio.layout.apply";
/// Removes the layout saved under `{name}`.
pub const LAYOUT_REMOVE: &str = "studio.layout.remove";
/// Shows the problems of the console (the status bar's count).
pub const PROBLEMS_SHOW: &str = "studio.problems.show";
/// Selects the entity `{id}` and shows its row (a result of the palette).
pub const ENTITY_SHOW: &str = "studio.entity.show";
/// What a result of the palette that is an entity begins with, before its id.
pub const ENTITY_RESULT: &str = "entity:";
/// Shows a file of the project (`{path}`) in the Files panel.
pub const FILE_SHOW: &str = "studio.file.show";
/// Opens the project file `{path}` in the person's code editor at `{line}` and `{column}`.
pub const FILE_EDIT: &str = "studio.file.edit";
/// Opens the menu of layouts under the layout button.
pub const LAYOUT_MENU: &str = "studio.layout.menu";
/// Opens the Keyboard Shortcuts list (Help > Keyboard Shortcuts): every registered key.
pub const SHORTCUTS: &str = "studio.shortcuts";

/// The command that shows or hides panel `id` (`studio.panel.toggle.console`): the last word of
/// the id, so the palette has one of each.
#[must_use]
pub fn toggle_of(id: &str) -> String {
    format!("{TOGGLE_PANEL}.{}", id.rsplit('.').next().unwrap_or(id))
}

/// Runs the project in a separate process (resumes a paused run).
pub const PLAY: &str = "studio.play";
/// Stops the run.
pub const STOP: &str = "studio.stop";
/// Pauses the run.
pub const PAUSE: &str = "studio.pause";
/// Runs one tick of a paused run.
pub const STEP: &str = "studio.step";
/// Chooses how Play shows the run (`{mode}`: `game`, `window` or `headless`; none switches
/// between the Game panel and the separate window), saved per project.
pub const PLAY_MODE: &str = "studio.play.mode";
/// Opens the menu of the run target under its button.
pub const PLAY_TARGET: &str = "studio.play.target";
/// Switches *Maximise on play* (the Game panel fills the dock while a run is live), saved per
/// project.
pub const PLAY_MAXIMISE: &str = "studio.play.maximise";
/// Switches *Pause on error* (a run pauses at the end of a tick that logs a coded error), saved
/// per project.
pub const PLAY_PAUSE_ON_ERROR: &str = "studio.play.pause_on_error";
/// *Play from here*: Play with the scene's first camera at the editor camera.
pub const PLAY_HERE: &str = "studio.play.here";
/// Stops the live run and plays again as it was launched.
pub const PLAY_RESTART: &str = "studio.play.restart";
/// Sets the time scale of the runs (`{scale}`, percent).
pub const PLAY_SCALE: &str = "studio.play.scale";
/// Sets the gizmo's axes (`{space}`: `global` or `local`); the toolbar's Global and Local buttons
/// run it, so a click on the shown one changes nothing (`viewport.space.toggle` is the key `T`).
pub const SPACE_SET: &str = "studio.space.set";
/// Saves a version of the project (saving it first when it has unsaved changes).
pub const VERSION_SAVE: &str = "studio.version.save";
/// Restores a version (`{version}`); the first call arms it, the second with the same version
/// restores.
pub const VERSION_RESTORE: &str = "studio.version.restore";
/// Recovers the unsaved work found at open.
pub const RECOVER: &str = "studio.recover";
/// Discards the unsaved work found at open.
pub const DISCARD_RECOVERY: &str = "studio.recover.discard";
/// The context key that is set while recovered work waits for a decision.
pub const RECOVERY_PENDING: &str = "recovery.pending";

/// The condition of the start screen's commands: no project is open.
const START_SHOWN: &str = "!project.open"; // fixed: the start screen shows only without a project

/// Shows the New project form, with `{template}` chosen when given.
pub const PROJECT_NEW: &str = "studio.project.new";
/// Creates a project through `project.create` in the folder of the New project form and opens it.
pub const PROJECT_CREATE: &str = "studio.project.create";
/// Closes the project (asked first over unsaved work): this window shows the start screen with
/// it selected.
pub const PROJECT_CLOSE: &str = "studio.project.close";
/// Opens the recent project `{path}` (asked first over unsaved work): the start screen's rows
/// and File > Open Recent.
pub const RECENT_OPEN: &str = "studio.recent.open";
/// Pins or unpins the recent project `{path}`.
pub const RECENT_PIN: &str = "studio.recent.pin";
/// Removes the recent project `{path}` (none: the selected one) from the list, never its
/// files; the start screen's notice puts it back.
pub const RECENT_REMOVE: &str = "studio.recent.remove";
/// Asks for the new folder of the recent project `{path}` in the open field.
pub const RECENT_LOCATE: &str = "studio.recent.locate";
/// Opens the recent project `{path}` (none: the selected one) once without its last scene.
pub const START_SCENE: &str = "studio.start.empty_view";
/// Selects the recent project `{path}` in the start screen.
pub const START_SELECT: &str = "studio.start.select";
/// Opens the more menu of the selected project.
pub const START_MORE: &str = "studio.start.more";
/// Puts the folder of the recent project `{path}` (none: the selected one) on the clipboard.
pub const START_COPY_PATH: &str = "studio.start.copy_path";
/// Puts back the project last removed from the list.
pub const START_UNDO: &str = "studio.start.undo";
/// Leaves the New project view for the project list.
pub const START_BACK: &str = "studio.start.back";

/// Chooses a folder with the system's dialog (`{for}`: `open`, also with none, opens the project in
/// it; `new` is the folder of the New project form).
pub const FOLDER_CHOOSE: &str = "studio.folder.choose";
/// Shows the file or folder `{path}` in the system's file manager (none: the open project's).
pub const SHOW_IN_FOLDER: &str = "studio.show_in_folder";
/// Opens the system's file manager in the open project's folder (File > Show Project Folder).
pub const PROJECT_SHOW: &str = "studio.project.show";
/// The context key that is set while the Studio has the system's dialogs.
pub const DIALOGS: &str = "dialogs.any";

/// The context key with the state of the run (`stopped`, `starting`, `running`, `paused`,
/// `stopping`, `crashed`).
pub const PLAY_STATE: &str = "play.state";

/// One Studio command: id, title key, default shortcut, category, `when`.
struct Own(
    &'static str,
    &'static str,
    Option<&'static str>,
    &'static str,
    Option<&'static str>,
);

/// The context key that is set while there is a step of the person to undo.
pub const UNDO_ANY: &str = "undo.any";
/// The context key that is set while an entity is selected.
pub const SELECTION_ANY: &str = "selection.any";

/// Whether `id` acts on the selected entities and does nothing without one.
#[must_use]
pub fn needs_selection(id: &str) -> bool {
    use crate::panels::hierarchy::{group, REPARENT};
    [
        several::CUT,
        several::COPY,
        several::DUPLICATE,
        several::DELETE,
        REPARENT,
        "scene.entity.rename",
    ]
    .contains(&id)
        || group::OVER_SELECTION.contains(&id)
        || crate::viewport::pivot::ALL.contains(&id)
}

/// Whether `ctx` says an entity of the scene is selected.
fn selection_any(ctx: &Context) -> bool {
    ctx.get(SELECTION_ANY) == Some(&atlas_ui::commands::ContextValue::Bool(true))
}

/// Whether the palette, a key or a menu may run the project command `spec`: those give no
/// arguments, so it needs none, acts on the selection (the hierarchy gives the ids) or is the
/// entity paste (the shell gives the clipboard's text).
#[must_use]
pub fn runs_without_arguments(spec: &CommandSpec) -> bool {
    needs_selection(&spec.id)
        || spec.id == several::PASTE
        || spec.args.validate(&Value::Struct(Vec::new())).is_ok()
}

/// The context key that is set while a project is open.
pub const PROJECT_OPEN: &str = "project.open";

const OWN: &[Own] = &[
    Own(PALETTE, "cmd.studio.palette", Some("Ctrl+K"), "view", None),
    Own(
        UNDO,
        "cmd.studio.undo",
        Some("Ctrl+Z"),
        "edit",
        Some(UNDO_ANY),
    ),
    Own(
        REDO,
        "cmd.studio.redo",
        Some("Ctrl+Y"),
        "edit",
        Some(PROJECT_OPEN),
    ),
    Own(OPEN, "cmd.studio.open", Some("Ctrl+O"), "file", None),
    Own(
        SAVE,
        "cmd.studio.save",
        Some("Ctrl+S"),
        "file",
        Some(PROJECT_OPEN),
    ),
    Own(QUIT, "cmd.studio.quit", Some("Ctrl+Q"), "file", None),
    Own(SCENE_NEW, "cmd.studio.scene.new", Some("Ctrl+N"), "file", Some(PROJECT_OPEN)),
    Own(SCENE_SAVE_AS, "cmd.studio.scene.save_as", None, "file", Some(PROJECT_OPEN)),
    Own(LEAVE_SAVE, "cmd.studio.leave.save", None, "file", Some(LEAVE_PENDING)),
    Own(LEAVE_DISCARD, "cmd.studio.leave.discard", None, "file", Some(LEAVE_PENDING)),
    Own(LEAVE_CANCEL, "cmd.studio.leave.cancel", None, "file", Some(LEAVE_PENDING)),
    Own(CONFIRM_ACCEPT, "cmd.studio.confirm.accept", None, "file", Some(LEAVE_PENDING)),
    Own(THEME, "cmd.studio.theme", Some("Ctrl+T"), "view", None),
    Own(LANG, "cmd.studio.lang", Some("Ctrl+L"), "view", None),
    Own(ACCENT, "cmd.studio.accent", None, "view", None),
    // The keys by place (studio-ux-v2 4.1): `=` and `-` are the two keys right of `0` on any
    // layout (on a Spanish keyboard they print `'` and an inverted exclamation mark).
    Own(ZOOM_IN, "cmd.studio.zoom.in", Some("Ctrl+="), "view", None),
    Own(ZOOM_OUT, "cmd.studio.zoom.out", Some("Ctrl+-"), "view", None),
    Own(ZOOM_RESET, "cmd.studio.zoom.reset", Some("Ctrl+0"), "view", None),
    Own(TOGGLE_PANEL, "cmd.studio.panel.toggle", None, "view", None),
    Own(PANEL_MOVE, "cmd.studio.panel.move", None, "view", Some(PROJECT_OPEN)),
    Own("studio.panel.move.left", "cmd.studio.panel.move.left", None, "view", Some(PROJECT_OPEN)),
    Own("studio.panel.move.right", "cmd.studio.panel.move.right", None, "view", Some(PROJECT_OPEN)),
    Own("studio.panel.move.up", "cmd.studio.panel.move.up", None, "view", Some(PROJECT_OPEN)),
    Own("studio.panel.move.down", "cmd.studio.panel.move.down", None, "view", Some(PROJECT_OPEN)),
    Own("studio.panel.move.tab", "cmd.studio.panel.move.tab", None, "view", Some(PROJECT_OPEN)),
    Own(PANEL_ACTIVATE, "cmd.studio.panel.activate", None, "view", Some(PROJECT_OPEN)),
    Own(PANEL_MAXIMISE, "cmd.studio.panel.maximise", Some("Shift+Space"), "view", Some(PROJECT_OPEN)),
    Own(LAYOUT_SCENE, "cmd.studio.layout.scene", Some("Ctrl+1"), "view", Some(PROJECT_OPEN)),
    Own(LAYOUT_SCRIPT, "cmd.studio.layout.script", Some("Ctrl+2"), "view", Some(PROJECT_OPEN)),
    Own(LAYOUT_ANIMATION, "cmd.studio.layout.animation", Some("Ctrl+3"), "view", Some(PROJECT_OPEN)),
    Own(LAYOUT_RESET, "cmd.studio.layout.reset", None, "view", Some(PROJECT_OPEN)),
    Own(LAYOUT_SAVE, "cmd.studio.layout.save", None, "view", Some(PROJECT_OPEN)),
    Own(LAYOUT_SAVE_PROJECT, "cmd.studio.layout.save_project", None, "view", Some(PROJECT_OPEN)),
    Own(LAYOUT_APPLY, "cmd.studio.layout.apply", None, "view", Some(PROJECT_OPEN)),
    Own(LAYOUT_REMOVE, "cmd.studio.layout.remove", None, "view", Some(PROJECT_OPEN)),
    Own(PROBLEMS_SHOW, "cmd.studio.problems.show", None, "view", Some(PROJECT_OPEN)),
    Own(ENTITY_SHOW, "cmd.studio.entity.show", None, "view", Some(PROJECT_OPEN)),
    Own(LAYOUT_MENU, "cmd.studio.layout.menu", None, "view", Some(PROJECT_OPEN)),
    Own(SHORTCUTS, "cmd.studio.shortcuts", None, "help", None),
    Own(
        VERSION_SAVE,
        "cmd.studio.version.save",
        Some("Ctrl+Shift+S"),
        "file",
        Some(PROJECT_OPEN),
    ),
    Own(
        VERSION_RESTORE,
        "cmd.studio.version.restore",
        None,
        "file",
        Some(PROJECT_OPEN),
    ),
    Own(
        RECOVER,
        "cmd.studio.recover",
        None,
        "file",
        Some(RECOVERY_PENDING),
    ),
    Own(
        DISCARD_RECOVERY,
        "cmd.studio.recover.discard",
        None,
        "file",
        Some(RECOVERY_PENDING),
    ),
    Own(
        PLAY,
        "cmd.studio.play",
        Some("F5"),
        "run",
        Some("project.open && (play.state == 'stopped' || play.state == 'crashed' || play.state == 'paused')"),
    ),
    Own(
        PAUSE,
        "cmd.studio.pause",
        Some("F6"),
        "run",
        Some("play.state == 'running' || play.state == 'paused'"),
    ),
    Own(
        STEP,
        "cmd.studio.step",
        Some("F7"),
        "run",
        Some("play.state == 'paused'"),
    ),
    Own(
        STOP,
        "cmd.studio.stop",
        Some("Shift+F5"),
        "run",
        Some("play.state == 'starting' || play.state == 'running' || play.state == 'paused'"),
    ),
    Own(
        PLAY_MODE,
        "cmd.studio.play.mode",
        None,
        "run",
        Some(PROJECT_OPEN),
    ),
    Own(PLAY_TARGET, "cmd.studio.play.target", None, "run", Some(PROJECT_OPEN)),
    Own(
        PLAY_MAXIMISE,
        "cmd.studio.play.maximise",
        None,
        "run",
        Some(PROJECT_OPEN),
    ),
    Own(
        PLAY_PAUSE_ON_ERROR,
        "cmd.studio.play.pause_on_error",
        None,
        "run",
        Some(PROJECT_OPEN),
    ),
    Own(
        PLAY_HERE,
        "cmd.studio.play.here",
        None,
        "run",
        Some("project.open && (play.state == 'stopped' || play.state == 'crashed')"),
    ),
    Own(
        PLAY_RESTART,
        "cmd.studio.play.restart",
        Some("Ctrl+Shift+F5"),
        "run",
        Some("play.state == 'starting' || play.state == 'running' || play.state == 'paused'"),
    ),
    Own(
        PLAY_SCALE,
        "cmd.studio.play.scale",
        None,
        "run",
        Some(PROJECT_OPEN),
    ),
    Own(
        SPACE_SET,
        "cmd.studio.space.set",
        None,
        "view",
        Some(PROJECT_OPEN),
    ),
    Own(PROJECT_NEW, "cmd.studio.project.new", None, "file", Some(START_SHOWN)),
    Own(PROJECT_CREATE, "cmd.studio.project.create", None, "file", Some(START_SHOWN)),
    Own(RECENT_OPEN, "cmd.studio.recent.open", None, "file", None),
    Own(
        PROJECT_CLOSE,
        "cmd.studio.project.close",
        Some("Ctrl+Shift+Q"),
        "file",
        Some(PROJECT_OPEN),
    ),
    Own(RECENT_PIN, "cmd.studio.recent.pin", None, "file", Some(START_SHOWN)),
    Own(RECENT_REMOVE, "cmd.studio.recent.remove", None, "file", Some(START_SHOWN)),
    Own(RECENT_LOCATE, "cmd.studio.recent.locate", None, "file", Some(START_SHOWN)),
    Own(FOLDER_CHOOSE, "cmd.studio.folder.choose", None, "file", Some(DIALOGS)),
    Own(SHOW_IN_FOLDER, "cmd.studio.show_in_folder", None, "file", Some(DIALOGS)),
    Own(PROJECT_SHOW, "cmd.studio.project.show", None, "file", Some(DIALOGS)),
    Own(START_SCENE, "cmd.studio.start.empty_view", None, "file", Some(START_SHOWN)),
    Own(START_SELECT, "cmd.studio.start.select", None, "file", Some(START_SHOWN)),
    Own(START_MORE, "cmd.studio.start.more", None, "file", Some(START_SHOWN)),
    Own(START_COPY_PATH, "cmd.studio.start.copy_path", None, "file", Some(START_SHOWN)),
    Own(START_UNDO, "cmd.studio.start.undo", None, "file", Some(START_SHOWN)),
    Own(START_BACK, "cmd.studio.start.back", None, "file", Some(START_SHOWN)),
    Own(
        crate::live::DISK_RELOAD,
        "cmd.studio.disk.reload",
        None,
        "file",
        Some(crate::live::DISK_CHANGED),
    ),
    Own(
        crate::live::DISK_KEEP,
        "cmd.studio.disk.keep",
        None,
        "file",
        Some(crate::live::DISK_CHANGED),
    ),
]; // fixed: the shell's own commands

/// A Studio command spec: read tier, any arguments, queued for the shell.
#[must_use]
pub fn spec(id: &str, summary: &str) -> CommandSpec {
    CommandSpec::new(
        id,
        summary,
        Tier::Read,
        Schema::Any,
        Schema::Any,
        Value::Struct(Vec::new()),
    )
}

/// The Studio dispatcher: the shell's commands and every panel's.
///
/// # Errors
/// A duplicate id among the panels' commands, or a command that does not declare itself well.
pub fn studio_dispatcher(panels: &PanelHost) -> Result<Dispatcher<Intents>> {
    let mut registry: Registry<Intents> = Registry::new();
    let mut specs: Vec<CommandSpec> = OWN
        .iter()
        .map(|o| {
            let mut s = spec(o.0, o.1).title(o.1).category(o.3);
            if let Some(chord) = o.2 {
                s = s.shortcut(chord);
            }
            if let Some(when) = o.4 {
                s = s.when(when);
            }
            s
        })
        .collect();
    for p in panels.panels() {
        specs.extend(p.commands());
        // A panel of an extension has no title of its own here: its panel's.
        let id = toggle_of(p.id());
        let own = format!("cmd.{id}");
        let title = if crate::strings::KEYS.contains(&own.as_str()) {
            own
        } else {
            p.title_key().to_owned()
        };
        specs.push(
            spec(&id, &title)
                .title(&title)
                .category("view")
                .when(PROJECT_OPEN),
        );
    }
    for s in specs {
        let id = s.id.clone();
        registry.register(s, move |queue: &mut Intents, args| {
            queue.push((id.clone(), args.clone()));
            Ok(Done::new(Value::Struct(Vec::new())))
        })?;
    }
    let mut d = Dispatcher::new(registry, HostKind::Editor);
    d.set_default_grants(Grants::read_only());
    Ok(d)
}

/// What the menus and the bridge ask about commands, for both registries at once.
#[derive(Debug, Default)]
pub struct Catalog {
    table: CommandTable,
    granted: BTreeMap<String, bool>,
    project: BTreeSet<String>,
    project_open: bool,
}

fn snapshot<S>(d: &Dispatcher<S>, actor: &Actor, catalog: &mut Catalog) -> BTreeSet<String> {
    let reg = RegistryCatalog::new(d, actor, &CommandTable::new());
    let none = Context::new();
    let mut ids = BTreeSet::new();
    for spec in d.specs() {
        let info = reg
            .info(&spec.id)
            .cloned()
            .unwrap_or_else(|| CommandInfo::new(&spec.id, &format!("cmd.{}", spec.id)));
        let granted = d.grants_of(actor).allows(spec.tier)
            && reg.availability(&spec.id, &none) != Availability::Unknown;
        catalog.granted.insert(spec.id.clone(), granted);
        catalog.table.add(info);
        ids.insert(spec.id.clone());
    }
    ids
}

impl Catalog {
    /// A snapshot of the Studio commands and, when a project is open, the project's.
    #[must_use]
    pub fn new(studio: &Dispatcher<Intents>, actor: &Actor, shared: &Shared) -> Self {
        let mut c = Self::default();
        snapshot(studio, actor, &mut c);
        if let Some(p) = &*shared.project {
            c.project = snapshot(p.dispatcher(), p.actor(), &mut c);
            c.project_open = true;
        }
        c
    }

    /// Whether `id` is a project command.
    #[must_use]
    pub fn is_project(&self, id: &str) -> bool {
        self.project.contains(id)
    }

    /// Every known command id.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.granted.keys().map(String::as_str)
    }
}

impl CommandCatalog for Catalog {
    fn info(&self, id: &str) -> Option<&CommandInfo> {
        self.table.info(id)
    }

    fn availability(&self, id: &str, ctx: &Context) -> Availability {
        match self.granted.get(id) {
            None => Availability::Unknown,
            Some(false) => Availability::Disabled,
            Some(true) if self.is_project(id) && !self.project_open => Availability::Disabled,
            // A key, a menu or the palette gives these no arguments: the selection is them.
            Some(true) if needs_selection(id) && !selection_any(ctx) => Availability::Disabled,
            // Edits stay enabled while a run is live: they go to the edit state (PT-3).
            Some(true) => self.table.availability(id, ctx),
        }
    }
}

/// Runs a command: a project command on the project (with the focused panel's arguments when
/// it came with none), a Studio command into the queue.
pub struct Sink<'a> {
    /// The document model.
    pub shared: &'a mut Shared,
    /// The panels (for arguments from context).
    pub panels: &'a PanelHost,
    /// The Studio dispatcher.
    pub studio: &'a mut Dispatcher<Intents>,
    /// The Studio queue.
    pub queue: &'a mut Intents,
    /// The person.
    pub actor: &'a Actor,
}

impl std::fmt::Debug for Sink<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sink").finish_non_exhaustive()
    }
}

fn is_empty(args: &Value) -> bool {
    matches!(args, Value::Struct(f) if f.is_empty()) || matches!(args, Value::Null)
}

impl CommandSink for Sink<'_> {
    fn run(&mut self, id: &str, args: &Value) -> Result<()> {
        let project_command = self
            .shared
            .project
            .as_ref()
            .is_some_and(|p| p.dispatcher().spec(id).is_some());
        if project_command {
            let args = if is_empty(args) {
                self.panels
                    .command_args(self.shared, id)
                    .unwrap_or_else(|| args.clone())
            } else {
                args.clone()
            };
            return self.shared.run(id, args).map(|_| ());
        }
        self.studio
            .run(self.queue, self.actor, &Request::new(id, args.clone()))
            .map(|_| ())
    }
}

/// Second keys of commands, beside the one each registers: the palette keeps `Ctrl+Shift+P`
/// beside `Ctrl+K` (studio-ux-v2 section 6.2); zoom in also on the keypad's plus (its minus and
/// `0` read as the main block's, studio-ux-v2 section 4.1); ungroup also on `Ctrl+U`.
const ALIASES: &[(&str, &str)] = &[
    (PALETTE, "Ctrl+Shift+P"),
    (ZOOM_IN, "Ctrl+Plus"),
    (crate::panels::hierarchy::group::UNGROUP, "Ctrl+U"),
]; // fixed: owner decision 2026-12-01; the keypad zoom of section 4.1

/// The default shortcuts of every command that registered one, and the [`ALIASES`], in the
/// default layer; some keys of the viewport act only while it has the focus
/// ([`crate::viewport::panel::is_view_key`]), and the entity clipboard's only while the hierarchy or
/// the viewport has it. A shortcut text that does not parse is skipped and returned.
pub fn bindings<'a>(specs: impl Iterator<Item = &'a CommandSpec>) -> (BindingTable, Vec<String>) {
    let mut table = BindingTable::new();
    let mut bad = Vec::new();
    let view_keys = When::parse(crate::viewport::panel::VIEW_KEYS_WHEN).ok();
    let entity_keys = When::parse(several::ENTITY_KEYS_WHEN).ok();
    let selection_keys = When::parse(several::SELECTION_KEYS_WHEN).ok();
    let find_key = When::parse(filter::FIND_WHEN).ok();
    // The aliases first: the menus show the command's own key, the latest bound.
    for (id, text) in ALIASES {
        match Sequence::parse(text) {
            Ok(seq) => {
                let when = several::is_selection_key(id).then(|| selection_keys.clone());
                table.bind(Layer::Default, seq, id, None, when.flatten());
            }
            Err(_) => bad.push((*id).to_owned()),
        }
    }
    // The keys of Files act while it has the focus; a key of another command that is one of
    // them and has no focus of its own acts everywhere else (FB-4: no key runs two commands).
    let files_keys = When::parse(files::FILES_KEYS_WHEN).ok();
    let inspector_keys = When::parse(&format!(
        "panel.focused == '{}'",
        crate::panels::inspector::ID
    ))
    .ok();
    let elsewhere = When::parse(&format!("panel.focused != '{}'", files::ID)).ok();
    let specs: Vec<&CommandSpec> = specs.collect();
    let files_chords: BTreeSet<&str> = specs
        .iter()
        .filter(|s| files::is_files_key(&s.id))
        .filter_map(|s| s.presentation.default_shortcut.as_deref())
        .collect();
    for spec in specs {
        let Some(text) = &spec.presentation.default_shortcut else {
            continue;
        };
        let when = if crate::viewport::panel::is_view_key(&spec.id) {
            view_keys.clone()
        } else if several::is_entity_key(&spec.id) {
            entity_keys.clone()
        } else if spec.id == filter::FIND {
            find_key.clone()
        } else if several::is_selection_key(&spec.id) {
            selection_keys.clone()
        } else if files::is_files_key(&spec.id) {
            files_keys.clone()
        } else if spec.id == crate::panels::inspector::RESET {
            inspector_keys.clone()
        } else if files_chords.contains(text.as_str()) {
            elsewhere.clone()
        } else {
            None
        };
        match Sequence::parse(text) {
            Ok(seq) => table.bind(Layer::Default, seq, &spec.id, None, when),
            Err(_) => bad.push(spec.id.clone()),
        }
    }
    (table, bad)
}
