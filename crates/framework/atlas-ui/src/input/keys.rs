//! The entry point of the router and the keyboard: key, text and composition events go to the
//! focused node (or the root of the active scope when nothing has focus) and bubble; then the
//! router applies its defaults: `Tab` and `Shift+Tab` move focus, arrows move it spatially inside
//! a directional composite, `Enter` and `Space` activate the focused node (a text input is not
//! activated: it types), and `Esc` cancels a captured or dragging pointer instead of reaching
//! anyone.

use crate::input::event::{Action, EventKind, FocusReason, InputEvent, Key, KeyEvent, Modifiers};
use crate::input::router::{InputRouter, NavDir};
use crate::key::WidgetKey;
use crate::kind::NodeKind;
use crate::UiTree;

impl InputRouter {
    /// Handles one event: the actions to apply are appended to `out`, in order.
    pub fn handle(&mut self, tree: &mut UiTree, event: &InputEvent, out: &mut Vec<Action>) {
        match event {
            InputEvent::Pointer(p) => self.on_pointer(tree, p, out),
            InputEvent::Key(k) => self.on_key(tree, k, out),
            InputEvent::Text(t) => {
                let path = self.focused_path(tree);
                Self::dispatch(out, path, EventKind::Text(t.clone()));
            }
            InputEvent::Ime(i) => {
                let path = self.focused_path(tree);
                Self::dispatch(out, path, EventKind::Ime(i.clone()));
            }
        }
    }

    /// The path keys go to: the focused node, else the root of the active scope.
    fn focused_path(&self, tree: &UiTree) -> Vec<WidgetKey> {
        let key = self
            .focus
            .focused
            .or_else(|| self.active_scope())
            .or_else(|| tree.root().and_then(|r| tree.key(r)));
        key.map(|k| Self::path_or_self(tree, k)).unwrap_or_default()
    }

    fn on_key(&mut self, tree: &mut UiTree, ev: &KeyEvent, out: &mut Vec<Action>) {
        if ev.pressed && ev.key == Key::Escape {
            let ids = self.gesture_ids();
            if !ids.is_empty() {
                for id in ids {
                    self.cancel_pointer(tree, id, out);
                }
                return;
            }
        }
        let path = self.focused_path(tree);
        Self::dispatch(out, path, EventKind::Key(*ev));
        if !ev.pressed {
            return;
        }
        if !self.focus.visible && self.focus.focused.is_some() {
            let now = self.focus.focused;
            self.set_focus(tree, now, true, FocusReason::Keyboard, out);
        }
        let plain = !ev.modifiers.contains(Modifiers::CTRL)
            && !ev.modifiers.contains(Modifiers::ALT)
            && !ev.modifiers.contains(Modifiers::META);
        match ev.key {
            Key::Tab if plain && !self.focused_keeps_tab() => {
                let to = self.tab_target(tree, ev.modifiers.contains(Modifiers::SHIFT));
                if to.is_some() {
                    self.set_focus(tree, to, true, FocusReason::Keyboard, out);
                }
            }
            Key::Up | Key::Down | Key::Left | Key::Right if plain => self.arrow(tree, ev.key, out),
            Key::Enter | Key::Space if !ev.repeat => self.activate(tree, out),
            _ => {}
        }
    }

    /// Whether the focused node keeps `Tab` ([`crate::input::NodeProps::keeps_tab`]).
    fn focused_keeps_tab(&self) -> bool {
        self.focus
            .focused
            .and_then(|f| self.props.get(&f))
            .is_some_and(|p| p.keeps_tab)
    }

    fn arrow(&mut self, tree: &mut UiTree, key: Key, out: &mut Vec<Action>) {
        let Some(from) = self.focus.focused else {
            return;
        };
        let Some(path) = Self::path_of(tree, from) else {
            return;
        };
        if !path
            .iter()
            .any(|k| self.props.get(k).is_some_and(|p| p.directional))
        {
            return;
        }
        let dir = match key {
            Key::Up => NavDir::Up,
            Key::Down => NavDir::Down,
            Key::Left => NavDir::Left,
            _ => NavDir::Right,
        };
        if let Some(to) = self.focus_direction(tree, from, dir) {
            self.set_focus(tree, Some(to), true, FocusReason::Keyboard, out);
        }
    }

    fn activate(&self, tree: &UiTree, out: &mut Vec<Action>) {
        let Some(focused) = self.focus.focused else {
            return;
        };
        let Some(node) = tree.find(focused) else {
            return;
        };
        if tree.kind(node) == Some(NodeKind::TextInput) {
            return;
        }
        Self::dispatch(out, Self::path_or_self(tree, focused), EventKind::Activate);
        if let Some(cmd) = self.props.get(&focused).and_then(|p| p.command.clone()) {
            out.push(Action::Command(cmd));
        }
    }
}
