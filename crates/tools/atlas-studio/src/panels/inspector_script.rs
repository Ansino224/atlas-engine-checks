//! The rows of a behaviour script in the inspector (IN-2, inspector-scripts section 6): the fields
//! it exports in their order, whatever its language, under the groups it names, each with the
//! value the entity stores or the default of the script.
//!
//! Only what a person sets is stored, so *Reset* takes the stored value out (`inspector.reset`,
//! `scene.component.remove` with its `field`); the button of it is drawn while the pointer or the
//! keyboard is on the row, and its place is kept, so nothing moves. A value that no field takes is
//! never dropped: a line under its row says so with the code a run warns with
//! (`ATL-PROJECT-0060`); one of a field the script no longer has is a row in Complete mode.

use std::collections::{BTreeMap, BTreeSet};

use atlas_command::Step;
use atlas_core::{err, AtlasError, Diagnostic};
use atlas_project::errors::SCRIPT_VALUE_UNUSED;
use atlas_project::ScriptComponent;
use atlas_reflect::{FieldSchema, Value};
use atlas_ui::input::{EventKind, HitMode, PointerKind};
use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len};
use atlas_ui::widgets::{with_tooltip, Access, Role, Widget};
use atlas_ui::{Decl, LocalKey, NodeKind, NodeProps, StyleOverrides, UiNode};
use atlas_ui_style::{resolve, ColorRole, Component, Density, State, StudioIcon, Theme};

use super::inspector::Inspector;
use super::inspector_clip::RESET;
use super::inspector_rows::{number, scalar_kind, Mode, Row, RowKind};
use super::number::show;
use crate::look::{icon_button, icon_in, rule, rule_style, ICON_BUTTON};
use crate::panel::{PanelCx, Shared, ELLIPSIS};
use crate::project::{obj, text, Project};

/// The name of a field's reset button.
pub const FIELD_RESET: &str = "field_reset";
/// The name of the language tag of a script's header.
pub const TAG: &str = "tag";

/// The height of a group's band.
pub(super) const GROUP_H: f32 = 24.0; // fixed: studio-visual-language 7, the group band inside a component
/// Its indent.
const GROUP_PAD: f32 = 8.0; // fixed: studio-visual-language 7, the group band inside a component
/// The side of its chevron.
const GROUP_FOLD: f32 = 12.0; // fixed: studio-visual-language 7, the group band inside a component
/// The characters of a default text that its tooltip shows.
const TIP_CHARS: usize = 40; // fixed: a line of a tooltip

/// The type names a script's field may have.
const TYPES: [&str; 8] = ["bool", "i32", "i64", "u32", "u64", "f32", "f64", "String"]; // fixed: the types of a script's variables

/// What a row of a script has beside one of a reflected type.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScriptRow {
    /// The language of the script, on its header.
    pub tag: &'static str,
    /// The key of the group's row the field is under.
    pub group: Option<String>,
    /// The doc comment of the field.
    pub doc: Option<String>,
    /// What an entity that does not set the field has.
    pub default: Option<Value>,
    /// The name its value is stored under, the field's or an earlier one (of a header, of the
    /// first field that has one); none when nothing is.
    pub stored: Option<String>,
    /// Why no field takes the stored value.
    pub refused: Option<String>,
    /// The script has no such field any more.
    pub unused: bool,
    /// Why the script does not load, on its header.
    pub error: Option<Diagnostic>,
}

impl ScriptRow {
    /// The header's of `script`, whose component stores `stored`.
    pub(super) fn head(script: &ScriptComponent, stored: &[(String, Value)]) -> Self {
        let first = script.fields().iter().find_map(|f| place(f, stored));
        Self {
            tag: tag(script),
            stored: first.map(|(name, _)| name.clone()),
            error: script.error().cloned(),
            ..Self::default()
        }
    }

    /// Takes in the same row of another selected entity: what one of them has can be reset, and
    /// is told.
    pub(super) fn join(&mut self, other: &Self) {
        self.stored = self.stored.take().or_else(|| other.stored.clone());
        self.refused = self.refused.take().or_else(|| other.refused.clone());
    }

    /// Whether a line under the row says something is wrong.
    pub(super) fn has_problem(&self) -> bool {
        self.refused.is_some() || self.error.is_some()
    }

    /// The key of what that line says.
    pub(super) fn problem_words(&self) -> &'static str {
        match (&self.error, self.unused) {
            (Some(_), _) => "inspector.script.failed",
            (None, true) => "inspector.script.unused",
            (None, false) => "inspector.script.no_fit",
        }
    }

    /// The error of the row `row` of `entity`, as a run says it.
    pub(super) fn problem(&self, entity: &str, row: &Row) -> Option<AtlasError> {
        if let Some(error) = &self.error {
            return Some(AtlasError::coded(error.clone()));
        }
        Some(err!(
            SCRIPT_VALUE_UNUSED,
            component = row.component.as_deref()?,
            field = self.stored.as_deref()?,
            entity = entity,
            reason = self.refused.as_deref()?
        ))
    }
}

/// The language of `script` in a few letters, by the ending of its file.
pub(super) fn tag(script: &ScriptComponent) -> &'static str {
    match script.file().rsplit_once('.') {
        Some((_, "as")) => "AS",
        Some((_, "ats")) => "ATS",
        Some((_, "lua")) => "Lua",
        _ => "",
    }
}

/// The value of `field` among the `stored` ones and the name it is under: its own, else the first
/// of its earlier ones (the rule of a run).
fn place<'a>(field: &FieldSchema, stored: &'a [(String, Value)]) -> Option<&'a (String, Value)> {
    let mut names = std::iter::once(&field.name).chain(&field.was);
    names.find_map(|name| stored.iter().find(|(n, _)| n == name))
}

/// A value as a row that does not edit it shows it.
fn plain(value: &Value) -> String {
    match value {
        Value::Str(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Int(_) | Value::UInt(_) => number(value).map(|n| show(n, true)).unwrap_or_default(),
        Value::Float(x) => show(*x, false),
        other => format!("{other:?}"),
    }
}

/// The stored fields of the component `component` of the entity `id`.
fn stored_of<'a>(shared: &'a Shared, id: &str, component: &str) -> &'a [(String, Value)] {
    let scene = shared.project.as_ref().and_then(|p| p.scene());
    let row = scene.and_then(|s| s.entity(id));
    let found = row.and_then(|e| e.fields.iter().find(|(name, _)| name == component));
    match found {
        Some((_, Value::Struct(stored))) => stored,
        _ => &[],
    }
}

/// The row of the group `name` of `component`, with a key no row of `out` has.
fn group_row(out: &[Row], component: &str, name: &str, folded: &BTreeSet<String>) -> Row {
    let mut key = format!("g:{component}.{name}");
    while out.iter().any(|row| row.key == key) {
        key.push('+');
    }
    let open = !folded.contains(&key);
    let kind = RowKind::Group { open };
    let mut row = Row::new(key, Some(component.to_owned()), None, kind);
    name.clone_into(&mut row.label);
    row.script = Some(Box::default());
    row
}

/// The rows of `script`, the component `component`, on an entity that stores `stored`.
pub(super) fn script_rows(
    out: &mut Vec<Row>,
    (component, script): (&str, &ScriptComponent),
    stored: &[(String, Value)],
    folded: &BTreeSet<String>,
    mode: Mode,
) {
    let refused: BTreeMap<String, String> = script.refused(stored).into_iter().collect();
    let mut used = BTreeSet::new();
    let mut last: Option<&str> = None;
    let mut group: Option<(String, bool)> = None;
    let row_of = |field: &str, kind: RowKind| {
        let key = format!("f:{component}.{field}");
        Row::new(
            key,
            Some(component.to_owned()),
            Some(field.to_owned()),
            kind,
        )
    };
    for field in script.fields() {
        let found = place(field, stored);
        used.extend(found.map(|(name, _)| name.as_str()));
        if field.hidden || (field.advanced && mode == Mode::Simple) {
            continue;
        }
        if field.group.as_deref() != last {
            last = field.group.as_deref();
            group = last.map(|name| {
                let row = group_row(out, component, name, folded);
                let of = (row.key.clone(), !folded.contains(&row.key));
                out.push(row);
                of
            });
        }
        if group.as_ref().is_some_and(|(_, open)| !open) {
            continue;
        }
        let why = found.and_then(|(name, _)| refused.get(name));
        let value = found.map(|(_, value)| value.clone());
        let value = value.or_else(|| field.reset_value()).unwrap_or(Value::Null);
        let kind = if why.is_some() {
            RowKind::Other(plain(&value))
        } else {
            scalar_kind(&value)
        };
        let mut row = row_of(&field.name, kind);
        row.type_name = TYPES.into_iter().find(|t| *t == field.type_name);
        row.range = field.range;
        row.step = field.step;
        row.unit = field.unit.clone().map(Into::into);
        row.script = Some(Box::new(ScriptRow {
            group: group.as_ref().map(|(key, _)| key.clone()),
            doc: field.doc.clone(),
            default: field.reset_value(),
            stored: found.map(|(name, _)| name.clone()),
            refused: why.cloned(),
            ..ScriptRow::default()
        }));
        out.push(row);
    }
    // Of a script that never loaded nothing is known: every value shows, and none is blamed.
    let known = script.is_known();
    if known && mode == Mode::Simple {
        return;
    }
    for (name, value) in stored.iter().filter(|(n, _)| !used.contains(n.as_str())) {
        let mut row = row_of(name, RowKind::Other(plain(value)));
        row.script = Some(Box::new(ScriptRow {
            stored: known.then(|| name.clone()),
            refused: refused.get(name).cloned(),
            unused: true,
            ..ScriptRow::default()
        }));
        out.push(row);
    }
}

/// The command that takes the stored value `field` of `component` out of the entity `id`.
fn take_out(id: &str, component: &str, field: &str) -> Step {
    let args = [
        ("id", text(id)),
        ("component", text(component)),
        ("field", text(field)),
    ];
    Step::new("scene.component.remove", obj(&args))
}

/// What goes out with `sets` (`{id, path, value}` each): the value a script's field has under an
/// earlier name, which the new one would leave behind.
pub(super) fn earlier(shared: &Shared, sets: &[Value]) -> Vec<Step> {
    let Some(types) = shared.project.as_ref().map(Project::components) else {
        return Vec::new();
    };
    let of = |set: &Value| {
        let (Some(Value::Str(id)), Some(Value::Str(path))) = (set.field("id"), set.field("path"))
        else {
            return None;
        };
        let (component, name) = path.split_once('.')?;
        let fields = types.script(component)?.fields();
        let field = fields.iter().find(|f| f.name == name)?;
        let (under, _) = place(field, stored_of(shared, id, component))?;
        (under != name).then(|| take_out(id, component, under))
    };
    sets.iter().filter_map(of).collect()
}

/// Whether the field `field` of `script` takes `value`; none when it has no such field.
pub(super) fn takes(script: &ScriptComponent, field: &str, value: &Value) -> Option<bool> {
    script.fields().iter().find(|f| f.name == field)?;
    let one = [(field.to_owned(), value.clone())];
    Some(script.refused(&one).is_empty())
}

/// The value the field `field` of the script `component` has on the entity `id`: the stored one
/// under any of its names, else the default.
pub(super) fn shown(shared: &Shared, id: &str, component: &str, field: &str) -> Option<Value> {
    let script = shared.project.as_ref()?.components().script(component)?;
    let field = script.fields().iter().find(|f| f.name == field)?;
    let stored = place(field, stored_of(shared, id, component));
    stored.map_or_else(|| field.reset_value(), |(_, value)| Some(value.clone()))
}

impl Inspector {
    /// Keeps which row the pointer or the keyboard is on, from the `event` on `node` in the row
    /// `row`.
    pub(super) fn follow(
        &mut self,
        cx: &PanelCx<'_>,
        node: Option<UiNode>,
        event: &EventKind,
        row: Option<&str>,
    ) {
        let Some(row) = row else { return };
        let grid = LocalKey::named(super::inspector::GRID);
        let whole = node
            .and_then(|n| cx.tree.parent(n))
            .is_some_and(|parent| cx.tree.local_key(parent) == Some(grid));
        match event {
            EventKind::Enter { .. } => self.near = Some(row.to_owned()),
            EventKind::Leave { .. } if whole => self.near = None,
            EventKind::Key(_) => {
                self.near = Some(row.to_owned());
                self.used = Some(row.to_owned());
            }
            EventKind::Pointer(p) if p.kind == PointerKind::Down => {
                self.used = Some(row.to_owned());
            }
            _ => {}
        }
    }

    /// Folds or opens the group whose row is `key`; `false` when that is no group.
    pub(super) fn toggle_group(&mut self, key: &str) -> bool {
        let of_group = |row: &Row| row.key == key && matches!(row.kind, RowKind::Group { .. });
        if !self.rows.iter().any(of_group) {
            return false;
        }
        if !self.folded.remove(key) {
            self.folded.insert(key.to_owned());
        }
        self.rebuild = true;
        true
    }

    /// `inspector.reset` on a script: takes the stored value of `field`, or of every field the
    /// script has, out of each of `targets`; one undo step.
    pub(super) fn reset_script(
        &mut self,
        cx: &mut PanelCx<'_>,
        targets: &[String],
        component: &str,
        field: Option<&str>,
    ) {
        let types = cx.shared.project.as_ref().map(Project::components);
        let Some(script) = types.and_then(|types| types.script(component)) else {
            return;
        };
        let mut steps = Vec::new();
        for id in targets {
            let stored = stored_of(cx.shared, id, component);
            let of_script = script.fields().iter();
            let wanted = of_script.filter(|f| field.is_none_or(|name| f.name == name));
            let mut names: BTreeSet<&str> = wanted
                .filter_map(|f| place(f, stored))
                .map(|(name, _)| name.as_str())
                .collect();
            // A value of no field is reset by its own name alone.
            let own = stored.iter().find(|(name, _)| Some(name.as_str()) == field);
            names.extend(own.map(|(name, _)| name.as_str()));
            steps.extend(names.iter().map(|name| take_out(id, component, name)));
        }
        let key = field.map_or_else(
            || format!("c:{component}"),
            |f| format!("f:{component}.{f}"),
        );
        self.run_steps(cx, &key, &steps);
    }

    /// The label of a script's field with what its author says of it, its type and its default.
    pub(super) fn tipped(row: &Row, shared: &Shared, label: Widget) -> Widget {
        let Some(script) = &row.script else {
            return label;
        };
        let mut lines: Vec<String> = script.doc.iter().cloned().collect();
        if let (Some(ty), Some(default)) = (row.type_name, &script.default) {
            let mut shown = plain(default);
            if matches!(default, Value::Str(_)) {
                if shown.chars().count() > TIP_CHARS {
                    shown = shown.chars().take(TIP_CHARS).collect();
                    shown.push(ELLIPSIS);
                }
                shown = format!("\"{shown}\"");
            }
            let args = [("type", ty), ("value", shown.as_str())];
            lines.push(shared.text("inspector.field.default", &args));
        }
        if lines.is_empty() {
            return label;
        }
        with_tooltip(label, &lines.join("\n")).with_props(NodeProps::new().hit(HitMode::Solid))
    }

    /// `w`, the row of a script's field, with its reset button at the end: its place is kept while
    /// nothing is stored, and it is drawn while the pointer or the keyboard is on the row.
    pub(super) fn with_reset(&self, w: Widget, row: &Row, theme: &Theme) -> Widget {
        let (Some(script), Some(field)) = (&row.script, &row.field) else {
            return w;
        };
        let mut w = w;
        if matches!(row.kind, RowKind::Scalar(Value::Bool(_))) {
            let mut rest = LayoutStyle::for_kind(NodeKind::Label);
            rest.grow = 1.0;
            w = w.child(Widget::new(Decl::named("rest", NodeKind::Label)).with_layout(rest));
        }
        let (Some(id), Some(component), Some(_)) = (&self.entity, &row.component, &script.stored)
        else {
            let mut room = LayoutStyle::row();
            super::inspector::fixed(&mut room, ICON_BUTTON);
            let room = Widget::new(Decl::named("no_reset", NodeKind::Container)).with_layout(room);
            return w.child(room);
        };
        let args = [
            ("id", text(id)),
            ("component", text(component)),
            ("field", text(field)),
        ];
        let command = Some((RESET, obj(&args)));
        let tip = "cmd.inspector.reset";
        let mut button = icon_button(FIELD_RESET, StudioIcon::Reset, tip, command, theme);
        if self.near.as_deref() != Some(row.key.as_str()) {
            for icon in &mut button.decl.children {
                icon.text.clear();
            }
        }
        w.child(button)
    }

    /// The band of a group: a line, the chevron and its name.
    pub(super) fn group_widget(row: &Row, open: bool, theme: &Theme) -> Widget {
        let mut outer = LayoutStyle::column();
        outer.height = Len::Px(GROUP_H);
        outer.shrink = 0.0;
        let mut band = LayoutStyle::row();
        band.grow = 1.0;
        band.padding = Edges::xy(Len::Px(GROUP_PAD), Len::Px(0.0));
        if let Container::Stack(s) = &mut band.container {
            // The padding of the caption parts it from the chevron.
            s.align = Align::Center;
        }
        let fold = if open {
            StudioIcon::ChevronDown
        } else {
            StudioIcon::ChevronRight
        };
        let title = Decl::named("title", NodeKind::Label)
            .component(Component::SectionLabel)
            .text(row.label.as_str())
            .overrides(StyleOverrides {
                fg: Some(theme.color(ColorRole::TextMuted)),
                ..StyleOverrides::NONE
            });
        let mut name = LayoutStyle::for_kind(NodeKind::Label);
        name.grow = 1.0;
        name.padding = Edges::all(Len::Px(0.0));
        let tone = theme.color(ColorRole::TextTertiary);
        let title = Widget::new(title).with_layout(name);
        let band = Widget::new(Decl::named("band", NodeKind::Container))
            .with_layout(band)
            .child(icon_in("fold", fold, GROUP_FOLD, tone))
            .child(title.with_props(NodeProps::new().hit(HitMode::Pass)));
        let access = Access {
            expanded: Some(open),
            ..Access::new(Role::Button, &row.label)
        };
        Widget::new(Decl::named(&row.key, NodeKind::Panel).component(Component::Text))
            .with_layout(outer)
            .with_props(NodeProps::new().reacts().focusable(true))
            .with_access(access)
            .child(Widget::new(rule(theme)).with_layout(rule_style()))
            .child(band)
    }

    /// The language of a script, on its header.
    pub(super) fn tag_widget(tag: &str, theme: &Theme) -> Widget {
        let mut style = LayoutStyle::for_kind(NodeKind::Label);
        style.shrink = 0.0;
        let caption = resolve(
            Component::SectionLabel,
            State::Rest,
            theme,
            Density::Compact,
        );
        let decl = Decl::named(TAG, NodeKind::Label)
            .component(Component::MonoText)
            .text(tag)
            .overrides(StyleOverrides {
                fg: Some(theme.color(ColorRole::TextTertiary)),
                font_size: Some(caption.font_size),
                ..StyleOverrides::NONE
            });
        Widget::new(decl).with_layout(style)
    }
}
