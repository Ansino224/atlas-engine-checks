//! The shell as the host's `UiApp`: declaration, configuration, the actions of a frame, the
//! key route and the after-layout work; and the reads of the panels' nodes in the host's tree.

use atlas_ui::commands::{route_key, Context};
use atlas_ui::input::{Key, KeyEvent, Modifiers};
use atlas_ui::layout::Rect;
use atlas_ui::widgets::{Output, Side, WidgetEvent};
use atlas_ui::{Action, Decl, InputEvent, LocalKey, NodeKind, UiNode, UiTree, WidgetKey};
use atlas_ui_host::{Ui, UiApp, View};
use atlas_ui_style::component::StateFlags;

use super::roots::{light, light_widget};
use super::{key_of, FieldClipboard, Studio};
use crate::chrome::{self, BODY, DOCK, OPEN_POPUP, PALETTE_POPUP, PATH, QUERY};
use crate::commands::{Catalog, REDO, UNDO};
use crate::panel::{path_from, PanelEvent};

impl Catalog {
    pub(super) fn availability_enabled(&self, id: &str, ctx: &Context) -> bool {
        atlas_ui::commands::CommandCatalog::availability(self, id, ctx)
            == atlas_ui::commands::Availability::Enabled
    }
}

impl UiApp for Studio {
    fn declare(&mut self, view: &View<'_>) -> Decl {
        self.frame_work(view);
        self.redeclare.dirty = true;
        self.wants_whole(view);
        self.build(view)
    }

    fn declare_if_changed(&mut self, view: &View<'_>) -> Option<Decl> {
        self.frame_work(view);
        let parts = !self.wants_whole(view) && self.build_parts(view);
        (!parts).then(|| self.build(view))
    }

    fn declare_parts(&mut self, _view: &View<'_>) -> Vec<(WidgetKey, Decl)> {
        self.roots.take_parts()
    }

    fn configure(&mut self, ui: &mut Ui<'_>) {
        self.apply_look(ui);
        if let (Some(root), Some(widget)) = (ui.tree.root(), self.built.take()) {
            if let Err(e) =
                self.widgets
                    .bind(ui.tree, ui.router, root, &widget, Some(&mut self.bridge))
            {
                self.fault = Some(e.to_string());
            }
        }
        self.bind_status(ui);
        Self::set_focus_fallback(ui);
        let dock_root = Self::node(ui.tree, &[BODY, DOCK]);
        if let Some(dock) = dock_root {
            Self::fill_body(ui.tree, dock);
        }
        self.panels.configure(
            ui.tree,
            ui.router,
            &mut self.widgets,
            &mut self.bridge,
            &mut self.fields,
            &self.text,
            dock_root,
        );
        self.panels.turn(&self.shared, ui.tree);
        let menu = Self::node(ui.tree, &[crate::look::PANEL_MENU]);
        if let Some((key, anchor)) = self.panels.take_menu(ui.tree, dock_root, menu) {
            let mut out = Output::default();
            self.widgets
                .open_popup(ui.tree, ui.router, key, anchor, Side::Below, None, &mut out);
            ui.out.extend(out.actions);
        }
        self.dialog_frame(ui);
        self.leave_configure(ui);
        self.shell_fields(ui.tree);
        self.start_configure(ui.tree);
        self.bridge.retain_live(ui.tree);
        self.bridge.sync(ui.tree, &self.catalog, &self.ctx);
        if let Some((panel, field)) = self.focus_after.take() {
            let key = match &panel {
                Some(p) => self
                    .panels
                    .field_key(p, &field)
                    .or_else(|| self.panels.named_key(ui.tree, p, &field)),
                None => Self::shell_field_key(ui.tree, &field),
            };
            match key {
                Some(k) => {
                    let _ = ui.router.focus(ui.tree, k, ui.out);
                }
                None => self.focus_after = Some((panel, field)),
            }
        }
        if let Some((panel, path, at)) = self.menu_after.take() {
            let id = self.panels.ids().get(panel).map(|s| (*s).to_owned());
            if let Some(id) = id {
                let content = Self::panels_content(ui.tree, &id);
                if let Some(node) = content.and_then(|c| path_from(ui.tree, c, &path)) {
                    if let Some(key) = ui.tree.key(node) {
                        let mut out = Output::default();
                        let anchor = Rect {
                            x: at[0],
                            y: at[1],
                            w: 0.0,
                            h: 0.0,
                        };
                        self.widgets.open_popup(
                            ui.tree,
                            ui.router,
                            key,
                            anchor,
                            Side::Below,
                            None,
                            &mut out,
                        );
                        ui.out.extend(out.actions);
                    }
                }
            }
        }
        let mut out = Output::default();
        if self.widgets.tick(ui.tree, self.time_ms, &mut out) {
            // Its text is declared on the next frame: until then it is not seen.
            if let Some(tips) = Self::node(ui.tree, &[chrome::TIPS]) {
                let _ = ui.tree.set_visible(tips, false);
            }
        }
        ui.out.extend(out.actions);
        // A Studio command queued with no input (an agent's, a tool's) runs on this frame, not
        // with the next input; the next frame declares what it changed. It is the last step: the
        // steps before it need the dock and the widgets this frame declared.
        let queued = self.shared.take_intents();
        if !queued.is_empty() {
            self.redeclare.dirty = true;
            for (id, args) in queued {
                self.intent(ui, &id, &args);
            }
        }
    }

    fn on_action(&mut self, ui: &mut Ui<'_>, action: &Action) {
        self.on_actions(ui, std::slice::from_ref(action));
    }

    fn on_actions(&mut self, ui: &mut Ui<'_>, actions: &[Action]) {
        self.redeclare.busy = true;
        // Without a project the start screen reacts, which is the shell's own.
        let mut light = self.shared.project.is_some() && actions.iter().all(light);
        for a in actions {
            self.track_focus(ui.tree, a);
            self.palette_key(ui, a);
        }
        self.publish();
        let mut out = Output::default();
        self.widgets
            .handle(ui.tree, ui.router, actions, self.time_ms, &mut out);
        let mut clipboard = FieldClipboard {
            inner: self.clipboard.as_mut(),
            failed: None,
        };
        let field_events = self.fields.handle(
            &self.text,
            ui.tree,
            &out.events,
            self.time_ms,
            &mut clipboard,
        );
        if let Some(e) = clipboard.failed {
            self.shared.report(crate::panel::Diagnostic::of(&e, None));
        }
        light &= field_events.is_empty() && out.events.iter().all(light_widget);
        for e in &field_events {
            if self.shell_field(ui, e) {
                continue;
            }
            let r = self
                .panels
                .field_event(&mut self.shared, ui.tree, self.time_ms, e);
            self.requests(ui.tree, r);
        }
        for e in &out.events {
            if !matches!(e, WidgetEvent::Field { .. }) {
                self.widget_event(ui, e);
            }
        }
        for a in actions {
            let target = match a {
                Action::Event(d) => Some(d.target),
                _ => None,
            };
            self.dock_action(ui.tree, a);
            if self.start_action(ui, a) {
                continue;
            }
            if let Some(i) = target.and_then(|t| self.panels.owner(ui.tree, t)) {
                let r = self.panels.deliver(
                    i,
                    &mut self.shared,
                    ui.tree,
                    self.time_ms,
                    &PanelEvent::Action(a),
                );
                self.requests(ui.tree, Some(r));
            }
        }
        light &= !self.commands(ui, actions);
        self.redeclare.dirty |= !light;
        ui.out.extend(out.actions);
    }

    fn route(&mut self, ui: &mut Ui<'_>, input: &InputEvent) -> bool {
        // A popup that has just opened has its place only after this frame's layout: the rest of
        // the frame's input waits for it, so a press made in the same frame finds its item.
        if self.widgets.popup_unplaced() || !self.held.is_empty() {
            self.held.push(input.clone());
            return true;
        }
        self.route_input(ui, input)
    }

    fn after_layout(&mut self, ui: &mut Ui<'_>) -> bool {
        let again = self.after_layout_work(ui);
        for input in std::mem::take(&mut self.held) {
            if !self.route_input(ui, &input) {
                ui.router.handle(ui.tree, &input, ui.out);
            }
        }
        again
    }

    fn glyph_run(&self, node: UiNode) -> Option<atlas_ui::paint::TextPlacement> {
        self.fields.glyph_run(node)
    }

    fn image(&self, node: UiNode) -> Option<atlas_ui::paint::ImageRef> {
        self.start_image(node)
    }

    fn stamps(&self, node: UiNode) -> &[atlas_ui::paint::Stamp] {
        self.panels.stamps(node)
    }
}

impl Studio {
    /// A focused node that goes with nothing before it leaves the focus in the hierarchy's list,
    /// whose arrows step; never in the first control of the window.
    fn set_focus_fallback(ui: &mut Ui<'_>) {
        let list = Self::panels_content(ui.tree, crate::panels::hierarchy::ID)
            .and_then(|c| path_from(ui.tree, c, &[crate::panels::hierarchy::LIST.to_owned()]));
        ui.router.set_root_fallback(key_of(ui.tree, list));
    }

    /// The dock fills the body. Its own axis is the root split's (the dock sets it): keep it, a
    /// column here broke the canvas's row of columns on every frame that declared nothing.
    fn fill_body(tree: &mut UiTree, dock: UiNode) {
        let old = tree.layout_style(dock).cloned();
        let mut s = old.clone().unwrap_or_else(chrome::body_style);
        s.grow = 1.0;
        s.basis = atlas_ui::layout::Len::Px(0.0);
        s.min_height = atlas_ui::layout::Len::Px(0.0);
        s.padding = atlas_ui::layout::Edges::all(atlas_ui::layout::Len::Px(0.0));
        if old.as_ref() != Some(&s) {
            let _ = tree.set_layout_style(dock, s);
        }
    }

    /// The node of a field of the shell's own by its name.
    fn shell_field_key(tree: &UiTree, field: &str) -> Option<WidgetKey> {
        let path: &[&str] = match field {
            QUERY => &[PALETTE_POPUP, "box", QUERY],
            chrome::LAYOUT_NAME => &[chrome::NAME_POPUP, "box", chrome::LAYOUT_NAME],
            crate::start::view::NEW_PATH => &crate::start::view::NEW_PATH_AT,
            crate::start::view::CREATE => &crate::start::view::CREATE_AT,
            crate::start::view::LIST => &[BODY, crate::start::view::LIST],
            _ => &[OPEN_POPUP, "box", PATH],
        };
        key_of(tree, Self::node(tree, path))
    }

    /// Offers a key to the shortcuts; `false` leaves the event to the router.
    fn route_input(&mut self, ui: &mut Ui<'_>, input: &InputEvent) -> bool {
        let InputEvent::Key(k) = input else {
            return false;
        };
        // Under the question of unsaved work no shortcut runs: the keys are the dialog's.
        if self.leaving.asks() {
            return false;
        }
        self.publish();
        if self.undo_key(ui, k) {
            return true;
        }
        route_key(
            ui.router,
            ui.tree,
            &mut self.shortcuts,
            &self.ctx,
            k,
            self.time_ms,
            ui.out,
        );
        true
    }

    /// Undo and redo in a field with nothing typed since it took the focus or committed are the
    /// scene's: the text has none of its own to take back. `true` when it took the key.
    fn undo_key(&mut self, ui: &mut Ui<'_>, k: &KeyEvent) -> bool {
        let shift = k.modifiers == Modifiers::CTRL.with(Modifiers::SHIFT);
        let chord = shift || k.modifiers == Modifiers::CTRL;
        let focused = ui.router.focused();
        if !k.pressed || !chord || !focused.is_some_and(|f| self.fields.is_settled(f)) {
            return false;
        }
        let id = match k.key {
            Key::Char('z' | 'Z') if !shift => UNDO,
            Key::Char('z' | 'Z') => REDO,
            Key::Char('y' | 'Y') if !shift => REDO,
            _ => return false,
        };
        if !self.catalog.availability_enabled(id, &self.ctx) {
            return false;
        }
        self.redeclare.dirty = true;
        self.redeclare.busy = true;
        self.intent(ui, id, &crate::project::obj(&[]));
        true
    }

    /// What follows a layout: the tooltip, the scrolls and the fields are placed.
    fn after_layout_work(&mut self, ui: &mut Ui<'_>) -> bool {
        let mut again = self.widgets.take_needs_layout();
        again |= self.widgets.place_tooltip(ui.tree);
        let dock = Self::node(ui.tree, &[BODY, DOCK]);
        again |= self.panels.apply_scrolls(ui.tree, dock);
        self.ask_game_size(ui.tree);
        self.find_cursor(ui.tree, ui.router);
        // The fields are placed again after a frame with input or a declaration, and while one
        // has the focus (its caret blinks); an idle frame leaves them as they are.
        let busy = std::mem::take(&mut self.redeclare.busy);
        let focused = ui
            .router
            .focused()
            .is_some_and(|k| self.fields.text(k).is_some());
        if busy || focused {
            again |= self
                .fields
                .sync(&self.text, ui.tree, &mut self.widgets, self.time_ms);
        }
        for key in self.panels.invalid_fields() {
            if let Some(node) = ui.tree.find(key) {
                if let Some(flags) = ui.tree.flags(node) {
                    if !flags.contains(StateFlags::ERROR) {
                        let _ = ui.tree.set_flags(node, flags.with(StateFlags::ERROR));
                    }
                }
            }
        }
        let at = (self.time_ms, &self.text);
        let all = self.roots.every_frame();
        self.panels.draw_marks(&self.shared, ui.tree, at, all);
        self.roots_wait(ui.tree);
        again
    }

    /// The names the hierarchy panel shows in `tree` (the host's tree after a frame), top to
    /// bottom: what a person sees, not what the scene holds.
    #[must_use]
    pub fn hierarchy_names(tree: &UiTree) -> Vec<String> {
        let Some(content) = Self::panels_content(tree, crate::panels::hierarchy::ID) else {
            return Vec::new();
        };
        let Some(list) = path_from(tree, content, &[crate::panels::hierarchy::LIST.to_owned()])
        else {
            return Vec::new();
        };
        let name = LocalKey::named("name");
        tree.children(list)
            .filter_map(|row| {
                tree.children(row)
                    .find(|c| tree.local_key(*c) == Some(name))
                    .and_then(|n| crate::look::shown_text(tree, n))
            })
            .collect()
    }

    pub(super) fn panels_content(tree: &UiTree, id: &str) -> Option<UiNode> {
        let dock = Self::node(tree, &[BODY, DOCK])?;
        let mut stack = vec![dock];
        let want = LocalKey::named(id);
        while let Some(n) = stack.pop() {
            if tree.local_key(n) == Some(want) && tree.kind(n) == Some(NodeKind::Panel) {
                return tree
                    .children(n)
                    .find(|c| tree.local_key(*c) == Some(LocalKey::named(crate::panel::CONTENT)));
            }
            if matches!(
                tree.kind(n),
                Some(NodeKind::Split | NodeKind::TabGroup | NodeKind::Container)
            ) {
                stack.extend(tree.children(n));
            }
        }
        None
    }
}
