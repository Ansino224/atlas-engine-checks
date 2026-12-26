//! The text field as data (slice UI-R10, the text part): the declaration of a field and its
//! parts, and the input half that turns the router's actions on a field into [`FieldInput`]s.
//! This crate knows no text: editing, the caret, the selection, the clipboard and scrolling
//! are done by the host's field system (`atlas-ui-text`), which reads the `Field` events,
//! places the parts and writes the accessibility state back with [`Widgets::set_text_state`].
//!
//! Parts, in paint order: [`FIELD_SELECTION`] (up to four rectangles, one per visual piece of
//! the selection), [`FIELD_TEXT`] (the node whose run the host draws, clipped to the inner box)
//! and [`FIELD_CARET`].

use atlas_ui_style::component::StateFlags;
use atlas_ui_style::Component;

use super::driver::{Output, WidgetEvent, Widgets};
use super::spec::{Access, Behavior, Metrics, Role, Widget};
use crate::input::{
    Button, Dispatch, EventKind, HitMode, ImeEvent, KeyEvent, Modifiers, NodeProps, PointerKind,
};
use crate::key::WidgetKey;
use crate::layout::{Edges, LayoutStyle, Len, Position};
use crate::{Decl, InputRouter, NodeKind, UiTree};

/// The local names of the selection rectangles of a field.
pub const FIELD_SELECTION: [&str; 4] = ["sel0", "sel1", "sel2", "sel3"]; // fixed: a single line of mixed direction text rarely has more pieces; the last takes the rest
/// The local name of the node that shows the text of a field.
pub const FIELD_TEXT: &str = "text";
/// The local name of the caret of a field.
pub const FIELD_CARET: &str = "caret";
/// The longest pause between presses of one double or triple click, in milliseconds.
pub const MULTI_CLICK_MS: u64 = 500; // fixed: the usual double-click time of desktop systems
/// How far apart two presses of one multiple click may be, in logical pixels.
const MULTI_CLICK_PX: f32 = 4.0; // fixed: the usual double-click distance

/// What a field holds, for its role and its style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FieldKind {
    /// Plain text.
    #[default]
    Text,
    /// Hidden text.
    Password,
    /// A number.
    Number,
}

/// One input to a text field, for the host's field system.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldInput {
    /// The field got (`true`) or lost keyboard focus.
    Focus(bool),
    /// A key went down while the field had focus.
    Key(KeyEvent),
    /// Committed text.
    Text(String),
    /// Composition of an input method.
    Ime(ImeEvent),
    /// The primary button went down on the field.
    Press {
        /// Where, in surface coordinates.
        at: [f32; 2],
        /// 1 for a click, 2 for a double click, 3 for a triple click.
        clicks: u8,
        /// Shift was held: extend the selection.
        extend: bool,
    },
    /// The pointer moved with the button down after a press on the field.
    Drag {
        /// Where, in surface coordinates.
        at: [f32; 2],
    },
}

/// A text field. `placeholder_key` is the localisation key shown while the field is empty;
/// the value itself lives in the host's field system, not in the declaration. A disabled field
/// takes no focus; a read-only one still selects and copies.
#[must_use]
pub fn text_field(
    name: &str,
    metrics: &Metrics,
    name_key: &str,
    placeholder_key: &str,
    kind: FieldKind,
    read_only: bool,
    disabled: bool,
) -> Widget {
    let component = match kind {
        FieldKind::Number => Component::NumberField,
        FieldKind::Text | FieldKind::Password => Component::TextField,
    };
    let mut decl = Decl::named(name, NodeKind::TextInput).component(component);
    // The selection is a selected row's fill (`bg_selected`, set by the host with the `SELECTED`
    // flag): the text keeps its own tone on it, and the audit proves every text tone readable
    // there. The accent fill read 2.5:1 under the digits (L-studio-101).
    for part in FIELD_SELECTION {
        decl = decl.child(Decl::named(part, NodeKind::Panel).component(Component::PropertyRow));
    }
    // The text node always has text, so the paint pass asks the host for its run. A value is
    // body text in the primary tone (a number: the mono face of its box, so editing it does not
    // change its look); the host sets `PLACEHOLDER` while the hint shows, which takes
    // `text_tertiary`. The label default (a section label) drew every value small and faint.
    let text = if placeholder_key.is_empty() {
        name_key
    } else {
        placeholder_key
    };
    let value = match kind {
        FieldKind::Number => Component::MonoText,
        FieldKind::Text | FieldKind::Password => Component::FieldText,
    };
    decl = decl
        .child(
            Decl::named(FIELD_TEXT, NodeKind::Label)
                .component(value)
                .text(text),
        )
        .child(Decl::named(FIELD_CARET, NodeKind::Panel).component(Component::ButtonPrimary));
    let mut widget = Widget::new(decl);
    let mut access = Access::new(Role::TextField, name_key);
    access.read_only = read_only;
    access.protected = kind == FieldKind::Password;
    access.disabled = disabled;
    access.text = (kind != FieldKind::Password).then(String::new);
    access.text_selection = Some([0, 0]);
    let mut layout = LayoutStyle::column();
    layout.width = Len::Px(metrics.control * 6.0);
    layout.height = Len::Px(metrics.control);
    layout.shrink = 0.0;
    let root = widget.root();
    root.layout = Some(layout);
    root.props = Some(
        NodeProps::new()
            .focusable(true)
            .takes_keys()
            .capture_on_press(),
    );
    root.behavior = Some(Behavior::TextField);
    root.access = Some(access);
    let pad = metrics.gap;
    // As large as the field, whatever size its host gives it: the text stands in its middle.
    let mut inner = LayoutStyle::column();
    inner.position = Position::Absolute(Edges::xy(Len::Px(pad), Len::ZERO));
    widget.part(FIELD_TEXT, inner, NodeProps::new().hit(HitMode::Pass));
    for part in FIELD_SELECTION.iter().chain([&FIELD_CARET]) {
        widget.part(
            part,
            rect_style([0.0; 4]),
            NodeProps::new().hit(HitMode::Pass),
        );
        widget.at(&[*part]).hidden = true;
    }
    widget
}

/// The style of a part at `[x, y, w, h]` relative to the field.
#[must_use]
pub fn rect_style(r: [f32; 4]) -> LayoutStyle {
    let mut s = LayoutStyle::column().sized(Len::Px(r[2]), Len::Px(r[3]));
    s.position = Position::Absolute(Edges {
        start: Len::Px(r[0]),
        end: Len::Auto,
        top: Len::Px(r[1]),
        bottom: Len::Auto,
    });
    s.shrink = 0.0;
    s
}

/// The last press on a field, to count double and triple clicks.
#[derive(Debug)]
pub(super) struct LastPress {
    field: WidgetKey,
    time: u64,
    at: [f32; 2],
    clicks: u8,
}

impl Widgets {
    /// True when the node is a bound text field.
    #[must_use]
    pub fn is_field(&self, key: WidgetKey) -> bool {
        matches!(
            self.nodes.get(&key).map(|n| &n.behavior),
            Some(Behavior::TextField)
        )
    }

    /// Writes the state of a field the host's field system holds into its accessibility data:
    /// the text (ignored for a password field), the selected byte range and the invalid state,
    /// which also sets the `ERROR` style flag.
    pub fn set_text_state(
        &mut self,
        tree: &mut UiTree,
        key: WidgetKey,
        text: &str,
        selection: [usize; 2],
        invalid: bool,
    ) {
        let Some(n) = self.nodes.get_mut(&key) else {
            return;
        };
        if !n.access.protected && n.access.text.as_deref() != Some(text) {
            n.access.text = Some(text.to_owned());
        }
        n.access.text_selection = Some(selection);
        n.access.invalid = invalid;
        InputRouter::set_flag(tree, key, StateFlags::ERROR, invalid);
    }

    /// Turns an action on a text field into a [`FieldInput`]; `false` when the action is not
    /// for a field (or not one a field takes), so the other widgets see it.
    pub(super) fn field_event(&mut self, d: &Dispatch, now_ms: u64, out: &mut Output) -> bool {
        let Some(key) = d.path.iter().rev().copied().find(|k| self.is_field(*k)) else {
            return false;
        };
        let input = match &d.event {
            EventKind::Key(k) if k.pressed => FieldInput::Key(*k),
            EventKind::Text(t) => FieldInput::Text(t.clone()),
            EventKind::Ime(i) => FieldInput::Ime(i.clone()),
            EventKind::Pointer(p)
                if p.kind == PointerKind::Down && p.button == Some(Button::Left) =>
            {
                let near = |a: [f32; 2]| {
                    (a[0] - p.position[0]).abs() <= MULTI_CLICK_PX
                        && (a[1] - p.position[1]).abs() <= MULTI_CLICK_PX
                };
                let clicks = match &self.last_press {
                    Some(l)
                        if l.field == key
                            && now_ms.saturating_sub(l.time) <= MULTI_CLICK_MS
                            && near(l.at) =>
                    {
                        l.clicks % 3 + 1
                    }
                    _ => 1,
                };
                self.last_press = Some(LastPress {
                    field: key,
                    time: now_ms,
                    at: p.position,
                    clicks,
                });
                FieldInput::Press {
                    at: p.position,
                    clicks,
                    extend: p.modifiers.contains(Modifiers::SHIFT),
                }
            }
            EventKind::DragMove { position, .. } => FieldInput::Drag { at: *position },
            EventKind::DragStart { .. } | EventKind::DragEnd { .. } => return true,
            _ => return false,
        };
        out.events.push(WidgetEvent::Field { node: key, input });
        true
    }
}
