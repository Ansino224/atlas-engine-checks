//! The rows of the hierarchy: the entity tree in file order under each parent, the icon of an
//! entity and its tint, and the rows a filter keeps (studio-ux-v2 CG-3).

use std::collections::{BTreeMap, BTreeSet};

use super::super::hierarchy_drop::{marker, Drop};
use super::index::TreeIndex;
use super::{Hierarchy, EYE, LOCK, NAME, RENAME, ROW_H, TWISTY};

use atlas_project::EntityRow;
use atlas_reflect::Value;
use atlas_scene::{entity_kind, Kind, Kinds};
use atlas_ui::containers::Window;
use atlas_ui::input::HitMode;
use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len};
use atlas_ui::widgets::{text_field, Access, FieldKind, Metrics, Role, Widget};
use atlas_ui::{Decl, LocalKey, NodeKind, NodeProps, StyleOverrides};
use atlas_ui_style::{ColorRole, Component, Rgba, StudioIcon, Theme};

use crate::look::{icon, icon_in, ICON_LIST};
use crate::panel::{PanelView, Shared};

#[cfg(test)]
#[path = "hierarchy_rows_tests.rs"]
pub(super) mod tests;

const INDENT: f32 = 16.0; // fixed: the indent of one level in logical pixels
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
    let icons: Vec<StudioIcon> = components()
        .filter(|(name, _)| kinds.of(name).unwrap_or(Kind::Empty) == kind)
        .filter_map(|(name, value)| light_kind(component_icon(name), value))
        .collect();
    let first = ROLES.into_iter().find(|icon| icons.contains(icon));
    (kind, first.unwrap_or(StudioIcon::Entity))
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

/// The eye of a row: dim while the entity is drawn, brighter and slashed (`hidden`) while the
/// person hid it (the name is dimmed too, so colour is not the only sign).
pub(super) fn eye(id: &str, shared: &Shared, theme: &Theme) -> Widget {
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
    switch(EYE, shape, role, theme, access)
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
    let tint = super::super::inspector_parts::swatch_color(&channels);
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
        start: Len::Px(4.0 + INDENT * depth as f32),
        end: Len::Px(8.0),
        ..Edges::all(Len::Px(0.0))
    };
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(4.0);
    }
    style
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
        view: &PanelView<'_>,
        m: &Metrics,
    ) -> Widget {
        let count = self.rows.len();
        let range = window.first()..window.end().min(count);
        let theme = view.tree.style_context().theme();
        let accent = theme.color(ColorRole::Accent);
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
            let w = Self::row_widget(&row, self.renaming.as_deref(), drop, view.shared, m, theme);
            list = list.child(w);
        }
        let left = count.saturating_sub(next);
        list.child(spacer("bottom", ROW_H * left as f32))
    }

    /// The widget of one row, with the marker of a drop on it.
    pub(super) fn row_widget(
        row: &Row,
        renaming: Option<&str>,
        drop: Option<(&Drop, Rgba)>,
        shared: &Shared,
        m: &Metrics,
        theme: &Theme,
    ) -> Widget {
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
        let mut w = Widget::new(decl)
            .with_layout(row_style(row.depth))
            .with_props(NodeProps::new().reacts())
            .with_access(Access {
                selected: Some(selected),
                ..Access::new(Role::Label, &row.name)
            });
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
        w = w.child(twisty).child(type_icon);
        let shown = shared.view.draw.is_shown(&row.id);
        if renaming == Some(row.id.as_str()) {
            let f = text_field(RENAME, m, &row.name, "", FieldKind::Text, false, false);
            w = w.child(f);
        } else {
            // A press on the name captures the pointer: a drag from it reparents. A name not
            // drawn in the view (hidden, or under a hidden parent) is dimmed.
            let mut name = Decl::named(NAME, NodeKind::Label)
                .component(Component::Text)
                .text(row.name.as_str());
            if !shown {
                name = name.overrides(StyleOverrides {
                    fg: Some(theme.color(ColorRole::TextDisabled)),
                    ..StyleOverrides::NONE
                });
            }
            w = w.child(Widget::new(name).with_props(NodeProps::new().capture_on_press()));
        }
        // The eye stands at the right edge of the row.
        let mut gap = LayoutStyle::row();
        gap.grow = 1.0;
        w = w
            .child(Widget::new(Decl::named("gap", NodeKind::Container)).with_layout(gap))
            .child(lock(&row.id, hovered, shared, theme))
            .child(eye(&row.id, shared, theme));
        if let Some((drop, accent)) = drop {
            w = w.child(marker(drop, 4.0 + INDENT * row.depth as f32, ROW_H, accent));
        }
        w
    }
}

/// Whether an icon of colour `tint` is seen on `panel`: their weighted light differs enough.
fn stands_out(tint: Rgba, panel: Rgba) -> bool {
    const LEAST: u32 = 70 * 1000; // fixed: what keeps a pale cube off the light panel
    let light = |c: Rgba| 299 * u32::from(c.r) + 587 * u32::from(c.g) + 114 * u32::from(c.b);
    light(tint).abs_diff(light(panel)) >= LEAST
}
