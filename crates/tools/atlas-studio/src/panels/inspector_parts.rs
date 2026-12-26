//! Small parts of the inspector's rows: the drag handle of a number, the number box, the
//! slider of a range field, the steppers, the colour swatch and the unit label.

use atlas_ui::input::HitMode;
use atlas_ui::layout::{Align, Container, Edges, Justify, LayoutStyle, Len};
use atlas_ui::widgets::{Metrics, Widget};
use atlas_ui::{Decl, NodeKind, NodeProps, StyleOverrides};
use atlas_ui_style::{ColorRole, Component, Rgba, StudioIcon, Theme};

use super::inspector::{fixed, grow_style, ROW_H, SLIDER, SWATCH, UNIT};

const TRACK_H: f32 = 4.0; // fixed: the slider track of the approved canvas
const THUMB: f32 = 12.0; // fixed: the slider thumb of the approved canvas
const CHECK: &str = "check"; // fixed: the node name of a check box
const CHECK_SIDE: f32 = 16.0; // fixed: the usual check box of desktop systems
const CHECK_MARK: f32 = 12.0; // fixed: the mark inside the box's edge
pub(super) const STEPPER_W: f32 = 20.0; // fixed: the `-` and `+` buttons of the approved canvas
const STEPPER_H: f32 = 22.0; // fixed: the `-` and `+` buttons of the approved canvas

/// A label that is a drag handle of a number.
pub(super) fn handle(name: &str, text: &str, style: LayoutStyle, color: Option<Rgba>) -> Widget {
    let mut decl = Decl::named(name, NodeKind::Label)
        .component(Component::FieldLabel)
        .text(text);
    if let Some(c) = color {
        decl = decl.overrides(StyleOverrides {
            fg: Some(c),
            ..StyleOverrides::NONE
        });
    }
    Widget::new(decl).with_layout(style).with_props(
        NodeProps::new()
            .hit(HitMode::Solid)
            .capture_on_press()
            .takes_wheel(),
    )
}

/// How a number box looks: the space inside its edge, its width (none: an equal share of the
/// row) and, for a value outside its range, the edge and text colours of the error.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct BoxLook {
    pub pad: f32,
    pub width: Option<f32>,
    pub error: Option<(Rgba, Rgba)>,
}

/// A number shown as a box that drags, steps with the wheel and the arrows, and takes focus;
/// the number, in the mono face, sits `look.pad` inside the box's edge on both sides.
pub(super) fn number_box(id: &str, value: &str, look: BoxLook) -> Widget {
    let mut text_style = LayoutStyle::for_kind(NodeKind::Label);
    text_style.grow = 1.0;
    text_style.min_width = Len::Px(0.0);
    let mut box_style = grow_style();
    if let Some(w) = look.width {
        fixed(&mut box_style, w);
        box_style.grow = 0.0;
        box_style.basis = Len::Px(w);
    }
    box_style.padding = Edges::xy(Len::Px(look.pad), Len::Px(0.0));
    if let Container::Stack(s) = &mut box_style.container {
        s.align = Align::Center;
    }
    let (mut decl, mut text) = (
        Decl::named(id, NodeKind::Panel).component(Component::NumberField),
        Decl::named("value", NodeKind::Label)
            .component(Component::MonoText)
            .text(value),
    );
    if let Some((edge, fg)) = look.error {
        decl = decl.overrides(StyleOverrides {
            border: Some(edge),
            ..StyleOverrides::NONE
        });
        text = text.overrides(StyleOverrides {
            fg: Some(fg),
            ..StyleOverrides::NONE
        });
    }
    Widget::new(decl)
        .with_layout(box_style)
        .with_props(
            NodeProps::new()
                .focusable(true)
                .takes_keys()
                .capture_on_press()
                .takes_wheel(),
        )
        .child(
            Widget::new(text)
                .with_layout(text_style)
                .with_props(NodeProps::new().hit(HitMode::Pass)),
        )
}

/// The check box of a boolean row: a square that shows a mark while on and a dash for a mixed
/// selection (`None`). The row's label names it, so it has no words of its own; a press and
/// `Space` switch it.
pub(super) fn check_box(label: &str, on: Option<bool>, m: &Metrics, theme: &Theme) -> Widget {
    let mut w = atlas_ui::widgets::checkbox(CHECK, m, label, on == Some(true));
    w.decl.children.clear();
    let mut style = LayoutStyle::row();
    fixed(&mut style, CHECK_SIDE);
    style.height = Len::Px(CHECK_SIDE);
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.justify = Justify::Center;
    }
    let mark = match on {
        Some(false) => return w.with_layout(style),
        Some(true) => (StudioIcon::Check, ColorRole::TextOnAccent),
        None => (StudioIcon::Minus, ColorRole::Text),
    };
    w.with_layout(style).child(crate::look::icon_in(
        "mark",
        mark.0,
        CHECK_MARK,
        theme.color(mark.1),
    ))
}

/// A value that a press opens a list of: what is chosen, at the start, and the chevron that says
/// there is a list.
pub(super) fn drop_button(id: &str, text: &str, theme: &Theme) -> Widget {
    let m = Metrics::default();
    let mut style = grow_style();
    style.padding = Edges::xy(Len::Px(8.0), Len::Px(0.0));
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(4.0);
    }
    let mut shown = LayoutStyle::for_kind(NodeKind::Label);
    shown.grow = 1.0;
    shown.basis = Len::Px(0.0);
    shown.min_width = Len::Px(0.0);
    let label = Widget::new(
        Decl::named("value", NodeKind::Label)
            .component(Component::Text)
            .text(text),
    )
    .with_layout(shown)
    .with_props(NodeProps::new().hit(HitMode::Pass));
    let chevron = crate::look::icon_in(
        "chevron",
        StudioIcon::ChevronDown,
        crate::look::ICON_LIST,
        theme.color(ColorRole::TextTertiary),
    );
    let style_of = atlas_ui::widgets::ButtonStyle::Secondary;
    atlas_ui::widgets::button(id, &m, style_of, "", None, None)
        .with_access(atlas_ui::widgets::Access::new(
            atlas_ui::widgets::Role::Button,
            text,
        ))
        .with_layout(style)
        .child(label)
        .child(chevron)
}

/// The track of a range field: the filled part, the thumb and the rest, their shares the
/// value's place between `min` and `max` (`frac`, 0 to 1). It takes the pointer and the arrows
/// itself (the inspector turns a press and a drag into one command).
pub(super) fn slider(frac: f64, accent: Rgba) -> Widget {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a share from 0 to 1 as a flex ratio"
    )]
    let frac = frac.clamp(0.0, 1.0) as f32;
    let mut track = grow_style();
    if let Container::Stack(s) = &mut track.container {
        s.align = Align::Center;
    }
    let bar = |name: &str, grow: f32, component: Component, colour: Option<Rgba>| {
        let mut s = LayoutStyle::column();
        s.grow = grow;
        s.basis = Len::Px(0.0);
        s.height = Len::Px(TRACK_H);
        let mut d = Decl::named(name, NodeKind::Panel).component(component);
        if let Some(c) = colour {
            d = d.overrides(StyleOverrides {
                bg: Some(c),
                border: Some(c),
                ..StyleOverrides::NONE
            });
        }
        Widget::new(d)
            .with_layout(s)
            .with_props(NodeProps::new().hit(HitMode::Pass))
    };
    let mut thumb = LayoutStyle::column();
    fixed(&mut thumb, THUMB);
    thumb.height = Len::Px(THUMB);
    let thumb = Widget::new(
        Decl::named("thumb", NodeKind::Panel)
            .component(Component::ScrollThumb)
            .overrides(StyleOverrides {
                bg: Some(accent),
                border: Some(accent),
                ..StyleOverrides::NONE
            }),
    )
    .with_layout(thumb)
    .with_props(NodeProps::new().hit(HitMode::Pass));
    // A plain surface around the bars: the track has no box of its own.
    Widget::new(Decl::named(SLIDER, NodeKind::Panel).component(Component::Text))
        .with_layout(track)
        .with_props(
            NodeProps::new()
                .hit(HitMode::Solid)
                .focusable(true)
                .takes_keys()
                .capture_on_press(),
        )
        .child(bar("fill", frac, Component::ProgressBar, Some(accent)))
        .child(thumb)
        .child(bar("rest", 1.0 - frac, Component::ProgressBar, None))
}

/// A `-` or `+` button beside a number: it takes or adds one step.
pub(super) fn stepper(name: &str, icon_of: StudioIcon, tip: &str, theme: &Theme) -> Widget {
    let m = atlas_ui::widgets::Metrics::default();
    let mut w = atlas_ui::widgets::icon_button(name, &m, icon_of.name(), tip, None);
    w.decl.children.clear();
    let mut style = LayoutStyle::row();
    fixed(&mut style, STEPPER_W);
    style.height = Len::Px(STEPPER_H);
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.justify = Justify::Center;
    }
    w.with_layout(style).child(crate::look::icon_in(
        "icon",
        icon_of,
        crate::look::ICON_LIST,
        theme.color(ColorRole::TextMuted),
    ))
}

/// The swatch colour of linear channels (shown in sRGB).
pub(super) fn swatch_color(channels: &[f64]) -> Rgba {
    srgb_color(&super::number::to_srgb(channels))
}

/// The colour of sRGB channels.
pub(super) fn srgb_color(channels: &[f64]) -> Rgba {
    let byte = |c: Option<&f64>| {
        let s = c.copied().unwrap_or(0.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0..=255 before the cast"
        )]
        let b = (s * 255.0).round().clamp(0.0, 255.0) as u8;
        b
    };
    Rgba::rgb(
        byte(channels.first()),
        byte(channels.get(1)),
        byte(channels.get(2)),
    )
}

/// The swatch of a colour row.
pub(super) fn swatch(channels: &[f64]) -> Widget {
    let mut s = LayoutStyle::column();
    fixed(&mut s, ROW_H - 6.0);
    s.height = Len::Px(ROW_H - 6.0);
    Widget::new(
        Decl::named(SWATCH, NodeKind::Panel)
            .component(Component::ColorSwatch)
            .overrides(StyleOverrides {
                bg: Some(swatch_color(channels)),
                ..StyleOverrides::NONE
            }),
    )
    .with_layout(s)
    .with_props(NodeProps::new().hit(HitMode::Solid))
}

/// A unit as a person reads it: the sign of the degree, as in the toolbar and the status bar.
pub(super) fn shown_unit(unit: &str) -> &str {
    if unit == "deg" {
        "\u{b0}"
    } else {
        unit
    }
}

/// The unit after a row's numbers.
pub(super) fn unit(text: &str) -> Widget {
    let mut style = LayoutStyle::for_kind(NodeKind::Label);
    style.shrink = 0.0;
    Widget::new(Decl::named(UNIT, NodeKind::Label).text(shown_unit(text))).with_layout(style)
}

/// `w` as wide as the unit column of the rows of a transform, so their boxes line up.
pub(super) fn unit_column(w: Widget) -> Widget {
    const UNIT_W: f32 = 28.0; // fixed: `m`, the wider of the two units, and the label's padding
    let mut style = LayoutStyle::for_kind(NodeKind::Label);
    fixed(&mut style, UNIT_W);
    w.with_layout(style)
}
