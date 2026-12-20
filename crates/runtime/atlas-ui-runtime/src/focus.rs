//! Keyboard and gamepad focus of the game interface (GUI1-2, ui-and-hud section 6), with no code
//! per widget: the moves of a tick ([`UiNav`]) reach the view, which moves focus with the
//! router of `atlas-ui` (its spatial search, focus scopes and fallbacks) and presses the focused
//! button as a click does.
//!
//! - A direction goes to the element's explicit neighbour (`nav_up` and the others) when it can
//!   take focus, else to the nearest focusable element in that direction; with nothing focused,
//!   it focuses the `first_focus` of the top shown screen that has one, else the first
//!   focusable element in document order.
//! - Accept raises the focused element's command, the same string a click raises.
//! - The top shown `modal` screen is a focus scope: no move leaves it, and when it is hidden
//!   (the run hides it on `ui_back`) the scope closes and focus comes back.
//!
//! The moves are inputs of the simulation (the actions `ui_up` and the others of each tick, so
//! a replay gives the same moves); the focus itself is view state, never read by the world.

use atlas_ui::input::NavDir;
use atlas_ui::{LocalKey, NodeProps, WidgetKey};
use atlas_ui_host::Ui;

use crate::document::{Element, UiDocument};
use crate::model::UiState;
use crate::view::{node_kind, root_key};

/// One focus move or press of the game interface, from the actions of a tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiNav {
    /// Focus up (`ui_up`).
    Up,
    /// Focus down (`ui_down`).
    Down,
    /// Focus left (`ui_left`).
    Left,
    /// Focus right (`ui_right`).
    Right,
    /// Press the focused element (`ui_accept`).
    Accept,
}

impl UiNav {
    /// Every move, in the order a tick's actions are read.
    pub const ALL: [Self; 5] = [Self::Up, Self::Down, Self::Left, Self::Right, Self::Accept]; // fixed: the moves of GUI1-2

    /// The input action that makes this move.
    #[must_use]
    pub fn action(self) -> &'static str {
        match self {
            Self::Up => "ui_up",
            Self::Down => "ui_down",
            Self::Left => "ui_left",
            Self::Right => "ui_right",
            Self::Accept => "ui_accept",
        }
    }

    /// The direction of a move, and the index of its neighbour in `ElementNav::sides`.
    fn dir(self) -> Option<(NavDir, usize)> {
        match self {
            Self::Up => Some((NavDir::Up, 0)),
            Self::Down => Some((NavDir::Down, 1)),
            Self::Left => Some((NavDir::Left, 2)),
            Self::Right => Some((NavDir::Right, 3)),
            Self::Accept => None,
        }
    }
}

/// The node of the screen of `doc`.
fn screen_key(doc: &UiDocument) -> WidgetKey {
    root_key().child(LocalKey::named(&doc.name), atlas_ui::NodeKind::Container)
}

/// The node of the element at the joined key path `path` of `doc`.
fn key_of(doc: &UiDocument, path: &str) -> Option<WidgetKey> {
    let mut key = screen_key(doc);
    let mut list = &doc.elements;
    for name in path.split('/') {
        let e = list.iter().find(|e| e.key == name)?;
        key = key.child(LocalKey::named(&e.key), node_kind(e.kind));
        list = &e.children;
    }
    Some(key)
}

/// The chain of elements from the top of `list` down to the one whose node is `key`.
pub(crate) fn chain(list: &[Element], parent: WidgetKey, key: WidgetKey) -> Option<Vec<&Element>> {
    for e in list {
        let k = parent.child(LocalKey::named(&e.key), node_kind(e.kind));
        if k == key {
            return Some(vec![e]);
        }
        if let Some(mut below) = chain(&e.children, k, key) {
            below.insert(0, e);
            return Some(below);
        }
    }
    None
}

/// The shown screen and the element chain of the node `key`.
fn find(state: &UiState, key: WidgetKey) -> Option<(&UiDocument, Vec<&Element>)> {
    state
        .screens()
        .iter()
        .enumerate()
        .filter(|(i, _)| state.visible_at(*i))
        .find_map(|(_, s)| {
            let found = chain(&s.document.elements, screen_key(&s.document), key)?;
            Some((&s.document, found))
        })
}

/// The screen name and the joined key path of the node `key`.
pub(crate) fn describe(state: &UiState, key: WidgetKey) -> Option<(String, String)> {
    let (doc, found) = find(state, key)?;
    let path: Vec<&str> = found.iter().map(|e| e.key.as_str()).collect();
    Some((doc.name.clone(), path.join("/")))
}

/// Opens the focus scope of the top shown modal screen when it is not open yet, and forgets
/// the scopes whose screen went (the router closed them in its reconcile; `open` mirrors it).
pub(crate) fn sync_modals(open: &mut Vec<WidgetKey>, state: &UiState, ui: &mut Ui<'_>) {
    while open.last().is_some_and(|k| ui.tree.find(*k).is_none()) {
        open.pop();
    }
    let Some(top) = state.top_modal() else {
        return;
    };
    let key = screen_key(&top.document);
    if open.contains(&key) || ui.tree.find(key).is_none() {
        return;
    }
    let first = top
        .document
        .first_focus
        .as_deref()
        .and_then(|p| key_of(&top.document, p))
        .filter(|k| ui.tree.find(*k).is_some());
    // Both nodes were just found: the push cannot fail.
    if ui.router.push_scope(ui.tree, key, first, ui.out).is_ok() {
        open.push(key);
    }
}

/// Where focus goes from nothing: the `first_focus` of the top shown screen that has one, else
/// the first focusable node.
fn entry(state: &UiState, ui: &Ui<'_>) -> Vec<WidgetKey> {
    let declared = state
        .screens()
        .iter()
        .enumerate()
        .rev()
        .filter(|(i, _)| state.visible_at(*i))
        .find_map(|(_, s)| key_of(&s.document, s.document.first_focus.as_deref()?));
    declared
        .into_iter()
        .chain(ui.router.tab_order(ui.tree).first().copied())
        .collect()
}

/// Applies the moves `navs` in order; the commands of accepts join `clicks`. Returns whether
/// focus moved (the frame styles and lays out again to draw the ring).
pub(crate) fn apply(
    navs: &[UiNav],
    state: &UiState,
    ui: &mut Ui<'_>,
    clicks: &mut Vec<String>,
) -> bool {
    let mut moved = false;
    for &nav in navs {
        let Some((dir, side)) = nav.dir() else {
            let command = ui
                .router
                .focused()
                .and_then(|f| ui.router.props(f))
                .and_then(NodeProps::command_id);
            if let Some(command) = command {
                clicks.push(command.to_owned());
            }
            continue;
        };
        let candidates = match ui.router.focused() {
            None => entry(state, ui),
            Some(from) => {
                let explicit = find(state, from).and_then(|(doc, found)| {
                    let path = found.last()?.nav.sides()[side].1?;
                    key_of(doc, path)
                });
                explicit
                    .into_iter()
                    .chain(ui.router.focus_direction(ui.tree, from, dir))
                    .collect()
            }
        };
        for to in candidates {
            if ui.router.move_focus(ui.tree, to, ui.out).unwrap_or(false) {
                moved = true;
                break;
            }
        }
    }
    moved
}
