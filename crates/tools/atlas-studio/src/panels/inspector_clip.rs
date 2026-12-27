//! The component menu of the inspector: *Reset*, *Copy* and *Paste* for a component (its more
//! button) and for one of its fields (a right click). Reset writes the reflected default
//! ([`atlas_reflect::FieldInfo::reset_value`], the identity for the transform's parts); Copy puts
//! the values on the clipboard as an `.atl` document (`//! atlas component 1`, one field named
//! after the component holding its values); Paste reads such a text back onto the same
//! component or field. Each Reset or Paste is one `scene.entity.set` (one undo step); with
//! several entities selected it writes each of them in one `scene.entity.set_many`.
//!
//! The clipboard text is untrusted: it is read with small limits and checked before anything is
//! written; text that is not component values is `ATL-STUDIO-0010`, values of another component
//! or field `ATL-STUDIO-0011`, and the scene is left as it was.

use atlas_command::CommandSpec;
use atlas_core::{err, Result};
use atlas_format::{parse, to_text, Document, Limits};
use atlas_project::EntityRow;
use atlas_reflect::Value;
use atlas_ui::widgets::{menu, MenuEntry, MenuItemSpec, Metrics, Widget};

use super::inspector::{Inspector, ROW_MENU};
use super::inspector_rows::{
    field_info, number, transform_fields, Row, RowKind, TRANSFORM, TRANSFORM_PARTS,
};
use super::inspector_script;
use crate::commands::spec;
use crate::errors::{CLIP_TEXT, PASTE_OTHER_TYPE};
use crate::panel::{arg_text, Diagnostic, PanelCx, Shared};
use crate::project::{obj, text, Project};

/// Resets a component or one of its fields to the reflected default (`{id, component, field?}`).
pub const RESET: &str = "inspector.reset";
/// Its key, for the field that has the keyboard.
const RESET_KEY: &str = "Ctrl+Shift+Backspace"; // fixed: inspector-scripts 6.5
/// Puts the values of a component or of one field on the clipboard (`{id, component, field?}`).
pub const COPY: &str = "inspector.copy";
/// Pastes component values onto a component or a field (`{id, component, field?, text?}`; the
/// shell gives the clipboard's text when the call has none).
pub const PASTE: &str = "inspector.paste";

/// The document type of copied component values.
pub const CLIP_TYPE: &str = "component"; // fixed: the header word of the clipboard text
/// The version of copied component values.
pub const CLIP_VERSION: u32 = 1; // fixed: the first and only version of the clipboard text
/// The largest clipboard text read: far above any component, far below a scene.
const CLIP_BYTES: usize = 1 << 20; // fixed: a megabyte bounds an untrusted paste
/// The deepest nesting read from the clipboard.
const CLIP_DEPTH: usize = 16; // fixed: a component of lists of structs nests a few levels

/// Values of one component read from the clipboard.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// The component they were copied from.
    pub component: String,
    /// Its fields, in the copied order (one for a field's copy).
    pub fields: Vec<(String, Value)>,
}

/// The clipboard text of `fields` of `component`.
///
/// # Errors
/// `ATL-FORMAT-0008` when a name is not an identifier (a value never read from a scene).
pub fn clip_text(component: &str, fields: &[(String, Value)]) -> Result<String> {
    let value = Value::Struct(vec![(component.to_owned(), Value::Struct(fields.to_vec()))]);
    to_text(&Document::new(CLIP_TYPE, CLIP_VERSION, value))
}

/// Reads clipboard text as component values.
///
/// # Errors
/// `ATL-STUDIO-0010` with the reason: not an `.atl` document within the limits, another
/// document type or version, or not one component with at least one field.
pub fn read_clip(text: &str) -> Result<Clip> {
    let bad = |reason: String| err!(CLIP_TEXT, reason = reason);
    let limits = Limits {
        max_bytes: CLIP_BYTES,
        max_depth: CLIP_DEPTH,
        ..Limits::default()
    };
    let doc = parse("clipboard", text, &limits).map_err(|e| {
        let d = e.to_diagnostic();
        bad(format!("{} {}", d.code, d.message))
    })?;
    if doc.header.doc_type != CLIP_TYPE || doc.header.version != CLIP_VERSION {
        return Err(bad(format!(
            "it is a `{} {}` document, not `{CLIP_TYPE} {CLIP_VERSION}`",
            doc.header.doc_type, doc.header.version
        )));
    }
    match doc.value {
        Value::Struct(mut top) if top.len() == 1 => match top.pop() {
            Some((component, Value::Struct(fields))) if !fields.is_empty() => {
                Ok(Clip { component, fields })
            }
            _ => Err(bad("the component holds no field values".to_owned())),
        },
        _ => Err(bad("it holds no single component".to_owned())),
    }
}

impl Clip {
    /// What the clipboard holds, as a refusal names it: the component, or `Component.field`
    /// for one field.
    fn shown(&self) -> String {
        match self.fields.as_slice() {
            [(field, _)] => format!("{}.{field}", self.component),
            _ => self.component.clone(),
        }
    }

    /// Checks each value with `takes` (`None`: no such field; `Some(false)`: a value of another
    /// kind).
    ///
    /// # Errors
    /// `ATL-STUDIO-0010` naming the first field that does not fit.
    pub fn check(&self, takes: impl Fn(&str, &Value) -> Option<bool>) -> Result<()> {
        for (name, value) in &self.fields {
            let reason = match takes(name, value) {
                Some(true) => continue,
                Some(false) => format!("`{}.{name}` does not take {value:?}", self.component),
                None => format!("`{}` has no field `{name}`", self.component),
            };
            return Err(err!(CLIP_TEXT, reason = reason));
        }
        Ok(())
    }

    /// The value to write at the target: the merged component for a component (the copied
    /// fields over `own`, new ones after), the copied field's value for a field.
    ///
    /// # Errors
    /// `ATL-STUDIO-0011` when the clipboard holds values of another component, or lacks the
    /// field.
    pub fn onto(
        &self,
        component: &str,
        field: Option<&str>,
        own: &[(String, Value)],
    ) -> Result<Value> {
        let other = |target: String| err!(PASTE_OTHER_TYPE, found = self.shown(), target = target);
        if self.component != component {
            let target = field.map_or_else(|| component.to_owned(), |f| format!("{component}.{f}"));
            return Err(other(target));
        }
        let Some(field) = field else {
            let mut merged = own.to_vec();
            for (name, value) in &self.fields {
                match merged.iter_mut().find(|(n, _)| n == name) {
                    Some(slot) => slot.1 = value.clone(),
                    None => merged.push((name.clone(), value.clone())),
                }
            }
            return Ok(Value::Struct(merged));
        };
        self.fields
            .iter()
            .find(|(n, _)| n == field)
            .map(|(_, v)| v.clone())
            .ok_or_else(|| other(format!("{component}.{field}")))
    }
}

/// The commands of the component menu.
pub(super) fn specs() -> Vec<CommandSpec> {
    [
        (RESET, "Reset a component or a field to its default"),
        (COPY, "Copy the values of a component or a field"),
        (PASTE, "Paste copied values onto a component or a field"),
    ]
    .into_iter()
    .map(|(id, summary)| {
        let spec = spec(id, summary)
            .title(&format!("cmd.{id}"))
            .category("edit")
            .when(crate::commands::PROJECT_OPEN);
        if id == RESET {
            spec.shortcut(RESET_KEY)
        } else {
            spec
        }
    })
    .collect()
}

/// Whether a row has the component menu: a component's header, or a field of a component
/// edited on its row (not a list or an item of one).
pub(super) fn has_menu(row: &Row) -> bool {
    if row.script.as_ref().is_some_and(|s| s.stored.is_some()) {
        return true;
    }
    match (&row.kind, &row.component, &row.field) {
        (RowKind::Section { .. }, Some(_), _) => true,
        (
            RowKind::Scalar(_) | RowKind::Vector(_) | RowKind::Choice { .. } | RowKind::Color(_),
            Some(_),
            Some(f),
        ) => row.item.is_none() && row.parts.is_empty() && !f.contains('.'),
        _ => false,
    }
}

/// The fields of `component` on an entity as the inspector shows them (the transform with its
/// three parts), if it has that component.
fn own_fields(e: &EntityRow, component: &str) -> Option<Vec<(String, Value)>> {
    match e.fields.iter().find(|(n, _)| n == component)? {
        (_, Value::Struct(f)) if component == TRANSFORM => Some(transform_fields(f)),
        (_, Value::Struct(f)) => Some(f.clone()),
        _ => None,
    }
}

/// The value Reset writes to `field` of `component`: the identity for a transform part, else
/// the reflected reset value.
fn reset_of(shared: &Shared, component: &str, field: &str) -> Option<Value> {
    if component == TRANSFORM {
        return TRANSFORM_PARTS
            .iter()
            .find(|(p, _)| *p == field)
            .map(|(_, identity)| {
                Value::List(identity.iter().copied().map(Value::Float).collect())
            });
    }
    let types = shared.project.as_ref()?.components();
    types.info(component)?;
    field_info(types, component, field)?.reset_value()
}

/// Whether `value` fits `field` of `component` on an entity whose own fields are `own`: the
/// registered type's field, a transform part (numbers, as many as its identity), or a field the
/// entity has already (a value of the same shape).
fn takes(
    shared: &Shared,
    component: &str,
    own: &[(String, Value)],
    field: &str,
    value: &Value,
) -> Option<bool> {
    let registered = shared
        .project
        .as_ref()
        .and_then(|p| p.components().info(component).map(|_| p.components()));
    let types = shared.project.as_ref().map(Project::components);
    if let Some(script) = types.and_then(|types| types.script(component)) {
        return inspector_script::takes(script, field, value);
    }
    if let Some(types) = registered {
        return field_info(types, component, field).map(|f| f.takes(value));
    }
    if component == TRANSFORM {
        let (_, identity) = TRANSFORM_PARTS.iter().find(|(p, _)| *p == field)?;
        let numbers = |items: &[Value]| {
            items.len() == identity.len() && items.iter().all(|i| number(i).is_some())
        };
        return Some(matches!(value, Value::List(items) if numbers(items)));
    }
    let (_, old) = own.iter().find(|(n, _)| n == field)?;
    Some(std::mem::discriminant(old) == std::mem::discriminant(value))
}

impl Inspector {
    /// The menu of the row the person opened it on: Reset, Copy and Paste for its component or
    /// field, for the primary entity (and every other selected one).
    pub(super) fn row_menu(&self, shared: &Shared, m: &Metrics) -> Widget {
        let mut entries = Vec::new();
        let row = self
            .menu_row
            .as_ref()
            .and_then(|k| self.rows.iter().find(|r| r.key == *k));
        if let (Some(id), Some(row), Some(component)) =
            (&self.entity, row, row.and_then(|r| r.component.as_ref()))
        {
            let mut args = vec![("id", text(id)), ("component", text(component))];
            if let Some(f) = &row.field {
                args.push(("field", text(f)));
            }
            let resettable = match (&row.kind, &row.field) {
                _ if row.script.is_some() => {
                    row.script.as_ref().is_some_and(|s| s.stored.is_some())
                }
                (RowKind::Section { .. }, _) => true,
                (_, Some(f)) => reset_of(shared, component, f).is_some(),
                _ => false,
            };
            for (item, command, enabled) in [
                ("reset", RESET, resettable),
                ("copy", COPY, true),
                ("paste", PASTE, true),
            ] {
                let mut spec =
                    MenuItemSpec::new(item, &shared.text(&format!("cmd.{command}"), &[]));
                spec.command = Some((command.to_owned(), obj(&args)));
                spec.enabled = enabled;
                entries.push(MenuEntry::Item(spec));
            }
            // A component's menu ends with its removal (the canvas has no trash on the header).
            if matches!(row.kind, RowKind::Section { .. }) {
                let mut spec = MenuItemSpec::new("remove", &shared.text("inspector.remove", &[]));
                spec.command = Some((
                    "scene.component.remove".to_owned(),
                    obj(&[("id", text(id)), ("component", text(component))]),
                ));
                entries.push(MenuEntry::Separator);
                entries.push(MenuEntry::Item(spec));
            }
        }
        menu(ROW_MENU, m, &entries)
    }

    /// The component menu's commands: `true` when it took the call.
    pub(super) fn clip_command(&mut self, cx: &mut PanelCx<'_>, id: &str, args: &Value) -> bool {
        if !matches!(id, RESET | COPY | PASTE) {
            return false;
        }
        // The key names nothing: it is about the row that has the keyboard.
        let asks = id == RESET && args.field("id").is_none();
        let used = self.used_args().filter(|_| asks);
        let args = used.as_ref().unwrap_or(args);
        let (Some(entity), Some(component)) = (arg_text(args, "id"), arg_text(args, "component"))
        else {
            return false;
        };
        let field = arg_text(args, "field");
        let types = cx.shared.project.as_ref().map(Project::components);
        let script = types.is_some_and(|types| types.script(&component).is_some());
        let result = match id {
            RESET if script => {
                let targets = self.targets_of(&entity);
                self.reset_script(cx, &targets, &component, field.as_deref());
                Ok(())
            }
            COPY => Self::copy_values(cx, &entity, &component, field.as_deref()),
            RESET => {
                self.write_targets(cx, &entity, &component, field.as_deref(), |shared, own| {
                    Ok(match field.as_deref() {
                        Some(f) => reset_of(shared, &component, f),
                        None => Some(Value::Struct(
                            own.iter()
                                .map(|(n, v)| {
                                    (
                                        n.clone(),
                                        reset_of(shared, &component, n)
                                            .unwrap_or_else(|| v.clone()),
                                    )
                                })
                                .collect(),
                        )),
                    })
                })
            }
            _ => {
                let pasted = arg_text(args, "text").unwrap_or_default();
                match read_clip(&pasted) {
                    Ok(clip) => self.write_targets(
                        cx,
                        &entity,
                        &component,
                        field.as_deref(),
                        |shared, own| {
                            let value = clip.onto(&component, field.as_deref(), own)?;
                            clip.check(|n, v| takes(shared, &component, own, n, v))?;
                            Ok(Some(value))
                        },
                    ),
                    Err(e) => Err(e),
                }
            }
        };
        if let Err(e) = result {
            cx.shared.report(Diagnostic::of(&e, Some(&entity)));
        }
        true
    }

    /// The entities a command about `entity` is for: every selected one when it is the primary.
    fn targets_of(&self, entity: &str) -> Vec<String> {
        if self.selected.len() > 1 && self.entity.as_deref() == Some(entity) {
            self.selected.clone()
        } else {
            vec![entity.to_owned()]
        }
    }

    /// The arguments of a command of the component menu about the row that has the keyboard.
    fn used_args(&self) -> Option<Value> {
        let row = self
            .rows
            .iter()
            .find(|r| Some(&r.key) == self.used.as_ref())?;
        let (id, component) = (self.entity.as_ref()?, row.component.as_ref()?);
        let mut args = vec![("id", text(id)), ("component", text(component))];
        args.extend(row.field.as_ref().map(|f| ("field", text(f))));
        (has_menu(row) && row.field.is_some()).then(|| obj(&args))
    }

    /// Puts the values of `entity`'s component (or one field of it) on the clipboard.
    fn copy_values(
        cx: &mut PanelCx<'_>,
        entity: &str,
        component: &str,
        field: Option<&str>,
    ) -> Result<()> {
        let own = cx
            .shared
            .project
            .as_ref()
            .and_then(|p| p.scene()?.entity(entity))
            .and_then(|e| own_fields(e, component))
            .unwrap_or_default();
        let mut fields: Vec<(String, Value)> = match field {
            Some(f) => own.into_iter().filter(|(n, _)| n == f).collect(),
            None => own,
        };
        if let (Some(f), true) = (field, fields.is_empty()) {
            // A script's field that stores nothing shows its default.
            let shown = inspector_script::shown(cx.shared, entity, component, f);
            fields.extend(shown.map(|v| (f.to_owned(), v)));
        }
        if fields.is_empty() {
            return Ok(());
        }
        cx.copy = Some(clip_text(component, &fields)?);
        Ok(())
    }

    /// Writes what `make` gives for each target's own fields of `component` (the primary
    /// entity's call writes every selected entity that has it): the field's value, or the
    /// component's fields, each field that changes one set; all of them one undo step, and
    /// nothing is written when one target is refused.
    fn write_targets(
        &mut self,
        cx: &mut PanelCx<'_>,
        entity: &str,
        component: &str,
        field: Option<&str>,
        make: impl Fn(&Shared, &[(String, Value)]) -> Result<Option<Value>>,
    ) -> Result<()> {
        let mut sets = Vec::new();
        {
            let shared = &*cx.shared;
            let Some(scene) = shared.project.as_ref().and_then(|p| p.scene()) else {
                return Ok(());
            };
            for id in &self.targets_of(entity) {
                let Some(own) = scene.entity(id).and_then(|e| own_fields(e, component)) else {
                    continue;
                };
                // One set per field that changes: the rest of the text stays as it was.
                let changes = match (field, make(shared, &own)?) {
                    (Some(f), Some(v)) => vec![(f.to_owned(), v)],
                    (None, Some(Value::Struct(fields))) => fields,
                    _ => continue,
                };
                for (name, value) in changes {
                    if own.iter().any(|(n, old)| *n == name && *old == value) {
                        continue;
                    }
                    let path = format!("{component}.{name}");
                    sets.push(obj(&[
                        ("id", text(id)),
                        ("path", text(&path)),
                        ("value", value),
                    ]));
                }
            }
        }
        let key = field.map_or_else(
            || format!("c:{component}"),
            |f| format!("f:{component}.{f}"),
        );
        self.run_sets(cx, &key, sets);
        Ok(())
    }
}
