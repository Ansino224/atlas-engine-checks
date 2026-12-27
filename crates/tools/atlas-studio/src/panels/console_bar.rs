//! The console's bar over its header row: the Problems tab, the search field, the level chips,
//! copy-all and clear, as many as fit, and the commands that do the same from the panel's menu.

use atlas_ui::input::HitMode;
use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len, Position};
use atlas_ui::widgets::{text_field, Access, FieldKind, Metrics, Role, Widget};
use atlas_ui::{Decl, NodeKind, NodeProps, StyleOverrides};
use atlas_ui_style::{ColorRole, Component, Rgba, StudioIcon, Theme};
use atlas_ui_text::FieldSpec;

use atlas_core::Severity;

use super::console::{
    Console, Level, View, CLEAR, COPY_ALL, FILTER, FOUND, PROBLEMS_TAB, SEARCH, SEARCH_ROW,
};
use super::console_filters::{SHOW_DEBUG, SHOW_TRACE};
use crate::chrome::Ruler;
use crate::look::{
    icon_button, icon_color, icon_in, spacer, BAR_BUTTON_GAP, BAR_PAD, GROUP_BUTTON_H, HEADER,
    HEADER_H, ICON_BUTTON, ICON_LIST, MORE,
};
use crate::panel::{FieldDecl, PanelView, Shared, CONTENT};

/// The gap between the parts of the bar, and between the bar and the header's menu button.
const BAR_GAP: f32 = 6.0; // fixed: the canvas console header, 6 px between chips
/// The width of the search field, and of the number of lines it found.
const SEARCH_W: [f32; 2] = [140.0, 36.0]; // fixed: some fifteen characters; three digits

/// Where the bar lies over the header row, relative to the content: start, top, width, height
/// (logical pixels).
pub(super) type Place = [f32; 4];

/// Where the bar goes: from the end of the header's tabs (its spacer) to its menu button, as
/// the header was laid out in the frame before; `None` before the first layout.
pub(super) fn place(view: &PanelView<'_>) -> Option<Place> {
    let tree = view.tree;
    let content = view.node?;
    let header = tree.at(tree.parent(content)?, &[HEADER])?;
    let fill = tree.at(header, &["fill"])?;
    let more = tree.at(header, &[MORE])?;
    let [c, h, f, m] = [content, header, fill, more].map(|n| tree.layout_abs_rect(n));
    let (c, h, f, m) = (c?, h?, f?, m?);
    Some([f.x - c.x, h.y - c.y, (m.x - f.x - BAR_GAP).max(0.0), h.h])
}

/// The Problems tab: a pill like the header's tabs, filled while the problems show.
fn problems_tab(shared: &Shared, on: bool, theme: &Theme) -> Widget {
    let mut style = LayoutStyle::row();
    style.height = Len::Px(GROUP_BUTTON_H);
    style.shrink = 0.0;
    style.padding = Edges::xy(Len::Px(BAR_PAD), Len::Px(0.0));
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(BAR_BUTTON_GAP);
    }
    let title = shared.text("console.problems", &[]);
    let tone = theme.color(if on {
        ColorRole::Text
    } else {
        ColorRole::TextMuted
    });
    let clear = Rgba { a: 0, ..tone };
    let mut s = LayoutStyle::for_kind(NodeKind::Label);
    s.shrink = 0.0;
    // A panel node, not a container: a container is never the target of a hit itself.
    Widget::new(Decl::named(PROBLEMS_TAB, NodeKind::Panel).component(Component::DockTab))
        .with_layout(style)
        .with_access(Access {
            selected: Some(on),
            ..Access::new(Role::Tab, &title)
        })
        .with_props(NodeProps::new().reacts())
        .child(
            Widget::new(
                Decl::named("name", NodeKind::Label)
                    .component(Component::Text)
                    .text(title.as_str())
                    .overrides(StyleOverrides {
                        fg: Some(tone),
                        bg: Some(clear),
                        border: Some(clear),
                        ..StyleOverrides::NONE
                    }),
            )
            .with_layout(s)
            .with_props(NodeProps::new().hit(HitMode::Pass)),
        )
}

/// What a part of the bar does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    /// Shows the problems, or the log again.
    Problems,
    /// Shows or hides the lines of a level.
    Level(Level),
    /// Shows or hides the `debug` or the `trace` lines (menu items only).
    Detail(Severity),
    /// Copies every shown line.
    Copy,
    /// Clears the console.
    Clear,
    /// Gives the search field the focus.
    Search,
}

/// The commands of the parts of the bar, which the panel's menu has too: a narrow header shows
/// only some of them ([`fit`]).
pub(super) const COMMANDS: [(&str, Act); 9] = [
    ("console.show.problems", Act::Problems),
    ("console.show.errors", Act::Level(Level::Errors)),
    ("console.show.warnings", Act::Level(Level::Warnings)),
    ("console.show.messages", Act::Level(Level::Messages)),
    (SHOW_DEBUG, Act::Detail(Severity::Debug)),
    (SHOW_TRACE, Act::Detail(Severity::Trace)),
    ("console.copy_all", Act::Copy),
    ("console.clear", Act::Clear),
    ("console.search", Act::Search),
]; // fixed: the parts of the bar

/// How much of the bar fits the header row; what does not is in the panel's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Fit {
    /// Nothing.
    None,
    /// The Problems tab.
    Tab,
    /// The chip of the errors, an icon with its count.
    Errors,
    /// The chip of the warnings too.
    Issues,
    /// The chip of the messages too.
    Chips,
    /// Copy-all and clear too.
    Icons,
    /// The search field too.
    Search,
    /// Everything.
    Full,
}

impl Fit {
    /// The levels whose chip fits, the worst first.
    fn levels(self) -> &'static [Level] {
        match self {
            Self::None | Self::Tab => &[],
            Self::Errors => &[Level::Errors],
            Self::Issues => &[Level::Errors, Level::Warnings],
            Self::Chips | Self::Icons | Self::Search | Self::Full => &Level::ALL,
        }
    }
}

/// The padding of a chip at each side, without its name and with it.
const CHIP_X: [f32; 2] = [6.0, 8.0]; // fixed: three chips in 1024x640, in Spanish too; the canvas console header
/// The gap between the parts of a chip.
const CHIP_GAP: f32 = 6.0; // fixed: the canvas console header

/// What fits a bar `width` wide with these counts in its chips.
fn fit(width: f32, shared: &Shared, counts: [u64; 3], ruler: &Ruler<'_>) -> Fit {
    let title = |key: &str| ruler.label(Component::Text, &shared.text(key, &[]));
    let tab = title("console.problems") + 2.0 * BAR_PAD;
    let chip = |level: &Level| {
        let count = ruler.label(Component::Badge, &counts[level.index()].to_string());
        2.0 * CHIP_X[0] + ICON_LIST + CHIP_GAP + count
    };
    // Each part after a gap, and one more: the spacer between the tab and the rest.
    let chips = |fit: Fit| {
        let parts = fit.levels().iter().map(|l| chip(l) + BAR_GAP);
        tab + BAR_GAP + parts.sum::<f32>()
    };
    let icons = chips(Fit::Icons) + 2.0 * (ICON_BUTTON + BAR_GAP);
    let search = icons + SEARCH_W[0] + SEARCH_W[1] + 2.0 * BAR_GAP;
    let wider = 2.0 * (CHIP_X[1] - CHIP_X[0]);
    let titles = Level::ALL
        .into_iter()
        .map(|l| title(&format!("console.{}", l.name())) + CHIP_GAP + wider);
    let full = search + titles.sum::<f32>();
    let steps = [
        (full, Fit::Full),
        (search, Fit::Search),
        (icons, Fit::Icons),
        (chips(Fit::Chips), Fit::Chips),
        (chips(Fit::Issues), Fit::Issues),
        (chips(Fit::Errors), Fit::Errors),
        (tab, Fit::Tab),
    ];
    steps
        .into_iter()
        .find(|(least, _)| width >= *least)
        .map_or(Fit::None, |(_, fit)| fit)
}

/// The look of the chip of a level that is shown: a grey step. Blue is for what is selected, and
/// errors and warnings are shown from the start.
fn shown_look(theme: &Theme) -> StyleOverrides {
    StyleOverrides {
        bg: Some(theme.color(ColorRole::BgPressed)),
        border: Some(theme.color(ColorRole::BorderStrong)),
        ..StyleOverrides::NONE
    }
}

/// The search field and, while it has text, the number of lines it found.
fn search(
    shared: &Shared,
    query: &str,
    found: usize,
    path: &[&str],
    fields: &mut Vec<FieldDecl>,
    m: &Metrics,
) -> Vec<Widget> {
    let title = shared.text("console.search", &[]);
    let mut style = LayoutStyle::row();
    style.width = Len::Px(SEARCH_W[0]);
    style.height = Len::Px(GROUP_BUTTON_H);
    style.shrink = 0.0;
    fields.push(FieldDecl {
        id: SEARCH.to_owned(),
        path: path.iter().map(|p| (*p).to_owned()).collect(),
        spec: FieldSpec::default(),
        value: query.to_owned(),
        invalid: false,
    });
    let field = text_field(SEARCH, m, &title, &title, FieldKind::Text, false, false)
        .with_layout(style)
        .with_props(NodeProps::new().hit(HitMode::Solid));
    let mut out = vec![field];
    if !query.is_empty() {
        let mut s = LayoutStyle::for_kind(NodeKind::Label);
        s.shrink = 0.0;
        out.push(
            Widget::new(
                Decl::named(FOUND, NodeKind::Label)
                    .component(Component::Badge)
                    .text(found.to_string()),
            )
            .with_layout(s)
            .with_props(NodeProps::new().hit(HitMode::Pass)),
        );
    }
    out
}

impl Console {
    /// The search row over the lines, when the bar has no room for the field: shown while a
    /// search was asked for or goes on.
    pub(super) fn search_row(
        &self,
        shared: &Shared,
        fits: Fit,
        fields: &mut Vec<FieldDecl>,
        m: &Metrics,
    ) -> Option<Widget> {
        let wanted = self.searching || !self.filters.search.is_empty();
        if fits >= Fit::Search || !wanted || self.view == View::Problems {
            return None;
        }
        let mut style = LayoutStyle::row();
        style.shrink = 0.0;
        style.padding = Edges::xy(Len::Px(BAR_PAD), Len::Px(2.0));
        if let Container::Stack(s) = &mut style.container {
            s.align = Align::Center;
            s.gap = Len::Px(BAR_GAP);
        }
        let path = [CONTENT, SEARCH_ROW, SEARCH];
        let parts = search(
            shared,
            &self.filters.search,
            self.shown.len(),
            &path,
            fields,
            m,
        );
        Some(
            Widget::new(Decl::named(SEARCH_ROW, NodeKind::Container))
                .with_layout(style)
                .children(parts),
        )
    }

    /// The lines of each level left after the hides; the status bar counts every error.
    fn counts(&self, shared: &Shared) -> [u64; 3] {
        let mut counts = [0; 3];
        for d in shared.diagnostics.iter().filter(|d| !self.filters.hides(d)) {
            counts[Level::of(d.level).index()] += u64::from(d.count);
        }
        counts
    }

    /// What of the bar fits at `at`.
    pub(super) fn fits(&self, shared: &Shared, at: Option<Place>, ruler: &Ruler<'_>) -> Fit {
        let counts = self.counts(shared);
        at.map_or(Fit::Full, |at| fit(at[2], shared, counts, ruler))
    }

    /// The bar over the header row: the Problems tab, then, with the log, the search field, the
    /// hides applied, a chip per level with its icon and count, copy-all and clear, as many as `fits`.
    /// `at` is where it lies (see [`place`]).
    pub(super) fn bar(
        &self,
        shared: &Shared,
        (at, fits): (Option<Place>, Fit),
        fields: &mut Vec<FieldDecl>,
        m: &Metrics,
        theme: &Theme,
    ) -> Widget {
        let mut style = LayoutStyle::row();
        // Before the first layout it lies over the header from the start.
        let [start, top, width, height] =
            at.unwrap_or([0.0, -(HEADER_H + crate::look::CARD_EDGE), 0.0, HEADER_H]);
        style.position = Position::Absolute(Edges {
            start: Len::Px(start),
            end: Len::Auto,
            top: Len::Px(top),
            bottom: Len::Auto,
        });
        style.width = if at.is_some() {
            Len::Px(width)
        } else {
            Len::Auto
        };
        style.height = Len::Px(height);
        if let Container::Stack(s) = &mut style.container {
            s.align = Align::Center;
            s.gap = Len::Px(BAR_GAP);
        }
        let mut bar = Widget::new(Decl::named(FILTER, NodeKind::Container))
            .with_layout(style)
            .with_props(NodeProps::new().hit(HitMode::Children));
        if fits >= Fit::Tab {
            bar = bar.child(problems_tab(shared, self.view == View::Problems, theme));
        }
        bar = bar.child(spacer("fill", theme));
        if self.view == View::Problems {
            return bar;
        }
        if fits >= Fit::Search {
            let path = [CONTENT, FILTER, SEARCH];
            bar = bar.children(search(
                shared,
                &self.filters.search,
                self.shown.len(),
                &path,
                fields,
                m,
            ));
        }
        let counts = self.counts(shared);
        if fits >= Fit::Icons {
            bar = bar.children(self.filters.chips(shared, m, theme));
        }
        for level in fits.levels() {
            let count = counts[level.index()];
            bar = bar.child(self.level_chip(shared, *level, count, fits == Fit::Full, m, theme));
        }
        if fits < Fit::Icons {
            return bar;
        }
        bar.child(icon_button(
            COPY_ALL,
            StudioIcon::Copy,
            &shared.text("console.copy_all", &[]),
            None,
            theme,
        ))
        .child(icon_button(
            CLEAR,
            StudioIcon::Delete,
            &shared.text("console.clear", &[]),
            None,
            theme,
        ))
    }

    /// The chip that shows or hides one level: its icon, its name when `named`, and its count.
    fn level_chip(
        &self,
        shared: &Shared,
        level: Level,
        count: u64,
        named: bool,
        m: &Metrics,
        theme: &Theme,
    ) -> Widget {
        let mut chip = LayoutStyle::row();
        chip.shrink = 0.0;
        chip.height = Len::Px(m.control);
        chip.padding = Edges::xy(Len::Px(CHIP_X[usize::from(named)]), Len::Px(0.0));
        if let Container::Stack(s) = &mut chip.container {
            s.align = Align::Center;
            s.gap = Len::Px(CHIP_GAP);
        }
        let title = shared.text(&format!("console.{}", level.name()), &[]);
        let shows = self.shows(level);
        let label = |name: &str, text: String, component: Component| {
            let mut s = LayoutStyle::for_kind(NodeKind::Label);
            s.shrink = 0.0;
            Widget::new(
                Decl::named(name, NodeKind::Label)
                    .component(component)
                    .text(text),
            )
            .with_layout(s)
            .with_props(NodeProps::new().hit(HitMode::Pass))
        };
        let mut decl = Decl::named(level.name(), NodeKind::Panel).component(Component::FilterChip);
        if shows {
            decl = decl.overrides(shown_look(theme));
        }
        // The icon has the level's colour only when there is something to see.
        let tint = if count > 0 {
            icon_color(theme, level.icon())
        } else {
            theme.color(ColorRole::TextMuted)
        };
        let mut widget = Widget::new(decl)
            .with_layout(chip)
            .with_props(NodeProps::new().reacts())
            .with_access(Access {
                selected: Some(shows),
                ..Access::new(Role::ToggleButton, &title)
            })
            .child(icon_in("icon", level.icon(), ICON_LIST, tint));
        if named {
            widget = widget.child(label("title", title.clone(), Component::Text));
        }
        let count = label("count", count.to_string(), Component::Badge);
        widget.child(count)
    }
}
