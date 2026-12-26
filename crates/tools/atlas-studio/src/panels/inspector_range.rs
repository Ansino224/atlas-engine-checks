//! A value outside its declared range (CG-5 of studio-ux-v2, section 6 row 10). Its box takes
//! the error's edge, and a line under its row names the range and links the code
//! `ATL-STUDIO-0012`. The link runs the Studio command `inspector.show_problem` (`{id, path}`),
//! which writes the problem as a console line once and selects that line. The inspector keeps
//! its own edits inside the range; a value outside it comes from a file or another tool.

use atlas_command::CommandSpec;
use atlas_core::{err, AtlasError};
use atlas_reflect::Value;
use atlas_ui::input::HitMode;
use atlas_ui::layout::{Align, Container, Justify, LayoutStyle, Len};
use atlas_ui::widgets::{button, ButtonStyle, Metrics, Widget};
use atlas_ui::{Decl, NodeKind, NodeProps, StyleOverrides};
use atlas_ui_style::{ColorRole, Component, Theme};

use super::expression::ExpressionError;
use super::inspector::{Inspector, LINK};
use super::inspector_rows::Row;
use super::number::show;
use crate::commands::spec;
use crate::errors::FIELD_OUT_OF_RANGE;
use crate::panel::{arg_text, Diagnostic, PanelCx, Shared};
use crate::project::{obj, text};

/// Writes the problem of a field outside its range as a console line (once) and selects it
/// (`{id, path}`).
pub const SHOW_PROBLEM: &str = "inspector.show_problem";

/// The height of the line under a field outside its range.
pub(super) const HINT_H: f32 = 20.0; // fixed: one caption line of the approved canvas

/// The text size of that line.
const HINT_TEXT: u8 = 11; // fixed: the caption size of the approved canvas
/// The prefix of the key of the line under a row.
pub(super) const HINT_PREFIX: &str = "h:"; // fixed: a node name

/// The error of the field at `path` of `entity` holding `value`, outside `min` to `max`
/// (`ATL-STUDIO-0012`).
#[must_use]
pub fn out_of_range(entity: &str, path: &str, value: f64, min: f64, max: f64) -> AtlasError {
    err!(
        FIELD_OUT_OF_RANGE,
        path = path,
        entity = entity,
        value = show(value, false),
        min = show(min, false),
        max = show(max, false)
    )
}

/// The command of the code link.
pub(super) fn spec_of() -> CommandSpec {
    spec(
        SHOW_PROBLEM,
        "Write the problem of a field outside its range as a console line and select it",
    )
    .title(&format!("cmd.{SHOW_PROBLEM}"))
    .category("edit")
    .when(crate::commands::PROJECT_OPEN)
}

/// The error of a row of `entity`: its script does not load, no field takes its value, or the
/// value is outside its range.
fn problem_of(entity: &str, row: &Row) -> Option<AtlasError> {
    if let Some(script) = row.script.as_ref().filter(|s| s.has_problem()) {
        return script.problem(entity, row);
    }
    let (_, value) = row.outside()?;
    let range = row.range?;
    Some(out_of_range(
        entity,
        &row.path()?,
        value,
        range.min,
        range.max,
    ))
}

/// The line under `row`, under the value's right edge, the way the field's own text ends.
fn bar(row: &Row) -> Widget {
    let mut style = LayoutStyle::row();
    style.height = Len::Px(HINT_H);
    style.shrink = 0.0;
    style.padding = super::inspector::row_padding();
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.justify = Justify::End;
        s.gap = Len::Px(6.0);
    }
    Widget::new(
        Decl::named(&format!("{HINT_PREFIX}{}", row.key), NodeKind::Panel)
            .component(Component::Text),
    )
    .with_layout(style)
}

/// The words of the line; they give way before a link beside them, which stays whole.
fn words_of(name: &str, words: &str, theme: &Theme) -> Widget {
    let mut label = LayoutStyle::for_kind(NodeKind::Label);
    label.min_width = Len::Px(0.0);
    Widget::new(
        Decl::named(name, NodeKind::Label)
            .component(Component::FieldLabel)
            .text(words)
            .overrides(StyleOverrides {
                fg: Some(theme.color(ColorRole::TextDanger)),
                font_size: Some(HINT_TEXT),
                ..StyleOverrides::NONE
            }),
    )
    .with_layout(label)
    .with_props(NodeProps::new().hit(HitMode::Pass))
}

impl Inspector {
    /// Why the text typed into a number of the row `key` has no value, if one was left so.
    pub(super) fn typing_error(&self, key: &str) -> Option<ExpressionError> {
        self.typing
            .iter()
            .find(|(field, t)| t.error.is_some() && field.split('#').next() == Some(key))
            .and_then(|(_, t)| t.error)
    }

    /// The line under `row`: the range in words and the code as a link.
    pub(super) fn hint(&self, row: &Row, shared: &Shared, theme: &Theme) -> Option<Widget> {
        if let Some(e) = self.typing_error(&row.key) {
            let words = shared.text(e.key(), &[("n", &e.character())]);
            return Some(bar(row).child(words_of("reason", &words, theme)));
        }
        let entity = self.entity.as_deref()?;
        let code = problem_of(entity, row)?.code().to_string();
        let words = if let Some(s) = row.script.as_ref().filter(|s| s.has_problem()) {
            shared.text(s.problem_words(), &[])
        } else {
            let range = row.range?;
            let ends = [
                ("min", &*show(range.min, row.is_integer())),
                ("max", &*show(range.max, row.is_integer())),
            ];
            shared.text("inspector.range", &ends)
        };
        let args = obj(&[("id", text(entity)), ("path", text(&row.path()?))]);
        let mut link = button(
            LINK,
            &Metrics::default(),
            ButtonStyle::Ghost,
            &code,
            None,
            Some((SHOW_PROBLEM, args)),
        );
        link.decl.component = Some(Component::MonoText);
        link.decl.overrides = Some(StyleOverrides {
            fg: Some(theme.color(ColorRole::Accent)),
            font_size: Some(HINT_TEXT),
            ..StyleOverrides::NONE
        });
        let mut link_style = LayoutStyle::for_kind(NodeKind::Label);
        link_style.shrink = 0.0;
        link_style.height = Len::Px(HINT_H);
        Some(
            bar(row)
                .child(words_of("range", &words, theme))
                .child(link.with_layout(link_style)),
        )
    }

    /// `inspector.show_problem`: writes the problem of the field at `path` of the entity `id`
    /// as a console line, unless the newest same line is there, and selects that line.
    pub(super) fn show_problem(&mut self, cx: &mut PanelCx<'_>, args: &Value) -> bool {
        let (Some(entity), Some(path)) = (arg_text(args, "id"), arg_text(args, "path")) else {
            return false;
        };
        let row = self
            .rows
            .iter()
            .find(|r| r.path().as_deref() == Some(path.as_str()));
        let Some(error) = row.and_then(|r| problem_of(&entity, r)) else {
            return true;
        };
        let line = Diagnostic::of(&error, Some(&entity));
        let shared = &mut *cx.shared;
        let same = |d: &Diagnostic| {
            d.code == line.code && d.entity == line.entity && d.message == line.message
        };
        let found = shared.diagnostics.iter().rposition(same);
        if found.is_none() {
            shared.report(line);
        }
        let shown = found.map_or(shared.diagnostics.last(), |i| shared.diagnostics.get(i));
        if let Some(id) = shown.map(|d| d.id) {
            shared.focus_line(id);
        }
        shared.changed = true;
        true
    }
}
