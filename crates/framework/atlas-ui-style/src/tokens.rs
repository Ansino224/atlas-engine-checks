//! Design tokens that do not depend on colour: density, spacing, type, radius, elevation,
//! motion, layers, icon sizes, the Studio's canvas sizes and interaction states.
//!
//! Everything is a small `Copy` enum with `const`-friendly lookups, so a style can be resolved
//! without allocating and a scale can be listed (`ALL`) by the gallery and the tests.

/// The base unit of the layout grid in logical pixels.
// fixed: the 4 px grid of the visual identity (studio-ux.md section 2)
pub const BASE_UNIT: u8 = 4;

/// How much room controls take. Chosen per user and per panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Density {
    /// Tool density (default): 24 px rows, 24 px controls, 32 px list rows.
    Compact,
    /// Relaxed desktop: 32 px rows and controls, 38 px list rows.
    Comfortable,
    /// Finger targets: 44 px rows and controls.
    Touch,
}

impl Density {
    /// Every density, smallest first.
    pub const ALL: [Self; 3] = [Self::Compact, Self::Comfortable, Self::Touch];

    /// Stable name used in documents and settings.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Comfortable => "comfortable",
            Self::Touch => "touch",
        }
    }

    /// The density with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.name() == name)
    }

    /// Height of a list, tree or table row.
    #[must_use]
    pub const fn row_height(self) -> u8 {
        match self {
            Self::Compact => 24,
            Self::Comfortable => 32,
            Self::Touch => 44,
        }
    }

    /// Height of a list row that carries an icon, an id, a title and a trailing label (task
    /// lists, the assets list, command palette rows).
    #[must_use]
    pub const fn list_row_height(self) -> u8 {
        match self {
            Self::Compact => 32,
            Self::Comfortable => 38,
            Self::Touch => 48,
        }
    }

    /// Height of a group header band in a grouped list.
    #[must_use]
    pub const fn group_header_height(self) -> u8 {
        match self {
            Self::Compact => 28,
            Self::Comfortable => 32,
            Self::Touch => 40,
        }
    }

    /// Height of a sidebar navigation item.
    #[must_use]
    pub const fn nav_item_height(self) -> u8 {
        match self {
            Self::Compact => 28,
            Self::Comfortable => 32,
            Self::Touch => 44,
        }
    }

    /// Height of the large search field at the top of the command palette.
    #[must_use]
    pub const fn palette_input_height(self) -> u8 {
        match self {
            Self::Compact => 48,
            Self::Comfortable => 52,
            Self::Touch => 60,
        }
    }

    /// Height of a button, field or other control (at least the 24 px target minimum).
    #[must_use]
    pub const fn control_height(self) -> u8 {
        match self {
            Self::Compact => 24,
            Self::Comfortable => 32,
            Self::Touch => 44,
        }
    }

    /// Steps added to paddings on the spacing scale.
    #[must_use]
    pub const fn space_shift(self) -> i8 {
        match self {
            Self::Compact => 0,
            Self::Comfortable => 1,
            Self::Touch => 2,
        }
    }

    /// Pixels added to small text sizes. Compact and comfortable share one size: density
    /// changes room, not letter size.
    #[must_use]
    pub const fn font_bump(self) -> u8 {
        match self {
            Self::Compact | Self::Comfortable => 0,
            Self::Touch => 2,
        }
    }
}

/// The spacing scale: half a unit, then the unit and its multiples.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Space {
    /// 0 px.
    None,
    /// 2 px.
    Hair,
    /// 4 px.
    Xs,
    /// 8 px.
    Sm,
    /// 12 px.
    Md,
    /// 16 px.
    Lg,
    /// 24 px.
    Xl,
    /// 32 px.
    X2l,
    /// 48 px.
    X3l,
}

impl Space {
    /// Every step, smallest first.
    pub const ALL: [Self; 9] = [
        Self::None,
        Self::Hair,
        Self::Xs,
        Self::Sm,
        Self::Md,
        Self::Lg,
        Self::Xl,
        Self::X2l,
        Self::X3l,
    ];

    /// Logical pixels.
    #[must_use]
    pub const fn px(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Hair => 2,
            Self::Xs => 4,
            Self::Sm => 8,
            Self::Md => 12,
            Self::Lg => 16,
            Self::Xl => 24,
            Self::X2l => 32,
            Self::X3l => 48,
        }
    }

    /// Stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Hair => "hair",
            Self::Xs => "xs",
            Self::Sm => "sm",
            Self::Md => "md",
            Self::Lg => "lg",
            Self::Xl => "xl",
            Self::X2l => "2xl",
            Self::X3l => "3xl",
        }
    }

    /// The step `delta` places along the scale, stopping at both ends.
    #[must_use]
    pub fn shift(self, delta: i8) -> Self {
        let index = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        let last = i16::try_from(Self::ALL.len() - 1).unwrap_or(0);
        let moved = (i16::try_from(index).unwrap_or(0) + i16::from(delta)).clamp(0, last);
        Self::ALL[usize::try_from(moved).unwrap_or(0)]
    }
}

/// The type scale. Sizes are for [`Density::Compact`]; small steps grow with density.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypeStep {
    /// 11 px: captions, units, keycaps, section labels.
    Caption,
    /// 13 px: the name of a value and running text in a tool. The body size, but a theme's
    /// type bump leaves it alone, so the Studio's labels stay 13 px next to its 14 px body.
    Label,
    /// 13 px: default interface text.
    Body,
    /// 14 px: panel titles (hierarchy comes from weight and tone, not size).
    Subtitle,
    /// 16 px: dialog titles.
    Title,
    /// 20 px: empty states and headings.
    Heading,
    /// 28 px: splash and large numbers.
    Display,
}

impl TypeStep {
    /// Every step, smallest first.
    pub const ALL: [Self; 7] = [
        Self::Caption,
        Self::Label,
        Self::Body,
        Self::Subtitle,
        Self::Title,
        Self::Heading,
        Self::Display,
    ];

    /// Stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Caption => "caption",
            Self::Label => "label",
            Self::Body => "body",
            Self::Subtitle => "subtitle",
            Self::Title => "title",
            Self::Heading => "heading",
            Self::Display => "display",
        }
    }

    const fn base(self) -> (u8, u8) {
        match self {
            Self::Caption => (11, 16),
            Self::Label | Self::Body => (13, 18),
            Self::Subtitle => (14, 20),
            Self::Title => (16, 24),
            Self::Heading => (20, 28),
            Self::Display => (28, 36),
        }
    }

    const fn grows(self) -> bool {
        matches!(
            self,
            Self::Caption | Self::Label | Self::Body | Self::Subtitle
        )
    }

    /// Whether a theme's type bump grows the step: the small steps but the label.
    const fn bumps(self) -> bool {
        matches!(self, Self::Caption | Self::Body | Self::Subtitle)
    }

    /// Font size in logical pixels.
    #[must_use]
    pub const fn size(self, density: Density) -> u8 {
        let (size, _) = self.base();
        if self.grows() {
            size + density.font_bump()
        } else {
            size
        }
    }

    /// Line height in logical pixels.
    #[must_use]
    pub const fn line_height(self, density: Density) -> u8 {
        let (_, line) = self.base();
        if self.grows() {
            line + density.font_bump()
        } else {
            line
        }
    }

    /// Font size with a theme's bump on the small steps (caption, body, subtitle).
    #[must_use]
    pub const fn size_bumped(self, density: Density, bump: u8) -> u8 {
        if self.bumps() {
            self.size(density).saturating_add(bump)
        } else {
            self.size(density)
        }
    }

    /// Line height with a theme's bump: two pixels per pixel of size, so lines stay even.
    #[must_use]
    pub const fn line_height_bumped(self, density: Density, bump: u8) -> u8 {
        if self.bumps() {
            self.line_height(density)
                .saturating_add(bump.saturating_mul(2))
        } else {
            self.line_height(density)
        }
    }

    /// Letter spacing in thousandths of an em: small text opens up a little, large text
    /// tightens.
    #[must_use]
    pub const fn letter_spacing_milli(self) -> i8 {
        match self {
            Self::Caption => 10,
            Self::Label | Self::Body => 0,
            Self::Subtitle => -5,
            Self::Title => -10,
            Self::Heading => -15,
            Self::Display => -20,
        }
    }
}

/// Font weights. Hierarchy is made with weight and tone before size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    /// 400: running text, values.
    Regular,
    /// 500: labels, buttons, selected items.
    Medium,
    /// 600: headings and group headers.
    Semibold,
}

impl Weight {
    /// Every weight, lightest first.
    pub const ALL: [Self; 3] = [Self::Regular, Self::Medium, Self::Semibold];

    /// The numeric weight (the `wght` axis of a variable font).
    #[must_use]
    pub const fn value(self) -> u16 {
        match self {
            Self::Regular => 400,
            Self::Medium => 500,
            Self::Semibold => 600,
        }
    }

    /// Stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Medium => "medium",
            Self::Semibold => "semibold",
        }
    }
}

/// The two font families: a proportional face for the interface and a monospace face for ids,
/// values and code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontFamily {
    /// The interface face (tabular numerals switched on where numbers align).
    Ui,
    /// The monospace face: asset ids, `ATL-` codes, paths, numbers in tables, keycaps.
    Mono,
}

impl FontFamily {
    /// Both families.
    pub const ALL: [Self; 2] = [Self::Ui, Self::Mono];

    /// Stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ui => "ui",
            Self::Mono => "mono",
        }
    }

    /// The system-font stack of a page that bundles no face (the Studio and a game bundle
    /// their own). It names no font that has to be installed: every entry is a system face or
    /// a generic family.
    #[must_use]
    pub const fn stack(self) -> &'static str {
        match self {
            Self::Ui => {
                "\"Segoe UI Variable Text\", \"Segoe UI\", system-ui, -apple-system, \"SF Pro Text\", Roboto, \"Helvetica Neue\", Arial, sans-serif"
            }
            Self::Mono => {
                "ui-monospace, \"Cascadia Mono\", \"SF Mono\", Consolas, Menlo, \"DejaVu Sans Mono\", monospace"
            }
        }
    }
}

/// Corner radii. Flat and small by design.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Radius {
    /// Square.
    None,
    /// 3 px: keycaps, tags and checkboxes.
    Sm,
    /// 4 px: buttons, fields and table rows.
    Md,
    /// 6 px: list rows, sidebar items, selected rectangles (the largest control radius).
    Lg,
    /// 8 px: menus, popovers, tooltips and toasts.
    Xl,
    /// 10 px: the command palette and dialogs (the largest radius of any panel).
    X2l,
    /// Fully round (pill or circle).
    Full,
}

impl Radius {
    /// Every radius.
    pub const ALL: [Self; 7] = [
        Self::None,
        Self::Sm,
        Self::Md,
        Self::Lg,
        Self::Xl,
        Self::X2l,
        Self::Full,
    ];

    /// Logical pixels; 255 means fully round.
    #[must_use]
    pub const fn px(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Sm => 3,
            Self::Md => 4,
            Self::Lg => 6,
            Self::Xl => 8,
            Self::X2l => 10,
            Self::Full => 255,
        }
    }

    /// Stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Sm => "sm",
            Self::Md => "md",
            Self::Lg => "lg",
            Self::Xl => "xl",
            Self::X2l => "2xl",
            Self::Full => "full",
        }
    }
}

/// A crisp drop shadow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shadow {
    /// Vertical offset in pixels.
    pub offset_y: u8,
    /// Blur radius in pixels.
    pub blur: u8,
    /// Opacity of the shadow colour in percent.
    pub alpha_pct: u8,
}

/// How far a surface floats above the page. Higher levels also use lighter surface roles in
/// dark themes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Elevation {
    /// Part of the page; no shadow.
    Flat,
    /// A card or raised strip: a lighter surface, no shadow.
    Raised,
    /// Menus, popovers and tooltips.
    Menu,
    /// Dialogs.
    Dialog,
    /// Toasts.
    Toast,
}

impl Elevation {
    /// Every level, lowest first.
    pub const ALL: [Self; 5] = [
        Self::Flat,
        Self::Raised,
        Self::Menu,
        Self::Dialog,
        Self::Toast,
    ];

    /// Stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Raised => "raised",
            Self::Menu => "menu",
            Self::Dialog => "dialog",
            Self::Toast => "toast",
        }
    }

    /// The shadow of this level.
    #[must_use]
    pub const fn shadow(self) -> Shadow {
        match self {
            // Cards and panels are flat: a surface step carries the level.
            Self::Flat | Self::Raised => Shadow {
                offset_y: 0,
                blur: 0,
                alpha_pct: 0,
            },
            Self::Menu => Shadow {
                offset_y: 4,
                blur: 16,
                alpha_pct: 40,
            },
            Self::Dialog | Self::Toast => Shadow {
                offset_y: 12,
                blur: 32,
                alpha_pct: 45,
            },
        }
    }
}

/// Transition durations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Duration {
    /// No animation.
    Instant,
    /// Colour changes under the pointer (never longer than 60 ms).
    Hover,
    /// Press feedback, focus ring and small reveals.
    Fast,
    /// Menus, popovers and tooltips opening.
    Base,
    /// The command palette, dialogs and panels.
    Slow,
}

impl Duration {
    /// Every duration, shortest first.
    pub const ALL: [Self; 5] = [
        Self::Instant,
        Self::Hover,
        Self::Fast,
        Self::Base,
        Self::Slow,
    ];

    /// Stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Instant => "instant",
            Self::Hover => "hover",
            Self::Fast => "fast",
            Self::Base => "base",
            Self::Slow => "slow",
        }
    }

    /// Milliseconds; zero when the user asked for reduced motion.
    #[must_use]
    pub const fn ms(self, reduced_motion: bool) -> u16 {
        if reduced_motion {
            return 0;
        }
        match self {
            Self::Instant => 0,
            Self::Hover => 60,
            Self::Fast => 80,
            Self::Base => 120,
            Self::Slow => 180,
        }
    }
}

/// Easing curves as CSS-style cubic Beziers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Easing {
    /// Constant speed (progress).
    Linear,
    /// Default: things moving within the screen.
    Standard,
    /// Things entering.
    Decelerate,
    /// Things leaving.
    Accelerate,
}

impl Easing {
    /// Every curve.
    pub const ALL: [Self; 4] = [
        Self::Linear,
        Self::Standard,
        Self::Decelerate,
        Self::Accelerate,
    ];

    /// Stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Standard => "standard",
            Self::Decelerate => "decelerate",
            Self::Accelerate => "accelerate",
        }
    }

    /// The control points `[x1, y1, x2, y2]`.
    #[must_use]
    pub const fn bezier(self) -> [f64; 4] {
        match self {
            Self::Linear => [0.0, 0.0, 1.0, 1.0],
            Self::Standard => [0.2, 0.0, 0.0, 1.0],
            Self::Decelerate => [0.0, 0.0, 0.0, 1.0],
            Self::Accelerate => [0.3, 0.0, 1.0, 1.0],
        }
    }
}

/// Stacking layers, lowest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ZLayer {
    /// Ordinary content.
    Content,
    /// Sticky headers and toolbars.
    Sticky,
    /// Floating dock panels.
    Floating,
    /// Menus and dropdown lists.
    Menu,
    /// Popovers.
    Popover,
    /// The dimmed backdrop behind a modal.
    Scrim,
    /// Dialogs.
    Dialog,
    /// Toasts.
    Toast,
    /// Tooltips.
    Tooltip,
    /// The item being dragged.
    Drag,
}

impl ZLayer {
    /// Every layer, lowest first.
    pub const ALL: [Self; 10] = [
        Self::Content,
        Self::Sticky,
        Self::Floating,
        Self::Menu,
        Self::Popover,
        Self::Scrim,
        Self::Dialog,
        Self::Toast,
        Self::Tooltip,
        Self::Drag,
    ];

    /// Stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Content => "content",
            Self::Sticky => "sticky",
            Self::Floating => "floating",
            Self::Menu => "menu",
            Self::Popover => "popover",
            Self::Scrim => "scrim",
            Self::Dialog => "dialog",
            Self::Toast => "toast",
            Self::Tooltip => "tooltip",
            Self::Drag => "drag",
        }
    }

    /// The numeric order; layers are 100 apart so extensions can slot between them.
    #[must_use]
    pub const fn z(self) -> u16 {
        match self {
            Self::Content => 0,
            Self::Sticky => 100,
            Self::Floating => 200,
            Self::Menu => 300,
            Self::Popover => 400,
            Self::Scrim => 500,
            Self::Dialog => 600,
            Self::Toast => 700,
            Self::Tooltip => 800,
            Self::Drag => 900,
        }
    }
}

/// Icon sizes on the 16 px grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconSize {
    /// 12 px.
    Xs,
    /// 16 px: default.
    Sm,
    /// 20 px.
    Md,
    /// 24 px: touch density and toolbars.
    Lg,
    /// 32 px.
    Xl,
}

impl IconSize {
    /// The drawing grid of every icon: 16 by 16 units, scaled to the size.
    // fixed: the icon set is drawn on a 16 px grid (studio-visual-language.md section 9)
    pub const GRID: u8 = 16;

    /// Every size.
    pub const ALL: [Self; 5] = [Self::Xs, Self::Sm, Self::Md, Self::Lg, Self::Xl];

    /// Logical pixels.
    #[must_use]
    pub const fn px(self) -> u8 {
        match self {
            Self::Xs => 12,
            Self::Sm => 16,
            Self::Md => 20,
            Self::Lg => 24,
            Self::Xl => 32,
        }
    }

    /// Stroke width of a line icon in tenths of a logical pixel: thin, 1.5 px at the default
    /// size, kept optically even on the larger ones.
    #[must_use]
    pub const fn stroke_tenths(self) -> u8 {
        match self {
            Self::Xs => 12,
            Self::Sm | Self::Md => 15,
            Self::Lg | Self::Xl => 20,
        }
    }

    /// Stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Xs => "xs",
            Self::Sm => "sm",
            Self::Md => "md",
            Self::Lg => "lg",
            Self::Xl => "xl",
        }
    }
}

/// The named sizes of the Studio canvas (studio-visual-language section 5.6): sizes of the
/// approved canvas and of screen designs that are not on the spacing scale or a density. A
/// mockup reads them as `--size-<name>` from the mockup kit, the Studio as [`CanvasSize::px`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CanvasSize {
    /// 6 px: the dock's splitter strips and the margin around the dock.
    PanelGap,
    /// 44 px: the title bar.
    Header,
    /// 48 px: a toolbar row of tools with icon and label.
    Toolbar,
    /// 36 px: the header of a dock panel.
    PanelHeader,
    /// 28 px: a pill tab of a panel header or a workspace switch.
    TabHeight,
    /// 10 px: the side padding of a pill tab.
    TabSide,
    /// 28 px: a hierarchy, inspector or file row.
    Row,
    /// 28 px: an icon button in a bar or a header.
    IconButton,
    /// 64 px: a project row of the Hub (hub.md section 4.1).
    HubRow,
    /// 400 px: the project list of the Hub (hub.md section 4.1).
    HubList,
    /// 96 px: the width of a Hub row's picture (height 54, 16:9).
    HubThumb,
    /// 40 px: the height of the Open button of the Hub's details panel.
    HubOpen,
    /// 20 px: the padding of the Hub's details block.
    HubBlockPad,
    /// 96 px: the key column of a fact in the Hub's details block.
    HubKey,
    /// 260 px: the smallest width of a fact column in the Hub's details block.
    HubFact,
    /// 84 px: the letters of a cover in the Hub's picture panel.
    HubMonogram,
    /// 1100 px: under this width the Hub's picture is capped lower (hub.md section 4.2).
    HubBreakWide,
    /// 960 px: under this width the Hub's picture goes.
    HubBreakPicture,
    /// 760 px: under this width the Hub's list stands alone.
    HubBreakList,
}

impl CanvasSize {
    /// Every size, in the order of the visual language's table.
    pub const ALL: [Self; 19] = [
        Self::PanelGap,
        Self::Header,
        Self::Toolbar,
        Self::PanelHeader,
        Self::TabHeight,
        Self::TabSide,
        Self::Row,
        Self::IconButton,
        Self::HubRow,
        Self::HubList,
        Self::HubThumb,
        Self::HubOpen,
        Self::HubBlockPad,
        Self::HubKey,
        Self::HubFact,
        Self::HubMonogram,
        Self::HubBreakWide,
        Self::HubBreakPicture,
        Self::HubBreakList,
    ];

    /// Logical pixels at a UI scale of 100 percent.
    #[must_use]
    pub const fn px(self) -> u16 {
        match self {
            Self::PanelGap => 6,
            Self::Header => 44,
            Self::Toolbar => 48,
            Self::PanelHeader => 36,
            Self::TabHeight | Self::Row | Self::IconButton => 28,
            Self::TabSide => 10,
            Self::HubRow => 64,
            Self::HubList => 400,
            Self::HubThumb | Self::HubKey => 96,
            Self::HubOpen => 40,
            Self::HubBlockPad => 20,
            Self::HubFact => 260,
            Self::HubMonogram => 84,
            Self::HubBreakWide => 1100,
            Self::HubBreakPicture => 960,
            Self::HubBreakList => 760,
        }
    }

    /// Stable name (the CSS custom property is `--size-<name>`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::PanelGap => "panel-gap",
            Self::Header => "header",
            Self::Toolbar => "toolbar",
            Self::PanelHeader => "panel-header",
            Self::TabHeight => "tab-height",
            Self::TabSide => "tab-side",
            Self::Row => "row",
            Self::IconButton => "icon-button",
            Self::HubRow => "hub-row",
            Self::HubList => "hub-list",
            Self::HubThumb => "hub-thumb",
            Self::HubOpen => "hub-open",
            Self::HubBlockPad => "hub-block-pad",
            Self::HubKey => "hub-key",
            Self::HubFact => "hub-fact",
            Self::HubMonogram => "hub-monogram",
            Self::HubBreakWide => "hub-break-wide",
            Self::HubBreakPicture => "hub-break-picture",
            Self::HubBreakList => "hub-break-list",
        }
    }

    /// The size with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// The interaction state a component is drawn in. Hosts that track several facts at once
/// reduce them with [`crate::StateFlags`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    /// Idle.
    Rest,
    /// Pointer over it.
    Hover,
    /// Being pressed or dragged.
    Pressed,
    /// Has keyboard focus.
    Focused,
    /// Cannot be used.
    Disabled,
    /// Chosen, checked or current.
    Selected,
    /// Holds an invalid value or reports a failure.
    Error,
    /// Waiting for a result.
    Loading,
}

impl State {
    /// Every state in catalogue order.
    pub const ALL: [Self; 8] = [
        Self::Rest,
        Self::Hover,
        Self::Pressed,
        Self::Focused,
        Self::Disabled,
        Self::Selected,
        Self::Error,
        Self::Loading,
    ];

    /// Stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::Hover => "hover",
            Self::Pressed => "pressed",
            Self::Focused => "focused",
            Self::Disabled => "disabled",
            Self::Selected => "selected",
            Self::Error => "error",
            Self::Loading => "loading",
        }
    }

    /// The state with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}
