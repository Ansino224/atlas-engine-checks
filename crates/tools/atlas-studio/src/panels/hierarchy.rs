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
use atlas_ui::layout::{LayoutStyle, Len};
use atlas_ui::widgets::{button, menu, ButtonStyle, MenuEntry, MenuItemSpec, Metrics, Widget};
use atlas_ui::{Action, Decl, LocalKey, NodeKind, NodeProps, UiNode};
use atlas_ui_text::{FieldEvent, FieldSpec};

use super::add;
use super::hierarchy_drop::{targets_menu, RowDrag, TO};
use crate::commands::{needs_selection, spec, PROJECT_OPEN};
use crate::look::empty_state;
use crate::panel::{Dragging, FieldDecl, Panel, PanelCx, PanelDecl, PanelEvent, PanelView, Shared};
use crate::project::{obj, text};
use crate::selection::Pick;

#[path = "hierarchy_filter.rs"]
pub mod filter;
#[path = "hierarchy_group.rs"]
pub mod group;
#[path = "hierarchy_index.rs"]
pub mod index;
#[path = "hierarchy_query.rs"]
pub mod query;
#[path = "hierarchy_rows.rs"]
mod row_list;
#[path = "hierarchy_several.rs"]
pub mod several;
#[path = "hierarchy_view.rs"]
pub mod view;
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
/// The name of a row's lock.
pub const LOCK: &str = "lock";
/// The name of a row's count of entities under it.
pub const COUNT: &str = "count";
/// The name of a row's problem badge.
pub const BADGE: &str = "badge";
/// The start of the names of a row's component marks (`mark0`, ...).
pub const MARK: &str = "mark";
/// The start of the names of a row's indent guides (`guide0`, ... from the left).
pub const GUIDE: &str = "guide";

/// Shows the component marks of the rows, or hides them.
pub const SHOW_MARKS: &str = "hierarchy.show_marks";

pub(super) const ROW_H: f32 = 28.0; // fixed: the row of the approved canvas (studio-visual-language 7.2)
const OVERSCAN: usize = 4; // fixed: rows declared beyond the viewport on each side

struct Source<'a>(&'a index::Shown);

impl ListSource for Source<'_> {
    fn item_count(&self) -> usize {
        self.0.len()
    }
    fn key(&self, index: usize) -> LocalKey {
        LocalKey::named(self.0.id(index).unwrap_or(""))
    }
    fn item_extent(&self, _index: usize) -> f32 {
        ROW_H
    }
    fn fixed_extent(&self) -> Option<f32> {
        Some(ROW_H)
    }
}

/// The hierarchy panel.
#[derive(Debug, Default)]
pub struct Hierarchy {
    collapsed: BTreeSet<String>,
    pub(super) rows: index::Shown,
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
    /// The text of the filter field: while it has some, or there are chips, only the matching
    /// rows and their parents are listed.
    pub(super) filter: String,
    /// The finished terms of the filter, each a chip.
    chips: Vec<query::Term>,
    /// The rows folded while the filter is on.
    filter_folds: BTreeSet<String>,
    /// What the menu of terms lists.
    facets: filter::Facets,
    /// What the terms of the filter found last (HO-9).
    finder: query::Finder,
    /// The nodes the rows of the filter were made of.
    found: Vec<usize>,
    /// The text of the search of the targets menu.
    targets_query: String,
    /// The tree index of the scene revision shown and the last filter (HO-3).
    index: index::IndexCache,
    /// The errors and warnings the rows were made with ([`index::stamp`]).
    problems: u64,
    /// The folds the person saved (HO-6).
    folds: view::FoldMemory,
}

/// The part of a row an event reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Body,
    Twisty,
    Eye,
    Lock,
    Badge,
}

impl Hierarchy {
    /// The rows shown now.
    #[must_use]
    pub fn rows(&self) -> Vec<Row> {
        self.rows.to_vec()
    }

    fn refresh(&mut self, shared: &Shared) {
        let problems = index::stamp(&shared.diagnostics);
        let same = std::mem::replace(&mut self.problems, problems) == problems;
        if !self.rebuild && !shared.changed && same {
            // What is hidden, locked or selected changes with no change of the scene.
            let follows = self.filtering() && self.query().asks_a_state();
            if !follows || self.find(shared) == self.found {
                return;
            }
        }
        self.rows = if shared.project.as_ref().is_some_and(|p| p.scene().is_some()) {
            self.read_index(shared);
            self.keep_folds(shared, false);
            self.index.sort(shared.sort());
            self.count_facets(shared);
            if self.filtering() {
                self.found = self.find(shared);
                self.index.found(&self.filter_folds, &self.found)
            } else {
                self.index.rows(&self.collapsed, "")
            }
        } else {
            index::Shown::default()
        };
        self.rebuild = false;
        let mut list = VirtualList::new(OVERSCAN);
        list.reset(&Source(&self.rows));
        self.list = Some(list);
        if let Some(r) = &self.renaming {
            if self.rows.position(r).is_none() {
                self.renaming = None;
            }
        }
    }

    fn order(&self) -> Vec<&str> {
        self.rows.ids().collect()
    }

    /// Shows the children of `id`.
    pub(super) fn expand(&mut self, id: &str) {
        let shown = self.folds_shown().remove(id);
        if self.collapsed.remove(id) || shown {
            self.rebuild = true;
        }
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
                Some(k) if k == LocalKey::named(LOCK) => part = Part::Lock,
                Some(k) if k == LocalKey::named(BADGE) => part = Part::Badge,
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
        let folds = self.folds_shown();
        if !folds.remove(id) {
            folds.insert(id.to_owned());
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
                let collapsed = self.folds_shown().contains(&p);
                if collapsed == (key == Key::Right) {
                    self.toggle(&p);
                }
            }
            // The pivot edit its menu started, as in the viewport.
            Key::Escape => cx.shared.view.set_pivot_edit(None),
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
            EventKind::DragStart { origin } => {
                self.drag = None;
                self.drag_event(cx, node, Some(*origin), false);
            }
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
                    Part::Twisty
                        if self.modifiers.contains(Modifiers::SHIFT)
                            || self.modifiers.contains(Modifiers::ALT) =>
                    {
                        return self.toggle_branch(cx.shared, &id);
                    }
                    Part::Twisty => return self.toggle(&id),
                    Part::Lock => return cx.shared.toggle_locked(&id),
                    Part::Eye => return cx.shared.toggle_hidden(&id),
                    Part::Badge => return self.show_problems(cx.shared, &id),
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
            EventKind::Key(k) if k.pressed => {
                // The keys of a field are its text's.
                let field = node.filter(|n| cx.tree.kind(*n) == Some(NodeKind::TextInput));
                match field.and_then(|n| cx.tree.local_key(n)) {
                    None => self.on_key(cx, k.key, k.modifiers),
                    Some(name) if name == LocalKey::named(FILTER) => self.filter_key(cx, k.key),
                    Some(_) => {}
                }
            }
            _ => {}
        }
    }

    fn start_rename(&mut self, cx: &mut PanelCx<'_>, id: &str) {
        self.renaming = Some(id.to_owned());
        self.rename_refused = false;
        cx.focus_field = Some(RENAME.to_owned());
    }

    fn on_field(&mut self, cx: &mut PanelCx<'_>, field: &str, event: &FieldEvent) {
        if field == FILTER {
            return self.on_filter(cx, event);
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
                let same = self.rows.iter().any(|(r, _)| r.id == id && r.name == *name);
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
                .and_then(|n| crate::panel::path_from(cx.tree, n, &[LIST.to_owned()]))
                .and_then(|n| cx.tree.layout_abs_rect(n))
                .map_or([0.0, 0.0], |r| [r.x, r.y]);
            let at = if self.models_child { self.menu_at } else { top };
            cx.open_menu = Some((vec![add::MODELS.to_owned()], at));
        } else if add::add(cx.shared, id, args).is_some() {
            self.clear_filter(cx);
        }
    }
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
    let mut entries = vec![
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
    ];
    entries.extend(group::entries(shared));
    entries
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
    entries.extend(group::list_entries(shared));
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
            spec(SHOW_MARKS, "Show the component marks of the hierarchy")
                .title("cmd.hierarchy.show_marks")
                .category("view")
                .when(PROJECT_OPEN),
        ];
        specs.extend(several::specs());
        specs.extend(group::specs());
        specs.extend(view::specs());
        specs.extend(filter::specs());
        specs.extend(add::specs());
        specs
    }

    fn menu(&self, shared: &Shared) -> Option<Vec<(&'static str, Option<bool>)>> {
        let ids = [
            CREATE,
            group::NEW_FOLDER,
            several::SELECT_ALL,
            group::EXPAND_ALL,
            group::COLLAPSE_ALL,
        ];
        let sorts = view::Sort::ALL.map(|s| (s.command(), Some(s == shared.sort())));
        let marks = (SHOW_MARKS, Some(shared.hierarchy_look().marks));
        let ids = ids.map(|id| (id, None)).into_iter();
        Some(ids.chain(sorts).chain([marks]).collect())
    }

    fn declare(&mut self, view: &PanelView<'_>) -> PanelDecl {
        self.recall_folds(view.shared);
        self.drag_unfold(view.time_ms);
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
        // A viewport pick scrolls its row into the middle of the list, a drag near an edge the
        // list; the rows of that window are declared now, and the host scrolls after the layout.
        let dragged = self.drag_frame(view, list_node, offset);
        let scroll = reveal
            .and_then(|id| self.reveal_offset(&id, offset, viewport.max(ROW_H)))
            .or(dragged)
            .map(|y| {
                offset = y;
                (vec![LIST.to_owned()], y)
            });
        // The row a drag began on holds the pointer: it stays declared wherever the list is.
        let held = self.drag.as_ref().and_then(|d| self.rows.position(&d.id));
        let window = self
            .list
            .get_or_insert_with(|| VirtualList::new(OVERSCAN))
            .window(offset, viewport.max(ROW_H), held.as_slice());
        self.names.clear();
        let mut list_style = LayoutStyle::column();
        list_style.grow = 1.0;
        list_style.basis = Len::Px(0.0);
        list_style.min_height = Len::Px(0.0);
        let list = Widget::new(Decl::named(LIST, NodeKind::Scroll))
            .with_layout(list_style)
            .with_props(NodeProps::new().focusable(true));
        let width = list_node
            .and_then(|n| view.tree.layout_rect(n))
            .map(|r| r.w);
        let list = self.list_rows(list, &window, width, view, &m);
        let mut content_style = LayoutStyle::column();
        content_style.grow = 1.0;
        let body = if self.rows.is_empty() && !self.filtering() && view.shared.project.is_some() {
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
            widget = widget
                .child(self.filter_bar(view, &m, &mut fields))
                .children(self.chip_row(view, view.node));
        }
        let widget = widget
            .child(body)
            .child(menu_widget(&m, view.shared))
            .child(self.filter_menu(view.shared, &m))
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
                .find(|(r, _)| r.id == *id)
                .map_or_else(String::new, |(r, _)| r.name.to_owned());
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

    fn dragging(&self) -> Dragging {
        self.drag.as_ref().map(RowDrag::asks).unwrap_or_default()
    }

    fn on_event(&mut self, cx: &mut PanelCx<'_>, event: &PanelEvent<'_>) {
        self.report_folds(cx.shared);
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
            group::ORGANISE => group::organise(cx.shared, args),
            SHOW_MARKS => cx.shared.toggle_marks(),
            "scene.entity.rename" => match cx.shared.selection.primary().map(str::to_owned) {
                Some(p) => self.start_rename(cx, &p),
                None => return false,
            },
            _ => {
                return self.grouping(cx.shared, id)
                    || self.sort_by(cx.shared, id)
                    || self.filter_command(cx, id, args)
                    || self.several(cx, id, args)
            }
        }
        true
    }
}
