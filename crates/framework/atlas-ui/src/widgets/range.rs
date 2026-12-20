//! Widgets over a range: the slider and the scroll bar. Both place their parts with flex
//! ratios (a spacer, the thumb, a spacer), so the layout engine does the arithmetic and the
//! driver only sets the ratios.

use atlas_ui_style::Component;

use super::spec::{fixed, stack, Access, Behavior, Metrics, Role, Widget};
use crate::input::{HitMode, NodeProps};
use crate::layout::{Align, Axis, LayoutStyle, Len};
use crate::{Decl, NodeKind};

/// The value a slider takes for a raw value: inside `min` and `max`, on the grid `min + k * step`
/// (a step of zero or less, or one that is not a number, means no grid). Not a number gives `min`;
/// infinity gives the nearest end.
#[must_use]
pub fn snap(value: f64, min: f64, max: f64, step: f64) -> f64 {
    let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
    if value.is_nan() {
        return lo;
    }
    let v = value.clamp(lo, hi);
    if !(step.is_finite() && step > 0.0) {
        return v;
    }
    let last = ((hi - lo) / step).floor();
    let k = ((v - lo) / step).round().min(last);
    (lo + k * step).clamp(lo, hi)
}

/// The share of the way from `min` to `max` a value is at, zero to one.
#[must_use]
pub fn fraction(value: f64, min: f64, max: f64) -> f64 {
    if max > min {
        ((value - min) / (max - min)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

pub(crate) fn slider_layout(frac: f64) -> [LayoutStyle; 2] {
    let mut before = LayoutStyle::column();
    before.grow = frac as f32;
    before.basis = Len::Px(0.0);
    before.shrink = 1.0;
    let mut after = before.clone();
    after.grow = (1.0 - frac) as f32;
    [before, after]
}

/// A slider. `value` is snapped to the grid; keyboard and pointer change it through the driver.
#[must_use]
pub fn slider(
    name: &str,
    metrics: &Metrics,
    name_key: &str,
    value: f64,
    range: [f64; 2],
    step: f64,
) -> Widget {
    let [min, max] = range;
    let value = snap(value, min, max, step);
    let decl = Decl::named(name, NodeKind::Panel)
        .component(Component::Slider)
        .child(Decl::named("fill", NodeKind::Panel).component(Component::ButtonPrimary))
        .child(Decl::named("thumb", NodeKind::Panel).component(Component::ScrollThumb))
        .child(Decl::named("rest", NodeKind::Panel).component(Component::ProgressBar));
    let mut widget = Widget::new(decl);
    let mut access = Access::new(Role::Slider, name_key);
    access.value = Some(value);
    access.range = Some([min, max]);
    let mut layout = stack(Axis::Row, 0.0, Align::Center);
    layout.height = Len::Px(metrics.control);
    layout.shrink = 0.0;
    let root = widget.root();
    root.layout = Some(layout);
    root.props = Some(NodeProps::new().focusable(true).capture_on_press());
    root.behavior = Some(Behavior::Slider { min, max, step });
    root.access = Some(access);
    let [mut fill, mut rest] = slider_layout(fraction(value, min, max));
    fill.height = Len::Px(metrics.gap);
    rest.height = Len::Px(metrics.gap);
    let thumb = fixed(LayoutStyle::column(), metrics.bar + 4.0, metrics.bar + 4.0);
    widget.part("fill", fill, pass());
    widget.part("thumb", thumb, pass());
    widget.part("rest", rest, pass());
    widget
}

fn pass() -> NodeProps {
    NodeProps::new().hit(HitMode::Pass)
}

/// The flex ratios of a scroll bar: the space before the thumb, the thumb and the space after
/// it are the offset, the viewport and the rest of the content, so the thumb has the share of
/// the track that the viewport has of the content.
pub(crate) fn thumb_layout(
    axis: Axis,
    content: f32,
    viewport: f32,
    offset: f32,
    bar: f32,
) -> [LayoutStyle; 3] {
    let content = content.max(viewport).max(f32::EPSILON);
    let offset = offset.clamp(0.0, content - viewport);
    let rest = (content - viewport - offset).max(0.0);
    let part = |grow: f32| {
        let mut s = LayoutStyle::column();
        s.grow = grow;
        s.basis = Len::Px(0.0);
        s.shrink = 1.0;
        match axis {
            Axis::Column => s.width = Len::Px(bar),
            Axis::Row => s.height = Len::Px(bar),
        }
        s
    };
    [part(offset), part(viewport), part(rest)]
}

/// A scroll bar along `axis`: a track with a thumb. Link it to a scroll node with
/// `Widgets::attach_scroll`; the driver sizes and places the thumb from the scroll state.
#[must_use]
pub fn scroll_bar(name: &str, metrics: &Metrics, axis: Axis) -> Widget {
    let decl = Decl::named(name, NodeKind::Panel)
        .component(Component::ProgressBar)
        .child(Decl::named("before", NodeKind::Panel))
        .child(Decl::named("thumb", NodeKind::Panel).component(Component::ScrollThumb))
        .child(Decl::named("after", NodeKind::Panel));
    let mut widget = Widget::new(decl);
    let mut layout = stack(axis, 0.0, Align::Stretch);
    match axis {
        Axis::Column => layout.width = Len::Px(metrics.bar),
        Axis::Row => layout.height = Len::Px(metrics.bar),
    }
    layout.shrink = 0.0;
    let mut access = Access::new(Role::ScrollBar, name);
    access.value = Some(0.0);
    let root = widget.root();
    root.layout = Some(layout);
    root.props = Some(NodeProps::new());
    root.behavior = Some(Behavior::ScrollBar { axis });
    root.access = Some(access);
    let [before, thumb, after] = thumb_layout(axis, 1.0, 1.0, 0.0, metrics.bar);
    widget.part("before", before, pass());
    widget.part("thumb", thumb, NodeProps::new().capture_on_press());
    widget.part("after", after, pass());
    widget
}
