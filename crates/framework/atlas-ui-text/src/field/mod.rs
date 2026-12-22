//! The text field system: the editing of the fields that `atlas-ui` declares
//! (`atlas_ui::widgets::text_field`). It keeps a [`TextEdit`] per field, turns the
//! `WidgetEvent::Field` inputs into edit operations (keys, text, composition, presses and
//! drags), talks to the clipboard through the [`Clipboard`] trait the host implements, and
//! places the caret and the selection parts from the layout of the text (see [`TextFields::sync`]).
//!
//! The value is the host's: [`TextFields::declare`] gives it, [`FieldEvent`]s report changes,
//! `Enter` and losing focus commit, `Esc` reverts to the value the field had when it got focus.
//! Time is the input clock of each call; the caret blinks on it, never on the wall clock, and
//! stays on under reduced motion.

mod input;
mod number;
mod view;

pub use number::NumberSpec;

use std::collections::BTreeMap;

use atlas_text::{Change, EditOp, TextEdit};
use atlas_ui::paint::TextPlacement;
use atlas_ui::{UiNode, WidgetKey};

use crate::{NodeText, TextBridge};

/// How long the caret shows, then hides, in milliseconds of input time.
pub const BLINK_MS: u64 = 530; // fixed: the usual caret blink period of desktop systems

/// The clipboard as the host gives it: plain text in, plain text out. The library makes no
/// platform call.
pub trait Clipboard {
    /// The text on the clipboard, if any.
    fn read(&mut self) -> Option<String>;
    /// Puts text on the clipboard.
    fn write(&mut self, text: &str);
}

/// What a field holds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FieldMode {
    /// Plain text.
    #[default]
    Text,
    /// Hidden text: drawn as masking dots, never copied or cut.
    Password,
    /// A number: commits clamped, the up and down arrows step, text that is not a number is
    /// shown invalid and kept.
    Number(NumberSpec),
}

/// How a field behaves.
#[derive(Clone, Copy, Debug, Default)]
pub struct FieldSpec {
    /// What it holds.
    pub mode: FieldMode,
    /// Selects and copies, never changes.
    pub read_only: bool,
    /// The most characters it holds.
    pub max_chars: Option<usize>,
    /// The characters typing and pasting keep.
    pub filter: Option<fn(char) -> bool>,
    /// Getting the focus selects the whole text, so typing replaces it; a press right after it
    /// (the second of a double click) keeps it selected.
    pub select_on_focus: bool,
    /// Losing the focus commits a text that did not change too (the host ends an edit in place).
    pub commit_unchanged: bool,
}

/// What a field tells the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldEvent {
    /// The text changed while editing.
    Changed {
        /// The field.
        node: WidgetKey,
        /// The text now.
        text: String,
    },
    /// `Enter` or a focus loss committed the text (a number field commits it clamped).
    Committed {
        /// The field.
        node: WidgetKey,
        /// The committed text.
        text: String,
    },
    /// `Esc` put back the value the field had when it got focus.
    Reverted {
        /// The field.
        node: WidgetKey,
        /// The text put back.
        text: String,
    },
}

/// The default text of a field before its style is known (the bridge's default size).
const DEFAULT_TEXT: NodeText = NodeText {
    size: 0,
    line_height: 0,
    weight: 400,
    mono: false,
    letter_spacing_milli: 0,
}; // fixed: a size of 0 keeps the default style of the bridge

/// One field.
#[derive(Debug)]
struct Field {
    spec: FieldSpec,
    edit: TextEdit,
    /// The text when the field got focus (or last committed), while it has focus.
    at_focus: Option<String>,
    /// Nothing was edited since it got the focus or committed.
    settled: bool,
    /// The value the host declared last.
    declared: String,
    /// The input time it got the focus at.
    focused_ms: u64,
    /// Horizontal scroll of the text, in logical pixels.
    scroll: f32,
    /// The input time the caret blink started from.
    blink_from: u64,
    invalid: bool,
    style: NodeText,
    /// What was last drawn: (display text, scroll), to mark the text node for repaint.
    painted: Option<(String, u32)>,
    /// The text node and the run the paint hooks give it (none for an empty field).
    placed: Option<(UiNode, Option<TextPlacement>)>,
}

impl Field {
    fn validate(&mut self) {
        self.invalid = match self.spec.mode {
            FieldMode::Number(_) => NumberSpec::parse(self.edit.text()).is_none(),
            FieldMode::Text | FieldMode::Password => false,
        };
    }
}

/// The text fields of one surface.
#[derive(Debug, Default)]
pub struct TextFields {
    fields: BTreeMap<WidgetKey, Field>,
    reduced_motion: bool,
}

impl TextFields {
    /// No fields.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reduced motion: the caret does not blink.
    pub fn set_reduced_motion(&mut self, on: bool) {
        self.reduced_motion = on;
    }

    /// Declares a field (after each reconcile, like `Widgets::bind`): its spec, and the value
    /// of the host's model, which replaces the text unless the field is being edited: it has
    /// the focus, and its text was edited since ([`Self::is_settled`]) or the value is the one
    /// declared before.
    pub fn declare(&mut self, bridge: &TextBridge, node: WidgetKey, spec: FieldSpec, value: &str) {
        let field = self.fields.entry(node).or_insert_with(|| Field {
            spec,
            edit: TextEdit::new(value, &mut bridge.segmenter(DEFAULT_TEXT)),
            at_focus: None,
            settled: true,
            declared: value.to_owned(),
            focused_ms: 0,
            scroll: 0.0,
            blink_from: 0,
            invalid: false,
            style: DEFAULT_TEXT,
            painted: None,
            placed: None,
        });
        field.spec = spec;
        field.edit.set_max_chars(spec.max_chars);
        field.edit.set_filter(spec.filter);
        let moved = field.settled && field.declared != value;
        if (field.at_focus.is_none() || moved) && field.edit.text() != value {
            field
                .edit
                .set_text(value, &mut bridge.segmenter(field.style));
            if let Some(at_focus) = &mut field.at_focus {
                value.clone_into(at_focus);
            }
        }
        value.clone_into(&mut field.declared);
        field.validate();
    }

    /// Forgets a field that is no longer declared.
    pub fn remove(&mut self, node: WidgetKey) {
        self.fields.remove(&node);
    }

    /// The editing state of a field.
    #[must_use]
    pub fn edit(&self, node: WidgetKey) -> Option<&TextEdit> {
        self.fields.get(&node).map(|f| &f.edit)
    }

    /// The text of a field.
    #[must_use]
    pub fn text(&self, node: WidgetKey) -> Option<&str> {
        self.fields.get(&node).map(|f| f.edit.text())
    }

    /// Whether nothing was edited in a field since it got the focus or committed: an undo is not
    /// its text's.
    #[must_use]
    pub fn is_settled(&self, node: WidgetKey) -> bool {
        self.fields.get(&node).is_some_and(|f| f.settled)
    }

    /// The horizontal scroll of a field's text.
    #[must_use]
    pub fn scroll(&self, node: WidgetKey) -> Option<f32> {
        self.fields.get(&node).map(|f| f.scroll)
    }

    /// Whether a field holds text that its mode cannot read (a number field).
    #[must_use]
    pub fn is_invalid(&self, node: WidgetKey) -> bool {
        self.fields.get(&node).is_some_and(|f| f.invalid)
    }

    /// Whether the caret of a focused field shows at input time `now_ms`.
    #[must_use]
    pub fn caret_on(&self, node: WidgetKey, now_ms: u64) -> bool {
        self.fields.get(&node).is_some_and(|f| {
            f.at_focus.is_some()
                && (self.reduced_motion
                    || (now_ms.saturating_sub(f.blink_from) / BLINK_MS).is_multiple_of(2))
        })
    }

    /// Applies one edit operation to a field and reports text changes as events.
    fn apply(
        &mut self,
        bridge: &TextBridge,
        node: WidgetKey,
        op: &EditOp,
        now_ms: u64,
        out: &mut Vec<FieldEvent>,
    ) -> Change {
        let Some(f) = self.fields.get_mut(&node) else {
            return Change::default();
        };
        let change = f.edit.apply(op, &mut bridge.segmenter(f.style), now_ms);
        f.blink_from = now_ms;
        if change.text {
            f.settled = false;
            f.validate();
            out.push(FieldEvent::Changed {
                node,
                text: f.edit.text().to_owned(),
            });
        }
        change
    }

    /// Replaces the text of a field as one undo step (a number step).
    fn replace_all(
        &mut self,
        bridge: &TextBridge,
        node: WidgetKey,
        text: &str,
        now_ms: u64,
        out: &mut Vec<FieldEvent>,
    ) {
        self.apply(bridge, node, &EditOp::SelectAll, now_ms, out);
        self.apply(bridge, node, &EditOp::Paste(text.to_owned()), now_ms, out);
    }

    /// Commits a field: a number is clamped and formatted (text that is not a number is kept
    /// and stays invalid, with no event).
    fn commit(&mut self, bridge: &TextBridge, node: WidgetKey, out: &mut Vec<FieldEvent>) {
        let Some(f) = self.fields.get_mut(&node) else {
            return;
        };
        let text = match f.spec.mode {
            FieldMode::Number(n) => match n.commit(f.edit.text()) {
                Some(t) => t,
                None => return,
            },
            FieldMode::Text | FieldMode::Password => f.edit.text().to_owned(),
        };
        if text != f.edit.text() {
            f.edit.set_text(&text, &mut bridge.segmenter(f.style));
        }
        f.validate();
        f.settled = true;
        if f.at_focus.is_some() {
            f.at_focus = Some(text.clone());
        }
        out.push(FieldEvent::Committed { node, text });
    }

    /// `Esc`: the value at focus time comes back.
    fn revert(&mut self, bridge: &TextBridge, node: WidgetKey, out: &mut Vec<FieldEvent>) {
        let Some(f) = self.fields.get_mut(&node) else {
            return;
        };
        let Some(old) = f.at_focus.clone() else {
            return;
        };
        if old != f.edit.text() {
            f.edit.set_text(&old, &mut bridge.segmenter(f.style));
            f.validate();
        }
        f.settled = true;
        out.push(FieldEvent::Reverted { node, text: old });
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_golden;
#[cfg(test)]
mod tests_support;
