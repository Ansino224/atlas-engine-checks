//! The inspector panel (`atlas.inspector`), after the approved canvas (CG-5 of studio-ux-v2): a
//! header with the entity's icon tile, name, id, lock, Simple and Complete switch and property
//! filter ([`inspector_head`](super::inspector_head)), then the fields as rows of a virtualised
//! property grid. A field whose value is a struct is a component (a collapsible header with its
//! icon and its more menu); the editor of each field follows its value, its reflected type and
//! the engine's field meanings (see [`inspector_rows`](super::inspector_rows)): numbers in the
//! mono face, a slider beside a number with a small declared range, `-` and `+` steppers beside
//! another single number, vectors on one row with coloured axis labels and their unit after
//! them, rotation in Euler degrees, dropdowns, colours as a swatch (which opens the colour
//! picker, [`color_picker`](super::color_picker)) and hex, check boxes, text.
//!
//! A number is changed by dragging it or its label horizontally, by the wheel over it, by the
//! arrows while it has focus (Ctrl a tenth of the step, Shift ten steps), by its steppers or its
//! slider, kept in the range its field declares; a click, `Enter` or a typed digit turns it into a
//! text field that takes a number or an [`expression`](super::expression). `Enter`, `Tab` and a
//! click elsewhere write it, `Escape` puts the number back; a text that has no value stays, with
//! the reason under it. Each change is one scene command (one undo step): a drag shows its value
//! in the inspector and the viewport while it moves and runs one command on release. A refused
//! edit shows the field invalid with the coded error's first hint on hover; a value outside its
//! range has a line under it with the code as a link ([`inspector_range`](super::inspector_range)).

use std::collections::{BTreeMap, BTreeSet};

use atlas_ui::containers::{ListSource, VirtualList};
use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len};
use atlas_ui::widgets::{FieldKind, Metrics, Widget};
use atlas_ui::{Decl, LocalKey, NodeKind, NodeProps};
use atlas_ui_style::{resolve, ColorRole, Component, State, Theme};
use atlas_ui_text::FieldSpec;

use super::color_picker::{self, Picking};
use super::expression::ExpressionError;
use super::inspector_asset::has_picker;
use super::inspector_fields::Edit;

use super::inspector_parts::{check_box, drop_button, swatch};
use super::inspector_range::{HINT_H, HINT_PREFIX};
use super::number::{hex, to_srgb};
use crate::look::empty_state;
use crate::panel::{FieldDecl, Panel, PanelDecl, PanelEvent, PanelView, Shared, CONTENT};

pub use super::color_picker::{PICKER, PICKER_ALPHA, PICKER_HUE, PICKER_SV};
pub use super::inspector_clip::{
    clip_text, read_clip, Clip, CLIP_TYPE, CLIP_VERSION, COPY, PASTE, RESET,
};
pub use super::inspector_head::{COMPLETE, LOCK_COMMAND, SIMPLE};
pub use super::inspector_list::{ITEM_ADD, ITEM_DOWN, ITEM_REMOVE, ITEM_UP};
pub use super::inspector_range::{out_of_range, SHOW_PROBLEM};
pub use super::inspector_rows::{
    common_rows, rows, ItemAt, Mode, Row, RowKind, VectorRow, NAME_ROW, SLIDER_SPAN,
};
pub use super::inspector_script::{ScriptRow, FIELD_RESET, TAG};
use super::inspector_wrap::{Form, Measure};

/// The slot id.
pub const ID: &str = "atlas.inspector";
/// The name of the property list.
pub const GRID: &str = "grid";
/// The name of the add-component menu.
pub const ADD_MENU: &str = "add_menu";
/// The name of the box of the add menu (its search field and its list).
pub const ADD_BOX: &str = "box";
/// The name of the scrolling list of the add menu.
pub const ADD_LIST: &str = super::pick_list::LIST;
/// The name of the search field of the add menu.
pub const ADD_SEARCH: &str = "search";
/// The name of the menu of a dropdown's names.
pub const CHOICE_MENU: &str = "choice_menu";
/// The name of the component menu (Reset, Copy, Paste, Remove) of a component or a field.
pub const ROW_MENU: &str = "row_menu";
/// The name of a component's more button, which opens its menu.
pub const MORE: &str = "more";
/// The name of a colour's swatch.
pub const SWATCH: &str = "swatch";
/// The name of the unit label after a row's numbers.
pub const UNIT: &str = "unit";
/// The name of the Simple and Complete switch of the header.
pub const MODE: &str = "mode";
/// The name of the header (icon tile, name, id, lock, mode, filter).
pub const HEAD: &str = "head";
/// The name of the header's icon tile.
pub const TILE: &str = "tile";
/// The name of the entity id under the name.
pub const ENTITY_ID: &str = "entity_id";
/// The name of the lock button.
pub const LOCK: &str = "lock";
/// The name (and field id) of the property filter.
pub const FILTER: &str = "filter";
/// The name of a range field's slider.
pub const SLIDER: &str = "slider";
/// The name of the stepper that takes one step off.
pub const STEP_DOWN: &str = "step_down";
/// The name of the stepper that adds one step.
pub const STEP_UP: &str = "step_up";
/// The name of the code link of a value outside its range.
pub const LINK: &str = "code";

pub(super) const ROW_H: f32 = 28.0; // fixed: the row of the approved canvas (studio-visual-language 7.2)
const SECTION_H: f32 = 36.0; // fixed: the component header of the approved canvas
pub(super) const ADD_H: f32 = 46.0; // fixed: the 34 px add button of the approved canvas and its padding
const OVERSCAN: usize = 4; // fixed: rows declared beyond the viewport on each side
/// The label column: a share of the row between two widths (studio-visual-language 11).
const LABEL_SHARE: f32 = 0.4; // fixed: the label column of the property row spec
const LABEL_MIN: f32 = 96.0; // fixed: the narrowest label column
const LABEL_MAX: f32 = 160.0; // fixed: the widest label column

/// The width of the label column of a row `inner` wide.
pub(super) fn label_width(inner: f32) -> f32 {
    (LABEL_SHARE * inner).clamp(LABEL_MIN, LABEL_MAX)
}

/// The part of a row a pointer is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// The number itself.
    Number,
    /// Its label or axis letter (a drag handle).
    Handle,
    /// The dropdown button.
    Choice,
    /// A colour's swatch (opens the picker).
    Swatch,
    /// The track of a range field.
    Slider,
}

/// A drag of a number.
#[derive(Clone, Debug)]
pub(super) struct Scrub {
    /// The field id (`<row>` or `<row>#<index>`).
    pub field: String,
    /// Where the press was, x.
    pub origin: f32,
    /// The value at the press.
    pub start: f64,
    /// Past the slop: a drag, not a click.
    pub moved: bool,
    /// The press was on the number itself: without a drag its release starts typing.
    pub edits: bool,
    /// On a slider: the left edge and the width of its track (the value follows the pointer).
    pub track: Option<[f32; 2]>,
}

/// A number shown as a text field to type into.
#[derive(Clone, Debug, Default)]
pub(super) struct Typing {
    /// The text as typed so far.
    pub text: String,
    /// The edit began with a typed character: the text is not selected.
    pub seeded: bool,
    /// Why the text has no value, once it was to be written.
    pub error: Option<ExpressionError>,
}

/// A refused edit: the code and the first hint.
#[derive(Clone, Debug)]
pub(super) struct Refused {
    pub tip: String,
}

/// One line of the grid: a row, or the line under a row whose value is outside its range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Line {
    Row(usize),
    Hint(usize),
}

/// The inspector panel.
#[derive(Debug, Default)]
pub struct Inspector {
    pub(super) folded: BTreeSet<String>,
    pub(super) rows: Vec<Row>,
    pub(super) entity: Option<String>,
    /// Every selected entity that exists, the primary one first: what an edit writes.
    pub(super) selected: Vec<String>,
    /// The entities the lock holds the inspector on (none: it follows the selection).
    pub(super) locked: Option<Vec<String>>,
    /// The text of the property filter.
    pub(super) filter: String,
    /// The lines the grid shows.
    pub(super) lines: Vec<Line>,
    /// The text of the add menu's search field.
    pub(super) add_query: String,
    pub(super) rebuild: bool,
    pub(super) refused: BTreeMap<String, Refused>,
    pub(super) names: BTreeMap<LocalKey, String>,
    pub(super) list: Option<VirtualList>,
    /// The number being dragged.
    pub(super) scrub: Option<Scrub>,
    /// The value a drag shows before its command runs.
    pub(super) preview: Option<(String, f64)>,
    /// The numbers shown as text fields to type into, by field id: the one being typed into and
    /// those left with a text that has no value.
    pub(super) typing: BTreeMap<String, Typing>,
    /// The row whose dropdown menu is declared.
    pub(super) choosing: Option<String>,
    /// The row whose component menu is declared.
    pub(super) menu_row: Option<String>,
    /// The open picker of a field that names a file.
    pub(super) assets: Option<super::inspector_asset::Picker>,
    /// The open colour picker.
    pub(super) picking: Option<Picking>,
    /// The key of the row the pointer or the keyboard is on.
    pub(super) near: Option<String>,
    /// The key of the row that took the last press or key.
    pub(super) used: Option<String>,
    /// Simple or Complete.
    pub(super) mode: Mode,
    /// The space between a number box's edge and its number: the number field's padding of
    /// the theme and density (studio-visual-language section 11).
    pub(super) number_pad: f32,
    /// What the forms of the rows are measured with.
    pub(super) measure: Measure,
    /// The form of each row.
    pub(super) forms: Vec<Form>,
}

/// The heights of the lines of the grid.
struct Source(Vec<f32>);

impl ListSource for Source {
    fn item_count(&self) -> usize {
        self.0.len()
    }
    fn key(&self, index: usize) -> LocalKey {
        LocalKey::from_id(index as u64)
    }
    fn item_extent(&self, index: usize) -> f32 {
        self.0.get(index).copied().unwrap_or(ROW_H)
    }
    fn fixed_extent(&self) -> Option<f32> {
        None
    }
}

pub(super) fn fixed(style: &mut LayoutStyle, w: f32) {
    style.width = Len::Px(w);
    style.shrink = 0.0;
}

/// The style of the label column: the same share of every row, so the values line up.
pub(super) fn label_column() -> LayoutStyle {
    let mut style = LayoutStyle::for_kind(NodeKind::Label);
    style.width = Len::Pct(LABEL_SHARE);
    style.min_width = Len::Px(LABEL_MIN);
    style.max_width = Len::Px(LABEL_MAX);
    style.shrink = 0.0;
    style
}

/// The padding of a row of the grid.
pub(super) fn row_padding() -> Edges {
    Edges::xy(Len::Px(6.0), Len::Px(1.0))
}

fn row_style(height: f32) -> LayoutStyle {
    let mut style = LayoutStyle::row();
    style.height = Len::Px(height);
    style.shrink = 0.0;
    style.padding = row_padding();
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(super::inspector_wrap::ROW_GAP);
    }
    style
}

/// The style of a value that takes an equal share of the rest of the row.
pub(super) fn grow_style() -> LayoutStyle {
    let mut style = LayoutStyle::row();
    style.grow = 1.0;
    style.basis = Len::Px(0.0);
    style.min_width = Len::Px(0.0);
    style.height = Len::Px(ROW_H - 2.0);
    style
}

/// The shown label of a row: the localised name of its component or field (the reflected name
/// in title case without one), `Item <n>` for an item of a list; the row's own label (empty)
/// for the name and add rows.
pub(super) fn shown_label(row: &Row, shared: &Shared) -> String {
    if let (Some(at), true) = (row.item, row.label.is_empty()) {
        return shared.text("inspector.item", &[("n", &at.index.to_string())]);
    }
    if row.script.is_some() {
        // The words of the script's author, which no catalogue has; a group's as they are.
        return match row.kind {
            RowKind::Group { .. } => row.label.clone(),
            _ => crate::shared::title_case(&row.label),
        };
    }
    match (&row.kind, &row.component, &row.field) {
        (RowKind::Section { .. }, Some(c), _) => shared.component_name(c),
        (_, _, Some(_)) => shared.field_name(&row.label),
        (_, Some(f), None) => shared.field_name(f),
        _ => row.label.clone(),
    }
}

impl Inspector {
    /// The rows shown now.
    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The primary entity and every other one the inspector shows: the lock's entities that
    /// still exist, else the selection's.
    fn targets(&self, shared: &Shared) -> (Option<String>, Vec<String>) {
        let Some(scene) = shared.project.as_ref().and_then(|p| p.scene()) else {
            return (None, Vec::new());
        };
        let exists = |id: &&String| scene.entity(id).is_some();
        if let Some(ids) = &self.locked {
            let kept: Vec<String> = ids.iter().filter(exists).cloned().collect();
            return (kept.first().cloned(), kept);
        }
        let Some(primary) = shared.selection.primary().map(str::to_owned) else {
            return (None, Vec::new());
        };
        let selected = std::iter::once(&primary)
            .chain(shared.selection.ids().iter().filter(|id| **id != primary))
            .filter(exists)
            .cloned()
            .collect();
        (Some(primary), selected)
    }

    fn refresh(&mut self, shared: &Shared) {
        let (entity, selected) = self.targets(shared);
        if !self.rebuild && !shared.changed && entity == self.entity && selected == self.selected {
            return;
        }
        if entity != self.entity || selected != self.selected {
            self.refused.clear();
            self.typing.clear();
            self.scrub = None;
            self.preview = None;
            self.picking = None;
        }
        let scene = shared.project.as_ref().and_then(|p| p.scene());
        self.rows = match (scene, &*shared.project) {
            (Some(scene), Some(p)) => {
                let entities: Vec<_> = selected.iter().filter_map(|id| scene.entity(id)).collect();
                common_rows(&entities, p.components(), &self.folded, self.mode)
            }
            _ => Vec::new(),
        };
        self.selected = selected;
        let open = |k: &String| self.rows.iter().any(|r| r.key == *k);
        if !self.picking.as_ref().is_some_and(|p| open(&p.row)) {
            self.picking = None;
        }
        self.entity = entity;
        self.rebuild = false;
        self.lines = self
            .shown_rows(shared)
            .into_iter()
            .flat_map(|i| {
                let row = &self.rows[i];
                let script = row.script.as_ref().is_some_and(|s| s.has_problem());
                let hint =
                    script || row.outside().is_some() || self.typing_error(&row.key).is_some();
                let hint = hint.then_some(Line::Hint(i));
                std::iter::once(Line::Row(i)).chain(hint)
            })
            .collect();
        self.forms.clear();
        self.make_list();
    }

    /// The heights of the lines as a list.
    pub(super) fn make_list(&mut self) {
        let mut list = VirtualList::new(OVERSCAN);
        list.reset(&Source(
            self.lines.iter().map(|l| self.extent(*l)).collect(),
        ));
        self.list = Some(list);
    }

    /// The height of a line of the grid.
    fn extent(&self, line: Line) -> f32 {
        match line {
            Line::Hint(_) => HINT_H,
            Line::Row(i) => match self.rows.get(i).map(|r| &r.kind) {
                Some(RowKind::Section { .. }) => SECTION_H,
                Some(RowKind::Add) => ADD_H,
                Some(RowKind::Group { .. }) => super::inspector_script::GROUP_H,
                _ => self.forms.get(i).copied().unwrap_or_default().height(),
            },
        }
    }

    /// The name of the primary entity.
    pub(super) fn primary_name(&self, shared: &Shared) -> String {
        let scene = shared.project.as_ref().and_then(|p| p.scene());
        self.entity
            .as_deref()
            .and_then(|id| scene?.entity(id)?.name.clone())
            .unwrap_or_default()
    }

    fn row_widget(
        &self,
        row: &Row,
        height: f32,
        cx: (&Shared, &Metrics, &Theme),
        fields: &mut Vec<FieldDecl>,
    ) -> Widget {
        let (shared, m, theme) = cx;
        if let RowKind::Group { open } = row.kind {
            return Self::group_widget(row, open, theme);
        }
        let section = matches!(row.kind, RowKind::Section { .. });
        let component = if section {
            Component::GroupHeader
        } else {
            Component::PropertyRow
        };
        let mut style = row_style(height);
        if matches!(row.kind, RowKind::Add) {
            style.padding = Edges::xy(Len::Px(6.0), Len::Px(6.0));
        }
        let form = self.form(row);
        form.row(&mut style);
        let mut w = Widget::new(Decl::named(&row.key, NodeKind::Panel).component(component))
            .with_layout(style);
        if section {
            w = w.with_props(NodeProps::new().reacts());
        }
        let shown = shown_label(row, shared);
        let label = Widget::new(
            Decl::named("label", NodeKind::Label)
                .component(Component::FieldLabel)
                .text(shown.as_str()),
        )
        .with_layout(form.label(label_column()));
        let label = Self::tipped(row, shared, label);
        let mixed = row.is_mixed(None);
        let plain = |id: String, value: String| Edit {
            id,
            spec: FieldSpec::default(),
            value,
            kind: FieldKind::Text,
            mixed,
        };
        let w = match &row.kind {
            // The name is in the header.
            RowKind::Name | RowKind::Group { .. } => w,
            RowKind::Section { open } => {
                w.children(Self::section_widgets(row, &shown, theme, *open))
            }
            RowKind::Scalar(atlas_reflect::Value::Bool(b)) => {
                w.child(label)
                    .child(check_box(&shown, (!mixed).then_some(*b), m, theme))
            }
            RowKind::Scalar(atlas_reflect::Value::Str(s)) if has_picker(row) => w
                .child(label)
                .child(Self::asset_button(row, s, shared, theme)),
            RowKind::Scalar(atlas_reflect::Value::Str(s)) => w.child(label).child(
                self.field_widget(row, shared, m, fields, plain(row.key.clone(), s.clone())),
            ),
            RowKind::Scalar(_) => self.scalar_widgets(w, row, &shown, cx, fields),
            RowKind::Vector(v) => self.vector_widgets(w.child(label), row, v, cx, fields),
            RowKind::Choice { current, .. } => {
                let mark = shared.text("inspector.mixed", &[]);
                let text = if mixed {
                    mark
                } else {
                    shared.choice_name(current)
                };
                w.child(label).child(drop_button(&row.key, &text, theme))
            }
            RowKind::Color(channels) => {
                let shown = match &self.picking {
                    Some(p) if p.row == row.key => p.channels(),
                    _ => channels.clone(),
                };
                w.child(label)
                    .child(swatch(&shown))
                    .child(self.field_widget(
                        row,
                        shared,
                        m,
                        fields,
                        plain(row.key.clone(), hex(&to_srgb(channels))),
                    ))
            }
            RowKind::Other(t) => {
                let value = Widget::new(Decl::named("value", NodeKind::Label).text(t.as_str()));
                w.child(label).child(match row.script {
                    // Its end stays free for the reset button.
                    Some(_) => value.with_layout(grow_style()),
                    None => value,
                })
            }
            RowKind::List { .. } | RowKind::Item => Self::list_head(w, label, row, shared, theme),
            RowKind::Add => w.child(Self::add_widget(shared, theme)),
        };
        self.with_reset(Self::list_buttons(w, row, theme), row, theme)
    }
}

impl Inspector {
    /// The inspected asset's rows, unless the inspector is locked on an entity.
    fn asset(&mut self, view: &PanelView<'_>) -> Option<PanelDecl> {
        let asset = view.shared.shaders.asset();
        let asset = asset.filter(|_| self.locked.is_none())?;
        self.names.clear();
        Some(super::asset::declare(asset, view))
    }
}

impl Panel for Inspector {
    fn id(&self) -> &'static str {
        ID
    }

    fn title_key(&self) -> &'static str {
        "panel.inspector"
    }

    fn declare(&mut self, view: &PanelView<'_>) -> PanelDecl {
        if let Some(decl) = self.asset(view) {
            return decl;
        }
        self.refresh(view.shared);
        let m = Metrics::default();
        let style = view.tree.style_context();
        let field = resolve(
            Component::NumberField,
            State::Rest,
            style.theme(),
            style.density(),
        );
        self.number_pad = f32::from(field.pad_x);
        let grid_node = view.node.and_then(|n| view.tree.at(n, &[GRID]));
        let (offset, viewport) = grid_node.map_or((0.0, 0.0), |n| {
            (
                view.tree.scroll_offset(n).map_or(0.0, |o| o[1]),
                view.tree.layout_rect(n).map_or(0.0, |r| r.h),
            )
        });
        let width = grid_node
            .and_then(|n| view.tree.layout_rect(n))
            .map(|r| r.w);
        let measure = Measure::of(view, width, self.number_pad);
        self.take_forms(measure);
        let list = self.list.get_or_insert_with(|| VirtualList::new(OVERSCAN));
        let window = list.window(offset, viewport.max(ROW_H), &[]);
        let (first, end) = (
            window.first().min(self.lines.len()),
            window.end().min(self.lines.len()),
        );
        let (top, bottom) = (
            list.offset_of(first),
            (list.total_extent() - list.offset_of(end)).max(0.0),
        );
        let mut grid_style = LayoutStyle::column();
        grid_style.grow = 1.0;
        grid_style.basis = Len::Px(0.0);
        grid_style.min_height = Len::Px(0.0);
        let spacer = |name: &str, h: f32| {
            let mut s = LayoutStyle::column();
            s.height = Len::Px(h);
            s.shrink = 0.0;
            Widget::new(Decl::named(name, NodeKind::Container)).with_layout(s)
        };
        let mut grid = Widget::new(Decl::named(GRID, NodeKind::Scroll))
            .with_layout(grid_style)
            .child(spacer("top", top));
        let mut fields = Vec::new();
        let theme = view.tree.style_context().theme();
        self.names.clear();
        for line in &self.lines[first..end] {
            let cx = (view.shared, &m, theme);
            let shown = match *line {
                Line::Row(i) => self.rows.get(i).map(|row| {
                    let w = self.row_widget(row, self.extent(*line), cx, &mut fields);
                    (row.key.clone(), w)
                }),
                Line::Hint(i) => self.rows.get(i).and_then(|row| {
                    let w = self.hint(row, view.shared, theme)?;
                    Some((format!("{HINT_PREFIX}{}", row.key), w))
                }),
            };
            if let Some((key, w)) = shown {
                self.names.insert(LocalKey::named(&key), key);
                grid = grid.child(w);
            }
        }
        grid = grid.child(spacer("bottom", bottom));
        let mut content = LayoutStyle::column();
        content.grow = 1.0;
        let mut widget =
            Widget::new(Decl::named(CONTENT, NodeKind::Container)).with_layout(content);
        if !self.rows.is_empty() {
            widget = widget.child(self.head(view.shared, &m, theme, &mut fields));
        }
        let mut widget = widget
            .child(if self.rows.is_empty() {
                empty_state([])
            } else {
                grid
            })
            .child(self.add_menu(view.shared, &m, &mut fields))
            .child(self.asset_menu(view.shared, &m, &mut fields))
            .child(self.choice_menu(view.shared, &m))
            .child(self.row_menu(view.shared, &m));
        if let Some(p) = &self.picking {
            let marks = view.tree.style_context().theme().color(ColorRole::Text);
            widget = widget.child(color_picker::widget(p, marks));
        }
        PanelDecl {
            widget,
            fields,
            scroll: None,
        }
    }

    fn menu(&self, _shared: &Shared) -> Option<Vec<(&'static str, Option<bool>)>> {
        Some(vec![(LOCK_COMMAND, Some(self.locked.is_some()))])
    }

    fn commands(&self) -> Vec<atlas_command::CommandSpec> {
        let mut specs = super::inspector_clip::specs();
        specs.push(super::inspector_head::lock_spec());
        specs.push(super::inspector_range::spec_of());
        specs.push(super::inspector_asset::spec_of());
        specs.push(super::asset::spec_of());
        specs
    }

    fn on_event(&mut self, cx: &mut crate::panel::PanelCx<'_>, event: &PanelEvent<'_>) {
        if !self.asset_event(cx, event) {
            self.event(cx, event);
        }
    }

    fn on_command(
        &mut self,
        cx: &mut crate::panel::PanelCx<'_>,
        id: &str,
        args: &atlas_reflect::Value,
    ) -> bool {
        match id {
            LOCK_COMMAND => {
                self.locked = match self.locked.take() {
                    Some(_) => None,
                    None => (!self.selected.is_empty()).then(|| self.selected.clone()),
                };
                self.rebuild = true;
                true
            }
            SHOW_PROBLEM => self.show_problem(cx, args),
            super::asset::SHOW_ERROR => {
                super::asset::show_error(cx.shared);
                true
            }
            super::inspector_asset::DROP => {
                self.drop_asset(cx, args);
                true
            }
            _ => self.clip_command(cx, id, args) || self.command_for_all(cx, id, args),
        }
    }
}
