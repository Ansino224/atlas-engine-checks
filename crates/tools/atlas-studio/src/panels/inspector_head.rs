//! The inspector's header (CG-5 of studio-ux-v2, section 6 row 8): the entity's icon in a tile,
//! its name as a field with its id in the mono face under it, the lock, the Simple and Complete
//! switch, and the property filter.
//!
//! The lock (the Studio command `inspector.lock`) keeps the inspector on the entities it shows
//! while the selection moves; pressed again it follows the selection. The filter shows the rows
//! whose shown or reflected name contains its text (any case) with the header of their
//! component and of their group; a component or a group whose name matches keeps all its rows.

use std::collections::BTreeSet;

use atlas_command::CommandSpec;
use atlas_ui::input::HitMode;
use atlas_ui::layout::{Align, Container, Edges, Grid, Justify, LayoutStyle, Len, Place, Track};
use atlas_ui::widgets::{
    button, text_field, with_tooltip, ButtonStyle, FieldKind, Metrics, Widget,
};
use atlas_ui::{Decl, NodeKind, NodeProps, StyleOverrides};
use atlas_ui_style::{ColorRole, Component, StudioIcon, Theme};
use atlas_ui_text::FieldSpec;

use super::inspector::{
    shown_label, Inspector, ENTITY_ID, FILTER, HEAD, LOCK, MODE, NAME_ROW, TILE,
};
use super::inspector_rows::{Mode, RowKind};
use crate::commands::spec;
use crate::look::{icon_in, ICON_BUTTON, ICON_LIST};
use crate::panel::{FieldDecl, Shared, CONTENT};
use crate::project::obj;

/// Keeps the inspector on the entities it shows, or lets it follow the selection again.
pub const LOCK_COMMAND: &str = "inspector.lock";
/// The name of the Simple button of the mode switch.
pub const SIMPLE: &str = "simple";
/// The name of the Complete button of the mode switch.
pub const COMPLETE: &str = "complete";

pub(super) const TILE_SIDE: f32 = 36.0; // fixed: the icon tile of the approved canvas
pub(super) const TILE_ICON: f32 = 20.0; // fixed: the icon in the tile of the approved canvas
const NAME_H: f32 = 24.0; // fixed: the name line of the approved canvas
const ID_H: f32 = 16.0; // fixed: the id line of the approved canvas
const FILTER_H: f32 = 28.0; // fixed: a field of the approved canvas
const GAP: f32 = 6.0; // fixed: the room between the header's parts
const SEGMENT_H: f32 = 24.0; // fixed: a button of the segmented switch of the approved canvas
const SEGMENT_TEXT: u8 = 12; // fixed: the text of the segmented switch of the approved canvas

/// The command of the lock button.
pub(super) fn lock_spec() -> CommandSpec {
    spec(
        LOCK_COMMAND,
        "Keep the inspector on the entities it shows, or follow the selection again",
    )
    .title(&format!("cmd.{LOCK_COMMAND}"))
    .category("view")
    .when(crate::commands::PROJECT_OPEN)
}

/// A child placed at `column` and `row` of the header's grid, `span` columns and `rows` rows.
fn cell(mut style: LayoutStyle, column: i16, span: u16, row: i16, rows: u16) -> LayoutStyle {
    style.column = Place::at(column, span);
    style.row = Place::at(row, rows);
    style
}

/// Where the mode switch stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Switch {
    /// After the lock.
    Beside,
    /// On a line of its own.
    Line,
    /// On a line each.
    Lines,
}

impl Switch {
    fn height(self) -> f32 {
        match self {
            Self::Beside => 0.0,
            Self::Line => SEGMENT_H + SWITCH_EDGE,
            Self::Lines => 2.0 * SEGMENT_H + SWITCH_EDGE,
        }
    }
}

/// The room of the switch around its buttons.
const SWITCH_EDGE: f32 = 4.0; // fixed: its padding, twice 2
/// The advance of a character of the id, and over the mean one of the switch's.
const CHAR_W: [f32; 2] = [8.0, 6.6]; // fixed: 13 px mono and 12 px text
/// The room of a button of the switch around its text.
const SEGMENT_PAD: f32 = 26.0; // fixed: the button's padding and edge
/// The padding of the header at both sides.
const HEAD_PAD: f32 = 24.0; // fixed: the header's padding, twice 12

pub(super) fn centred(width: f32, height: f32) -> LayoutStyle {
    let mut s = LayoutStyle::row();
    s.width = Len::Px(width);
    s.height = Len::Px(height);
    s.shrink = 0.0;
    s.align_self = Some(Align::Center);
    if let Container::Stack(st) = &mut s.container {
        st.align = Align::Center;
        st.justify = Justify::Center;
    }
    s
}

impl Inspector {
    /// Where the switch stands in the header's width, the characters of the id that show and the
    /// room of the name.
    fn head_fit(&self, shared: &Shared) -> (Switch, usize, Track) {
        let id = self.entity.as_deref().unwrap_or_default().chars().count();
        let Some(width) = self.measure.width() else {
            return (Switch::Beside, id, Track::Fr(1.0));
        };
        let text = |m: Mode| shared.text(m.key(), &[]).chars().count() as f32 * CHAR_W[1];
        let buttons = text(Mode::Simple) + text(Mode::Complete) + 2.0 * SEGMENT_PAD;
        let switch = buttons + SWITCH_EDGE;
        let inner = width - HEAD_PAD;
        let room = inner - TILE_SIDE - ICON_BUTTON - 3.0 * GAP;
        let (place, room) = if room - switch >= id as f32 * CHAR_W[0] {
            (Switch::Beside, room - switch)
        } else if switch <= inner {
            (Switch::Line, room)
        } else {
            (Switch::Lines, room)
        };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a small count of characters, never negative"
        )]
        let chars = (room / CHAR_W[0]).max(0.0) as usize;
        // A share of the room would be as wide as the text of what spans it.
        let name = match place {
            Switch::Beside => Track::Fr(1.0),
            _ => Track::Px(room.max(0.0)),
        };
        (place, id.min(chars), name)
    }

    /// The id under the name, its end cut when it has no room (the tooltip has it all).
    fn id_label(&self, chars: usize, theme: &Theme) -> Widget {
        let entity = self.entity.as_deref().unwrap_or_default();
        let whole = entity.chars().count() <= chars;
        let mut shown = entity.to_owned();
        if !whole {
            shown = entity.chars().take(chars.saturating_sub(1)).collect();
            shown.push(crate::panel::ELLIPSIS);
        }
        let mut style = LayoutStyle::for_kind(NodeKind::Label);
        style.min_width = Len::Px(0.0);
        let label = Widget::new(
            Decl::named(ENTITY_ID, NodeKind::Label)
                .component(Component::MonoText)
                .text(shown)
                .overrides(StyleOverrides {
                    fg: Some(theme.color(ColorRole::TextTertiary)),
                    ..StyleOverrides::NONE
                }),
        )
        .with_layout(cell(style, 2, 1, 2, 1));
        if whole {
            label
        } else {
            with_tooltip(label, entity).with_props(NodeProps::new().hit(HitMode::Solid))
        }
    }

    /// The header: tile, name, id, lock, mode switch, filter.
    pub(super) fn head(
        &self,
        shared: &Shared,
        m: &Metrics,
        theme: &Theme,
        fields: &mut Vec<FieldDecl>,
    ) -> Widget {
        let (switch, chars, name) = self.head_fit(shared);
        // The id is a tool's name of the entity: without it the name has the tile's height.
        let named = self.mode == Mode::Complete;
        let [first, second] = if named {
            [NAME_H, ID_H]
        } else {
            [TILE_SIDE - GAP, 0.0]
        };
        let mut lines = vec![Track::Px(first), Track::Px(second), Track::Px(FILTER_H)];
        if switch != Switch::Beside {
            lines.insert(2, Track::Px(switch.height()));
        }
        let mut grid = LayoutStyle::grid(
            vec![Track::Px(TILE_SIDE), name, Track::Auto, Track::Auto],
            lines,
        );
        grid.shrink = 0.0;
        grid.padding = Edges::xy(Len::Px(12.0), Len::Px(10.0));
        if let Container::Grid(Grid { gap, align, .. }) = &mut grid.container {
            *gap = Len::Px(GAP);
            *align = Align::Center;
        }
        Widget::new(Decl::named(HEAD, NodeKind::Panel).component(Component::Text))
            .with_layout(grid)
            .child(self.tile(shared, theme))
            .child(self.name_field(shared, m, fields))
            .children(named.then(|| self.id_label(chars, theme)))
            .child(self.lock_button(shared, theme))
            .child(self.mode_switch(shared, switch, m, theme))
            .child(self.filter_field(shared, switch, m, fields))
    }

    /// The icon of the primary entity in its tile.
    fn tile(&self, shared: &Shared, theme: &Theme) -> Widget {
        let scene = shared.project.as_ref().and_then(|p| p.scene());
        let kind = match (scene, self.entity.as_deref()) {
            (Some(s), Some(id)) => s.entity(id).map_or(StudioIcon::Entity, |e| {
                let children = s.entities().iter().any(|c| c.parent.as_deref() == Some(id));
                super::hierarchy::icon_of(e, children)
            }),
            _ => StudioIcon::Entity,
        };
        let raised = theme.color(ColorRole::BgRaised);
        Widget::new(
            Decl::named(TILE, NodeKind::Panel)
                .component(Component::ColorSwatch)
                .overrides(StyleOverrides {
                    bg: Some(raised),
                    border: Some(raised),
                    ..StyleOverrides::NONE
                }),
        )
        .with_layout(cell(centred(TILE_SIDE, TILE_SIDE), 1, 1, 1, 2))
        .child(icon_in(
            "icon",
            kind,
            TILE_ICON,
            crate::look::icon_color(theme, kind),
        ))
    }

    /// The name field of the selection (the mixed mark when the names differ).
    fn name_field(&self, shared: &Shared, m: &Metrics, fields: &mut Vec<FieldDecl>) -> Widget {
        let name_row = self.rows.iter().find(|r| r.kind == RowKind::Name);
        let mixed = name_row.is_some_and(|r| r.is_mixed(None));
        let label = shared.text("inspector.name", &[]);
        let hint = if mixed {
            shared.text("inspector.mixed", &[])
        } else {
            String::new()
        };
        fields.push(FieldDecl {
            id: NAME_ROW.to_owned(),
            path: vec![CONTENT.to_owned(), HEAD.to_owned(), NAME_ROW.to_owned()],
            spec: FieldSpec::default(),
            value: if mixed {
                String::new()
            } else {
                self.primary_name(shared)
            },
            invalid: self.refused.contains_key(NAME_ROW),
        });
        let mut style = LayoutStyle::row();
        style.height = Len::Px(NAME_H);
        style.width = Len::Pct(1.0);
        style.min_width = Len::Px(0.0);
        text_field(NAME_ROW, m, &label, &hint, FieldKind::Text, false, false)
            .with_layout(cell(style, 2, 1, 1, 1))
    }

    /// The lock: the accent colour while it holds the inspector.
    fn lock_button(&self, shared: &Shared, theme: &Theme) -> Widget {
        let tip = shared.text("inspector.lock", &[]);
        let m = Metrics::default();
        let mut w = atlas_ui::widgets::icon_button(
            LOCK,
            &m,
            StudioIcon::Lock.name(),
            &tip,
            Some((LOCK_COMMAND, obj(&[]))),
        );
        w.decl.children.clear();
        let colour = if self.locked.is_some() {
            theme.color(ColorRole::Accent)
        } else {
            theme.color(ColorRole::TextMuted)
        };
        w.with_layout(cell(centred(ICON_BUTTON, ICON_BUTTON), 3, 1, 1, 2))
            .child(icon_in("icon", StudioIcon::Lock, ICON_LIST, colour))
    }

    /// Simple and Complete side by side, the shown one filled.
    fn mode_switch(&self, shared: &Shared, switch: Switch, m: &Metrics, theme: &Theme) -> Widget {
        let mut row = match switch {
            Switch::Beside => cell(LayoutStyle::row(), 4, 1, 1, 2),
            Switch::Line => cell(LayoutStyle::row(), 1, 4, 3, 1),
            Switch::Lines => cell(LayoutStyle::column(), 1, 4, 3, 1),
        };
        row.shrink = 0.0;
        row.align_self = Some(Align::Center);
        row.padding = Edges::all(Len::Px(2.0));
        if let Container::Stack(s) = &mut row.container {
            s.align = Align::Center;
        }
        let raised = theme.color(ColorRole::BgRaised);
        let mut w = Widget::new(
            Decl::named(MODE, NodeKind::Panel)
                .component(Component::ColorSwatch)
                .overrides(StyleOverrides {
                    bg: Some(raised),
                    border: Some(raised),
                    ..StyleOverrides::NONE
                }),
        )
        .with_layout(row);
        for (name, mode) in [(SIMPLE, Mode::Simple), (COMPLETE, Mode::Complete)] {
            let style = if self.mode == mode {
                ButtonStyle::Secondary
            } else {
                ButtonStyle::Ghost
            };
            let mut b = LayoutStyle::for_kind(NodeKind::Button);
            b.shrink = 0.0;
            b.height = Len::Px(SEGMENT_H);
            b.min_height = Len::Px(SEGMENT_H);
            b.padding = Edges::xy(Len::Px(8.0), Len::Px(0.0));
            let mut segment = button(name, m, style, &shared.text(mode.key(), &[]), None, None);
            segment.decl.overrides = Some(StyleOverrides {
                font_size: Some(SEGMENT_TEXT),
                ..StyleOverrides::NONE
            });
            w = w.child(segment.with_layout(b));
        }
        w
    }

    /// The property filter, across the header.
    fn filter_field(
        &self,
        shared: &Shared,
        switch: Switch,
        m: &Metrics,
        fields: &mut Vec<FieldDecl>,
    ) -> Widget {
        let line = if switch == Switch::Beside { 3 } else { 4 };
        let label = shared.text("inspector.filter", &[]);
        fields.push(FieldDecl {
            id: FILTER.to_owned(),
            path: vec![CONTENT.to_owned(), HEAD.to_owned(), FILTER.to_owned()],
            spec: FieldSpec::default(),
            value: self.filter.clone(),
            invalid: false,
        });
        let mut style = LayoutStyle::row();
        style.height = Len::Px(FILTER_H);
        style.width = Len::Pct(1.0);
        style.min_width = Len::Px(0.0);
        text_field(FILTER, m, &label, &label, FieldKind::Text, false, false)
            .with_layout(cell(style, 1, 4, line, 1))
            .with_props(NodeProps::new().hit(HitMode::Solid))
    }

    /// The indices of the rows the grid shows: every row but the name (it is in the header),
    /// and while the filter has text only the matching rows and the headers of their
    /// components (a component whose name matches keeps all its rows; the add row is hidden).
    pub(super) fn shown_rows(&self, shared: &Shared) -> Vec<usize> {
        let query = self.filter.trim().to_lowercase();
        let all = (0..self.rows.len()).filter(|i| self.rows[*i].kind != RowKind::Name);
        if query.is_empty() {
            return all.collect();
        }
        let matches = |i: usize| {
            let row = &self.rows[i];
            shown_label(row, shared).to_lowercase().contains(&query)
                || row.label.to_lowercase().contains(&query)
        };
        let section = |i: usize| matches!(self.rows[i].kind, RowKind::Section { .. });
        let whole: BTreeSet<&str> = all
            .clone()
            .filter(|i| section(*i) && matches(*i))
            .filter_map(|i| self.rows[i].component.as_deref())
            .collect();
        let band = |i: usize| matches!(self.rows[i].kind, RowKind::Group { .. });
        let group = |i: usize| self.rows[i].script.as_ref()?.group.as_deref();
        let bands = all.clone().filter(|i| band(*i) && matches(*i));
        let bands: BTreeSet<&str> = bands.map(|i| self.rows[i].key.as_str()).collect();
        let fields: Vec<usize> = all
            .clone()
            .filter(|i| !section(*i) && !band(*i) && self.rows[*i].kind != RowKind::Add)
            .filter(|i| {
                matches(*i)
                    || group(*i).is_some_and(|g| bands.contains(g))
                    || self.rows[*i]
                        .component
                        .as_deref()
                        .is_some_and(|c| whole.contains(c))
            })
            .collect();
        let kept: BTreeSet<&str> = fields
            .iter()
            .filter_map(|i| self.rows[*i].component.as_deref())
            .chain(whole.iter().copied())
            .collect();
        let under: BTreeSet<&str> = fields.iter().filter_map(|i| group(*i)).collect();
        all.filter(|i| {
            if band(*i) {
                under.contains(self.rows[*i].key.as_str())
            } else if section(*i) {
                self.rows[*i]
                    .component
                    .as_deref()
                    .is_some_and(|c| kept.contains(c))
            } else {
                fields.contains(i)
            }
        })
        .collect()
    }
}
