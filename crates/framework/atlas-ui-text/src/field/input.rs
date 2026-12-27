//! The input half of the field system: what focus, keys, text, composition, presses and drags
//! do to a field.

use atlas_text::{EditOp, Motion};
use atlas_ui::input::{ImeEvent, Key, KeyEvent, Modifiers};
use atlas_ui::widgets::{FieldInput, WidgetEvent, MULTI_CLICK_MS};
use atlas_ui::UiTree;
use atlas_ui::WidgetKey;

use super::{Clipboard, FieldEvent, FieldMode, TextFields};
use crate::TextBridge;

impl TextFields {
    /// Handles the field inputs among the widget events of one input event; returns what the
    /// host must know. Call [`TextFields::sync`] after it (and after each layout pass).
    pub fn handle(
        &mut self,
        bridge: &TextBridge,
        tree: &UiTree,
        events: &[WidgetEvent],
        now_ms: u64,
        clipboard: &mut dyn Clipboard,
    ) -> Vec<FieldEvent> {
        let mut out = Vec::new();
        for e in events {
            let WidgetEvent::Field { node, input } = e else {
                continue;
            };
            let node = *node;
            let Some(f) = self.fields.get(&node) else {
                continue;
            };
            let writable = !f.spec.read_only;
            match input {
                FieldInput::Focus(true) => {
                    if let Some(f) = self.fields.get_mut(&node) {
                        f.at_focus = Some(f.edit.text().to_owned());
                        f.settled = true;
                        f.blink_from = now_ms;
                        f.focused_ms = now_ms;
                        if f.spec.select_on_focus {
                            self.apply(bridge, node, &EditOp::SelectAll, now_ms, &mut out);
                        }
                    }
                }
                FieldInput::Focus(false) => {
                    self.apply(bridge, node, &EditOp::CancelPreedit, now_ms, &mut out);
                    let commits = self.fields.get(&node).is_some_and(|f| {
                        f.at_focus
                            .as_deref()
                            .is_some_and(|old| f.spec.commit_unchanged || old != f.edit.text())
                    });
                    if commits {
                        self.commit(bridge, node, &mut out);
                    }
                    if let Some(f) = self.fields.get_mut(&node) {
                        f.at_focus = None;
                    }
                }
                FieldInput::Key(k) => self.key(bridge, node, k, now_ms, clipboard, &mut out),
                FieldInput::Text(t) if writable => {
                    self.apply(bridge, node, &EditOp::Insert(t.clone()), now_ms, &mut out);
                }
                FieldInput::Ime(i) if writable => {
                    let op = match i {
                        ImeEvent::Start => continue,
                        ImeEvent::Update { text, cursor } => EditOp::Preedit {
                            text: text.clone(),
                            cursor: *cursor,
                        },
                        ImeEvent::Commit(t) => EditOp::Commit(t.clone()),
                        ImeEvent::End => EditOp::CancelPreedit,
                    };
                    self.apply(bridge, node, &op, now_ms, &mut out);
                }
                FieldInput::Press { at, clicks, extend } => {
                    let hit = self.hit(bridge, tree, node, *at);
                    let just_selected = self.fields.get(&node).is_some_and(|f| {
                        f.spec.select_on_focus
                            && now_ms.saturating_sub(f.focused_ms) <= MULTI_CLICK_MS
                    });
                    let op = match clicks {
                        1 if just_selected && !extend => EditOp::SelectAll,
                        1 => EditOp::SetCaret {
                            index: hit.index,
                            affinity: hit.affinity,
                            extend: *extend,
                        },
                        2 => EditOp::SelectWord(hit.index),
                        _ => EditOp::SelectAll,
                    };
                    self.apply(bridge, node, &op, now_ms, &mut out);
                }
                FieldInput::Drag { at } => {
                    let hit = self.hit(bridge, tree, node, *at);
                    let op = EditOp::SetCaret {
                        index: hit.index,
                        affinity: hit.affinity,
                        extend: true,
                    };
                    self.apply(bridge, node, &op, now_ms, &mut out);
                }
                FieldInput::Text(_) | FieldInput::Ime(_) => {}
            }
        }
        out
    }

    /// A key on a focused field. Plain characters arrive as text, not here.
    fn key(
        &mut self,
        bridge: &TextBridge,
        node: WidgetKey,
        k: &KeyEvent,
        now_ms: u64,
        clipboard: &mut dyn Clipboard,
        out: &mut Vec<FieldEvent>,
    ) {
        let Some(f) = self.fields.get(&node) else {
            return;
        };
        let (writable, mode) = (!f.spec.read_only, f.spec.mode);
        let ctrl = k.modifiers.contains(Modifiers::CTRL);
        let extend = k.modifiers.contains(Modifiers::SHIFT);
        let go = |motion| EditOp::Move { motion, extend };
        let op = match k.key {
            Key::Left => go(if ctrl { Motion::WordLeft } else { Motion::Left }),
            Key::Right => go(if ctrl {
                Motion::WordRight
            } else {
                Motion::Right
            }),
            Key::Home => go(Motion::LineStart),
            Key::End => go(Motion::LineEnd),
            Key::Backspace if writable && ctrl => EditOp::DeleteWordBackward,
            Key::Backspace if writable => EditOp::DeleteBackward,
            Key::Delete if writable && ctrl => EditOp::DeleteWordForward,
            Key::Delete if writable => EditOp::DeleteForward,
            Key::Up | Key::Down if writable => {
                if let FieldMode::Number(n) = mode {
                    let steps = if k.key == Key::Up { 1.0 } else { -1.0 };
                    let text = n.stepped(f.edit.text(), steps);
                    if text != f.edit.text() {
                        self.replace_all(bridge, node, &text, now_ms, out);
                    }
                }
                return;
            }
            Key::Enter => {
                self.commit(bridge, node, out);
                return;
            }
            Key::Escape => {
                self.revert(bridge, node, out);
                return;
            }
            Key::Char(c) if ctrl => match c.to_ascii_lowercase() {
                'a' => EditOp::SelectAll,
                'c' => {
                    self.copy(node, clipboard);
                    return;
                }
                'x' if writable => {
                    if !self.copy(node, clipboard) {
                        return;
                    }
                    EditOp::Cut
                }
                'v' if writable => match clipboard.read() {
                    Some(t) => EditOp::Paste(t),
                    None => return,
                },
                'z' if writable && extend => EditOp::Redo,
                'z' if writable => EditOp::Undo,
                'y' if writable => EditOp::Redo,
                _ => return,
            },
            _ => return,
        };
        self.apply(bridge, node, &op, now_ms, out);
    }

    /// Puts the selection on the clipboard; `false` for a password field or an empty
    /// selection.
    fn copy(&self, node: WidgetKey, clipboard: &mut dyn Clipboard) -> bool {
        let Some(f) = self.fields.get(&node) else {
            return false;
        };
        let text = f.edit.selected_text();
        if f.spec.mode == FieldMode::Password || text.is_empty() {
            return false;
        }
        clipboard.write(text);
        true
    }
}
