//! The editors of the inspector's rows (CG-5 of studio-ux-v2): text fields, the number box in
//! the mono face, vectors with their axis letters, a single number with its slider (a small
//! declared range) or its `-` and `+` steppers, a component's header and the add button.

use atlas_ui::layout::{Align, Container, LayoutStyle, Len};
use atlas_ui::widgets::{fraction, text_field, with_tooltip, FieldKind, Metrics, Widget};
use atlas_ui::{Decl, NodeKind, NodeProps};
use atlas_ui_style::{ColorRole, Component, Rgba, StudioIcon, Theme};
use atlas_ui_text::FieldSpec;

use super::hierarchy::component_icon;
use super::inspector::{
    fixed, grow_style, label_column, shown_label, Inspector, ADD_H, GRID, MORE, STEP_DOWN, STEP_UP,
};
use super::inspector_parts::{handle, number_box, slider, stepper, unit, BoxLook};
use super::inspector_rows::{Row, VectorRow};
use super::inspector_wrap::Form;
use super::number::show;
use crate::look::{icon, icon_in, ICON_LIST};
use crate::panel::{FieldDecl, Shared, CONTENT};

pub(super) const SLIDER_BOX_W: f32 = 64.0; // fixed: the number beside a slider of the approved canvas
pub(super) const AXIS_W: f32 = 12.0; // fixed: the width of an axis letter
const AXES: [&str; 4] = ["X", "Y", "Z", "W"]; // fixed: the axis letters of a vector row
/// The axis colours of the viewport tokens (studio-visual-language 5.5): `#e5534b`, a green,
/// `#4f8fe0`, the same hues as the gizmo; the fourth component has none.
const AXIS_COLOR: [Rgba; 3] = [
    Rgba::rgb(0xe5, 0x53, 0x4b),
    Rgba::rgb(0x6b, 0xce, 0x54),
    Rgba::rgb(0x4f, 0x8f, 0xe0),
]; // fixed: the axis tokens of the viewport

/// An axis colour as a letter on the panel of `theme`: darker on a light one, where the tokens
/// are too pale to read.
fn readable(c: Rgba, theme: &Theme) -> Rgba {
    const DARKER: f32 = 0.56; // fixed: the palest token at 4.5 to 1 on the light panel
    if theme.color(ColorRole::BgPanel).g < 0x80 {
        return c;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a share of a byte"
    )]
    let part = |v: u8| (f32::from(v) * DARKER) as u8;
    Rgba::rgb(part(c.r), part(c.g), part(c.b))
}

pub(super) fn grow(w: Widget) -> Widget {
    w.with_layout(grow_style())
}

/// The style of a number that has a line of its own.
fn line_style(width: f32) -> LayoutStyle {
    LayoutStyle {
        basis: Len::Px(width),
        ..grow_style()
    }
}

/// The style of an axis letter.
fn axis_style() -> LayoutStyle {
    let mut style = LayoutStyle::for_kind(NodeKind::Label);
    fixed(&mut style, AXIS_W);
    style
}

/// One text field to declare: its id, behaviour, model value and kind.
pub(super) struct Edit {
    pub(super) id: String,
    pub(super) spec: FieldSpec,
    pub(super) value: String,
    pub(super) kind: FieldKind,
    /// The value differs among the selection: the field is empty and shows the mixed mark.
    pub(super) mixed: bool,
}

impl Inspector {
    pub(super) fn field_widget(
        &self,
        row: &Row,
        shared: &Shared,
        m: &Metrics,
        fields: &mut Vec<FieldDecl>,
        edit: Edit,
    ) -> Widget {
        let name = shown_label(row, shared);
        let (value, hint) = if edit.mixed {
            (String::new(), shared.text("inspector.mixed", &[]))
        } else if edit.value.is_empty() && edit.kind == FieldKind::Text && row.field.is_some() {
            // An empty text says so; without a hint it would show its own label.
            (String::new(), shared.text("inspector.none", &[]))
        } else {
            (edit.value, String::new())
        };
        let f = grow(text_field(
            &edit.id, m, &name, &hint, edit.kind, false, false,
        ));
        let f = match self.refused.get(&edit.id) {
            Some(r) => with_tooltip(f, &r.tip),
            None => f,
        };
        fields.push(FieldDecl {
            path: vec![
                CONTENT.to_owned(),
                GRID.to_owned(),
                row.key.clone(),
                edit.id.clone(),
            ],
            invalid: self.refused.contains_key(&edit.id)
                || self.typing.get(&edit.id).is_some_and(|t| t.error.is_some()),
            id: edit.id,
            spec: edit.spec,
            value,
        });
        f
    }

    /// The number a row shows at `index`: a drag's value while it moves, else the stored one.
    pub(super) fn shown_number(&self, row: &Row, index: Option<usize>) -> (f64, bool) {
        let id = index.map_or_else(|| row.key.clone(), |i| format!("{}#{i}", row.key));
        match &self.preview {
            Some((field, v)) if *field == id => (*v, false),
            _ => (row.number(index).unwrap_or(0.0), row.is_mixed(index)),
        }
    }

    /// The editor of one number: a box, or a text field while typing into it.
    pub(super) fn number_widget(
        &self,
        row: &Row,
        index: Option<usize>,
        cx: (&Shared, &Metrics, &Theme),
        fields: &mut Vec<FieldDecl>,
        width: Option<f32>,
    ) -> Widget {
        let (shared, m, theme) = cx;
        let id = index.map_or_else(|| row.key.clone(), |i| format!("{}#{i}", row.key));
        let integer = row.is_integer();
        let (value, mixed) = self.shown_number(row, index);
        if let Some(t) = self.typing.get(&id) {
            let edit = Edit {
                id,
                spec: FieldSpec {
                    select_on_focus: !t.seeded,
                    commit_unchanged: true,
                    ..FieldSpec::default()
                },
                value: t.text.clone(),
                kind: FieldKind::Number,
                mixed: mixed && t.text.is_empty(),
            };
            let f = self.field_widget(row, shared, m, fields, edit);
            return match width.filter(|_| index.is_some()) {
                Some(w) => f.with_layout(line_style(w)),
                None => f,
            };
        }
        let shown = if mixed {
            shared.text("inspector.mixed", &[])
        } else {
            show(value, integer)
        };
        let outside = row
            .outside()
            .is_some_and(|(at, _)| at == index && self.preview.is_none());
        let look = BoxLook {
            pad: self.number_pad,
            width,
            error: outside.then(|| {
                (
                    theme.color(ColorRole::Danger),
                    theme.color(ColorRole::TextDanger),
                )
            }),
        };
        let b = number_box(&id, &shown, look);
        let refused = self.refused.get(&id).map(|r| r.tip.clone());
        match refused.or_else(|| Self::whole(row, value, mixed)) {
            Some(tip) => with_tooltip(b, &tip),
            None => b,
        }
    }

    /// The numbers of a vector row, each after its axis letter (a drag handle).
    pub(super) fn vector_widgets(
        &self,
        mut w: Widget,
        row: &Row,
        v: &VectorRow,
        cx: (&Shared, &Metrics, &Theme),
        fields: &mut Vec<FieldDecl>,
    ) -> Widget {
        // A number with a line of its own takes all of it.
        let own_line = match self.form(row) {
            Form::Each { .. } => Some(self.measure.line_w()),
            _ => None,
        };
        for i in 0..v.values.len() {
            let letter = v
                .names
                .as_ref()
                .and_then(|n| n.get(i))
                .map_or_else(|| AXES[i.min(3)].to_owned(), |n| n.to_uppercase());
            w = w
                .child(handle(
                    &format!("axis{i}"),
                    &letter,
                    axis_style(),
                    AXIS_COLOR.get(i).map(|c| readable(*c, cx.2)),
                ))
                .child(self.number_widget(row, Some(i), cx, fields, own_line));
        }
        match row.unit {
            Some(u) => w.child(unit(u)),
            None => w,
        }
    }

    /// A single number: its handle, then a slider and a narrow box for a small declared range,
    /// else the box, its unit and the `-` and `+` steppers.
    pub(super) fn scalar_widgets(
        &self,
        w: Widget,
        row: &Row,
        label: &str,
        cx: (&Shared, &Metrics, &Theme),
        fields: &mut Vec<FieldDecl>,
    ) -> Widget {
        let (shared, _, theme) = cx;
        let column = self.form(row).label(label_column());
        let w = w.child(handle("label", label, column, None));
        let w = match row.slider_range() {
            Some([min, max]) => {
                let (v, _) = self.shown_number(row, None);
                w.child(slider(
                    fraction(v, min, max),
                    theme.color(ColorRole::Accent),
                ))
                .child(self.number_widget(
                    row,
                    None,
                    cx,
                    fields,
                    Some(SLIDER_BOX_W),
                ))
            }
            None => w.child(self.number_widget(row, None, cx, fields, None)),
        };
        let w = match row.unit {
            Some(u) => w.child(unit(u)),
            None => w,
        };
        if row.slider_range().is_some() {
            return w;
        }
        let tip = |key: &str| shared.text(key, &[]);
        w.child(stepper(
            STEP_DOWN,
            StudioIcon::Minus,
            &tip("inspector.step_down"),
            theme,
        ))
        .child(stepper(
            STEP_UP,
            StudioIcon::Plus,
            &tip("inspector.step_up"),
            theme,
        ))
    }

    /// A component's header: the fold chevron, its icon, its title and its more button (Reset,
    /// Copy, Paste, Remove).
    pub(super) fn section_widgets(
        row: &Row,
        title: &str,
        theme: &Theme,
        open: bool,
    ) -> [Widget; 4] {
        let fold = if open {
            StudioIcon::ChevronDown
        } else {
            StudioIcon::ChevronRight
        };
        let mut head = LayoutStyle::for_kind(NodeKind::Label);
        head.grow = 1.0;
        let kind = component_icon(&row.label).unwrap_or(StudioIcon::Entity);
        [
            icon_in(
                "fold",
                fold,
                ICON_LIST,
                theme.color(ColorRole::TextTertiary),
            ),
            icon("icon", kind, ICON_LIST, theme),
            Widget::new(
                Decl::named("title", NodeKind::Label)
                    .component(Component::Text)
                    .text(title),
            )
            .with_layout(head),
            crate::look::icon_button(MORE, StudioIcon::More, "inspector.more", None, theme),
        ]
    }

    /// The add-component button across the row, its edge dashed, its plus and title centred.
    pub(super) fn add_widget(shared: &Shared, theme: &Theme) -> Widget {
        let mut style = LayoutStyle::row();
        style.grow = 1.0;
        style.height = Len::Px(ADD_H - 12.0);
        if let Container::Stack(s) = &mut style.container {
            s.align = Align::Center;
            s.justify = atlas_ui::layout::Justify::Center;
            s.gap = Len::Px(6.0);
        }
        let title = shared.text("inspector.add", &[]);
        let mut label = LayoutStyle::for_kind(NodeKind::Label);
        label.shrink = 0.0;
        Widget::new(Decl::named("add", NodeKind::Panel).component(Component::FilterChip))
            .with_layout(style)
            .with_props(NodeProps::new().reacts())
            .with_access(atlas_ui::widgets::Access::new(
                atlas_ui::widgets::Role::Button,
                &title,
            ))
            .child(icon("icon", StudioIcon::Plus, ICON_LIST, theme))
            .child(
                Widget::new(
                    Decl::named("title", NodeKind::Label)
                        .component(Component::Text)
                        .text(title.as_str()),
                )
                .with_layout(label)
                .with_props(NodeProps::new().hit(atlas_ui::input::HitMode::Pass)),
            )
    }
}
