//! The inspector's list editor (L-studio-37): a field holding a list of structs (a compound
//! collider's `boxes`, the `parts` of `Colliders`) or of text is a header row with its length
//! and an add button, then one row per item: a struct item is a header with its fields under
//! it, a text item a text field; each item has buttons to move it up or down and to remove it.
//! Add appends a copy of the last item (an empty text list gets an empty text). Every change is
//! one `scene.entity.set` of the whole list (an item's field: of that field), one undo step,
//! and with several entities selected it applies to each entity's own list.

use std::collections::BTreeSet;

use atlas_project::{ComponentTypes, EntityRow};
use atlas_reflect::Value;
use atlas_ui::layout::LayoutStyle;
use atlas_ui::widgets::Widget;
use atlas_ui::{Decl, NodeKind, NodeProps};
use atlas_ui_style::{ColorRole, StudioIcon, Theme};

use super::inspector::Inspector;
use super::inspector_rows::{kind_of, scalar_kind, ItemAt, Row, RowKind};
use crate::look::{icon_button, icon_in, ICON_LIST};
use crate::panel::{PanelCx, Shared};

/// The name of a list's add button.
pub const ITEM_ADD: &str = "item_add";
/// The name of an item's move-up button.
pub const ITEM_UP: &str = "item_up";
/// The name of an item's move-down button.
pub const ITEM_DOWN: &str = "item_down";
/// The name of an item's remove button.
pub const ITEM_REMOVE: &str = "item_remove";

/// The declared type of a list of text.
const TEXT_LIST: &str = "Vec<String>"; // fixed: the reflected name of a list of text

/// The items of `v` when the inspector edits it as a list: structs or texts, or an empty list
/// whose declared type is a list.
pub(super) fn list_of<'a>(v: &'a Value, type_name: Option<&str>) -> Option<&'a [Value]> {
    let Value::List(items) = v else { return None };
    let all = |f: fn(&Value) -> bool| !items.is_empty() && items.iter().all(f);
    let structs = all(|i| matches!(i, Value::Struct(_)));
    let texts = all(|i| matches!(i, Value::Str(_)));
    let declared = items.is_empty() && type_name.is_some_and(|t| t.starts_with("Vec<"));
    (structs || texts || declared).then_some(items.as_slice())
}

/// The rows of the list `field` of `component`: its header, then (unless folded) each item.
pub(super) fn list_rows(
    out: &mut Vec<Row>,
    types: &ComponentTypes,
    (component, field): (&str, &str),
    items: &[Value],
    type_name: Option<&'static str>,
    folded: &BTreeSet<String>,
) {
    let key = format!("f:{component}.{field}");
    let open = !folded.contains(&key);
    let c = Some(component.to_owned());
    let mut head = Row::new(
        key.clone(),
        c.clone(),
        Some(field.to_owned()),
        RowKind::List {
            len: items.len(),
            open,
        },
    );
    head.type_name = type_name;
    out.push(head);
    if !open {
        return;
    }
    let len = items.len();
    for (index, item) in items.iter().enumerate() {
        let at = ItemAt { index, len };
        let path = format!("{field}[{index}]");
        let item_key = format!("{key}[{index}]");
        match item {
            Value::Struct(fields) => {
                let mut h = Row::new(
                    item_key.clone(),
                    c.clone(),
                    Some(path.clone()),
                    RowKind::Item,
                );
                h.label = String::new();
                h.item = Some(at);
                out.push(h);
                for (sub, v) in fields {
                    let mut r = Row::new(
                        format!("{item_key}.{sub}"),
                        c.clone(),
                        Some(format!("{path}.{sub}")),
                        kind_of(types, component, sub, None, v),
                    );
                    r.label.clone_from(sub);
                    out.push(r);
                }
            }
            other => {
                let mut r = Row::new(item_key, c.clone(), Some(path), scalar_kind(other));
                r.label = String::new();
                r.item = Some(at);
                out.push(r);
            }
        }
    }
}

/// A change of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ListOp {
    /// Append a copy of the last item.
    Add,
    /// Remove the item.
    Remove(usize),
    /// Swap the item with the one before it.
    Up(usize),
    /// Swap the item with the one after it.
    Down(usize),
}

impl ListOp {
    /// The change a button of a row asks for.
    pub(super) fn of_button(name: &str, at: Option<ItemAt>) -> Option<Self> {
        match (name, at) {
            (ITEM_ADD, _) => Some(Self::Add),
            (ITEM_REMOVE, Some(a)) => Some(Self::Remove(a.index)),
            (ITEM_UP, Some(a)) => Some(Self::Up(a.index)),
            (ITEM_DOWN, Some(a)) => Some(Self::Down(a.index)),
            _ => None,
        }
    }

    /// `items` changed, or none when the change does not apply (an index past the end, the
    /// first item up, an empty list of structs to copy from).
    pub(super) fn apply(self, items: &[Value], text: bool) -> Option<Vec<Value>> {
        let mut out = items.to_vec();
        match self {
            Self::Add => {
                let new = match items.last() {
                    Some(last) => last.clone(),
                    None if text => Value::Str(String::new()),
                    None => return None,
                };
                out.push(new);
            }
            Self::Remove(i) if i < out.len() => {
                out.remove(i);
            }
            Self::Up(i) if i > 0 && i < out.len() => out.swap(i - 1, i),
            Self::Down(i) if i + 1 < out.len() => out.swap(i, i + 1),
            _ => return None,
        }
        Some(out)
    }
}

/// The list field of a list header (`parts`) or of an item (`parts[1]`).
pub(super) fn list_field(row: &Row) -> Option<&str> {
    let f = row.field.as_deref()?;
    Some(f.split_once('[').map_or(f, |(name, _)| name))
}

/// The items of the list `field` of `component` of an entity.
pub(super) fn list_value<'a>(
    e: &'a EntityRow,
    component: &str,
    field: &str,
) -> Option<&'a [Value]> {
    let (_, c) = e.fields.iter().find(|(n, _)| n == component)?;
    match c.field(field)? {
        Value::List(items) => Some(items),
        _ => None,
    }
}

impl Inspector {
    /// The start of a list header (fold, label, length) or of a struct item's header (label).
    pub(super) fn list_head(
        w: Widget,
        label: Widget,
        row: &Row,
        shared: &Shared,
        theme: &Theme,
    ) -> Widget {
        let mut rest = LayoutStyle::for_kind(NodeKind::Label);
        rest.grow = 1.0;
        let RowKind::List { len, open } = row.kind else {
            return w
                .child(label)
                .child(Widget::new(Decl::named("rest", NodeKind::Label)).with_layout(rest));
        };
        let fold = if open {
            StudioIcon::ChevronDown
        } else {
            StudioIcon::ChevronRight
        };
        let count = if row.is_mixed(None) {
            shared.text("inspector.mixed", &[])
        } else {
            len.to_string()
        };
        w.with_props(NodeProps::new().reacts())
            .child(icon_in(
                "fold",
                fold,
                ICON_LIST,
                theme.color(ColorRole::TextTertiary),
            ))
            .child(label)
            .child(
                Widget::new(Decl::named("count", NodeKind::Label).text(count.as_str()))
                    .with_layout(rest),
            )
    }

    /// The buttons after a list header (add) or an item (up, down, remove).
    pub(super) fn list_buttons(w: Widget, row: &Row, theme: &Theme) -> Widget {
        let button =
            |name: &str, icon: StudioIcon, tip: &str| icon_button(name, icon, tip, None, theme);
        match (&row.kind, row.item) {
            (RowKind::List { .. }, _) => {
                w.child(button(ITEM_ADD, StudioIcon::Plus, "inspector.item.add"))
            }
            (_, Some(at)) => {
                let mut w = w;
                if at.index > 0 {
                    w = w.child(button(ITEM_UP, StudioIcon::ChevronUp, "inspector.item.up"));
                }
                if at.index + 1 < at.len {
                    w = w.child(button(
                        ITEM_DOWN,
                        StudioIcon::ChevronDown,
                        "inspector.item.down",
                    ));
                }
                w.child(button(
                    ITEM_REMOVE,
                    StudioIcon::Delete,
                    "inspector.item.remove",
                ))
            }
            _ => w,
        }
    }

    /// Applies `op` to the list of `row` on every selected entity (its own list), one step.
    pub(super) fn run_list_op(&mut self, cx: &mut PanelCx<'_>, row: &Row, op: ListOp) {
        let (Some(component), Some(field)) = (row.component.clone(), list_field(row)) else {
            return;
        };
        let field = field.to_owned();
        let head = format!("f:{component}.{field}");
        let text = self
            .rows
            .iter()
            .find(|r| r.key == head)
            .is_some_and(|r| r.type_name == Some(TEXT_LIST));
        let path = format!("{component}.{field}");
        self.write_each(cx, &row.key, &head, &path, |e, _| {
            let items = list_value(e, &component, &field)?;
            let text = text || items.iter().any(|i| matches!(i, Value::Str(_)));
            op.apply(items, text).map(Value::List)
        });
    }
}
