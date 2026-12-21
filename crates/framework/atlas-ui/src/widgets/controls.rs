//! The simple controls: button family, toggle button, check box, switch, radio group, separator,
//! label, icon and progress bar. Each function returns a [`Widget`]: a declaration subtree plus
//! the data the driver and the router need. Texts are localisation keys; colours and sizes come
//! from the style components and the density [`Metrics`].

use atlas_reflect::Value;
use atlas_ui_style::Component;

use super::spec::{fixed, stack, Access, Behavior, Metrics, Role, Widget};
use crate::input::{HitMode, NodeProps};
use crate::layout::{Align, Axis, LayoutStyle, Len};
use crate::{Decl, NodeKind};

/// How a button looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonStyle {
    /// The main action.
    Primary,
    /// The usual button.
    Secondary,
    /// No frame until hovered.
    Ghost,
    /// An action that destroys something.
    Danger,
}

impl ButtonStyle {
    fn component(self) -> Component {
        match self {
            Self::Primary => Component::ButtonPrimary,
            Self::Secondary => Component::ButtonSecondary,
            Self::Ghost => Component::ButtonGhost,
            Self::Danger => Component::ButtonDanger,
        }
    }
}

/// A command a widget runs: the id and the arguments.
pub type CommandCall<'a> = (&'a str, Value);

/// One choice of a radio group or one tab.
#[derive(Clone, Copy, Debug)]
pub struct Choice<'a> {
    /// The stable id (the local key).
    pub id: &'a str,
    /// The localisation key of the name.
    pub name_key: &'a str,
}

fn press_props(command: Option<&CommandCall<'_>>) -> NodeProps {
    let p = NodeProps::new();
    match command {
        Some((id, _)) => p.command(*id),
        None => p,
    }
}

fn with_command(mut w: Widget, command: Option<CommandCall<'_>>) -> Widget {
    if let Some((id, args)) = command {
        w.root().command = Some((id.to_owned(), args));
    }
    w
}

fn icon_node(icon: &str) -> Decl {
    Decl::named("icon", NodeKind::Image).text(icon)
}

/// A button with a title key and an optional icon; it runs `command` when pressed.
#[must_use]
pub fn button(
    name: &str,
    m: &Metrics,
    style: ButtonStyle,
    title_key: &str,
    icon: Option<&str>,
    command: Option<CommandCall<'_>>,
) -> Widget {
    let mut decl = Decl::named(name, NodeKind::Button)
        .component(style.component())
        .text(title_key);
    if let Some(i) = icon {
        decl = decl.child(icon_node(i));
    }
    let props = press_props(command.as_ref());
    let mut w = Widget::new(decl);
    let mut layout = stack(Axis::Row, m.gap, Align::Center);
    layout.min_height = Len::Px(m.control);
    layout.min_width = Len::Px(m.control);
    // A text button is as wide as its text; an icon is a child that sizes it.
    layout.measured = icon.is_none();
    let root = w.root();
    root.layout = Some(layout);
    root.props = Some(props);
    root.behavior = Some(Behavior::Press);
    root.access = Some(Access::new(Role::Button, title_key));
    with_command(w, command)
}

/// A square button that shows an icon only; the name key is what a screen reader says.
#[must_use]
pub fn icon_button(
    name: &str,
    m: &Metrics,
    icon: &str,
    name_key: &str,
    command: Option<CommandCall<'_>>,
) -> Widget {
    let decl = Decl::named(name, NodeKind::Button)
        .component(Component::ButtonIcon)
        .child(icon_node(icon));
    let props = press_props(command.as_ref());
    let mut w = Widget::new(decl);
    let root = w.root();
    root.layout = Some(fixed(
        stack(Axis::Row, 0.0, Align::Center),
        m.control,
        m.control,
    ));
    root.props = Some(props);
    root.behavior = Some(Behavior::Press);
    root.access = Some(Access::new(Role::Button, name_key));
    with_command(w, command)
}

fn checkable(
    name: &str,
    m: &Metrics,
    component: Component,
    role: Role,
    behavior: Behavior,
    name_key: &str,
    checked: bool,
) -> Widget {
    let decl = Decl::named(name, NodeKind::Button)
        .component(component)
        .child(Decl::named("label", NodeKind::Label).text(name_key));
    let mut w = Widget::new(decl);
    let mut layout = stack(Axis::Row, m.gap, Align::Center);
    layout.min_height = Len::Px(m.control);
    layout.min_width = Len::Px(m.control);
    let mut access = Access::new(role, name_key);
    access.checked = Some(checked);
    let root = w.root();
    root.layout = Some(layout);
    root.props = Some(NodeProps::new());
    root.behavior = Some(behavior);
    root.access = Some(access);
    w
}

/// A button that stays pressed: `checked` is its state.
#[must_use]
pub fn toggle_button(name: &str, m: &Metrics, name_key: &str, checked: bool) -> Widget {
    let mut w = checkable(
        name,
        m,
        Component::ToggleButton,
        Role::ToggleButton,
        Behavior::Toggle,
        name_key,
        checked,
    );
    w.decl.children.clear();
    name_key.clone_into(&mut w.decl.text);
    w
}

/// A check box with a label.
#[must_use]
pub fn checkbox(name: &str, m: &Metrics, name_key: &str, checked: bool) -> Widget {
    checkable(
        name,
        m,
        Component::Checkbox,
        Role::Checkbox,
        Behavior::Toggle,
        name_key,
        checked,
    )
}

/// A switch with a label.
#[must_use]
pub fn switch(name: &str, m: &Metrics, name_key: &str, on: bool) -> Widget {
    checkable(
        name,
        m,
        Component::Switch,
        Role::Switch,
        Behavior::Toggle,
        name_key,
        on,
    )
}

/// A group of radio choices; exactly one is checked, and only it is a tab stop.
#[must_use]
pub fn radio_group(
    name: &str,
    m: &Metrics,
    name_key: &str,
    choices: &[Choice<'_>],
    selected: usize,
) -> Widget {
    let mut group = Widget::new(Decl::named(name, NodeKind::Container));
    let root = group.root();
    root.layout = Some(stack(Axis::Column, m.gap, Align::Start));
    root.behavior = Some(Behavior::RadioGroup);
    root.access = Some(Access::new(Role::RadioGroup, name_key));
    for (i, c) in choices.iter().enumerate() {
        let mut radio = checkable(
            c.id,
            m,
            Component::Radio,
            Role::Radio,
            Behavior::Radio,
            c.name_key,
            i == selected,
        );
        radio.root().props = Some(NodeProps::new().tab_index(if i == selected { 0 } else { -1 }));
        group = group.child(radio);
    }
    group
}

/// A line between groups, one pixel thick; it takes no focus and no hits.
#[must_use]
pub fn separator(name: &str, axis: Axis) -> Widget {
    let mut w = Widget::new(Decl::named(name, NodeKind::Panel).component(Component::Splitter));
    let mut layout = LayoutStyle::column();
    match axis {
        Axis::Row => layout.height = Len::Px(1.0),
        Axis::Column => layout.width = Len::Px(1.0),
    }
    layout.shrink = 0.0;
    let root = w.root();
    root.layout = Some(layout);
    root.props = Some(NodeProps::new().hit(HitMode::Pass));
    root.access = Some(Access::new(Role::Separator, ""));
    w
}

/// A text label; `text_key` is a localisation key.
#[must_use]
pub fn label(name: &str, text_key: &str) -> Widget {
    let mut w = Widget::new(Decl::named(name, NodeKind::Label).text(text_key));
    w.root().access = Some(Access::new(Role::Label, text_key));
    w
}

/// An icon by name; the name key is what a screen reader says (empty: decorative).
#[must_use]
pub fn icon(name: &str, m: &Metrics, icon: &str, name_key: &str) -> Widget {
    let mut w = Widget::new(Decl::named(name, NodeKind::Image).text(icon));
    let root = w.root();
    root.layout = Some(fixed(LayoutStyle::column(), m.bar + 8.0, m.bar + 8.0));
    root.props = Some(NodeProps::new().hit(HitMode::Pass));
    root.access = Some(Access::new(Role::Icon, name_key));
    w
}

/// A progress bar: `value` is clamped to zero to one.
#[must_use]
pub fn progress(name: &str, m: &Metrics, name_key: &str, value: f64) -> Widget {
    let value = if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let decl = Decl::named(name, NodeKind::Panel)
        .component(Component::ProgressBar)
        .child(Decl::named("fill", NodeKind::Panel).component(Component::ButtonPrimary));
    let mut w = Widget::new(decl);
    let mut layout = LayoutStyle::row();
    layout.height = Len::Px(m.gap + 2.0);
    layout.shrink = 0.0;
    let mut access = Access::new(Role::ProgressBar, name_key);
    access.value = Some(value);
    access.range = Some([0.0, 1.0]);
    let root = w.root();
    root.layout = Some(layout);
    root.props = Some(NodeProps::new().hit(HitMode::Pass));
    root.access = Some(access);
    let mut fill = LayoutStyle::column();
    fill.width = Len::Pct(value as f32);
    fill.height = Len::Pct(1.0);
    fill.shrink = 0.0;
    let f = w.at(&["fill"]);
    f.layout = Some(fill);
    f.props = Some(NodeProps::new().hit(HitMode::Pass));
    w
}
