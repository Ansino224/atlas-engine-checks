//! The table of component specs: which colours, size class, radius and type each component of the
//! catalogue uses. [`crate::component::resolve`] turns a spec into concrete values.

use crate::component::{Boundary, Checks, Component};
use crate::theme::ColorRole;
use crate::tokens::{Elevation, FontFamily, Radius, Space, TypeStep, Weight};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    FilledAccent,
    FilledDanger,
    Outlined,
    Ghost,
    Field,
    Check,
    Row,
    Tab,
    DockTab,
    Surface,
    Track,
    Splitter,
    Thumb,
    Chip,
    Keycap,
    Bare,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Height {
    Control,
    Row,
    List,
    Group,
    Nav,
    Input,
    Auto,
    Thin(u8),
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "one flat record of independent yes/no style facts per component"
)]
pub(crate) struct Spec {
    pub(crate) kind: Kind,
    pub(crate) surface: ColorRole,
    pub(crate) fill: ColorRole,
    pub(crate) fg: ColorRole,
    pub(crate) checks: Checks,
    pub(crate) height: Height,
    pub(crate) pad_x: Space,
    pub(crate) pad_y: Space,
    pub(crate) radius: Radius,
    pub(crate) step: TypeStep,
    pub(crate) weight: Weight,
    pub(crate) family: FontFamily,
    pub(crate) tabular: bool,
    pub(crate) dashed: bool,
    pub(crate) divider: bool,
    pub(crate) square: bool,
    pub(crate) border: bool,
    pub(crate) elevation: Elevation,
}

pub(crate) const TEXT_EDGE: Checks = Checks {
    text: true,
    boundary: Boundary::Edge,
};
pub(crate) const TEXT_SOFT: Checks = Checks {
    text: true,
    boundary: Boundary::Soft,
};
pub(crate) const TEXT_FILL: Checks = Checks {
    text: true,
    boundary: Boundary::Fill,
};
pub(crate) const TEXT_ONLY: Checks = Checks {
    text: true,
    boundary: Boundary::None,
};
pub(crate) const EDGE_ONLY: Checks = Checks {
    text: false,
    boundary: Boundary::Edge,
};
pub(crate) const FILL_ONLY: Checks = Checks {
    text: false,
    boundary: Boundary::Fill,
};
pub(crate) const NOTHING: Checks = Checks {
    text: false,
    boundary: Boundary::None,
};

pub(crate) const fn base(kind: Kind) -> Spec {
    Spec {
        kind,
        surface: ColorRole::BgPanel,
        fill: ColorRole::BgPanel,
        fg: ColorRole::Text,
        checks: TEXT_ONLY,
        height: Height::Control,
        pad_x: Space::Md,
        pad_y: Space::Xs,
        radius: Radius::Md,
        step: TypeStep::Body,
        weight: Weight::Regular,
        family: FontFamily::Ui,
        tabular: false,
        dashed: false,
        divider: false,
        square: false,
        border: true,
        elevation: Elevation::Flat,
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one flat table is easier to audit than helper layers"
)]
pub(crate) const fn spec(component: Component) -> Spec {
    use Component as C;
    match component {
        C::ButtonPrimary => Spec {
            checks: TEXT_FILL,
            weight: Weight::Medium,
            ..base(Kind::FilledAccent)
        },
        C::ButtonDanger => Spec {
            checks: TEXT_FILL,
            weight: Weight::Medium,
            ..base(Kind::FilledDanger)
        },
        C::ButtonSecondary | C::ToggleButton => Spec {
            checks: TEXT_SOFT,
            fill: ColorRole::BgRaised,
            weight: Weight::Medium,
            ..base(Kind::Outlined)
        },
        C::ButtonGhost => Spec {
            border: false,
            ..base(Kind::Ghost)
        },
        C::ButtonIcon => Spec {
            border: false,
            square: true,
            pad_x: Space::Xs,
            ..base(Kind::Ghost)
        },
        C::Checkbox => Spec {
            checks: TEXT_EDGE,
            pad_x: Space::Sm,
            radius: Radius::Sm,
            ..base(Kind::Check)
        },
        C::Radio | C::Switch => Spec {
            checks: TEXT_EDGE,
            pad_x: Space::Sm,
            radius: Radius::Full,
            ..base(Kind::Check)
        },
        C::NumberField | C::VectorField => Spec {
            checks: TEXT_EDGE,
            pad_x: Space::Sm,
            tabular: true,
            ..base(Kind::Field)
        },
        C::TextField | C::SearchField | C::Dropdown | C::ComboBox => Spec {
            checks: TEXT_EDGE,
            pad_x: Space::Sm,
            ..base(Kind::Field)
        },
        C::ColorSwatch | C::CurveFrame => Spec {
            checks: EDGE_ONLY,
            height: Height::Auto,
            radius: Radius::Sm,
            ..base(Kind::Field)
        },
        C::Slider | C::RangeSlider => Spec {
            checks: EDGE_ONLY,
            radius: Radius::Full,
            ..base(Kind::Track)
        },
        C::ProgressBar => Spec {
            checks: EDGE_ONLY,
            height: Height::Thin(6),
            radius: Radius::Full,
            ..base(Kind::Track)
        },
        C::Spinner => Spec {
            checks: NOTHING,
            height: Height::Auto,
            border: false,
            ..base(Kind::Track)
        },
        C::Splitter => Spec {
            checks: NOTHING,
            height: Height::Thin(4),
            radius: Radius::None,
            border: false,
            ..base(Kind::Splitter)
        },
        C::ScrollThumb => Spec {
            checks: FILL_ONLY,
            height: Height::Thin(8),
            radius: Radius::Full,
            border: false,
            ..base(Kind::Thumb)
        },
        C::MenuItem => Spec {
            surface: ColorRole::BgOverlay,
            fill: ColorRole::BgOverlay,
            height: Height::Row,
            border: false,
            ..base(Kind::Row)
        },
        C::TreeRow => Spec {
            height: Height::Row,
            pad_x: Space::Sm,
            radius: Radius::None,
            ..base(Kind::Row)
        },
        C::PropertyRow => Spec {
            height: Height::Row,
            pad_x: Space::Sm,
            radius: Radius::None,
            border: false,
            ..base(Kind::Row)
        },
        C::TableRow => Spec {
            height: Height::Row,
            pad_x: Space::Sm,
            radius: Radius::None,
            border: false,
            divider: true,
            ..base(Kind::Row)
        },
        C::GroupHeader => Spec {
            fill: ColorRole::BgBand,
            height: Height::Group,
            radius: Radius::None,
            weight: Weight::Medium,
            border: false,
            ..base(Kind::Row)
        },
        C::ListRow => Spec {
            height: Height::List,
            radius: Radius::None,
            border: false,
            divider: true,
            ..base(Kind::Row)
        },
        C::PaletteRow => Spec {
            surface: ColorRole::BgOverlay,
            fill: ColorRole::BgOverlay,
            height: Height::List,
            pad_x: Space::Sm,
            radius: Radius::Lg,
            border: false,
            ..base(Kind::Row)
        },
        C::SidebarItem => Spec {
            surface: ColorRole::BgApp,
            fill: ColorRole::BgApp,
            fg: ColorRole::TextMuted,
            height: Height::Nav,
            pad_x: Space::Sm,
            radius: Radius::Lg,
            weight: Weight::Medium,
            border: false,
            ..base(Kind::Row)
        },
        C::PaletteInput => Spec {
            surface: ColorRole::BgOverlay,
            fill: ColorRole::BgOverlay,
            height: Height::Input,
            pad_x: Space::Lg,
            radius: Radius::None,
            step: TypeStep::Title,
            border: false,
            ..base(Kind::Bare)
        },
        C::Keycap => Spec {
            surface: ColorRole::BgOverlay,
            fill: ColorRole::BgKeycap,
            fg: ColorRole::TextMuted,
            checks: TEXT_SOFT,
            height: Height::Thin(18),
            pad_x: Space::Xs,
            radius: Radius::Sm,
            step: TypeStep::Caption,
            weight: Weight::Medium,
            square: true,
            family: FontFamily::Mono,
            tabular: true,
            ..base(Kind::Keycap)
        },
        C::FilterChip => Spec {
            fg: ColorRole::TextMuted,
            checks: TEXT_SOFT,
            height: Height::Row,
            pad_x: Space::Sm,
            dashed: true,
            ..base(Kind::Chip)
        },
        C::Breadcrumb => Spec {
            height: Height::Row,
            pad_x: Space::Sm,
            radius: Radius::Sm,
            border: false,
            ..base(Kind::Row)
        },
        C::Tab => Spec {
            surface: ColorRole::BgApp,
            radius: Radius::None,
            ..base(Kind::Tab)
        },
        C::DockTab => Spec {
            radius: Radius::Lg,
            weight: Weight::Medium,
            border: false,
            ..base(Kind::DockTab)
        },
        C::Tag => Spec {
            checks: TEXT_SOFT,
            fill: ColorRole::BgRaised,
            height: Height::Row,
            pad_x: Space::Sm,
            radius: Radius::Sm,
            ..base(Kind::Chip)
        },
        C::Badge => Spec {
            fill: ColorRole::BgKeycap,
            fg: ColorRole::TextMuted,
            height: Height::Auto,
            pad_x: Space::Xs,
            pad_y: Space::Hair,
            radius: Radius::Full,
            step: TypeStep::Caption,
            weight: Weight::Medium,
            border: false,
            family: FontFamily::Mono,
            tabular: true,
            ..base(Kind::Keycap)
        },
        C::MenuBar => Spec {
            surface: ColorRole::BgApp,
            fill: ColorRole::BgApp,
            pad_x: Space::Xs,
            radius: Radius::None,
            border: false,
            ..base(Kind::Surface)
        },
        C::ContextMenu | C::Submenu => Spec {
            fill: ColorRole::BgOverlay,
            height: Height::Auto,
            pad_x: Space::Xs,
            radius: Radius::Xl,
            elevation: Elevation::Menu,
            ..base(Kind::Surface)
        },
        C::Popover | C::ColorPicker => Spec {
            fill: ColorRole::BgOverlay,
            height: Height::Auto,
            radius: Radius::Xl,
            elevation: Elevation::Menu,
            ..base(Kind::Surface)
        },
        C::Tooltip => Spec {
            fill: ColorRole::BgOverlay,
            height: Height::Auto,
            pad_x: Space::Sm,
            radius: Radius::Lg,
            elevation: Elevation::Menu,
            ..base(Kind::Surface)
        },
        C::Dialog => Spec {
            fill: ColorRole::BgOverlay,
            height: Height::Auto,
            pad_x: Space::Lg,
            pad_y: Space::Lg,
            radius: Radius::X2l,
            elevation: Elevation::Dialog,
            ..base(Kind::Surface)
        },
        C::CommandPalette => Spec {
            fill: ColorRole::BgOverlay,
            height: Height::Auto,
            pad_x: Space::None,
            radius: Radius::X2l,
            elevation: Elevation::Dialog,
            ..base(Kind::Surface)
        },
        C::SectionLabel => Spec {
            fg: ColorRole::TextTertiary,
            height: Height::Auto,
            pad_x: Space::Sm,
            radius: Radius::None,
            step: TypeStep::Caption,
            weight: Weight::Medium,
            border: false,
            ..base(Kind::Surface)
        },
        C::Toast => Spec {
            fill: ColorRole::BgOverlay,
            height: Height::Auto,
            radius: Radius::Xl,
            elevation: Elevation::Toast,
            ..base(Kind::Surface)
        },
        C::TableHeader => Spec {
            fill: ColorRole::BgBand,
            fg: ColorRole::TextMuted,
            height: Height::Row,
            pad_x: Space::Sm,
            radius: Radius::None,
            step: TypeStep::Caption,
            weight: Weight::Medium,
            ..base(Kind::Surface)
        },
        C::Toolbar => Spec {
            pad_x: Space::Xs,
            radius: Radius::None,
            ..base(Kind::Surface)
        },
        C::StatusBar => Spec {
            surface: ColorRole::BgApp,
            fill: ColorRole::BgApp,
            height: Height::Row,
            pad_x: Space::Sm,
            radius: Radius::None,
            step: TypeStep::Caption,
            tabular: true,
            ..base(Kind::Surface)
        },
        C::EmptyState => Spec {
            fg: ColorRole::TextMuted,
            height: Height::Auto,
            pad_x: Space::Xl,
            pad_y: Space::Xl,
            radius: Radius::None,
            step: TypeStep::Subtitle,
            border: false,
            ..base(Kind::Surface)
        },
        C::Panel => Spec {
            height: Height::Auto,
            pad_x: Space::Sm,
            pad_y: Space::Sm,
            radius: Radius::None,
            ..base(Kind::Surface)
        },
        // A stack of the dock as a card on the app tone (the approved canvas): the panel's
        // fill, a hairline edge, the panel radius; flat, like every panel.
        C::DockPanel => Spec {
            height: Height::Auto,
            pad_x: Space::None,
            pad_y: Space::None,
            radius: Radius::Xl,
            ..base(Kind::Surface)
        },
        // Running text in a tool: label size, primary tone, no room of its own.
        C::Text => Spec {
            height: Height::Auto,
            pad_x: Space::None,
            pad_y: Space::None,
            radius: Radius::None,
            step: TypeStep::Label,
            border: false,
            ..base(Kind::Surface)
        },
        // The name of a value in a property row: label size, secondary tone.
        C::FieldLabel => Spec {
            fg: ColorRole::TextMuted,
            height: Height::Auto,
            pad_x: Space::None,
            pad_y: Space::None,
            radius: Radius::None,
            step: TypeStep::Label,
            border: false,
            ..base(Kind::Surface)
        },
        // A number or an id inside a field: label size, primary tone, the mono face with
        // tabular figures (studio-visual-language 6.1).
        C::MonoText => Spec {
            height: Height::Auto,
            pad_x: Space::None,
            pad_y: Space::None,
            radius: Radius::None,
            step: TypeStep::Label,
            border: false,
            family: FontFamily::Mono,
            tabular: true,
            ..base(Kind::Surface)
        },
        // The value inside a text field: body step, primary tone, on the field's fill; the hint
        // of an empty field takes `text_tertiary` through the `PLACEHOLDER` flag.
        C::FieldText => Spec {
            surface: ColorRole::BgInput,
            fill: ColorRole::BgInput,
            height: Height::Auto,
            pad_x: Space::None,
            pad_y: Space::None,
            radius: Radius::None,
            border: false,
            ..base(Kind::Surface)
        },
        C::ErrorText => Spec {
            fg: ColorRole::TextDanger,
            height: Height::Auto,
            pad_x: Space::None,
            pad_y: Space::None,
            radius: Radius::None,
            step: TypeStep::Caption,
            border: false,
            ..base(Kind::Surface)
        },
    }
}
