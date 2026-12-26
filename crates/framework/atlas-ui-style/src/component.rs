//! Component styles: [`resolve`] maps (component, state, theme, density) to concrete values.
//!
//! The mapping is a pure function over small `Copy` data, so it allocates nothing and can run
//! for every visible widget every frame; hosts normally cache the result per (component, state)
//! and re-resolve only when the theme or density changes.

use crate::color::Rgba;
use crate::spec::{spec, Height, Kind, Spec};
use crate::theme::{ColorRole, Theme, ThemeKind};
use crate::tokens::{Density, Elevation, FontFamily, Space, State};

macro_rules! components {
    ($($variant:ident = $name:literal;)+) => {
        /// A kind of control or surface in the catalogue.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Component {
            $(#[doc = concat!("`", $name, "`")] $variant,)+
        }

        impl Component {
            /// Every component in catalogue order.
            pub const ALL: [Self; components!(@count $($variant)+)] = [$(Self::$variant,)+];

            /// Stable name used in documents, styles and the gallery.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $name,)+ }
            }

            /// The component with this name.
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)+ _ => None }
            }
        }
    };
    (@count) => { 0 };
    (@count $head:ident $($tail:ident)*) => { 1 + components!(@count $($tail)*) };
}

components! {
    ButtonPrimary = "button_primary";
    ButtonSecondary = "button_secondary";
    ButtonGhost = "button_ghost";
    ButtonDanger = "button_danger";
    ButtonIcon = "button_icon";
    ToggleButton = "toggle_button";
    Checkbox = "checkbox";
    Radio = "radio";
    Switch = "switch";
    TextField = "text_field";
    NumberField = "number_field";
    SearchField = "search_field";
    VectorField = "vector_field";
    Slider = "slider";
    RangeSlider = "range_slider";
    Dropdown = "dropdown";
    ComboBox = "combo_box";
    MenuBar = "menu_bar";
    ContextMenu = "context_menu";
    Submenu = "submenu";
    MenuItem = "menu_item";
    Tab = "tab";
    DockTab = "dock_tab";
    TreeRow = "tree_row";
    TableHeader = "table_header";
    TableRow = "table_row";
    PropertyRow = "property_row";
    ColorSwatch = "color_swatch";
    CurveFrame = "curve_frame";
    Tag = "tag";
    Badge = "badge";
    Tooltip = "tooltip";
    Popover = "popover";
    ColorPicker = "color_picker";
    Dialog = "dialog";
    Toast = "toast";
    ProgressBar = "progress_bar";
    Spinner = "spinner";
    Splitter = "splitter";
    ScrollThumb = "scroll_thumb";
    Toolbar = "toolbar";
    Breadcrumb = "breadcrumb";
    StatusBar = "status_bar";
    EmptyState = "empty_state";
    Panel = "panel";
    ErrorText = "error_text";
    Keycap = "keycap";
    FilterChip = "filter_chip";
    GroupHeader = "group_header";
    ListRow = "list_row";
    PaletteRow = "palette_row";
    PaletteInput = "palette_input";
    CommandPalette = "command_palette";
    SidebarItem = "sidebar_item";
    SectionLabel = "section_label";
    Text = "text";
    FieldLabel = "field_label";
    MonoText = "mono_text";
    FieldText = "field_text";
    DockPanel = "dock_panel";
}

/// Several facts about a widget at once; [`StateFlags::state`] picks the one to draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StateFlags(u8);

impl StateFlags {
    /// Nothing set: the widget is at rest.
    pub const NONE: Self = Self(0);
    /// The pointer is over the widget.
    pub const HOVER: Self = Self(1);
    /// The widget is being pressed.
    pub const PRESSED: Self = Self(2);
    /// The widget has keyboard focus.
    pub const FOCUSED: Self = Self(4);
    /// The widget cannot be used.
    pub const DISABLED: Self = Self(8);
    /// The widget is selected or checked.
    pub const SELECTED: Self = Self(16);
    /// The widget holds an invalid value.
    pub const ERROR: Self = Self(32);
    /// The widget waits for a result.
    pub const LOADING: Self = Self(64);
    /// The text of an empty field shows its hint in place of a value: it takes the hint's
    /// tone (`text_tertiary`) in any state but disabled.
    pub const PLACEHOLDER: Self = Self(128);

    /// These flags plus the ones in `other`.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// These flags without the ones in `other`.
    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// True when every flag of `other` is set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The state to draw. Precedence: disabled, loading, error, pressed, selected, focused,
    /// hover, rest. Focus is drawn as a ring on top of any state; see [`resolve_flags`].
    #[must_use]
    pub const fn state(self) -> State {
        if self.contains(Self::DISABLED) {
            State::Disabled
        } else if self.contains(Self::LOADING) {
            State::Loading
        } else if self.contains(Self::ERROR) {
            State::Error
        } else if self.contains(Self::PRESSED) {
            State::Pressed
        } else if self.contains(Self::SELECTED) {
            State::Selected
        } else if self.contains(Self::FOCUSED) {
            State::Focused
        } else if self.contains(Self::HOVER) {
            State::Hover
        } else {
            State::Rest
        }
    }
}

/// Everything a renderer needs to draw one component in one state. Lengths are logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StyleValues {
    /// Text and glyph colour.
    pub fg: Rgba,
    /// Fill colour, opaque (a transparent control shows its surface here).
    pub bg: Rgba,
    /// Edge colour.
    pub border: Rgba,
    /// The surface the component sits on.
    pub surface: Rgba,
    /// Focus ring colour.
    pub focus_ring: Rgba,
    /// Edge width, 0 for none.
    pub border_width: u8,
    /// Focus ring width, 0 when the component is not focused.
    pub focus_ring_width: u8,
    /// Gap between the component edge and the focus ring.
    pub focus_ring_offset: u8,
    /// Horizontal padding.
    pub pad_x: u8,
    /// Vertical padding.
    pub pad_y: u8,
    /// Gap between children (icon and label).
    pub gap: u8,
    /// Corner radius, 255 for fully round.
    pub radius: u8,
    /// Minimum width, 0 when unconstrained.
    pub min_width: u8,
    /// Minimum height (the click target).
    pub min_height: u8,
    /// Font size.
    pub font_size: u8,
    /// Line height.
    pub line_height: u8,
    /// Font weight: 400 regular, 500 medium or 600 semibold.
    pub font_weight: u16,
    /// The font family: the interface face or the monospace face.
    pub font_family: FontFamily,
    /// Letter spacing in thousandths of an em.
    pub letter_spacing_milli: i8,
    /// Whether tabular numerals are on (numbers that line up in columns).
    pub tabular: bool,
    /// The dashed edge of an add-filter chip.
    pub border_dashed: bool,
    /// The colour of the hairline divider under a row (the `border` role).
    pub divider: Rgba,
    /// Width of the divider under the component, 0 for none.
    pub divider_width: u8,
    /// Icon size.
    pub icon_size: u8,
    /// Opacity of the whole component in percent.
    pub opacity_pct: u8,
    /// Shadow level.
    pub elevation: Elevation,
    /// Whether a spinner should show.
    pub busy: bool,
}

/// What a colour pair of a component promises (see [`crate::audit_theme`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    /// Nothing to see apart from its text.
    None,
    /// The edge must reach the UI contrast against the surface.
    Edge,
    /// The fill must reach the UI contrast against the surface.
    Fill,
    /// The edge must reach the soft minimum: a control that its label identifies (a button, a
    /// chip, a keycap) needs an edge that is seen without looking for it, not a 3:1 line.
    Soft,
}

/// The contrast promises of a component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checks {
    /// Whether `fg` is text or a glyph that must reach the text contrast against `bg`.
    pub text: bool,
    /// What must be visible against the surface.
    pub boundary: Boundary,
}

/// The role of the surface a component is drawn on.
#[must_use]
pub const fn surface_role(component: Component) -> ColorRole {
    spec(component).surface
}

/// The contrast promises of a component.
#[must_use]
pub const fn checks(component: Component) -> Checks {
    spec(component).checks
}

/// The text role of a component that is quiet at rest and primary when it is pointed at,
/// pressed or selected.
const fn rest_or_text(state: State, rest: ColorRole) -> ColorRole {
    match state {
        State::Rest | State::Focused | State::Loading => rest,
        _ => ColorRole::Text,
    }
}

/// Whether a component is in the colour set of `state` (some states look like rest).
#[expect(
    clippy::too_many_lines,
    reason = "one match per state reads better than helper functions"
)]
fn colors(kind: Kind, s: &Spec, state: State, theme: &Theme) -> (Rgba, Rgba, Rgba) {
    use ColorRole as R;
    let c = |role: R| theme.color(role);
    let surface = c(s.surface);
    let disabled_fill = match kind {
        Kind::Field | Kind::Check => R::BgApp,
        Kind::FilledAccent | Kind::FilledDanger | Kind::Outlined | Kind::Chip => R::BgRaised,
        _ => s.surface,
    };
    if state == State::Disabled {
        return match kind {
            Kind::Surface => (c(R::TextDisabled), c(s.fill), c(R::Border)),
            Kind::Track | Kind::Splitter | Kind::Thumb => (c(R::Border), surface, c(R::Border)),
            _ => (c(R::TextDisabled), c(disabled_fill), c(R::Border)),
        };
    }
    let (fg, bg, border) = match kind {
        Kind::FilledAccent | Kind::FilledDanger => {
            let (rest, hover, pressed, on) = if kind == Kind::FilledAccent {
                (R::Accent, R::AccentHover, R::AccentPressed, R::TextOnAccent)
            } else {
                (R::Danger, R::DangerHover, R::DangerPressed, R::TextOnDanger)
            };
            let fill = match state {
                State::Hover => hover,
                State::Pressed => pressed,
                State::Error if kind == Kind::FilledAccent => R::Danger,
                _ => rest,
            };
            let on = if fill == R::Danger {
                R::TextOnDanger
            } else {
                on
            };
            (c(on), c(fill), c(fill))
        }
        Kind::Outlined | Kind::Chip => {
            let (bg, border) = match state {
                State::Hover => (R::BgHover, R::BorderStrong),
                State::Pressed => (R::BgPressed, R::BorderStrong),
                State::Selected => (R::BgSelected, R::Accent),
                State::Error => (s.fill, R::Danger),
                _ => (s.fill, R::BorderStrong),
            };
            (c(rest_or_text(state, s.fg)), c(bg), c(border))
        }
        Kind::Keycap => (c(s.fg), c(s.fill), c(R::BorderStrong)),
        Kind::Bare => (c(s.fg), c(s.fill), c(s.fill)),
        Kind::Ghost | Kind::Row => {
            let bg = match state {
                State::Hover => R::BgHover,
                State::Pressed => R::BgPressed,
                State::Selected => R::BgSelected,
                _ => s.fill,
            };
            let fg = if state == State::Error {
                R::TextDanger
            } else {
                rest_or_text(state, s.fg)
            };
            // A row that draws an edge shows the selection with the accent (the one accent of
            // the interface); the other states keep the edge the colour of the fill.
            let edge = if s.border && state == State::Selected {
                c(R::Accent)
            } else {
                c(bg)
            };
            (c(fg), c(bg), edge)
        }
        Kind::Field => {
            let border = match state {
                State::Hover => R::TextMuted,
                State::Pressed | State::Focused | State::Selected => R::Accent,
                State::Error => R::Danger,
                _ => R::BorderControl,
            };
            (c(R::Text), c(R::BgInput), c(border))
        }
        Kind::Check => match state {
            State::Selected => (c(R::TextOnAccent), c(R::Accent), c(R::Accent)),
            State::Hover => (c(R::Text), c(R::BgHover), c(R::BorderControl)),
            State::Pressed => (c(R::Text), c(R::BgPressed), c(R::BorderControl)),
            State::Error => (c(R::Text), c(R::BgInput), c(R::Danger)),
            _ => (c(R::Text), c(R::BgInput), c(R::BorderControl)),
        },
        // The tab of a dock stack, a pill in the panel's header (the approved canvas): every
        // stack has an active tab, so the accent is left to the selection and the focus; the
        // active tab is filled with the raised tone, the others are text on the panel.
        Kind::DockTab => match state {
            State::Selected => (c(R::Text), c(R::BgRaised), c(R::BgRaised)),
            State::Hover => (c(R::Text), c(R::BgHover), c(R::BgHover)),
            State::Pressed => (c(R::Text), c(R::BgPressed), c(R::BgPressed)),
            State::Error => (c(R::TextDanger), surface, surface),
            _ => (c(R::TextMuted), surface, surface),
        },
        Kind::Tab => match state {
            State::Selected => (c(R::Text), c(R::BgPanel), c(R::Accent)),
            State::Hover => (c(R::Text), c(R::BgHover), c(R::Border)),
            State::Pressed => (c(R::Text), c(R::BgPressed), c(R::Border)),
            State::Error => (c(R::TextDanger), surface, c(R::Border)),
            _ => (c(R::TextMuted), surface, c(R::Border)),
        },
        Kind::Surface => {
            let border = match state {
                State::Error => R::Danger,
                State::Selected => R::Accent,
                _ => R::Border,
            };
            (c(s.fg), c(s.fill), c(border))
        }
        Kind::Track => {
            let (fg, border) = match state {
                State::Hover => (R::AccentHover, R::BorderControl),
                State::Pressed => (R::AccentPressed, R::BorderControl),
                State::Error => (R::Danger, R::Danger),
                _ => (R::Accent, R::BorderControl),
            };
            (c(fg), surface, c(border))
        }
        Kind::Splitter => {
            let fill = match state {
                State::Hover | State::Focused => R::Accent,
                State::Pressed => R::AccentPressed,
                _ => R::Border,
            };
            (c(fill), c(fill), c(fill))
        }
        Kind::Thumb => {
            let fill = match state {
                State::Hover => R::TextMuted,
                State::Pressed => R::Text,
                _ => R::BorderControl,
            };
            (c(fill), c(fill), c(fill))
        }
    };
    (fg, bg, border)
}

/// The style of a component in a state, theme and density. Pure and allocation-free.
#[must_use]
pub fn resolve(component: Component, state: State, theme: &Theme, density: Density) -> StyleValues {
    let s = spec(component);
    let (fg, bg, border) = colors(s.kind, &s, state, theme);
    let high = theme.kind == ThemeKind::HighContrast;
    let min_height = match s.height {
        Height::Control => density.control_height(),
        Height::Row => density.row_height(),
        Height::List => density.list_row_height(),
        Height::Group => density.group_header_height(),
        Height::Nav => density.nav_item_height(),
        Height::Input => density.palette_input_height(),
        Height::Auto => 0,
        Height::Thin(px) => px,
    };
    let line_height = s.step.line_height_bumped(density, theme.type_bump());
    let shift = density.space_shift();
    let pad_y = match s.height {
        Height::Control
        | Height::Row
        | Height::List
        | Height::Group
        | Height::Nav
        | Height::Input => min_height.saturating_sub(line_height) / 2,
        Height::Thin(_) => 0,
        Height::Auto => s.pad_y.shift(shift).px(),
    };
    let focused = state == State::Focused;
    StyleValues {
        fg,
        bg,
        border,
        surface: theme.color(s.surface),
        focus_ring: theme.color(ColorRole::FocusRing),
        border_width: if s.border {
            if high {
                2
            } else {
                1
            }
        } else {
            0
        },
        focus_ring_width: if focused {
            if high {
                3
            } else {
                2
            }
        } else {
            0
        },
        focus_ring_offset: 1,
        pad_x: s.pad_x.shift(shift).px(),
        pad_y,
        gap: Space::Xs.shift(shift).px(),
        radius: s.radius.px(),
        min_width: if s.square { min_height } else { 0 },
        min_height,
        font_size: s.step.size_bumped(density, theme.type_bump()),
        line_height,
        font_weight: s.weight.value(),
        font_family: s.family,
        letter_spacing_milli: if s.family == FontFamily::Mono {
            0
        } else {
            s.step.letter_spacing_milli()
        },
        tabular: s.tabular,
        border_dashed: s.dashed && state != State::Selected,
        divider: theme.color(ColorRole::Border),
        divider_width: if s.divider {
            if high {
                2
            } else {
                1
            }
        } else {
            0
        },
        icon_size: if density == Density::Touch { 24 } else { 16 },
        opacity_pct: 100,
        elevation: s.elevation,
        busy: state == State::Loading,
    }
}

/// Like [`resolve`] for a widget that tracks several facts: the state to draw comes from
/// [`StateFlags::state`], and the focus ring shows whenever the widget is focused and not
/// disabled, whatever else is true of it.
#[must_use]
pub fn resolve_flags(
    component: Component,
    flags: StateFlags,
    theme: &Theme,
    density: Density,
) -> StyleValues {
    let mut values = resolve(component, flags.state(), theme, density);
    if flags.contains(StateFlags::FOCUSED) && !flags.contains(StateFlags::DISABLED) {
        values.focus_ring_width =
            resolve(component, State::Focused, theme, density).focus_ring_width;
    }
    if flags.contains(StateFlags::PLACEHOLDER) && !flags.contains(StateFlags::DISABLED) {
        values.fg = theme.color(ColorRole::TextTertiary);
    }
    values
}
