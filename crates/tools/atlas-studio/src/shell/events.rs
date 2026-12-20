//! The shell's reactions: Studio commands (intents), panel requests, the palette and the open
//! field, focus tracking and widget events routed to the panel that owns the node.

use std::path::PathBuf;

use atlas_reflect::Value;
use atlas_ui::commands::CommandResult;
use atlas_ui::input::{Key, KeyEvent, Modifiers};
use atlas_ui::widgets::{FieldInput, Output, WidgetEvent};
use atlas_ui::{Action, UiTree, WidgetKey};
use atlas_ui_host::Ui;
use atlas_ui_text::FieldEvent;

use super::leaving::{Leave, DIALOG};
use super::{key_of, FieldClipboard, Studio};
use crate::chrome::{self, BODY, OPEN_POPUP, PALETTE_POPUP, PATH, QUERY};
use crate::commands::{self, Sink};
use crate::look::PANEL_MENU;
use crate::panel::{arg_text, Diagnostic, PanelEvent, Requests};
use crate::panels::hierarchy::several;
use crate::play::{PlayEvent, PlayMode};
use crate::prefs::Zoom;

impl Studio {
    /// Sets how Play shows the next run (`None` switches to the other mode) and saves it in the
    /// open project's user layer; a failed write is a console line.
    pub(crate) fn set_play_mode(&mut self, mode: Option<PlayMode>) {
        self.redeclare.dirty = true;
        let mode = mode.unwrap_or_else(|| self.shared.play.mode().other());
        self.shared.play.set_mode(mode);
        let root = self
            .shared
            .project
            .as_ref()
            .and_then(|p| p.root())
            .map(std::path::Path::to_path_buf);
        if let Some(root) = root {
            if let Err(e) = crate::play::save_mode(&root, mode) {
                self.shared.report(Diagnostic::of(&e, None));
            }
        }
    }

    /// A preference command: the theme, the accent (`{accent}`, none takes the next) or a zoom
    /// key; a change shows at once and is saved in the person's state folder.
    fn prefs_intent(&mut self, ui: &mut Ui<'_>, id: &str, args: &Value) {
        let mut prefs = self.prefs;
        match id {
            commands::THEME => prefs.theme = prefs.theme.other(),
            commands::ACCENT => {
                prefs.accent = arg_text(args, "accent")
                    .and_then(|a| atlas_ui_style::Accent::from_name(&a))
                    .unwrap_or_else(|| prefs.accent.next());
            }
            commands::ZOOM_IN => _ = prefs.zoom(Zoom::In),
            commands::ZOOM_OUT => _ = prefs.zoom(Zoom::Out),
            _ => _ = prefs.zoom(Zoom::Reset),
        }
        if prefs != self.prefs {
            self.set_prefs(prefs, true);
            self.apply_look(ui);
        }
    }

    /// Undoes the person's latest step and selects what it brought back.
    fn undo_step(&mut self) {
        let before = several::entity_ids(&self.shared);
        let Some(project) = self.shared.project.as_mut() else {
            return;
        };
        match project.undo() {
            Ok(_) => {
                self.shared.changed = true;
                several::select_restored(&mut self.shared, &before);
            }
            Err(e) => self.shared.report(Diagnostic::of(&e, None)),
        }
    }

    pub(super) fn intent(&mut self, ui: &mut Ui<'_>, id: &str, args: &Value) {
        match id {
            commands::PALETTE | commands::SHORTCUTS => {
                self.palette.open = true;
                self.palette.keys = id == commands::SHORTCUTS;
                self.palette.query.clear();
                self.run_palette_query();
                let at = Self::center_anchor(ui.tree, chrome::PALETTE_SIZE[0]);
                self.open_popup_at(ui, &[PALETTE_POPUP], at);
                self.focus_after = Some((None, QUERY.to_owned()));
            }
            // The system's picker when there is one (SE-2), else the typed field.
            commands::OPEN if *self.shared.dialogs => {
                self.dialog_intent(commands::FOLDER_CHOOSE, &Value::Null);
            }
            commands::OPEN => {
                self.leaving.refused = None;
                self.show_open_field(ui);
            }
            // Shown as saving for one frame, written the next (studio-ux-v2 5.2).
            commands::SAVE => {
                if self.shared.project.is_some() {
                    self.marks.ask();
                }
            }
            commands::VERSION_SAVE => self.save_version(),
            commands::VERSION_RESTORE => self.restore_version(args),
            commands::RECOVER => self.recover(),
            commands::DISCARD_RECOVERY => self.discard_recovery(),
            commands::PLAY => self.play_control(PlayEvent::Play),
            // Pause is a toggle (`F6`): a paused run resumes, so the key works while the game
            // has the input, when `F5` is the game's.
            commands::PAUSE if self.shared.play.state() == crate::play::PlayState::Paused => {
                self.play_control(PlayEvent::Play);
            }
            commands::PAUSE => self.play_control(PlayEvent::Pause),
            commands::STEP => self.play_control(PlayEvent::Step),
            commands::STOP => self.play_control(PlayEvent::Stop),
            commands::PLAY_MODE => match arg_text(args, "mode") {
                None => self.set_play_mode(None),
                Some(word) => {
                    if let Some(mode) = PlayMode::from_key(&word) {
                        self.set_play_mode(Some(mode));
                    }
                }
            },
            commands::PLAY_MAXIMISE => self.set_play_maximise(None),
            commands::PLAY_PAUSE_ON_ERROR => self.set_play_pause_on_error(None),
            commands::PLAY_HERE => self.play_from_here(),
            commands::PLAY_RESTART => self.play_restart(),
            commands::PLAY_SCALE => {
                if let Some(scale) = arg_text(args, "scale").and_then(|s| s.parse().ok()) {
                    self.set_play_scale(scale);
                }
            }
            commands::SPACE_SET => {
                use crate::viewport::gizmo::Space;
                let wanted = match arg_text(args, "space").as_deref() {
                    Some("global") => Some(Space::Global),
                    Some("local") => Some(Space::Local),
                    _ => None,
                };
                if wanted.is_some_and(|w| w != self.shared.view.gizmo().space) {
                    self.shared.view.toggle_space();
                    self.redeclare.dirty = true;
                }
            }
            commands::MENUS_CLOSE => self.close_menus(ui),
            commands::UNDO => self.undo_step(),
            commands::REDO => {
                let _ = self.shared.run("scene.redo", crate::project::obj(&[]));
            }
            commands::QUIT => self.leave(ui, Leave::Quit),
            commands::THEME
            | commands::ACCENT
            | commands::ZOOM_IN
            | commands::ZOOM_OUT
            | commands::ZOOM_RESET => self.prefs_intent(ui, id, args),
            commands::LANG => *self.shared.lang = self.shared.lang.other(),
            other if self.layout_intent(ui, other, args) => {}
            other if self.leave_intent(ui, other, args) => {}
            other if self.scene_intent(ui, other, args) => {}
            other if self.start_intent(ui, other, args) => {}
            other if self.dialog_intent(other, args) => {}
            commands::FILE_EDIT => self.edit_file(args),
            other if crate::live::intent(&mut self.shared, other) => {}
            other => {
                let r = self
                    .panels
                    .command(&mut self.shared, ui.tree, self.time_ms, other, args);
                self.requests(ui.tree, r);
            }
        }
    }

    pub(super) fn requests(&mut self, tree: &UiTree, r: Option<Requests>) {
        let Some(r) = r else { return };
        let id = self.panels.ids().get(r.panel).map(|s| (*s).to_owned());
        if let Some((path, at)) = r.open_menu {
            self.menu_after = Some((r.panel, path, at));
        }
        if let Some((field, text)) = r.set_field {
            let key = id.as_deref().and_then(|p| self.panels.field_key(p, &field));
            if let Some(key) = key {
                self.set_field_text(tree, key, &text);
            }
        }
        if let Some(field) = r.focus_field {
            self.focus_after = Some((id, field));
        }
        if let Some(text) = r.copy {
            self.copy(&text);
        }
    }

    /// Gives a field `text` as the keyboard would, so an undo in the field takes it back.
    fn set_field_text(&mut self, tree: &UiTree, node: WidgetKey, text: &str) {
        let all = KeyEvent {
            modifiers: Modifiers::CTRL,
            ..KeyEvent::press(Key::Char('a'))
        };
        let typed = if text.is_empty() {
            FieldInput::Key(KeyEvent::press(Key::Backspace))
        } else {
            FieldInput::Text(text.to_owned())
        };
        let events = [FieldInput::Key(all), typed];
        let events = events.map(|input| WidgetEvent::Field { node, input });
        let mut clipboard = FieldClipboard {
            inner: self.clipboard.as_mut(),
            failed: None,
        };
        // The panel that asked knows the text: what the field says of it is not sent back.
        let _ = self
            .fields
            .handle(&self.text, tree, &events, self.time_ms, &mut clipboard);
    }

    /// A Paste (the inspector's, the hierarchy's) called with no text takes the clipboard's (an
    /// agent passes its own).
    fn with_clipboard(&mut self, id: &str, args: Value) -> Value {
        let paste = id == crate::panels::inspector::PASTE || id == several::PASTE;
        if !paste || arg_text(&args, "text").is_some() {
            return args;
        }
        match (args, self.clipboard.read()) {
            (Value::Struct(mut fields), Some(text)) => {
                fields.push(("text".to_owned(), Value::Str(text)));
                Value::Struct(fields)
            }
            (args, _) => args,
        }
    }

    pub(super) fn run_command(&mut self, ui: &mut Ui<'_>, id: &str, args: Value) {
        let args = self.with_clipboard(id, args);
        let r = self
            .panels
            .command(&mut self.shared, ui.tree, self.time_ms, id, &args);
        if r.is_some() {
            self.requests(ui.tree, r);
            return;
        }
        let Some(person) = &self.person else { return };
        let mut sink = Sink {
            shared: &mut self.shared,
            panels: &self.panels,
            studio: &mut self.own,
            queue: &mut self.queue,
            actor: person,
        };
        let _ = atlas_ui::commands::CommandSink::run(&mut sink, id, &args);
    }

    /// Runs the commands of `actions` and what they queued; `true` when there was one.
    pub(super) fn commands(&mut self, ui: &mut Ui<'_>, actions: &[Action]) -> bool {
        // The bridge pairs each command with the arguments of the button that requested it; a
        // panel's command gets them as well as the sink's (L-studio-35).
        let mut rest = Vec::new();
        let calls = self.bridge.calls(actions);
        let mut ran = !calls.is_empty();
        for (id, args) in calls {
            let args = self.with_clipboard(&id, args);
            if self.catalog.availability_enabled(&id, &self.ctx) {
                let r = self
                    .panels
                    .command(&mut self.shared, ui.tree, self.time_ms, &id, &args);
                if r.is_some() {
                    self.requests(ui.tree, r);
                    continue;
                }
            }
            rest.push((id, args));
        }
        let Some(person) = &self.person else {
            return ran;
        };
        let mut sink = Sink {
            shared: &mut self.shared,
            panels: &self.panels,
            studio: &mut self.own,
            queue: &mut self.queue,
            actor: person,
        };
        let results = self.bridge.run(&self.catalog, &mut sink, &self.ctx, &rest);
        for (id, result) in results {
            if let CommandResult::Failed(e) = result {
                if !self.catalog.is_project(&id) {
                    self.shared.report(Diagnostic::of(&e, None));
                }
            }
        }
        for (id, args) in std::mem::take(&mut self.queue) {
            ran = true;
            self.intent(ui, &id, &args);
        }
        for (id, args) in self.shared.take_intents() {
            ran = true;
            self.intent(ui, &id, &args);
        }
        ran
    }

    pub(super) fn shell_field(&mut self, ui: &mut Ui<'_>, event: &FieldEvent) -> bool {
        let node = match event {
            FieldEvent::Changed { node, .. }
            | FieldEvent::Committed { node, .. }
            | FieldEvent::Reverted { node, .. } => *node,
        };
        let query = key_of(ui.tree, Self::node(ui.tree, &[PALETTE_POPUP, "box", QUERY]));
        let paths = [
            key_of(ui.tree, Self::node(ui.tree, &[OPEN_POPUP, "box", PATH])),
            key_of(ui.tree, Self::node(ui.tree, &[BODY, PATH])),
        ];
        if Some(node) == query {
            match event {
                FieldEvent::Changed { text, .. } => {
                    self.palette.query.clone_from(text);
                    self.run_palette_query();
                }
                FieldEvent::Committed { .. } => self.palette_run(ui),
                FieldEvent::Reverted { .. } => self.close_menus(ui),
            }
            return true;
        }
        if paths.contains(&Some(node)) {
            // `Enter` opens; a field left (its popup closed, a press elsewhere) opens nothing.
            let entered = ui.router.focused() == Some(node);
            if let (FieldEvent::Committed { text, .. }, true) = (event, entered) {
                let dir = PathBuf::from(text.trim());
                self.open_field(ui, &dir);
            }
            return true;
        }
        if self.layout_field(ui, event) {
            return true;
        }
        if Self::is_new_path(ui.tree, node) {
            let entered = ui.router.focused() == Some(node);
            match event {
                FieldEvent::Committed { text, .. } if entered => self.create_from_start(ui, text),
                FieldEvent::Committed { .. } => {}
                FieldEvent::Changed { text, .. } | FieldEvent::Reverted { text, .. } => {
                    self.dialogs.new_path.clone_from(text);
                }
            }
            return true;
        }
        false
    }

    /// Opens the project-open field.
    pub(super) fn show_open_field(&mut self, ui: &mut Ui<'_>) {
        self.open_popup = true;
        let at = Self::center_anchor(ui.tree, chrome::OPEN_SIZE[0]);
        self.open_popup_at(ui, &[OPEN_POPUP], at);
        self.focus_after = Some((None, PATH.to_owned()));
    }

    /// Closes every open popup; the focus returns to what had it.
    pub(super) fn close_menus(&mut self, ui: &mut Ui<'_>) {
        let mut out = Output::default();
        self.widgets.close_all(ui.tree, ui.router, &mut out);
        ui.out.extend(out.actions);
        self.palette.open = false;
        self.open_popup = false;
    }

    pub(super) fn palette_run(&mut self, ui: &mut Ui<'_>) {
        let Some(result) = self.palette.results.get(self.palette.index) else {
            return;
        };
        let (id, args) = commands::result_call(result);
        self.close_menus(ui);
        self.run_command(ui, &id, args);
        for (id, args) in std::mem::take(&mut self.queue) {
            self.intent(ui, &id, &args);
        }
        for (id, args) in self.shared.take_intents() {
            self.intent(ui, &id, &args);
        }
    }

    pub(super) fn palette_key(&mut self, ui: &mut Ui<'_>, action: &Action) {
        let Action::Event(d) = action else { return };
        let atlas_ui::input::EventKind::Key(k) = &d.event else {
            return;
        };
        if !k.pressed || !self.palette.open {
            return;
        }
        let query = key_of(ui.tree, Self::node(ui.tree, &[PALETTE_POPUP, "box", QUERY]));
        if Some(d.target) != query {
            return;
        }
        let n = self.palette.results.len();
        match k.key {
            atlas_ui::input::Key::Down if n > 0 => {
                self.palette.index = (self.palette.index + 1) % n;
            }
            atlas_ui::input::Key::Up if n > 0 => {
                self.palette.index = (self.palette.index + n - 1) % n;
            }
            _ => {}
        }
    }

    pub(super) fn track_focus(&mut self, tree: &UiTree, action: &Action) {
        let key = match action {
            Action::FocusChanged { to: Some(k), .. } => Some(*k),
            Action::Event(d) => match &d.event {
                atlas_ui::input::EventKind::Pointer(p)
                    if p.kind == atlas_ui::input::PointerKind::Down =>
                {
                    Some(d.target)
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(i) = key.and_then(|k| self.panels.owner(tree, k)) {
            if let Some(id) = self.panels.ids().get(i) {
                self.panels.focus(id);
            }
        }
    }

    pub(super) fn widget_event(&mut self, ui: &mut Ui<'_>, event: &WidgetEvent) {
        if let WidgetEvent::Closed(key) = event {
            let palette = key_of(ui.tree, Self::node(ui.tree, &[PALETTE_POPUP]));
            if palette == Some(*key) {
                self.palette.open = false;
            }
            if key_of(ui.tree, Self::node(ui.tree, &[OPEN_POPUP])) == Some(*key) {
                self.open_popup = false;
                self.leaving.refused = None;
            }
            if key_of(ui.tree, Self::node(ui.tree, &[DIALOG])) == Some(*key) {
                self.leave_closed();
            }
            if key_of(ui.tree, Self::node(ui.tree, &[PANEL_MENU])) == Some(*key) {
                self.panels.menu_closed();
            }
            return;
        }
        if let WidgetEvent::Resized { split, weights } = event {
            if let Some(dock) = Self::node(ui.tree, &[BODY, chrome::DOCK]) {
                self.layout_moved |= self.panels.resized(ui.tree, dock, *split, weights);
            }
        }
        let node = match event {
            WidgetEvent::Pressed(k) | WidgetEvent::Opened(k) | WidgetEvent::TooltipShown(k) => *k,
            WidgetEvent::Toggled { node, .. }
            | WidgetEvent::Changed { node, .. }
            | WidgetEvent::Field { node, .. } => *node,
            WidgetEvent::Chose { group, .. } => *group,
            WidgetEvent::TabSelected { strip, .. } => *strip,
            WidgetEvent::Scrolled { bar, .. } => *bar,
            WidgetEvent::Resized { split, .. } => *split,
            _ => return,
        };
        if let Some(i) = self.panels.owner(ui.tree, node) {
            let r = self.panels.deliver(
                i,
                &mut self.shared,
                ui.tree,
                self.time_ms,
                &PanelEvent::Widget(event),
            );
            self.requests(ui.tree, Some(r));
        }
    }
}
