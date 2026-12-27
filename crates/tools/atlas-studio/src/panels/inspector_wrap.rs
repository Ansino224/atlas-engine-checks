//! How the numbers of an inspector row stand in the width it has (SA-7): beside their label while
//! every number fits its box whole (five characters at least), else on a line under the label,
//! else a line each; and the tooltip of a number shown shorter than it is.

use atlas_ui::layout::{Container, LayoutStyle, Len};
use atlas_ui_style::{resolve, Component, State};

use super::inspector::{label_width, Inspector, ROW_H};
use super::inspector_fields::{AXIS_W, SLIDER_BOX_W};
use super::inspector_parts::{shown_unit, STEPPER_W};
use super::inspector_rows::{Row, RowKind};
use super::number::show;
use crate::panel::PanelView;

/// The characters a number box always has room for.
const LEAST_CHARS: usize = 5; // fixed: SA-7, `1.209`
/// The gap between the parts of a row.
pub(super) const ROW_GAP: f32 = 4.0; // fixed: the canvas's property row
/// The padding of a row at both sides.
const ROW_PAD: f32 = 12.0; // fixed: the row's padding, twice 6
/// The shortest slider track.
const TRACK_W: f32 = 40.0; // fixed: the thumb and some way to go
/// The room between two lines of one row.
const LINE_GAP: f32 = 2.0; // fixed: the row gap less the boxes' own margin

/// How the numbers of a row stand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Form {
    /// Beside the label.
    #[default]
    Beside,
    /// On a line under it.
    Under,
    /// A line each under it, and one for what follows them.
    Each {
        /// The lines of the row.
        lines: u8,
    },
}

impl Form {
    /// The height of the row.
    pub(super) fn height(self) -> f32 {
        let lines = match self {
            Self::Beside => return ROW_H,
            Self::Under => 2.0,
            Self::Each { lines } => f32::from(lines),
        };
        lines * ROW_H + (lines - 1.0) * LINE_GAP
    }

    /// The label's style in this form: it has a line of its own unless the numbers are beside it.
    pub(super) fn label(self, beside: LayoutStyle) -> LayoutStyle {
        if self == Self::Beside {
            return beside;
        }
        LayoutStyle {
            width: Len::Pct(1.0),
            min_width: Len::Auto,
            max_width: Len::Auto,
            ..beside
        }
    }

    /// Lets the parts of the row go on over its lines.
    pub(super) fn row(self, style: &mut LayoutStyle) {
        if let (Container::Stack(s), true) = (&mut style.container, self != Self::Beside) {
            s.wrap = true;
        }
    }
}

/// What the forms are measured with.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Measure {
    /// The width of the grid; none before its first layout.
    width: Option<f32>,
    /// The advance of a character of a number.
    char_w: f32,
    /// The space inside a number box's edges, both sides.
    pad: f32,
}

impl Measure {
    /// The measures of `view`, whose grid was laid out `width` wide.
    pub(super) fn of(view: &PanelView<'_>, width: Option<f32>, pad: f32) -> Self {
        const ADVANCE: f32 = 0.62; // fixed: the mono face's advance is six tenths of its size
        let style = view.tree.style_context();
        let mono = resolve(
            Component::MonoText,
            State::Rest,
            style.theme(),
            style.density(),
        );
        Self {
            width: width.filter(|w| *w > 0.0),
            char_w: f32::from(mono.font_size) * ADVANCE,
            pad: 2.0 * pad,
        }
    }

    /// The width of the panel; none before its first layout.
    pub(super) fn width(&self) -> Option<f32> {
        self.width
    }

    /// The width of the box of a number of `chars` characters.
    fn box_w(&self, chars: usize) -> f32 {
        chars.max(LEAST_CHARS) as f32 * self.char_w + self.pad
    }

    /// The width of the line of one number under its label, after its axis letter.
    pub(super) fn line_w(&self) -> f32 {
        let width = self.width.unwrap_or(0.0);
        (width - ROW_PAD - AXIS_W - 2.0 * ROW_GAP).max(0.0)
    }
}

impl Inspector {
    /// How the numbers of `row` stand.
    pub(super) fn form(&self, row: &Row) -> Form {
        let m = &self.measure;
        let Some(width) = m.width else {
            return Form::Beside;
        };
        let inner = width - ROW_PAD;
        let chars = |index| {
            let (value, mixed) = self.shown_number(row, index);
            if mixed {
                0
            } else {
                show(value, row.is_integer()).chars().count()
            }
        };
        // What follows the numbers: the unit and, of an item of a list, its buttons. The rows of
        // a transform keep the room of one letter, the scale too, so the three stand alike.
        let units = row.unit.as_deref().map(|u| shown_unit(u).chars().count());
        let units = units.or(row.is_transform().then_some(1));
        let unit = units.map_or(0.0, |n| m.char_w * (n as f32 + 1.0) + m.pad + ROW_GAP);
        // One of a script's field keeps the room of its reset button.
        let buttons = match (row.item, &row.script) {
            (Some(_), _) => 3.0,
            (None, Some(_)) => 1.0,
            (None, None) => 0.0,
        };
        let after = unit + buttons * (crate::look::ICON_BUTTON + ROW_GAP);
        let label = label_width(inner) + ROW_GAP;
        match &row.kind {
            RowKind::Vector(v) => {
                let count = v.values.len().max(1);
                let longest = (0..v.values.len()).map(|i| chars(Some(i))).max();
                let one = AXIS_W + m.box_w(longest.unwrap_or(0)) + 2.0 * ROW_GAP;
                let all = one * count as f32 + after;
                if label + all <= inner {
                    Form::Beside
                } else if all <= inner {
                    Form::Under
                } else {
                    let last = row.unit.is_some() || row.item.is_some();
                    let lines = 1 + count + usize::from(last);
                    Form::Each {
                        lines: u8::try_from(lines).unwrap_or(u8::MAX),
                    }
                }
            }
            RowKind::Scalar(v) if super::inspector_rows::number(v).is_some() => {
                let need = if row.slider_range().is_some() {
                    TRACK_W + ROW_GAP + SLIDER_BOX_W + after
                } else {
                    m.box_w(chars(None)) + after + 2.0 * (STEPPER_W + ROW_GAP)
                };
                if label + need <= inner {
                    Form::Beside
                } else {
                    Form::Under
                }
            }
            _ => Form::Beside,
        }
    }

    /// Takes the measures of this frame and the forms they give; the lines of the grid are made
    /// again when a form changed.
    pub(super) fn take_forms(&mut self, mut measure: Measure) {
        // Behind another tab the grid has no width: the rows stay as they were.
        measure.width = measure.width.or(self.measure.width);
        self.measure = measure;
        let forms: Vec<Form> = self.rows.iter().map(|r| self.form(r)).collect();
        if forms != self.forms {
            self.forms = forms;
            self.make_list();
        }
    }

    /// The whole value of a number whose box shows less of it.
    pub(super) fn whole(row: &Row, value: f64, mixed: bool) -> Option<String> {
        let shown = show(value, row.is_integer());
        // `-0` is shown as `0`.
        let whole = (value + 0.0).to_string();
        (!mixed && shown != whole).then_some(whole)
    }
}
