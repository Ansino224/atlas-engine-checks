//! The shell's part of the layout (CU-1, CU-6): the commands of the panels and the layouts, what
//! a drag of a panel or a splitter leaves, where the layout of a project comes from (the person's,
//! else the project's, else the built-in one) and where it is kept.

use std::path::Path;

use atlas_reflect::Value;
use atlas_ui::input::{EventKind, PointerKind};
use atlas_ui::{Action, UiTree};
use atlas_ui_host::Ui;
use atlas_ui_text::FieldEvent;

use super::{key_of, Studio, LAYOUT_FILE};
use crate::chrome::{self, BODY, DOCK, HEADER, LAYOUT, LAYOUT_MENU, LAYOUT_NAME, NAME_POPUP};
use crate::commands;
use crate::layouts::{self, Preset};
use crate::panel::layout::MoveTo;
use crate::panel::menus::TabClick;
use crate::panel::{arg_text, Diagnostic};
use crate::panels::console;

impl Studio {
    /// Gives the project at `dir` its layout: the person's, else the project's, else the built-in
    /// one; a document that does not read is a console line and the next one is used. Reads the
    /// person's named layouts too.
    pub(super) fn load_layouts(&mut self, dir: &Path) {
        let mut problems = Vec::new();
        let mut keep = |r: atlas_core::Result<Option<_>>| {
            r.unwrap_or_else(|e| {
                problems.push(e);
                None
            })
        };
        let project = keep(layouts::load(
            &dir.join(layouts::PROJECT_LAYOUT_FILE),
            layouts::parse_project,
        ));
        self.panels.set_project_layout(project);
        self.panels.reset_layout();
        match layouts::load(&dir.join(layouts::NAMED_FILE), layouts::parse_named) {
            Ok(named) => *self.panels.named_mut() = named.unwrap_or_default(),
            Err(e) => {
                self.panels.named_mut().clear();
                problems.push(e);
            }
        }
        let person = layouts::load(&dir.join(LAYOUT_FILE), |_, text| {
            Ok(layouts::split_person(text))
        });
        let look = person.as_ref().ok().and_then(|p| p.as_ref());
        self.shared.load_look(look.map(|p| p.1).unwrap_or_default());
        match person {
            Ok(Some((text, _))) if !text.trim().is_empty() => {
                if let Err(e) = self.panels.load_layout(&text) {
                    problems.push(e);
                }
            }
            Ok(_) => {}
            Err(e) => problems.push(e),
        }
        for e in problems {
            self.shared.report(Diagnostic::of(&e, None));
        }
    }

    /// Writes the person's layout of the open project (not the layout of a run that fills the
    /// dock, which goes when the run ends); a failed write is a console line.
    pub(super) fn keep_layout(&mut self) {
        self.redeclare.dirty = true;
        if self.play.maximised() {
            return;
        }
        let text = self.panels.layout_text();
        let text = layouts::person_layout(&text, self.shared.hierarchy_look());
        self.write_layout(LAYOUT_FILE, Ok(text), layouts::reads_person);
    }

    /// Writes a layout file of the open project, a file there that `reads` refuses kept aside
    /// first ([`crate::kept`]); a refusal is a console line.
    fn write_layout(
        &mut self,
        file: &str,
        text: atlas_core::Result<String>,
        reads: impl Fn(&str) -> bool,
    ) {
        let root = self.shared.project.as_ref().and_then(|p| p.root());
        let Some(path) = root.map(|r| r.join(file)) else {
            return;
        };
        let written = text.and_then(|t| crate::kept::write_kept(&path, &t, reads));
        if let Err(e) = written {
            self.shared.report(Diagnostic::of(&e, None));
        }
    }

    /// Keeps the layout after `change`, or shows why it was refused.
    fn changed_layout(&mut self, change: atlas_core::Result<()>) {
        match change {
            Ok(()) => self.keep_layout(),
            Err(e) => {
                self.redeclare.dirty = true;
                self.shared.report(Diagnostic::of(&e, None));
            }
        }
    }

    /// The panel of a command: its argument, else the focused one while it is shown, else the
    /// view (a command of the View menu with the focus nowhere).
    fn panel_arg(&self, args: &Value) -> String {
        let focused = || self.panels.focused().filter(|id| self.panels.is_open(id));
        arg_text(args, "panel")
            .or_else(|| focused().map(str::to_owned))
            .unwrap_or_else(|| crate::viewport::panel::ID.to_owned())
    }

    /// Runs a command of the panels or the layouts; `false` when `id` is none of them.
    pub(super) fn layout_intent(&mut self, ui: &mut Ui<'_>, id: &str, args: &Value) -> bool {
        let preset = Preset::ALL.into_iter().find(|p| p.command() == id);
        if let Some(preset) = preset {
            let change = self.panels.show_preset(preset);
            self.changed_layout(change);
            return true;
        }
        let toggled = self
            .panels
            .ids()
            .into_iter()
            .find(|p| commands::toggle_of(p) == id);
        if let Some(panel) = toggled {
            let change = self.panels.toggle(panel);
            self.changed_layout(change);
            return true;
        }
        let moved = id
            .strip_prefix(commands::PANEL_MOVE)
            .and_then(|rest| match rest {
                "" => MoveTo::from_word(&arg_text(args, "to")?),
                word => MoveTo::from_word(word.strip_prefix('.')?),
            });
        if let Some(to) = moved {
            let target = arg_text(args, "target");
            let panel = self.panel_arg(args);
            let change = self.panels.move_panel(&panel, to, target.as_deref());
            self.changed_layout(change);
            return true;
        }
        match id {
            commands::TOGGLE_PANEL => {
                if let Some(panel) = arg_text(args, "panel") {
                    let change = self.panels.toggle(&panel);
                    self.changed_layout(change);
                }
            }
            commands::PANEL_ACTIVATE => {
                if let Some(panel) = arg_text(args, "panel") {
                    let change = self.panels.activate(&panel);
                    self.changed_layout(change);
                }
            }
            commands::PANEL_MAXIMISE => {
                // Not the layout: nothing is written.
                self.redeclare.dirty = true;
                let panel = self.panel_arg(args);
                if let Err(e) = self.panels.toggle_maximise(&panel) {
                    self.shared.report(Diagnostic::of(&e, None));
                }
            }
            commands::LAYOUT_RESET => {
                self.panels.reset_layout();
                self.keep_layout();
            }
            commands::PROBLEMS_SHOW => {
                self.show_panel(console::ID);
                let entity = arg_text(args, "entity");
                let args = console::shown_problems(entity.as_deref());
                let id = console::SHOW_PROBLEMS;
                let (shared, time) = (&mut self.shared, self.time_ms);
                let _ = self.panels.command(shared, ui.tree, time, id, &args);
            }
            commands::FILE_SHOW => {
                if let Some(path) = arg_text(args, "path") {
                    self.show_file(&path);
                }
            }
            commands::ENTITY_SHOW => self.show_entity(args),
            commands::LAYOUT_MENU => self.show_menu_under(ui, &[HEADER, LAYOUT], LAYOUT_MENU),
            commands::PLAY_TARGET => {
                let button = [HEADER, chrome::RUN_BAR, chrome::TARGET];
                self.show_menu_under(ui, &button, chrome::TARGET_MENU);
            }
            commands::LAYOUT_SAVE => match arg_text(args, "name") {
                Some(name) => self.save_named(&name),
                None => self.ask_layout_name(ui),
            },
            commands::LAYOUT_APPLY => {
                let name = arg_text(args, "name").unwrap_or_default();
                let found = self.panels.named().iter().find(|n| n.name == name);
                if let Some(text) = found.map(|n| n.dock.clone()) {
                    let change = self.panels.load_layout(&text);
                    self.changed_layout(change);
                }
            }
            commands::LAYOUT_REMOVE => {
                let name = arg_text(args, "name").unwrap_or_default();
                self.panels.named_mut().retain(|n| n.name != name);
                self.write_named();
            }
            commands::LAYOUT_SAVE_PROJECT => {
                let text = self.panels.layout_text();
                self.panels.set_project_layout(Some(text.clone()));
                let file = layouts::PROJECT_LAYOUT_FILE;
                let reads = |t: &str| layouts::parse_project(file, t).is_ok();
                self.write_layout(file, layouts::project_text(&text), reads);
            }
            _ => return false,
        }
        true
    }

    /// Selects the entity `{id}` of the open scene and shows its row.
    fn show_entity(&mut self, args: &Value) {
        let scene = self.shared.project.as_ref().and_then(|p| p.scene());
        let id = arg_text(args, "id");
        if let Some(id) = id.filter(|id| scene.is_some_and(|s| s.entity(id).is_some())) {
            self.shared.selection.set(&id);
            self.shared.reveal(&id);
        }
    }

    /// Brings a panel to the front, opened when it is closed.
    pub(super) fn show_panel(&mut self, id: &str) {
        let before = self.panels.layout_text();
        let change = self.panels.open_panel(id);
        if change.is_err() || self.panels.layout_text() != before {
            self.changed_layout(change);
        }
        self.redeclare.dirty = true;
    }

    fn write_named(&mut self) {
        self.redeclare.dirty = true;
        let text = layouts::named_text(self.panels.named());
        let reads = |t: &str| layouts::parse_named(layouts::NAMED_FILE, t).is_ok();
        self.write_layout(layouts::NAMED_FILE, text, reads);
    }

    /// Saves the layout under the name a person typed, when it can be one.
    fn save_named(&mut self, typed: &str) {
        if let Some(name) = layouts::name_of(typed) {
            let text = self.panels.layout_text();
            layouts::put(self.panels.named_mut(), &name, &text);
            self.write_named();
        }
    }

    /// Opens the field of the layout's name.
    fn ask_layout_name(&mut self, ui: &mut Ui<'_>) {
        let at = Self::center_anchor(ui.tree, chrome::NAME_SIZE[0]);
        self.open_popup_at(ui, &[NAME_POPUP], at);
        self.focus_after = Some((None, LAYOUT_NAME.to_owned()));
    }

    /// Opens the menu of layouts under the layout button.
    fn show_menu_under(&mut self, ui: &mut Ui<'_>, button: &[&str], menu: &str) {
        let button = Self::node(ui.tree, button);
        let Some(anchor) = button.and_then(|b| ui.tree.layout_abs_rect(b)) else {
            return;
        };
        self.open_popup_at(ui, &[menu], anchor);
    }

    /// The field of the layout's name: `Enter` saves and closes; leaving it saves nothing. `true`
    /// when the event was its.
    pub(super) fn layout_field(&mut self, ui: &mut Ui<'_>, event: &FieldEvent) -> bool {
        let node = match event {
            FieldEvent::Changed { node, .. }
            | FieldEvent::Committed { node, .. }
            | FieldEvent::Reverted { node, .. } => *node,
        };
        let path = [NAME_POPUP, "box", LAYOUT_NAME];
        if key_of(ui.tree, Self::node(ui.tree, &path)) != Some(node) {
            return false;
        }
        let entered = ui.router.focused() == Some(node);
        if let (FieldEvent::Committed { text, .. }, true) = (event, entered) {
            self.save_named(text);
            self.close_menus(ui);
        }
        true
    }

    /// The pointer on the dock's headers and dividers: a panel is dragged and dropped, a tab
    /// clicked, a menu asked for, a splitter put back.
    pub(super) fn dock_action(&mut self, tree: &UiTree, action: &Action) {
        let Action::Event(d) = action else { return };
        let dock = Self::node(tree, &[BODY, DOCK]);
        let body = Self::node(tree, &[BODY]);
        let held = self.panels.divider_held(tree, dock, d.target, &d.event);
        if let Some(held) = held {
            self.shared.view.set_stretches(held);
        }
        match self.panels.drag_event(tree, dock, body, d.target, &d.event) {
            Ok(false) => {}
            Ok(true) => self.keep_layout(),
            Err(e) => self.shared.report(Diagnostic::of(&e, None)),
        }
        match &d.event {
            EventKind::DragEnd { .. } => self.save_moved_layout(),
            EventKind::Click { button } => {
                let time = self.time_ms;
                if self.panels.click_tab(tree, d.target, *button, time) == TabClick::Changed {
                    self.keep_layout();
                }
                // The menu is declared for its panel and opened after the next configure.
                if self.panels.click_menu(tree, d.target) {
                    self.redeclare.dirty = true;
                }
            }
            EventKind::DoubleClick { .. } => {
                if dock.is_some_and(|dock| self.panels.reset_divider(tree, dock, d.target)) {
                    self.keep_layout();
                }
            }
            EventKind::Pointer(p) if p.kind == PointerKind::Cancel => {
                self.redeclare.dirty = true;
            }
            _ => {}
        }
    }
}
