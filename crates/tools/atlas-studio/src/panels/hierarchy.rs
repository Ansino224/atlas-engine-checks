//! The hierarchy panel (`atlas.hierarchy`): the entity tree of the open scene as a virtualised
//! list of the visible rows, expand and collapse, selection (click, `Shift` range, `Ctrl`
//! toggle, arrows), rename in place, create, delete, duplicate, copy and paste (over the whole
//! selection: [`several`]), reparent (a drag of a name, or
//! "Reparent to..." and a menu of targets, see [`hierarchy_drop`](super::hierarchy_drop)) and a
//! context menu. Every change is a scene command; the rows follow the scene after every change,
//! the person's or an agent's.

use std::collections::{BTreeMap, BTreeSet};

use atlas_command::CommandSpec;
use atlas_reflect::Value;
use atlas_ui::containers::{ListSource, VirtualList};
use atlas_ui::input::{EventKind, Key, Modifiers, PointerKind};
use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len};
use atlas_ui::widgets::{
    button, menu, text_field, Access, ButtonStyle, FieldKind, MenuEntry, MenuItemSpec, Metrics,
    Role, Widget,
};
use atlas_ui::{Action, Decl, LocalKey, NodeKind, NodeProps, UiNode};
use atlas_ui_style::{ColorRole, Component, Rgba, StudioIcon, Theme};
use atlas_ui_text::{FieldEvent, FieldSpec};

use super::add;
use super::hierarchy_drop::{marker, targets_menu, Drop, RowDrag, TO};
use crate::commands::{needs_selection, spec};
use crate::look::{empty_state, icon, icon_in, ICON_LIST};
use crate::panel::{FieldDecl, Panel, PanelCx, PanelDecl, PanelEvent, PanelView, Shared};
use crate::project::{obj, text};
use crate::selection::Pick;

#[path = "hierarchy_rows.rs"]
mod row_list;
#[path = "hierarchy_several.rs"]
pub mod several;
pub(crate) use row_list::icon_of;
pub use row_list::{component_icon, filtered, role_icon, rows, Row};

/// The slot id.
pub const ID: &str = "atlas.hierarchy";
/// Creates an entity beside the selected one (under it from a row's menu).
pub const CREATE: &str = "hierarchy.create";
/// Moves the selected entities (`{to}`: under that entity, or to the root when it is empty;
/// without it, opens the menu of the places they can move to).
pub const REPARENT: &str = "hierarchy.reparent";

/// The name of the list node.
pub const LIST: &str = "list";
/// The name of the context menu.
pub const MENU: &str = "menu";
/// The name of a row's expand button.
pub const TWISTY: &str = "twisty";
/// The name of a row's label.
pub const NAME: &str = "name";
/// The name of the rename field.
pub const RENAME: &str = "rename";
/// The name of the drop marker on a row.
pub const DROP: &str = "drop";
/// The name of the menu of reparent targets.
pub const TARGETS: &str = "targets";
/// The name of its search field.
pub const TARGETS_SEARCH: &str = "targets_search";
/// The name of the root entry of the targets menu.
pub const ROOT: &str = "root";
/// The name of the filter field.
pub const FILTER: &str = "filter";
/// The name of a row's eye (shown or hidden in the viewport).
pub const EYE: &str = "eye";

const ROW_H: f32 = 28.0; // fixed: the row of the approved canvas (studio-visual-language 7.2)
const INDENT: f32 = 16.0; // fixed: the indent of one level in logical pixels
const OVERSCAN: usize = 4; // fixed: rows declared beyond the viewport on each side
/// The alpha of the selected row's accent fill (the approved canvas, visual language 5.6).
const PRIMARY_FILL: u8 = 0x42; // fixed: the accent at 26 percent
/// The alpha of a secondary selected row's accent fill: half the primary's (studio-ux-v2 5.1).
const SECONDARY_FILL: u8 = 0x21; // fixed: 13 percent, half the selected row's 26
/// The height of the filter field and its margin (the approved canvas).
const FILTER_H: f32 = 30.0; // fixed: the canvas's filter field
const FILTER_MARGIN: f32 = 8.0; // fixed: the canvas's margin around the filter field

struct Source<'a>(&'a [Row]);

impl ListSource for Source<'_> {
    fn item_count(&self) -> usize {
        self.0.len()
    }
    fn key(&self, index: usize) -> LocalKey {
        LocalKey::named(self.0.get(index).map_or("", |r| r.id.as_str()))
    }
    fn item_extent(&self, _index: usize) -> f32 {
        ROW_H
    }
    fn fixed_extent(&self) -> Option<f32> {
        Some(ROW_H)
    }
}

fn spacer(name: &str, height: f32) -> Widget {
    let mut style = LayoutStyle::column();
    style.height = Len::Px(height);
    style.shrink = 0.0;
    Widget::new(Decl::named(name, NodeKind::Container)).with_layout(style)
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

/// The hierarchy panel.
#[derive(Debug, Default)]
pub struct Hierarchy {
    collapsed: BTreeSet<String>,
    pub(super) rows: Vec<Row>,
    rebuild: bool,
    pub(super) names: BTreeMap<LocalKey, String>,
    renaming: Option<String>,
    rename_refused: bool,
    modifiers: Modifiers,
    list: Option<VirtualList>,
    /// The row being dragged to a new parent.
    pub(super) drag: Option<RowDrag>,
    /// Where the context menu last opened (the targets menu opens there).
    menu_at: [f32; 2],
    /// What the models menu adds goes under the selected entity.
    models_child: bool,
    /// The count of the last viewport pick shown ([`Shared::reveal`]).
    revealed: u64,
    /// The text of the filter field: while it has some, only the matching rows and their
    /// parents are listed.
    filter: String,
    /// The text of the search of the targets menu.
    targets_query: String,
}

/// The part of a row an event reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Body,
    Twisty,
    Eye,
}

impl Hierarchy {
    /// The rows shown now.
    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    fn refresh(&mut self, shared: &Shared) {
        let scene = shared.project.as_ref().and_then(|p| p.scene());
        if !self.rebuild && !shared.changed {
            return;
        }
        self.rows = match scene {
            None => Vec::new(),
            Some(s) if self.filter.trim().is_empty() => rows(s.entities(), &self.collapsed),
            Some(s) => filtered(s.entities(), &self.filter),
        };
        self.rebuild = false;
        let mut list = VirtualList::new(OVERSCAN);
        list.reset(&Source(&self.rows));
        self.list = Some(list);
        if let Some(r) = &self.renaming {
            if !self.rows.iter().any(|row| row.id == *r) {
                self.renaming = None;
            }
        }
    }

    fn order(&self) -> Vec<&str> {
        self.rows.iter().map(|r| r.id.as_str()).collect()
    }

    /// Shows the children of `id`.
    pub(super) fn expand(&mut self, id: &str) {
        if self.collapsed.remove(id) {
            self.rebuild = true;
        }
    }

    /// The entity of a new viewport pick, if one came since the last declaration: its parents
    /// are unfolded so its row is in the list.
    fn take_reveal(&mut self, shared: &Shared) -> Option<String> {
        let (count, id) = shared
            .reveal
            .as_ref()
            .filter(|(n, _)| *n != self.revealed)?;
        self.revealed = *count;
        let scene = shared.project.as_ref().and_then(|p| p.scene())?;
        let mut up = scene.entity(id).and_then(|e| e.parent.clone());
        while let Some(parent) = up {
            self.expand(&parent);
            up = scene.entity(&parent).and_then(|e| e.parent.clone());
        }
        Some(id.clone())
    }

    /// The offset that brings the row of `id` to the middle of a list `viewport` high, when it
    /// is not wholly shown at `offset`.
    fn reveal_offset(&self, id: &str, offset: f32, viewport: f32) -> Option<f32> {
        let top = ROW_H * self.rows.iter().position(|r| r.id == id)? as f32;
        let shown = top >= offset && top + ROW_H <= offset + viewport;
        let most = (ROW_H * self.rows.len() as f32 - viewport).max(0.0);
        (!shown).then(|| (top - (viewport - ROW_H) / 2.0).clamp(0.0, most))
    }

    /// The pointer entered or left a row: that entity is hovered in the viewport too.
    fn hover_event(&self, cx: &mut PanelCx<'_>, node: Option<UiNode>, entered: bool) {
        let Some((id, _)) = self.row_at(cx, node) else {
            return;
        };
        if entered {
            cx.shared.view.set_hovered(Some(&id));
            return;
        }
        // Only leaving the row itself counts (not moving between its parts).
        let is_row = node
            .and_then(|n| cx.tree.local_key(n))
            .is_some_and(|k| self.names.get(&k) == Some(&id));
        if is_row && cx.shared.view.hovered() == Some(id.as_str()) {
            cx.shared.view.set_hovered(None);
        }
    }

    fn row_widget(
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
            decl = decl.overrides(atlas_ui::StyleOverrides {
                bg: Some(bg),
                border: Some(bg),
                ..atlas_ui::StyleOverrides::NONE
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
        .with_props(NodeProps::new().hit(atlas_ui::input::HitMode::Solid));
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
                name = name.overrides(atlas_ui::StyleOverrides {
                    fg: Some(theme.color(ColorRole::TextDisabled)),
                    ..atlas_ui::StyleOverrides::NONE
                });
            }
            w = w.child(Widget::new(name).with_props(NodeProps::new().capture_on_press()));
        }
        // The eye stands at the right edge of the row.
        let mut gap = LayoutStyle::row();
        gap.grow = 1.0;
        w = w
            .child(Widget::new(Decl::named("gap", NodeKind::Container)).with_layout(gap))
            .child(Self::eye(&row.id, shared, theme));
        if let Some((drop, accent)) = drop {
            w = w.child(marker(drop, 4.0 + INDENT * row.depth as f32, ROW_H, accent));
        }
        w
    }

    /// The eye of a row: dim while the entity is drawn, brighter while the person hid it (the
    /// name is dimmed too, so colour is not the only sign).
    fn eye(id: &str, shared: &Shared, theme: &Theme) -> Widget {
        let hidden = shared.view.draw.is_hidden(id);
        let role = if hidden {
            ColorRole::TextMuted
        } else {
            ColorRole::TextDisabled
        };
        icon_in(EYE, StudioIcon::Visible, ICON_LIST, theme.color(role))
            .with_props(NodeProps::new().hit(atlas_ui::input::HitMode::Solid))
            .with_access(Access {
                checked: Some(!hidden),
                ..Access::new(Role::Checkbox, &shared.text("hierarchy.eye", &[]))
            })
    }

    /// The row under `node` and whether the event reached its twisty.
    pub(super) fn row_at(&self, cx: &PanelCx<'_>, node: Option<UiNode>) -> Option<(String, bool)> {
        self.row_part(cx, node)
            .map(|(id, part)| (id, part == Part::Twisty))
    }

    /// The row under `node` and the part of it the event reached.
    fn row_part(&self, cx: &PanelCx<'_>, node: Option<UiNode>) -> Option<(String, Part)> {
        let tree = cx.tree;
        let list = LocalKey::named(LIST);
        let mut n = node?;
        let mut part = Part::Body;
        loop {
            match tree.local_key(n) {
                Some(k) if k == LocalKey::named(TWISTY) => part = Part::Twisty,
                Some(k) if k == LocalKey::named(EYE) => part = Part::Eye,
                _ => {}
            }
            let parent = tree.parent(n)?;
            if tree.local_key(parent) == Some(list) {
                let id = self.names.get(&tree.local_key(n)?)?;
                return Some((id.clone(), part));
            }
            n = parent;
        }
    }

    fn toggle(&mut self, id: &str) {
        if !self.collapsed.remove(id) {
            self.collapsed.insert(id.to_owned());
        }
        self.rebuild = true;
    }

    fn step(&mut self, cx: &mut PanelCx<'_>, delta: isize, shift: bool) {
        let order = self.order();
        if order.is_empty() {
            return;
        }
        let at = cx
            .shared
            .selection
            .primary()
            .and_then(|p| order.iter().position(|r| *r == p));
        let next = match at {
            None => 0,
            Some(i) => i
                .saturating_add_signed(delta)
                .min(order.len().saturating_sub(1)),
        };
        let id = order[next].to_owned();
        let pick = if shift { Pick::Range } else { Pick::Replace };
        cx.shared.selection.click(&id, pick, &order);
    }

    fn on_key(&mut self, cx: &mut PanelCx<'_>, key: Key, mods: Modifiers) {
        let shift = mods.contains(Modifiers::SHIFT);
        match key {
            Key::Up => self.step(cx, -1, shift),
            Key::Down => self.step(cx, 1, shift),
            Key::Left | Key::Right => {
                let Some(p) = cx.shared.selection.primary().map(str::to_owned) else {
                    return;
                };
                let collapsed = self.collapsed.contains(&p);
                if collapsed == (key == Key::Right) {
                    self.toggle(&p);
                }
            }
            _ => {}
        }
    }

    fn on_action(&mut self, cx: &mut PanelCx<'_>, action: &Action) {
        let Action::Event(d) = action else { return };
        let node = cx.tree.find(d.target);
        match &d.event {
            EventKind::Pointer(p) if p.kind == PointerKind::Down => {
                self.modifiers = p.modifiers;
                if p.button == Some(atlas_ui::input::Button::Right) {
                    if let Some((id, _)) = self.row_at(cx, node) {
                        if !cx.shared.selection.contains(&id) {
                            cx.shared.selection.set(&id);
                        }
                        self.menu_at = p.position;
                        cx.open_menu = Some((vec![MENU.to_owned()], p.position));
                    }
                }
            }
            EventKind::Enter { .. } => self.hover_event(cx, node, true),
            EventKind::Leave { .. } => self.hover_event(cx, node, false),
            EventKind::DragStart { origin } => self.drag_event(cx, node, Some(*origin), false),
            EventKind::DragMove { position, .. } => {
                self.drag_event(cx, node, Some(*position), false);
            }
            EventKind::DragEnd {
                cancelled: false, ..
            } => self.drag_event(cx, node, None, true),
            EventKind::DragEnd { .. } => self.drag = None,
            EventKind::Click { button } if *button == atlas_ui::input::Button::Left => {
                let Some((id, part)) = self.row_part(cx, node) else {
                    return;
                };
                match part {
                    Part::Twisty => return self.toggle(&id),
                    Part::Eye => return cx.shared.toggle_hidden(&id),
                    Part::Body => {}
                }
                if self.renaming.as_deref().is_some_and(|r| r != id) {
                    self.renaming = None;
                }
                let pick = if self.modifiers.contains(Modifiers::SHIFT) {
                    Pick::Range
                } else if self.modifiers.contains(Modifiers::CTRL) {
                    Pick::Toggle
                } else {
                    Pick::Replace
                };
                let order = self.order();
                cx.shared.selection.click(&id, pick, &order);
            }
            EventKind::DoubleClick { .. } => {
                if let Some((id, Part::Body)) = self.row_part(cx, node) {
                    self.start_rename(cx, &id);
                }
            }
            EventKind::Key(k) if k.pressed => self.on_key(cx, k.key, k.modifiers),
            _ => {}
        }
    }

    /// The filter field at the top of the panel (the approved canvas): typing keeps the matching
    /// rows and their parents.
    fn filter_field(&self, shared: &Shared, m: &Metrics, fields: &mut Vec<FieldDecl>) -> Widget {
        let label = shared.text("hierarchy.filter", &[]);
        fields.push(FieldDecl {
            id: FILTER.to_owned(),
            path: vec![crate::panel::CONTENT.to_owned(), FILTER.to_owned()],
            spec: FieldSpec::default(),
            value: self.filter.clone(),
            invalid: false,
        });
        let mut style = LayoutStyle::row();
        style.height = Len::Px(FILTER_H);
        style.shrink = 0.0;
        style.margin = Edges::all(Len::Px(FILTER_MARGIN));
        text_field(FILTER, m, &label, &label, FieldKind::Text, false, false)
            .with_layout(style)
            .with_props(NodeProps::new().hit(atlas_ui::input::HitMode::Solid))
    }

    fn start_rename(&mut self, cx: &mut PanelCx<'_>, id: &str) {
        self.renaming = Some(id.to_owned());
        self.rename_refused = false;
        cx.focus_field = Some(RENAME.to_owned());
    }

    fn on_field(&mut self, cx: &mut PanelCx<'_>, field: &str, event: &FieldEvent) {
        if field == FILTER {
            let (FieldEvent::Changed { text, .. }
            | FieldEvent::Committed { text, .. }
            | FieldEvent::Reverted { text, .. }) = event;
            if *text != self.filter {
                self.filter.clone_from(text);
                self.rebuild = true;
            }
            return;
        }
        if field == TARGETS_SEARCH {
            if let FieldEvent::Changed { text, .. } = event {
                self.targets_query.clone_from(text);
            }
            return;
        }
        let Some(id) = self.renaming.clone() else {
            return;
        };
        match event {
            FieldEvent::Committed { text: name, .. } => {
                let same = self.rows.iter().any(|r| r.id == id && r.name == *name);
                if same {
                    self.renaming = None;
                    return;
                }
                let args = obj(&[("id", text(&id)), ("name", text(name))]);
                match cx.shared.run("scene.entity.rename", args) {
                    Ok(_) => self.renaming = None,
                    Err(_) => self.rename_refused = true,
                }
            }
            FieldEvent::Reverted { .. } => self.renaming = None,
            FieldEvent::Changed { .. } => self.rename_refused = false,
        }
    }

    /// Runs an Add command; the filter gives way to the new row. A model with no path opens the
    /// menu of the project's models, at the row's menu or the top of the list.
    fn add(&mut self, cx: &mut PanelCx<'_>, id: &str, args: &Value) {
        if id == add::MODEL && crate::panel::arg_text(args, "path").is_none() {
            self.models_child = add::is_child(args);
            let top = cx
                .node
                .and_then(|n| cx.tree.layout_abs_rect(n))
                .map_or([0.0, 0.0], |r| [r.x, r.y + FILTER_H + 2.0 * FILTER_MARGIN]);
            let at = if self.models_child { self.menu_at } else { top };
            cx.open_menu = Some((vec![add::MODELS.to_owned()], at));
        } else if add::add(cx.shared, id, args).is_some() {
            self.filter.clear();
            self.rebuild = true;
        }
    }
}

/// Whether an icon of colour `tint` is seen on `panel`: their weighted light differs enough.
fn stands_out(tint: Rgba, panel: Rgba) -> bool {
    const LEAST: u32 = 70 * 1000; // fixed: what keeps a pale cube off the light panel
    let light = |c: Rgba| 299 * u32::from(c.r) + 587 * u32::from(c.g) + 114 * u32::from(c.b);
    light(tint).abs_diff(light(panel)) >= LEAST
}

/// An item of a context menu: what acts on the selection is disabled without one.
fn entry(shared: &Shared, id: &str, command: &str, args: Value) -> MenuEntry {
    let mut spec = MenuItemSpec::new(id, &shared.text(&format!("cmd.{command}"), &[]));
    spec.command = Some((command.to_owned(), args));
    spec.enabled = shared.selection.primary().is_some() || !needs_selection(command);
    MenuEntry::Item(spec)
}

/// The items that act on entities, which both context menus have: `own` after Duplicate.
fn entity_entries(shared: &Shared, own: (&str, &str)) -> Vec<MenuEntry> {
    let item = |id: &str, command: &str| entry(shared, id, command, obj(&[]));
    vec![
        item("cut", several::CUT),
        item("copy", several::COPY),
        item("paste", several::PASTE),
        item("select_all", several::SELECT_ALL),
        MenuEntry::Separator,
        item("rename", "scene.entity.rename"),
        item("duplicate", several::DUPLICATE),
        item(own.0, own.1),
        item("delete", several::DELETE),
        MenuEntry::Separator,
    ]
}

/// The context menu of the viewport's picture; what it adds goes beside the selection.
pub(crate) fn picture_entries(shared: &Shared) -> Vec<MenuEntry> {
    let mut entries = entity_entries(shared, ("frame", crate::viewport::panel::FRAME));
    entries.push(entry(shared, "create", CREATE, obj(&[])));
    entries.extend(add::entries(shared, false));
    entries
}

fn menu_widget(m: &Metrics, shared: &Shared) -> Widget {
    let mut entries = entity_entries(shared, ("reparent", REPARENT));
    let child = obj(&[(add::CHILD, Value::Bool(true))]);
    entries.push(entry(shared, "create", CREATE, child));
    entries.extend(add::entries(shared, true));
    menu(MENU, m, &entries)
}

impl Panel for Hierarchy {
    fn id(&self) -> &'static str {
        ID
    }

    fn title_key(&self) -> &'static str {
        "panel.hierarchy"
    }

    fn commands(&self) -> Vec<CommandSpec> {
        let mut specs = vec![
            spec(CREATE, "Create an entity beside the selected one")
                .title("cmd.hierarchy.create")
                .shortcut("Ctrl+Shift+N")
                .category("scene"),
            spec(REPARENT, "Move the selected entity under a chosen one")
                .title("cmd.hierarchy.reparent")
                .category("scene"),
        ];
        specs.extend(several::specs());
        specs.extend(add::specs());
        specs
    }

    fn menu(&self, _shared: &Shared) -> Option<Vec<(&'static str, Option<bool>)>> {
        Some(vec![(CREATE, None), (several::SELECT_ALL, None)])
    }

    fn declare(&mut self, view: &PanelView<'_>) -> PanelDecl {
        let reveal = self.take_reveal(view.shared);
        self.refresh(view.shared);
        let m = Metrics::default();
        let list_node = view
            .node
            .and_then(|n| crate::panel::path_from(view.tree, n, &[LIST.to_owned()]));
        let (mut offset, viewport) = list_node.map_or((0.0, 0.0), |n| {
            let offset = view.tree.scroll_offset(n).map_or(0.0, |o| o[1]);
            let h = view.tree.layout_rect(n).map_or(0.0, |r| r.h);
            (offset, h)
        });
        // A viewport pick scrolls its row into the middle of the list; the rows of that window
        // are declared now, and the host scrolls after the layout.
        let scroll = reveal
            .and_then(|id| self.reveal_offset(&id, offset, viewport.max(ROW_H)))
            .map(|y| {
                offset = y;
                (vec![LIST.to_owned()], y)
            });
        let window = self
            .list
            .get_or_insert_with(|| VirtualList::new(OVERSCAN))
            .window(offset, viewport.max(ROW_H), &[]);
        let total = ROW_H * self.rows.len() as f32;
        self.names.clear();
        let mut list_style = LayoutStyle::column();
        list_style.grow = 1.0;
        list_style.basis = Len::Px(0.0);
        list_style.min_height = Len::Px(0.0);
        let mut list = Widget::new(Decl::named(LIST, NodeKind::Scroll))
            .with_layout(list_style)
            .with_props(NodeProps::new().focusable(true));
        let range = window.first()..window.end();
        let first_y = ROW_H * range.start as f32;
        list = list.child(spacer("top", first_y));
        let end = range.end.min(self.rows.len());
        let theme = view.tree.style_context().theme();
        let accent = theme.color(ColorRole::Accent);
        for row in &self.rows[range.start.min(end)..end] {
            self.names.insert(LocalKey::named(&row.id), row.id.clone());
            let drop = self.drop_on(&row.id).map(|d| (d, accent));
            let w = Self::row_widget(row, self.renaming.as_deref(), drop, view.shared, &m, theme);
            list = list.child(w);
        }
        let end_y = ROW_H * range.end.min(self.rows.len()) as f32;
        list = list.child(spacer("bottom", (total - end_y).max(0.0)));
        let mut content_style = LayoutStyle::column();
        content_style.grow = 1.0;
        let filtering = !self.filter.trim().is_empty();
        let body = if self.rows.is_empty() && !filtering && view.shared.project.is_some() {
            empty_state([button(
                "create",
                &m,
                ButtonStyle::Secondary,
                "+",
                None,
                Some((CREATE, obj(&[]))),
            )])
        } else {
            list
        };
        let mut fields = Vec::new();
        let mut widget = Widget::new(Decl::named(crate::panel::CONTENT, NodeKind::Container))
            .with_layout(content_style);
        if view.shared.project.is_some() {
            widget = widget.child(self.filter_field(view.shared, &m, &mut fields));
        }
        let widget = widget
            .child(body)
            .child(menu_widget(&m, view.shared))
            .child(targets_menu(
                &m,
                view.shared,
                &self.targets_query,
                &mut fields,
            ))
            .child(add::models_menu(&m, view.shared, self.models_child));
        if let Some(id) = &self.renaming {
            let value = self
                .rows
                .iter()
                .find(|r| r.id == *id)
                .map_or_else(String::new, |r| r.name.clone());
            fields.push(FieldDecl {
                id: RENAME.to_owned(),
                path: vec![
                    crate::panel::CONTENT.to_owned(),
                    LIST.to_owned(),
                    id.clone(),
                    RENAME.to_owned(),
                ],
                spec: FieldSpec::default(),
                value,
                invalid: self.rename_refused,
            });
        }
        PanelDecl {
            widget,
            fields,
            scroll,
        }
    }

    fn on_event(&mut self, cx: &mut PanelCx<'_>, event: &PanelEvent<'_>) {
        match event {
            PanelEvent::Action(a) => self.on_action(cx, a),
            PanelEvent::Field { id, event } => self.on_field(cx, id, event),
            PanelEvent::Widget(_) => {}
        }
    }

    fn on_command(&mut self, cx: &mut PanelCx<'_>, id: &str, args: &Value) -> bool {
        match id {
            CREATE
            | add::CUBE
            | add::SPHERE
            | add::POINT_LIGHT
            | add::SPOT_LIGHT
            | add::CAMERA
            | add::MODEL => self.add(cx, id, args),
            REPARENT => {
                if cx.shared.selection.primary().is_none() {
                    return false;
                }
                if args.field(TO).is_some() {
                    self.reparent_selected(cx, args);
                    return true;
                }
                self.targets_query.clear();
                cx.open_menu = Some((vec![TARGETS.to_owned()], self.menu_at));
                cx.focus_field = Some(TARGETS_SEARCH.to_owned());
            }
            "scene.entity.rename" => match cx.shared.selection.primary().map(str::to_owned) {
                Some(p) => self.start_rename(cx, &p),
                None => return false,
            },
            _ => return self.several(cx, id, args),
        }
        true
    }
}
