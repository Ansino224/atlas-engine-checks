//! The interaction-script harness: a tiny text format that drives the router and records the
//! resulting actions as lines, so a test reads like a scenario.
//!
//! ```text
//! move 10 20; down left; move 30 20; up left; key Tab; wait 600; wheel 0 30
//! ```

use std::collections::BTreeMap;

use crate::input::event::{Action, EventKind, FocusReason, ImeEvent, PointerKind};
use crate::key::{LocalKey, WidgetKey};
use crate::{UiNode, UiTree};

/// The names of nodes in a script and its log: the last segment of a `/` path of local key
/// names, which must be unique among the named nodes.
#[derive(Clone, Debug, Default)]
pub struct Names {
    by_key: BTreeMap<WidgetKey, String>,
    by_name: BTreeMap<String, WidgetKey>,
}

impl Names {
    /// Names the nodes at these paths (`root/group/a`); a path that does not exist is skipped.
    #[must_use]
    pub fn from_paths(tree: &UiTree, paths: &[&str]) -> Self {
        let mut names = Self::default();
        for path in paths {
            let mut node: Option<UiNode> = tree.root();
            for (n, seg) in path.split('/').enumerate() {
                let local = LocalKey::named(seg);
                node = if n == 0 {
                    node.filter(|r| tree.local_key(*r) == Some(local))
                } else {
                    node.and_then(|p| tree.children(p).find(|c| tree.local_key(*c) == Some(local)))
                };
            }
            if let (Some(node), Some(name)) = (node, path.rsplit('/').next()) {
                if let Some(key) = tree.key(node) {
                    names.by_key.insert(key, name.to_owned());
                    names.by_name.insert(name.to_owned(), key);
                }
            }
        }
        names
    }

    /// The key of a name.
    #[must_use]
    pub fn key(&self, name: &str) -> Option<WidgetKey> {
        self.by_name.get(name).copied()
    }

    /// The name of a key, or its hex form.
    #[must_use]
    pub fn name(&self, key: WidgetKey) -> String {
        self.by_key
            .get(&key)
            .cloned()
            .unwrap_or_else(|| format!("#{:x}", key.raw()))
    }

    fn opt(&self, key: Option<WidgetKey>) -> String {
        key.map_or_else(|| "-".to_owned(), |k| self.name(k))
    }

    /// One action as one line of the log.
    #[must_use]
    pub fn describe(&self, action: &Action) -> String {
        match action {
            Action::Event(d) => {
                let path: Vec<String> = d.path.iter().map(|k| self.name(*k)).collect();
                format!("{} {}", event_word(&d.event), path.join("/"))
            }
            Action::Command(id) => format!("command {id}"),
            Action::Scrolled { node, offset } => {
                format!("scroll {} {} {}", self.name(*node), offset[0], offset[1])
            }
            Action::FocusChanged {
                from,
                to,
                visible,
                reason,
            } => format!(
                "focus {} -> {} {} {}",
                self.opt(*from),
                self.opt(*to),
                match reason {
                    FocusReason::Keyboard => "keyboard",
                    FocusReason::Pointer => "pointer",
                    FocusReason::Program => "program",
                    FocusReason::Scope => "scope",
                    FocusReason::Lost => "lost",
                },
                if *visible { "visible" } else { "hidden" }
            ),
        }
    }
}

fn event_word(event: &EventKind) -> String {
    match event {
        EventKind::Pointer(p) => match p.kind {
            PointerKind::Down => "down",
            PointerKind::Up => "up",
            PointerKind::Move => "move",
            PointerKind::Wheel => "wheel",
            PointerKind::Cancel => "cancel",
        }
        .to_owned(),
        EventKind::Enter { .. } => "enter".to_owned(),
        EventKind::Leave { .. } => "leave".to_owned(),
        EventKind::Click { .. } => "click".to_owned(),
        EventKind::DoubleClick { .. } => "dblclick".to_owned(),
        EventKind::DragStart { .. } => "dragstart".to_owned(),
        EventKind::DragMove { .. } => "dragmove".to_owned(),
        EventKind::DragEnd { cancelled, .. } => {
            if *cancelled { "dragcancel" } else { "dragend" }.to_owned()
        }
        EventKind::Key(k) => format!("{}{:?}", if k.pressed { "key " } else { "keyup " }, k.key),
        EventKind::Text(t) => format!("text {t}"),
        EventKind::Ime(i) => match i {
            ImeEvent::Start => "ime start".to_owned(),
            ImeEvent::Update { text, .. } => format!("ime update {text}"),
            ImeEvent::Commit(t) => format!("ime commit {t}"),
            ImeEvent::End => "ime end".to_owned(),
        },
        EventKind::Activate => "activate".to_owned(),
    }
}
