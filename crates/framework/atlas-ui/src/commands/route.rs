//! The key route: the focused widget first, then the shortcut dispatcher, then the router's own
//! defaults. A node that takes keys (a text field, an open menu) keeps the plain keys and its
//! editing chords; every other chord is offered to the dispatcher, and only a key it leaves
//! alone reaches the router (`Tab`, arrows, `Enter`).

use super::shortcuts::{KeyOutcome, Shortcuts};
use super::when::Context;
use crate::input::{Action, InputEvent, InputRouter, Key, KeyEvent, Modifiers, NodeProps};
use crate::{NodeKind, UiTree};

/// The characters a text field takes with `Ctrl`: select all, copy, cut, paste, undo, redo.
const EDIT_CHORDS: [char; 6] = ['a', 'c', 'x', 'v', 'z', 'y']; // fixed: the usual editing chords

/// Whether the focused node takes the event before the dispatcher.
fn focus_takes(router: &InputRouter, tree: &UiTree, event: &KeyEvent) -> bool {
    // With nothing focused the keys go to the open scope (a menu nothing of which is focused).
    let Some(mut node) = router
        .focused()
        .or_else(|| router.active_scope())
        .and_then(|k| tree.find(k))
    else {
        return false;
    };
    let mut takes = false;
    loop {
        let key = tree.key(node);
        takes |= tree.kind(node) == Some(NodeKind::TextInput)
            || key
                .and_then(|k| router.props(k))
                .is_some_and(NodeProps::takes_keys_value);
        match tree.parent(node) {
            Some(p) => node = p,
            None => break,
        }
    }
    if !takes {
        return false;
    }
    let held = |m: Modifiers| event.modifiers.contains(m);
    if !held(Modifiers::CTRL) && !held(Modifiers::ALT) && !held(Modifiers::META) {
        return true;
    }
    held(Modifiers::CTRL)
        && !held(Modifiers::ALT)
        && !held(Modifiers::META)
        && matches!(event.key, Key::Char(c) if EDIT_CHORDS.contains(&c.to_ascii_lowercase()))
}

/// Handles one key event: appends `Action::Command` for a shortcut, or what the router does.
pub fn route_key(
    router: &mut InputRouter,
    tree: &mut UiTree,
    shortcuts: &mut Shortcuts,
    ctx: &Context,
    event: &KeyEvent,
    now_ms: u64,
    out: &mut Vec<Action>,
) {
    if event.pressed && !focus_takes(router, tree, event) {
        match shortcuts.key(event, ctx, now_ms) {
            KeyOutcome::Run(id) => {
                out.push(Action::Command(id));
                return;
            }
            KeyOutcome::Pending | KeyOutcome::Cancelled => return,
            KeyOutcome::Unbound => {}
        }
    } else {
        shortcuts.tick(now_ms);
    }
    router.handle(tree, &InputEvent::Key(*event), out);
}
