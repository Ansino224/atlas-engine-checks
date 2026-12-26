//! Responsive rules. Breakpoints belong to a panel's own width, never to the window: a docked
//! inspector 300 px wide is "compact" even on a 4K monitor, and a floating panel can be wide
//! on a small one. Components collapse in a fixed order as the width shrinks.

/// A band of panel widths (logical pixels), narrowest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Breakpoint {
    /// Under 180 px: an icon strip.
    Tiny,
    /// 180 to 279 px: a narrow sidebar.
    Narrow,
    /// 280 to 419 px: a default inspector or hierarchy.
    Compact,
    /// 420 to 639 px.
    Regular,
    /// 640 px and more: editors, tables and the viewport.
    Wide,
}

impl Breakpoint {
    /// Every breakpoint, narrowest first.
    pub const ALL: [Self; 5] = [
        Self::Tiny,
        Self::Narrow,
        Self::Compact,
        Self::Regular,
        Self::Wide,
    ];

    /// Stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tiny => "tiny",
            Self::Narrow => "narrow",
            Self::Compact => "compact",
            Self::Regular => "regular",
            Self::Wide => "wide",
        }
    }

    /// The smallest width of this band (0 for the narrowest).
    #[must_use]
    pub const fn min_width(self) -> u32 {
        match self {
            Self::Tiny => 0,
            Self::Narrow => 180,
            Self::Compact => 280,
            Self::Regular => 420,
            Self::Wide => 640,
        }
    }
}

/// The band of a panel width in logical pixels.
#[must_use]
pub fn breakpoint_for_width(width: u32) -> Breakpoint {
    let mut found = Breakpoint::Tiny;
    for bp in Breakpoint::ALL {
        if width >= bp.min_width() {
            found = bp;
        }
    }
    found
}

/// Pixels a width must pass a boundary by before [`breakpoint_with_hysteresis`] switches.
// fixed: larger than a scrollbar so a scrollbar appearing cannot flip the layout back and forth
pub const HYSTERESIS_PX: u32 = 12;

/// Like [`breakpoint_for_width`], but stays in the `previous` band until the width is clearly
/// inside the new one, so a layout does not flicker while a splitter is dragged along a boundary.
#[must_use]
pub fn breakpoint_with_hysteresis(width: u32, previous: Breakpoint) -> Breakpoint {
    let now = breakpoint_for_width(width);
    let settled_up =
        now > previous && breakpoint_for_width(width.saturating_sub(HYSTERESIS_PX)) == now;
    let settled_down =
        now < previous && breakpoint_for_width(width.saturating_add(HYSTERESIS_PX)) == now;
    if settled_up || settled_down {
        now
    } else {
        previous
    }
}

/// Things that give up room when a panel gets narrow, in the order they go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Collapse {
    /// Keyboard shortcut hints in menus and tooltips disappear.
    ShortcutHints,
    /// Secondary table columns hide (still reachable from the column menu).
    SecondaryColumns,
    /// The middle of a breadcrumb becomes an ellipsis menu.
    BreadcrumbMiddle,
    /// Buttons show only their icon, with the label as a tooltip.
    ButtonLabels,
    /// Property rows stack the label above the value.
    StackPropertyRows,
    /// Toolbar items that do not fit move to an overflow menu.
    ToolbarOverflow,
    /// Tabs that do not fit move to a list menu.
    TabOverflow,
    /// Panel header actions move into one menu.
    HeaderActions,
}

impl Collapse {
    /// Every step in the order it happens as the panel narrows.
    pub const ORDER: [Self; 8] = [
        Self::ShortcutHints,
        Self::SecondaryColumns,
        Self::BreadcrumbMiddle,
        Self::ButtonLabels,
        Self::StackPropertyRows,
        Self::ToolbarOverflow,
        Self::TabOverflow,
        Self::HeaderActions,
    ];

    /// Stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ShortcutHints => "shortcut_hints",
            Self::SecondaryColumns => "secondary_columns",
            Self::BreadcrumbMiddle => "breadcrumb_middle",
            Self::ButtonLabels => "button_labels",
            Self::StackPropertyRows => "stack_property_rows",
            Self::ToolbarOverflow => "toolbar_overflow",
            Self::TabOverflow => "tab_overflow",
            Self::HeaderActions => "header_actions",
        }
    }

    /// The widest band in which this step has already happened.
    #[must_use]
    pub const fn collapses_at(self) -> Breakpoint {
        match self {
            Self::ShortcutHints | Self::SecondaryColumns => Breakpoint::Regular,
            Self::BreadcrumbMiddle | Self::ButtonLabels => Breakpoint::Compact,
            Self::StackPropertyRows | Self::ToolbarOverflow | Self::TabOverflow => {
                Breakpoint::Narrow
            }
            Self::HeaderActions => Breakpoint::Tiny,
        }
    }

    /// Whether this step has happened in `breakpoint`.
    #[must_use]
    pub fn is_collapsed(self, breakpoint: Breakpoint) -> bool {
        breakpoint <= self.collapses_at()
    }
}

/// How a property row lays out its label and value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyLayout {
    /// Label and value on one line; the label takes this many pixels.
    Side(u32),
    /// The label above the value, both full width.
    Stacked,
}

/// The layout of a property row in a panel `width` pixels wide: 35 % for the label up to
/// 168 px, or stacked once [`Collapse::StackPropertyRows`] has happened.
#[must_use]
pub fn property_layout(width: u32) -> PropertyLayout {
    if Collapse::StackPropertyRows.is_collapsed(breakpoint_for_width(width)) {
        return PropertyLayout::Stacked;
    }
    // fixed: label share and cap of the property grid (ui-style-library.md section 7)
    PropertyLayout::Side((width * 35 / 100).min(168))
}
