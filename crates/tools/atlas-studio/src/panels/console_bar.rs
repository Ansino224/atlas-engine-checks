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
use crate::look::{
    icon, icon_button, spacer, BAR_BUTTON_GAP, BAR_PAD, GROUP_BUTTON_H, HEADER, HEADER_H,
    ICON_BUTTON, ICON_LIST, MORE,
};
use crate::panel::{path_from, FieldDecl, PanelView, Shared, CONTENT};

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
    let header = path_from(tree, tree.parent(content)?, &[HEADER.to_owned()])?;
    let fill = path_from(tree, header, &["fill".to_owned()])?;
    let more = path_from(tree, header, &[MORE.to_owned()])?;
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

/// How much of the bar fits the header row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Fit {
    /// Nothing.
    None,
    /// The Problems tab.
    Tab,
    /// The chips without their words.
    Icons,
    /// The search field too.
    Search,
    /// Everything.
    Full,
}

/// About how wide a label is.
fn words(text: &str) -> f32 {
    const CHAR: f32 = 6.8; // fixed: the mean advance of the 13 px label face
    text.chars().count() as f32 * CHAR
}

/// What fits a bar `width` wide: its words are measured roughly, so it drops them a little early
/// rather than run over the header's menu button.
fn fit(width: f32, shared: &Shared) -> Fit {
    const CHIP: f32 = 54.0; // fixed: the chip's padding, icon, gap and a count
    let title = |level: Level| shared.text(&format!("console.{}", level.name()), &[]);
    let tab = words(&shared.text("console.problems", &[])) + 2.0 * BAR_PAD;
    let chips = Level::ALL.len() as f32;
    let icons = tab + chips * CHIP + 2.0 * ICON_BUTTON + (chips + 3.0) * BAR_GAP;
    let titles = Level::ALL.into_iter().map(|l| words(&title(l)) + 6.0);
    let search = icons + SEARCH_W[0] + SEARCH_W[1] + 2.0 * BAR_GAP;
    let full = search + titles.sum::<f32>();
    let steps = [
        (full, Fit::Full),
        (search, Fit::Search),
        (icons, Fit::Icons),
    ];
    steps
        .into_iter()
        .chain([(tab, Fit::Tab)])
        .find(|(least, _)| width >= *least)
        .map_or(Fit::None, |(_, fit)| fit)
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

    /// What of the bar fits at `at`.
    pub(super) fn fits(shared: &Shared, at: Option<Place>) -> Fit {
        at.map_or(Fit::Full, |at| fit(at[2], shared))
    }

    /// The bar over the header row: the Problems tab, then, with the log, the search field, the
    /// hides applied, a chip per level with its icon and count, copy-all and clear. `at` is where it lies (see [`place`]).
    pub(super) fn bar(
        &self,
        shared: &Shared,
        at: Option<Place>,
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
        let fits = Self::fits(shared, at);
        let mut bar = Widget::new(Decl::named(FILTER, NodeKind::Container))
            .with_layout(style)
            .with_props(NodeProps::new().hit(HitMode::Children));
        if fits >= Fit::Tab {
            bar = bar.child(problems_tab(shared, self.view == View::Problems, theme));
        }
        bar = bar.child(spacer("fill", theme));
        if self.view == View::Problems || fits < Fit::Icons {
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
        // A chip counts the lines left after the hides; the status bar counts every error.
        let mut counts = [0u64; 3];
        for d in shared.diagnostics.iter().filter(|d| !self.filters.hides(d)) {
            counts[Level::of(d.level).index()] += u64::from(d.count);
        }
        bar = bar.children(self.filters.chips(shared, m, theme));
        for level in Level::ALL {
            let mut chip = LayoutStyle::row();
            chip.shrink = 0.0;
            chip.height = Len::Px(m.control);
            chip.padding = Edges::xy(Len::Px(8.0), Len::Px(0.0));
            if let Container::Stack(s) = &mut chip.container {
                s.align = Align::Center;
                s.gap = Len::Px(6.0);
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
            let mut widget = Widget::new(
                Decl::named(level.name(), NodeKind::Panel).component(Component::FilterChip),
            )
            .with_layout(chip)
            .with_props(NodeProps::new().reacts())
            .with_access(Access {
                selected: Some(shows),
                ..Access::new(Role::ToggleButton, &title)
            })
            .child(icon("icon", level.icon(), ICON_LIST, theme));
            if fits == Fit::Full {
                widget = widget.child(label("title", title.clone(), Component::Text));
            }
            let count = counts[level.index()].to_string();
            bar = bar.child(widget.child(label("count", count, Component::Badge)));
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
}
