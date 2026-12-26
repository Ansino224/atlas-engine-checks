//! The rows of the hierarchy: the entity tree in file order under each parent, the icon of an
//! entity and its tint, and the rows a filter keeps (studio-ux-v2 CG-3). A row reads, from the
//! left: the guides of its ancestors, the chevron, the icon, the name (cut with an ellipsis where
//! the rest begins), the component marks when the person shows them; from the right: the lock,
//! the eye, the problem badge and the count of a folded row (HO-4, hierarchy-organisation 4).

use std::collections::{BTreeMap, BTreeSet};

use super::super::hierarchy_drop::{marker, Drop};
use super::super::inspector_parts::srgb_color;
use super::super::number::srgb_channel;
use super::index::{Node, TreeIndex};
use super::query::Query;
use super::{Hierarchy, BADGE, COUNT, EYE, GUIDE, LOCK, MARK, NAME, RENAME, ROW_H, TWISTY};

use atlas_core::Severity;
use atlas_project::EntityRow;
use atlas_reflect::Value;
use atlas_scene::{entity_kind, Kind, Kinds};
use atlas_ui::containers::Window;
use atlas_ui::input::HitMode;
use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len, Position};
use atlas_ui::widgets::{text_field, with_tooltip, Access, FieldKind, Metrics, Role, Widget};
use atlas_ui::{Decl, LocalKey, NodeKind, NodeProps, StyleOverrides};
use atlas_ui_style::{ColorRole, Component, Rgba, State, StudioIcon, Theme};

use crate::commands::PROBLEMS_SHOW;
use crate::look::{icon, icon_in, no_fill, ICON_LIST};
use crate::panel::{cut, label_width, Diagnostic, PanelView, Shared};
use crate::project::{obj, text};

#[cfg(test)]
#[path = "hierarchy_rows_tests.rs"]
pub(super) mod tests;

const INDENT: f32 = 16.0; // fixed: the indent of one level in logical pixels
const START: f32 = 4.0; // fixed: the canvas's padding before the chevron of a root row
const END: f32 = 8.0; // fixed: the canvas's padding after the last mark of a row
const GAP: f32 = 4.0; // fixed: the canvas's gap between the parts of a row
/// What the measured width of a name leaves out of rounding.
const SLACK: f32 = 2.0; // fixed: a pixel at each side
/// The text of the letters a filter found: the size of a name at the heaviest weight the
/// component table has (500; the 600 of the visual language has no component yet).
const HEAVY: Component = Component::GroupHeader; // fixed: L-studio-117
/// The most component marks of a row.
const MARKS: usize = 3; // fixed: hierarchy-organisation 4.2
/// The alpha of the selected row's accent fill (the approved canvas, visual language 5.6).
const PRIMARY_FILL: u8 = 0x42; // fixed: the accent at 26 percent
/// The alpha of a secondary selected row's accent fill: half the primary's (studio-ux-v2 5.1).
const SECONDARY_FILL: u8 = 0x21; // fixed: 13 percent, half the selected row's 26

/// One visible row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The entity id.
    pub id: String,
    /// The shown name (the id when it has none).
    pub name: String,
    /// The depth from the root.
    pub depth: usize,
    /// Whether it has children.
    pub has_children: bool,
    /// Whether its children are shown.
    pub expanded: bool,
    /// The icon that stands for it.
    pub icon: StudioIcon,
    /// The colour of its icon when it is not the icon's own: a cube takes its look's colour.
    pub tint: Option<Rgba>,
}

/// The icon of an entity: that of a folder or a group when it has the component; a folder for
/// one with children and no field at all (it only holds them); else that of its role
/// ([`role_icon`]). A parent with a transform or a component shows
/// its own icon, its chevron saying it has children: it is not a folder.
pub(crate) fn icon_of(entity: &EntityRow, has_children: bool) -> StudioIcon {
    kind_and_icon(entity, has_children, &Kinds::new()).1
}

/// The kind of an entity and its icon ([`icon_of`]), with one table of kinds for many rows.
pub(super) fn kind_and_icon(
    entity: &EntityRow,
    has_children: bool,
    kinds: &Kinds,
) -> (Kind, StudioIcon) {
    let (kind, icon) = kind_and_role(&entity.fields, kinds);
    let has = |component: &str| entity.fields.iter().any(|(n, _)| n == component);
    if has("Folder") {
        return (kind, StudioIcon::Folder);
    }
    if has("Group") {
        return (kind, StudioIcon::Group);
    }
    if has_children && entity.fields.is_empty() {
        return (kind, StudioIcon::Folder);
    }
    (kind, icon)
}

/// The order of the icons inside one kind: the kind of an entity decides first
/// ([`atlas_scene::entity_kind`], the role order: what the scene needs one of, then what is drawn,
/// then what only collides), and among its components of that kind the first icon here wins (a
/// sun before a lamp, a cube before a sprite, a body before a collider).
const ROLES: [StudioIcon; 16] = [
    StudioIcon::Sun,
    StudioIcon::Spot,
    StudioIcon::Light,
    StudioIcon::Environment,
    StudioIcon::Camera,
    StudioIcon::Character,
    StudioIcon::Interface,
    StudioIcon::Script,
    StudioIcon::Entity,
    StudioIcon::Sprite,
    StudioIcon::Tilemap,
    StudioIcon::Particles,
    StudioIcon::Audio,
    StudioIcon::RigidBody,
    StudioIcon::Collider,
    StudioIcon::Animation,
]; // fixed: what tells one row from another

/// The icon of what an entity of these fields is.
#[must_use]
pub fn role_icon(fields: &[(String, Value)]) -> StudioIcon {
    kind_and_role(fields, &Kinds::new()).1
}

/// The kind of an entity of these fields and the icon of its role.
fn kind_and_role(fields: &[(String, Value)], kinds: &Kinds) -> (Kind, StudioIcon) {
    let components = || {
        fields
            .iter()
            .filter(|(n, v)| matches!(v, Value::Struct(_)) && n != "transform")
    };
    let kind = entity_kind(components().map(|(n, _)| n.as_str()), kinds);
    // A component without a kind (an animator) stands for an empty entity.
    let first = components()
        .filter(|(name, _)| kinds.of(name).unwrap_or(Kind::Empty) == kind)
        .filter_map(|(name, value)| light_kind(component_icon(name), value))
        .filter_map(|icon| ROLES.iter().position(|role| *role == icon))
        .min();
    (kind, first.map_or(StudioIcon::Entity, |role| ROLES[role]))
}

/// A light component's icon by its `kind` (a sun for a directional light, a cone for a spot);
/// any other icon as it is.
fn light_kind(icon: Option<StudioIcon>, value: &Value) -> Option<StudioIcon> {
    if icon != Some(StudioIcon::Light) {
        return icon;
    }
    match value.field("kind") {
        Some(Value::Str(k)) if k == "spot" => Some(StudioIcon::Spot),
        Some(Value::Str(k)) if k == "directional" || k == "sun" => Some(StudioIcon::Sun),
        _ => icon,
    }
}

/// The icon of a component by its name, if it has its own.
#[must_use]
pub fn component_icon(name: &str) -> Option<StudioIcon> {
    let icon = match name {
        n if n.contains("Directional") || n.starts_with("Sun") => StudioIcon::Sun,
        n if n.starts_with("Spot") => StudioIcon::Spot,
        n if n.contains("Light") => StudioIcon::Light,
        n if n.contains("Particle") => StudioIcon::Particles,
        n if n.starts_with("Sprite") => StudioIcon::Sprite,
        n if n.starts_with("TileMap") || n.starts_with("Tilemap") => StudioIcon::Tilemap,
        "Environment" => StudioIcon::Environment,
        "Folder" => StudioIcon::Folder,
        "Group" => StudioIcon::Group,
        n if n.starts_with("Camera") => StudioIcon::Camera,
        "Look" | "Mesh" => StudioIcon::Entity,
        n if n.starts_with("Character") => StudioIcon::Character,
        n if n.contains("Body") => StudioIcon::RigidBody,
        n if n.contains("Collider") || n.contains("Collision") => StudioIcon::Collider,
        n if n.contains("Sound") || n.contains("Audio") => StudioIcon::Audio,
        n if n.starts_with("Ui") => StudioIcon::Interface,
        n if n.contains("Script") => StudioIcon::Script,
        n if n.contains("Anim") => StudioIcon::Animation,
        "transform" => StudioIcon::Move,
        _ => return None,
    };
    Some(icon)
}

/// An icon at the right edge of a row that switches a state of the person.
fn switch(name: &str, shape: StudioIcon, role: ColorRole, theme: &Theme, access: Access) -> Widget {
    icon_in(name, shape, ICON_LIST, theme.color(role))
        .with_props(NodeProps::new().hit(HitMode::Solid))
        .with_access(access)
}

/// The eye of a row: open while the row is hovered, slashed (`hidden`) and always drawn while the
/// person hid the entity (the name is dimmed too). Its place is kept when nothing is drawn.
pub(super) fn eye(id: &str, hovered: bool, shared: &Shared, theme: &Theme) -> Widget {
    let hidden = shared.view.draw.is_hidden(id);
    let (role, shape) = if hidden {
        (ColorRole::TextMuted, StudioIcon::Hidden)
    } else {
        (ColorRole::TextDisabled, StudioIcon::Visible)
    };
    let access = Access {
        checked: Some(!hidden),
        ..Access::new(Role::Checkbox, &shared.text("hierarchy.eye", &[]))
    };
    let mut w = switch(EYE, shape, role, theme, access);
    if !hidden && !hovered {
        w.decl.text.clear();
    }
    w
}

/// The lock of a row: drawn while the person locked the entity, and open while the row is
/// hovered. Its place is kept when nothing is drawn.
pub(super) fn lock(id: &str, hovered: bool, shared: &Shared, theme: &Theme) -> Widget {
    let locked = shared.is_locked(id);
    let (role, shape) = if locked {
        (ColorRole::TextMuted, StudioIcon::Lock)
    } else {
        (ColorRole::TextDisabled, StudioIcon::Unlock)
    };
    let access = Access {
        checked: Some(locked),
        ..Access::new(Role::Checkbox, &shared.text("hierarchy.lock", &[]))
    };
    let mut w = switch(LOCK, shape, role, theme, access);
    if !locked && !hovered {
        w.decl.text.clear();
    }
    w
}

/// The darkest channel peak a look's colour needs to tint its icon; a darker look would vanish
/// on the panel, so its cube keeps the neutral icon colour.
const TINT_FLOOR: u8 = 0x60; // fixed: about 3:1 against the Studio panel for a pure hue

/// The tint of an entity's icon: a cube takes the colour of its `Look` (linear channels shown in
/// sRGB, as the inspector's swatch), as on the approved canvas; any other icon keeps its own.
pub(super) fn tint_of(entity: &EntityRow, icon: StudioIcon) -> Option<Rgba> {
    if icon != StudioIcon::Entity {
        return None;
    }
    let look = entity.fields.iter().find(|(n, _)| n == "Look")?;
    let channel = |c: &str| match look.1.field(c) {
        Some(Value::Float(v)) => Some(*v),
        _ => None,
    };
    let channels = [channel("r")?, channel("g")?, channel("b")?];
    let tint = srgb_color(&channels.map(srgb_channel));
    (tint.r.max(tint.g).max(tint.b) >= TINT_FLOOR).then_some(tint)
}

/// The visible rows: entities in file order under their parent, depth first, the children of a
/// collapsed entity left out. An entity whose parent is missing is a root. Builds a
/// [`TreeIndex`]; the panel keeps one per scene revision instead.
#[must_use]
pub fn rows(entities: &[EntityRow], collapsed: &BTreeSet<String>) -> Vec<Row> {
    TreeIndex::build(entities, &BTreeMap::new()).rows(collapsed)
}

/// The rows the filter `query` keeps: every entity whose name or id holds it (case does not
/// matter) and the parents above it, unfolded, in tree order. An empty query keeps every row.
#[must_use]
pub fn filtered(entities: &[EntityRow], query: &str) -> Vec<Row> {
    let index = TreeIndex::build(entities, &BTreeMap::new());
    index.filter_rows(&index.filter(query, None))
}

fn row_style(depth: usize) -> LayoutStyle {
    let mut style = LayoutStyle::row();
    style.height = Len::Px(ROW_H);
    style.shrink = 0.0;
    style.padding = Edges {
        start: Len::Px(START + INDENT * depth as f32),
        end: Len::Px(END),
        ..Edges::all(Len::Px(0.0))
    };
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(GAP);
    }
    style
}

/// The guide of one ancestor: a line down the middle of the column of its chevron, stronger for
/// an ancestor of the selected row.
fn guide(level: usize, strong: bool, theme: &Theme) -> Widget {
    let mut style = LayoutStyle::column();
    let x = START + INDENT * level as f32 + ICON_LIST / 2.0;
    style.position = Position::Absolute(Edges {
        start: Len::Px(x),
        end: Len::Auto,
        top: Len::Px(0.0),
        bottom: Len::Auto,
    });
    style.width = Len::Px(1.0);
    style.min_width = Len::Px(1.0);
    style.height = Len::Px(ROW_H);
    let line = theme.color(if strong {
        ColorRole::BorderStrong
    } else {
        ColorRole::Border
    });
    Widget::new(
        Decl::named(&format!("{GUIDE}{level}"), NodeKind::Panel).overrides(StyleOverrides {
            bg: Some(line),
            border: Some(line),
            ..StyleOverrides::NONE
        }),
    )
    .with_layout(style)
    .with_props(NodeProps::new().hit(HitMode::Pass))
}

/// The problem a row shows: its own, or the worst under it while it is folded.
struct Badge {
    level: Severity,
    /// The entity the problem is of, which Problems opens on.
    entity: String,
    /// The first message, and how many more there are.
    tip: String,
}

impl Badge {
    /// The icon, in the tone of its level.
    fn widget(&self, theme: &Theme) -> Widget {
        let (role, shape) = if self.level >= Severity::Error {
            (ColorRole::Danger, StudioIcon::Error)
        } else {
            (ColorRole::Warning, StudioIcon::Warning)
        };
        let w = icon_in(BADGE, shape, ICON_LIST, theme.color(role))
            .with_props(NodeProps::new().hit(HitMode::Solid))
            .with_access(Access::new(Role::Button, &self.tip));
        with_tooltip(w, &self.tip)
    }
}

/// The icons of the components of `entity` other than `own`, its row's, in the order of the
/// kinds: at most [`MARKS`].
fn marks_of(entity: &EntityRow, own: StudioIcon, kinds: &Kinds) -> Vec<StudioIcon> {
    let components = entity
        .fields
        .iter()
        .filter(|(name, value)| matches!(value, Value::Struct(_)) && name != "transform");
    let mut found: Vec<(Kind, StudioIcon)> = components
        .filter_map(|(name, value)| {
            let icon = light_kind(component_icon(name), value)?;
            Some((kinds.of(name).unwrap_or(Kind::Empty), icon))
        })
        .collect();
    found.sort_by_key(|(kind, _)| *kind);
    let mut icons: Vec<StudioIcon> = Vec::new();
    for (_, icon) in found {
        if icon != own && !icons.contains(&icon) {
            icons.push(icon);
        }
    }
    icons.truncate(MARKS);
    icons
}

/// What every row of one declaration is made with.
struct Rows<'a> {
    view: &'a PanelView<'a>,
    m: &'a Metrics,
    theme: &'a Theme,
    /// The width of the list, as it was last laid out.
    width: Option<f32>,
    /// The ancestors of the selected entity, as nodes of the index.
    branch: BTreeSet<usize>,
    kinds: Kinds,
    /// What the list is filtered by.
    query: Query,
}

fn spacer(name: &str, height: f32) -> Widget {
    let mut style = LayoutStyle::column();
    style.height = Len::Px(height);
    style.shrink = 0.0;
    Widget::new(Decl::named(name, NodeKind::Container)).with_layout(style)
}

impl Hierarchy {
    /// `list` with the rows of `window` and a spacer for each stretch of rows left out.
    pub(super) fn list_rows(
        &mut self,
        mut list: Widget,
        window: &Window,
        width: Option<f32>,
        view: &PanelView<'_>,
        m: &Metrics,
    ) -> Widget {
        let count = self.rows.len();
        let range = window.first()..window.end().min(count);
        let theme = view.tree.style_context().theme();
        let accent = theme.color(ColorRole::Accent);
        let index = self.rows.index();
        let mut up = view
            .shared
            .selection
            .primary()
            .and_then(|id| index.find(id));
        let mut branch = BTreeSet::new();
        while let Some(parent) = up.and_then(|at| index.nodes()[at].parent()) {
            branch.insert(parent);
            up = Some(parent);
        }
        let rows = Rows {
            view,
            m,
            theme,
            width,
            branch,
            kinds: Kinds::new(),
            query: self.query(),
        };
        let before = window.keep().iter().copied().filter(|i| *i < range.start);
        let after = window.keep().iter().copied().filter(|i| *i >= range.end);
        // A spacer stands for the rows left out before a row and after the last one.
        let mut next = 0;
        for i in before.chain(range.clone()).chain(after) {
            if i == range.start {
                list = list.child(spacer("top", ROW_H * (i - next) as f32));
            } else if i > next {
                list = list.child(spacer("held", ROW_H * (i - next) as f32));
            }
            next = i + 1;
            let Some(row) = self.rows.get(i) else {
                continue;
            };
            self.names.insert(LocalKey::named(&row.id), row.id.clone());
            let drop = self.drop_on(&row.id).map(|d| (d, accent));
            list = list.child(self.row_widget(&rows, i, &row, drop));
        }
        let left = count.saturating_sub(next);
        list.child(spacer("bottom", ROW_H * left as f32))
    }

    /// The node of the row at `i` and the problem it shows, if it has one.
    fn badge(&self, shared: &Shared, i: usize, folded: bool) -> Option<Badge> {
        let (at, index) = (self.rows.node(i)?, self.rows.index());
        let nodes = index.nodes();
        let node = nodes.get(at)?;
        let level = if folded { node.problem } else { node.own }?;
        let under = if folded { node.descendants() } else { 0 };
        let held: BTreeMap<&str, Severity> = nodes[at..=at + under]
            .iter()
            .filter_map(|n: &Node| Some((index.id(n), n.own?)))
            .collect();
        let entity = nodes[at..=at + under]
            .iter()
            .find(|n| n.own == Some(level))?;
        let of = |d: &&Diagnostic| {
            let id = d.entity.as_deref();
            d.is_issue() && id.is_some_and(|id| held.contains_key(id))
        };
        let first = shared
            .diagnostics
            .iter()
            .find(|d| d.level == level && d.entity.as_deref() == Some(index.id(entity)))?;
        let more = shared
            .diagnostics
            .iter()
            .filter(of)
            .count()
            .saturating_sub(1);
        let tip = if more == 0 {
            first.message.clone()
        } else {
            let count = more.to_string();
            let args = [
                ("message", first.message.as_str()),
                ("count", count.as_str()),
            ];
            shared.text("hierarchy.problem.more", &args)
        };
        Some(Badge {
            level,
            entity: index.id(entity).to_owned(),
            tip,
        })
    }

    /// Opens Problems on the entity the badge of the row of `id` is about; the selection stays.
    pub(super) fn show_problems(&self, shared: &mut Shared, id: &str) {
        let row = self.rows.position(id).and_then(|i| {
            let row = self.rows.get(i)?;
            self.badge(shared, i, row.has_children && !row.expanded)
        });
        if let Some(badge) = row {
            let args = obj(&[("entity", text(&badge.entity))]);
            let _ = shared.run(PROBLEMS_SHOW, args);
        }
    }

    /// The guides of a row at `depth`, those of the branch of the selection stronger.
    fn guides(&self, rows: &Rows<'_>, depth: usize, node: Option<&Node>) -> Vec<Widget> {
        let nodes = self.rows.index().nodes();
        let mut up = node.and_then(Node::parent);
        let mut out = Vec::new();
        for level in (0..depth).rev() {
            let strong = up.is_some_and(|at| rows.branch.contains(&at));
            out.push(guide(level, strong, rows.theme));
            up = up.and_then(|at| nodes[at].parent());
        }
        out
    }

    /// The widget of the row at `i`, with the marker of a drop on it.
    fn row_widget(
        &self,
        rows: &Rows<'_>,
        i: usize,
        row: &Row,
        drop: Option<(&Drop, Rgba)>,
    ) -> Widget {
        let Rows { view, m, theme, .. } = rows;
        let (shared, theme) = (view.shared, *theme);
        let at = self.rows.node(i);
        let node = at.and_then(|at| self.rows.index().nodes().get(at));
        let hovered = shared.view.hovered() == Some(row.id.as_str());
        let mut w = row_base(row, shared, theme);
        let chevron = if row.expanded {
            StudioIcon::ChevronDown
        } else {
            StudioIcon::ChevronRight
        };
        let mut twisty = icon_in(
            TWISTY,
            chevron,
            ICON_LIST,
            theme.color(ColorRole::TextTertiary),
        )
        .with_props(NodeProps::new().hit(HitMode::Solid));
        if !row.has_children {
            // The slot keeps the names in line; a leaf draws nothing in it.
            twisty.decl.text.clear();
        }
        let panel = theme.color(ColorRole::BgPanel);
        let type_icon = match row.tint.filter(|t| stands_out(*t, panel)) {
            Some(tint) => icon_in("icon", row.icon, ICON_LIST, tint),
            None => icon("icon", row.icon, ICON_LIST, theme),
        };
        // The guides first, under what the row draws.
        w = w.children(self.guides(rows, row.depth, node));
        w = w.child(twisty).child(type_icon);
        let folded = row.has_children && !row.expanded;
        let count = node.filter(|_| folded).map(|n| n.descendants().to_string());
        let badge = self.badge(shared, i, folded);
        let marks = node
            .filter(|_| shared.hierarchy_look().marks)
            .and_then(|n| {
                let scene = shared.project.as_ref()?.scene()?;
                Some(marks_of(
                    scene.entities().get(n.entity())?,
                    row.icon,
                    &rows.kinds,
                ))
            })
            .unwrap_or_default();
        // What the name leaves free: the chevron and the icon before it, the marks after it, and
        // at the right the count, the badge, the eye and the lock.
        let side = ICON_LIST + GAP;
        let icons = 4 + marks.len() + usize::from(badge.is_some());
        let count_w = count.as_ref().map_or(0.0, |c| {
            GAP + label_width(Component::Text, c, view.text, view.tree)
        });
        let around = START + INDENT * row.depth as f32 + END + GAP;
        let room = rows
            .width
            .map(|w| w - around - count_w - side * icons as f32 - SLACK);
        let shown = shared.view.draw.is_shown(&row.id);
        if self.renaming.as_deref() == Some(row.id.as_str()) {
            let f = text_field(RENAME, m, &row.name, "", FieldKind::Text, false, false);
            w = w.child(f);
        } else {
            // A name not drawn in the view (hidden, or under a hidden parent) is dimmed, and that
            // of a row a filter shows only for a match below it is quieter.
            let tone = match (shown, self.rows.only_above(i)) {
                (false, _) => Some(ColorRole::TextDisabled),
                (true, true) => Some(ColorRole::TextTertiary),
                (true, false) => None,
            };
            let tone = tone.map(|role| theme.color(role));
            w = w.child(name_label(row, room, tone, &rows.query, view));
        }
        for (n, shape) in marks.into_iter().enumerate() {
            let tone = theme.color(ColorRole::TextTertiary);
            w = w.child(icon_in(&format!("{MARK}{n}"), shape, ICON_LIST, tone));
        }
        // The count, the badge, the eye and the lock stand at the right edge, in this order.
        let mut gap = LayoutStyle::row();
        gap.grow = 1.0;
        w = w.child(Widget::new(Decl::named("gap", NodeKind::Container)).with_layout(gap));
        w = w
            .children(count.map(|c| count_label(COUNT, c, theme)))
            .children(badge.map(|b| b.widget(theme)))
            .child(eye(&row.id, hovered, shared, theme))
            .child(lock(&row.id, hovered, shared, theme));
        if let Some((drop, accent)) = drop {
            w = w.child(marker(
                drop,
                START + INDENT * row.depth as f32,
                ROW_H,
                accent,
            ));
        }
        w
    }
}

/// A row with nothing in it yet: its fill, its indent and what a reader says of it.
fn row_base(row: &Row, shared: &Shared, theme: &Theme) -> Widget {
    let selected = shared.selection.contains(&row.id);
    let mut decl = Decl::named(&row.id, NodeKind::Panel).component(Component::TreeRow);
    // One selection and hover in three places (studio-ux-v2 5.1): a secondary selected row
    // has a lighter fill than the primary one, and the entity hovered in the viewport fills
    // its row as the pointer would.
    let primary = shared.selection.primary() == Some(row.id.as_str());
    let hovered = shared.view.hovered() == Some(row.id.as_str());
    // The fills are opaque (the accent over the panel), so the edge that takes the fill
    // does not draw a second, stronger line over a see-through one.
    let accent = |a: u8| {
        Rgba {
            a,
            ..theme.color(ColorRole::Accent)
        }
        .over(theme.color(ColorRole::BgPanel))
    };
    let fill = match (selected, primary, hovered) {
        (true, true, _) => Some(accent(PRIMARY_FILL)),
        (true, false, _) => Some(accent(SECONDARY_FILL)),
        (false, _, true) => Some(theme.color(ColorRole::BgHover)),
        _ => None,
    };
    if let Some(bg) = fill {
        // The edge takes the fill: the selected row is filled, not an outlined box (CG-3).
        decl = decl.overrides(StyleOverrides {
            bg: Some(bg),
            border: Some(bg),
            ..StyleOverrides::NONE
        });
    }
    Widget::new(decl)
        .with_layout(row_style(row.depth))
        .with_props(NodeProps::new().reacts())
        .with_access(Access {
            selected: Some(selected),
            ..Access::new(Role::Label, &row.name)
        })
}

/// A quiet number at the right of a row or a field.
pub(super) fn count_label(name: &str, count: String, theme: &Theme) -> Widget {
    let mut style = LayoutStyle::for_kind(NodeKind::Label);
    style.shrink = 0.0;
    let label = Decl::named(name, NodeKind::Label)
        .component(Component::Text)
        .text(count)
        .overrides(StyleOverrides {
            fg: Some(theme.color(ColorRole::TextTertiary)),
            ..StyleOverrides::NONE
        });
    Widget::new(label)
        .with_layout(style)
        .with_props(NodeProps::new().hit(HitMode::Pass))
}

/// The name of a row in `room` pixels, cut with an ellipsis when it is longer, in `tone` when it
/// is not the text's own, the letters `query` found heavier. Its tooltip is the entity's id. A
/// press on it captures the pointer: a drag from it reparents.
fn name_label(
    row: &Row,
    room: Option<f32>,
    tone: Option<Rgba>,
    query: &Query,
    view: &PanelView<'_>,
) -> Widget {
    let wide = |w: f32| label_width(Component::Text, &row.name, view.text, view.tree) > w;
    let name = match room.filter(|w| wide(*w)) {
        Some(room) => cut(&row.name, room, view.text, view.tree),
        None => row.name.clone(),
    };
    let marks = query.marks(&name);
    if !marks.is_empty() {
        return with_tooltip(marked(&name, &marks, tone, view), &row.id);
    }
    let mut decl = Decl::named(NAME, NodeKind::Label)
        .component(Component::Text)
        .text(name);
    if tone.is_some() {
        decl = decl.overrides(StyleOverrides {
            fg: tone,
            ..StyleOverrides::NONE
        });
    }
    let w = Widget::new(decl).with_props(NodeProps::new().capture_on_press());
    with_tooltip(w, &row.id)
}

/// A name whose `marks` are heavier than the rest: one label for each run of letters.
fn marked(
    name: &str,
    marks: &[std::ops::Range<usize>],
    tone: Option<Rgba>,
    view: &PanelView<'_>,
) -> Widget {
    let theme = view.tree.style_context().theme();
    let fg = tone.unwrap_or_else(|| theme.color(ColorRole::Text));
    let mut style = LayoutStyle::row();
    style.shrink = 0.0;
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
    }
    let mut w = Widget::new(
        Decl::named(NAME, NodeKind::Panel)
            .component(Component::Text)
            .overrides(no_fill(theme)),
    )
    .with_layout(style)
    .with_props(NodeProps::new().hit(HitMode::Solid).capture_on_press());
    let mut runs = Vec::new();
    let mut from = 0;
    for mark in marks {
        runs.push((from..mark.start, Component::Text));
        runs.push((mark.clone(), HEAVY));
        from = mark.end;
    }
    runs.push((from..name.len(), Component::Text));
    runs.retain(|(range, _)| !range.is_empty());
    for (i, (range, component)) in runs.into_iter().enumerate() {
        let run = &name[range];
        let wide = |t: &str| label_width(component, t, view.text, view.tree);
        let mut style = LayoutStyle::for_kind(NodeKind::Label);
        style.shrink = 0.0;
        // A label has its component's padding: the margin takes it back, so the letters touch.
        let context = view.tree.style_context();
        let values = atlas_ui_style::resolve(component, State::Rest, theme, context.density());
        let pad = [values.pad_x, values.pad_y].map(f32::from);
        style.margin = Edges::xy(Len::Px(-pad[0]), Len::Px(-pad[1]));
        // The measure of a text leaves out the spaces at its ends: they are measured inside.
        if run.starts_with(' ') || run.ends_with(' ') {
            style.width = Len::Px(wide(&format!(".{run}.")) - wide("..") + 2.0 * pad[0]);
        }
        let label = Decl::named(&format!("run{i}"), NodeKind::Label)
            .component(component)
            .text(run)
            .overrides(StyleOverrides {
                fg: Some(fg),
                ..no_fill(theme)
            });
        w = w.child(
            Widget::new(label)
                .with_layout(style)
                .with_props(NodeProps::new().hit(HitMode::Pass)),
        );
    }
    w
}

/// Whether an icon of colour `tint` is seen on `panel`: their weighted light differs enough.
fn stands_out(tint: Rgba, panel: Rgba) -> bool {
    const LEAST: u32 = 70 * 1000; // fixed: what keeps a pale cube off the light panel
    let light = |c: Rgba| 299 * u32::from(c.r) + 587 * u32::from(c.g) + 114 * u32::from(c.b);
    light(tint).abs_diff(light(panel)) >= LEAST
}
