//! The filter of the hierarchy (HO-5, hierarchy-organisation section 5): the field with the
//! count of what it found, the clear button and the menu of terms; a chip for each finished term
//! with a key, in a row that is there only while there is a chip; and the folds while filtering,
//! which are not the person's. The query itself is in [`query`](super::query).

use std::cell::LazyCell;
use std::collections::{BTreeMap, BTreeSet};

use atlas_command::CommandSpec;
use atlas_reflect::Value;
use atlas_scene::Kind;
use atlas_ui::input::{HitMode, Key as InputKey};
use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len, Position};
use atlas_ui::widgets::{
    menu, text_field, with_tooltip, Access, FieldKind, MenuEntry, MenuItemSpec, Metrics, Role,
    Widget, FIELD_TEXT,
};
use atlas_ui::{Decl, LocalKey, NodeKind, NodeProps, UiNode};
use atlas_ui_style::{ColorRole, Component, StudioIcon};
use atlas_ui_text::{FieldEvent, FieldSpec};

use super::query::{Key, Query, State, Term, Test};
use super::row_list::count_label;
use super::{Hierarchy, FILTER, LIST};
use crate::commands::{spec, PROJECT_OPEN};
use crate::look::{filter_chip, icon_button, icon_in, spacer, CHIP_PAD, ICON_LIST};
use crate::panel::{
    arg_text, cut, label_width, path_from, FieldDecl, PanelCx, PanelView, Shared, CONTENT,
};
use crate::project::{obj, text};

#[cfg(test)]
#[path = "hierarchy_filter_tests.rs"]
mod tests;

/// The row of the field and its buttons, at the top of the panel.
pub const BAR: &str = "search";
/// The number of entities the filter found, inside the field.
pub const FOUND: &str = "found";
/// The button that empties the filter.
pub const CLEAR: &str = "clear";
/// The button that opens the menu of terms.
pub const FILTERS: &str = "filters";
/// The row of the chips.
pub const CHIPS: &str = "chips";
/// The menu of terms.
pub const FILTER_MENU: &str = "filter_menu";

/// Gives the filter field the focus.
pub const FIND: &str = "hierarchy.find";
/// Opens the menu of terms.
pub const FILTER_OPEN: &str = "hierarchy.filter.menu";
/// Adds a term to the filter (`{term}`, the text of it).
pub const FILTER_ADD: &str = "hierarchy.filter.add";
/// Takes a term with a key from the filter (`{term}`, the text of it).
pub const FILTER_REMOVE: &str = "hierarchy.filter.remove";
/// Empties the filter.
pub const FILTER_CLEAR: &str = "hierarchy.filter.clear";

/// The keys of the hierarchy alone act while it has the focus.
pub const FIND_WHEN: &str = "panel.focused == 'atlas.hierarchy'"; // fixed: this panel's slot id

const FIELD_H: f32 = 30.0; // fixed: the canvas's filter field
const MARGIN: f32 = 8.0; // fixed: the canvas's margin around the filter field
const PAD: f32 = 8.0; // fixed: studio-visual-language, "Search field", its padding
const GAP: f32 = 4.0; // fixed: the gap between the parts of the row and of the field

/// The kinds and the components of the scene with how many entities have each.
#[derive(Debug, Default)]
pub(super) struct Facets {
    /// The index they were counted over ([`super::index::IndexCache::builds`]).
    built: u64,
    kinds: BTreeMap<Kind, usize>,
    components: BTreeMap<String, usize>,
}

/// The commands of this file.
pub(super) fn specs() -> Vec<CommandSpec> {
    let one = |id: &str, summary: &str| {
        spec(id, summary)
            .title(&format!("cmd.{id}"))
            .category("view")
            .when(PROJECT_OPEN)
    };
    vec![
        one(FIND, "Type in the filter of the hierarchy").shortcut("Ctrl+F"),
        one(FILTER_OPEN, "Choose a filter of the hierarchy"),
        one(
            FILTER_ADD,
            "Add a term to the filter of the hierarchy (term)",
        ),
        one(
            FILTER_REMOVE,
            "Take a term from the filter of the hierarchy (term)",
        ),
        one(FILTER_CLEAR, "Empty the filter of the hierarchy"),
    ]
}

/// The words of a term on its chip.
fn words(shared: &Shared, term: &Term) -> String {
    let said = match &term.test {
        Test::Keyed(Key::Type, value) => {
            let kinds = Term::kinds(value).into_iter();
            let names = kinds.map(|k| kind_name(shared, k)).collect::<Vec<_>>();
            if names.is_empty() {
                format!("{}:{value}", Key::Type.word())
            } else {
                names.join(", ")
            }
        }
        Test::Keyed(Key::State, value) => match Term::state(value) {
            Some(state) => state_name(shared, state),
            None => format!("{}:{value}", Key::State.word()),
        },
        Test::Keyed(Key::In, value) => shared.text("hierarchy.chip.in", &[("name", value)]),
        Test::Keyed(_, value) | Test::Word(value) => value.clone(),
        Test::Unknown(key, value) => format!("{key}:{value}"),
    };
    if term.not {
        shared.text("hierarchy.chip.not", &[("term", &said)])
    } else {
        said
    }
}

fn kind_name(shared: &Shared, kind: Kind) -> String {
    shared.text(&format!("kind.{}", kind.name()), &[])
}

fn state_name(shared: &Shared, state: State) -> String {
    shared.text(&format!("hierarchy.state.{}", state.word()), &[])
}

/// `text` with a capital first letter (a chip's words as a menu's).
fn capital(text: &str) -> String {
    let mut rest = text.chars();
    let first = rest.next().into_iter().flat_map(char::to_uppercase);
    first.collect::<String>() + rest.as_str()
}

/// An item of the menu of terms: a choice adds `term`; `count` entities have it.
fn choice(id: &str, title: &str, term: String, count: Option<usize>) -> MenuEntry {
    let mut item = MenuItemSpec::new(id, title);
    item.shortcut = count.map(|n| n.to_string());
    item.command = Some((FILTER_ADD.to_owned(), obj(&[("term", Value::Str(term))])));
    MenuEntry::Item(item)
}

impl Hierarchy {
    /// What the person asked for: the chips, then the text of the field.
    pub(super) fn query(&self) -> Query {
        let mut terms = self.chips.clone();
        terms.extend(Query::parse(&self.filter).terms);
        Query { terms }
    }

    /// Whether the list is filtered.
    pub(super) fn filtering(&self) -> bool {
        !self.chips.is_empty() || !self.filter.trim().is_empty()
    }

    /// The folded rows of the list as it is shown: the person's, or those of the filter.
    pub(super) fn folds_shown(&mut self) -> &mut BTreeSet<String> {
        if self.filtering() {
            &mut self.filter_folds
        } else {
            &mut self.collapsed
        }
    }

    /// The nodes the filter finds.
    pub(super) fn find(&mut self, shared: &Shared) -> Vec<usize> {
        let query = self.query();
        if let Some(word) = query.only_word() {
            return self.index.word(word);
        }
        let Some(scene) = shared.project.as_ref().and_then(|p| p.scene()) else {
            return Vec::new();
        };
        let ids = || shared.selection.ids().iter().map(String::as_str);
        let selected = LazyCell::new(|| ids().collect::<BTreeSet<_>>());
        let is = |state: State, id: &str| match state {
            State::Hidden => shared.view.draw.is_hidden(id),
            State::Locked => shared.is_locked(id),
            State::Selected => selected.contains(id),
            // A problem is in the index; the instances of a scene are not rows yet (L-studio-117).
            State::Problem | State::Prefab => false,
        };
        let index = self.index.current();
        (self.finder).find(&query, scene.entities(), index, self.index.builds, &is)
    }

    /// The filter changed: the rows are read again, and one that ended leaves no folds.
    fn filtered_anew(&mut self) {
        if !self.filtering() {
            self.filter_folds.clear();
        }
        self.rebuild = true;
    }

    /// Empties the filter.
    pub(super) fn clear_filter(&mut self, cx: &mut PanelCx<'_>) {
        self.chips.clear();
        self.filter.clear();
        cx.set_field = Some((FILTER.to_owned(), String::new()));
        self.filtered_anew();
    }

    /// Adds a chip, once.
    fn add_chip(&mut self, term: Term) {
        if !self.chips.contains(&term) {
            self.chips.push(term);
        }
    }

    /// The field says something: typed text whose finished terms become chips, or `Escape`,
    /// which empties the filter and, when it is empty, goes back to the list.
    pub(super) fn on_filter(&mut self, cx: &mut PanelCx<'_>, event: &FieldEvent) {
        match event {
            FieldEvent::Changed { text, .. } => {
                let (terms, rest) = Query::take_finished(text);
                if !terms.is_empty() {
                    cx.set_field = Some((FILTER.to_owned(), rest.clone()));
                }
                for term in terms {
                    self.add_chip(term);
                }
                self.filter = rest;
                self.filtered_anew();
            }
            FieldEvent::Committed { text, .. } => {
                if *text != self.filter {
                    self.filter.clone_from(text);
                    self.filtered_anew();
                }
            }
            FieldEvent::Reverted { .. } => {
                if !self.filtering() {
                    cx.focus_field = Some(LIST.to_owned());
                }
                self.clear_filter(cx);
            }
        }
    }

    /// A key in the filter field: `Down` goes to the first row.
    pub(super) fn filter_key(&mut self, cx: &mut PanelCx<'_>, key: InputKey) {
        if key != InputKey::Down {
            return;
        }
        if let Some(first) = self.rows.id(0) {
            cx.shared.selection.set(first);
            cx.focus_field = Some(LIST.to_owned());
        }
    }

    /// A command of this file: `true` when it took the call.
    pub(super) fn filter_command(&mut self, cx: &mut PanelCx<'_>, id: &str, args: &Value) -> bool {
        let terms = || Query::parse(&arg_text(args, "term").unwrap_or_default()).terms;
        match id {
            FIND => cx.focus_field = Some(FILTER.to_owned()),
            FILTER_CLEAR => self.clear_filter(cx),
            FILTER_ADD => {
                for term in terms() {
                    self.add_chip(term);
                }
                self.filtered_anew();
            }
            FILTER_REMOVE => {
                let gone = terms();
                self.chips.retain(|t| !gone.contains(t));
                self.filtered_anew();
            }
            FILTER_OPEN => {
                let path = [BAR, FILTERS].map(str::to_owned);
                let button = cx.node.and_then(|n| path_from(cx.tree, n, &path));
                let at = button.and_then(|b| cx.tree.layout_abs_rect(b));
                let at = at.map_or([0.0, 0.0], |r| [r.x, r.y + r.h]);
                cx.open_menu = Some((vec![FILTER_MENU.to_owned()], at));
            }
            _ => return false,
        }
        true
    }

    /// The field with its count, and the buttons after it.
    pub(super) fn filter_bar(
        &self,
        view: &PanelView<'_>,
        m: &Metrics,
        fields: &mut Vec<FieldDecl>,
    ) -> Widget {
        let (shared, theme) = (view.shared, view.tree.style_context().theme());
        let label = shared.text("hierarchy.filter", &[]);
        fields.push(FieldDecl {
            id: FILTER.to_owned(),
            path: [CONTENT, BAR, FILTER].map(str::to_owned).to_vec(),
            spec: FieldSpec::default(),
            value: self.filter.clone(),
            invalid: false,
        });
        let mut style = LayoutStyle::row();
        style.height = Len::Px(FIELD_H);
        style.grow = 1.0;
        style.basis = Len::Px(0.0);
        style.min_width = Len::Px(0.0);
        style.padding = Edges::xy(Len::Px(PAD), Len::Px(0.0));
        if let Container::Stack(s) = &mut style.container {
            s.align = Align::Center;
            s.gap = Len::Px(GAP);
        }
        let tone = theme.color(ColorRole::TextTertiary);
        let mut field = text_field(FILTER, m, &label, &label, FieldKind::Text, false, false)
            .with_layout(style)
            .with_props(NodeProps::new().hit(HitMode::Solid));
        let count = self.filtering().then(|| self.rows.found()).flatten();
        let count = count.map(|n| n.to_string());
        let room = count.as_ref().map_or(0.0, |c| {
            GAP + label_width(Component::Text, c, view.text, view.tree)
        });
        // The text begins after the icon and ends before the count.
        let mut typed = LayoutStyle::column();
        typed.position = Position::Absolute(Edges {
            start: Len::Px(PAD + ICON_LIST + GAP),
            end: Len::Px(PAD + room),
            top: Len::Px(0.0),
            bottom: Len::Px(0.0),
        });
        let at = field
            .decl
            .children
            .iter()
            .position(|c| c.local == LocalKey::named(FIELD_TEXT));
        if let Some(inner) = at.map(|at| field.decl.children.remove(at)) {
            field = field.child(
                Widget::new(inner)
                    .with_layout(typed)
                    .with_props(NodeProps::new().hit(HitMode::Pass)),
            );
        }
        field = field
            .child(icon_in("mark", StudioIcon::Search, ICON_LIST, tone))
            .child(spacer("fill", theme));
        if let Some(count) = count {
            let said = shared.text("hierarchy.filter.count", &[("count", &count)]);
            let label = count_label(FOUND, count, theme);
            field = field.child(label.with_access(Access::new(Role::Label, &said)));
        }
        let mut bar = LayoutStyle::row();
        bar.shrink = 0.0;
        bar.padding = Edges::all(Len::Px(MARGIN));
        if let Container::Stack(s) = &mut bar.container {
            s.align = Align::Center;
            s.gap = Len::Px(GAP);
        }
        let button = |name: &str, shape, tip: &str, command: &str| {
            let tip = shared.text(tip, &[]);
            icon_button(name, shape, &tip, Some((command, obj(&[]))), theme)
                .with_props(NodeProps::new().keeps_focus())
        };
        let clear = self
            .filtering()
            .then(|| button(CLEAR, StudioIcon::Close, "hierarchy.clear", FILTER_CLEAR));
        let terms = format!("cmd.{FILTER_OPEN}");
        Widget::new(Decl::named(BAR, NodeKind::Container))
            .with_layout(bar)
            .child(field)
            .children(clear)
            .child(button(FILTERS, StudioIcon::Filter, &terms, FILTER_OPEN))
    }

    /// The row of the chips, while there is one.
    pub(super) fn chip_row(&self, view: &PanelView<'_>, node: Option<UiNode>) -> Option<Widget> {
        if self.chips.is_empty() {
            return None;
        }
        let (shared, theme) = (view.shared, view.tree.style_context().theme());
        let mut style = LayoutStyle::row();
        style.shrink = 0.0;
        style.padding = Edges {
            bottom: Len::Px(MARGIN),
            ..Edges::xy(Len::Px(MARGIN), Len::Px(0.0))
        };
        if let Container::Stack(s) = &mut style.container {
            s.wrap = true;
            s.align = Align::Center;
            s.gap = Len::Px(GAP);
        }
        let width = node.and_then(|n| view.tree.layout_rect(n)).map(|r| r.w);
        let tip = shared.text(&format!("cmd.{FILTER_REMOVE}"), &[]);
        let chips = self.chips.iter().enumerate().map(|(i, term)| {
            let said = words(shared, term);
            let unknown = term.is_unknown();
            // A chip is never wider than the panel: its words are cut.
            let mark = if unknown { 2.0 } else { 1.0 };
            let around = 2.0 * (MARGIN + CHIP_PAD[0]) + mark * (ICON_LIST + CHIP_PAD[1]) + 2.0;
            let wide = |w: f32| label_width(Component::Text, &said, view.text, view.tree) > w;
            let shown = match width.map(|w| w - around).filter(|w| wide(*w)) {
                Some(room) => cut(&said, room, view.text, view.tree),
                None => said.clone(),
            };
            let remove = (FILTER_REMOVE, obj(&[("term", text(&term.to_string()))]));
            let chip = filter_chip(&format!("chip{i}"), &shown, unknown, &tip, remove, theme);
            if unknown {
                with_tooltip(chip, &shared.text("hierarchy.filter.unknown", &[]))
            } else {
                chip
            }
        });
        Some(
            Widget::new(Decl::named(CHIPS, NodeKind::Container))
                .with_layout(style)
                .children(chips),
        )
    }

    /// Counts the kinds and the components again when the index is another.
    pub(super) fn count_facets(&mut self, shared: &Shared) {
        if self.facets.built == self.index.builds {
            return;
        }
        let mut facets = Facets {
            built: self.index.builds,
            ..Facets::default()
        };
        for node in self.index.current().nodes() {
            *facets.kinds.entry(node.kind).or_default() += 1;
        }
        let scene = shared.project.as_ref().and_then(|p| p.scene());
        for entity in scene.iter().flat_map(|s| s.entities()) {
            for (name, value) in &entity.fields {
                if !matches!(value, Value::Struct(_)) || name == "transform" {
                    continue;
                }
                match facets.components.get_mut(name) {
                    Some(n) => *n += 1,
                    None => {
                        facets.components.insert(name.clone(), 1);
                    }
                }
            }
        }
        self.facets = facets;
    }

    /// The entries of the menu of terms: the kinds and the components of the scene, with how
    /// many entities have each, and the states.
    pub(super) fn filter_entries(&self, shared: &Shared) -> Vec<MenuEntry> {
        let kinds = Kind::ALL.into_iter().filter_map(|kind| {
            let count = self.facets.kinds.get(&kind)?;
            let term = format!("{}:{}", Key::Type.word(), kind.name());
            Some(choice(
                kind.name(),
                &kind_name(shared, kind),
                term,
                Some(*count),
            ))
        });
        let components = self.facets.components.iter().map(|(name, count)| {
            let term = format!("{}:{name}", Key::Component.word());
            choice(name, name, term, Some(*count))
        });
        let states = [State::Hidden, State::Locked, State::Problem].map(|state| {
            let term = format!("{}:{}", Key::State.word(), state.word());
            choice(
                state.word(),
                &capital(&state_name(shared, state)),
                term,
                None,
            )
        });
        let list = |id: &str, entries: Vec<MenuEntry>| MenuEntry::Submenu {
            id: id.to_owned(),
            title_key: shared.text(&format!("hierarchy.filter.{id}"), &[]),
            entries,
        };
        let mut lists = vec![
            list("kinds", kinds.collect()),
            list("components", components.collect()),
            list("state", states.to_vec()),
        ];
        // A scene with no component has no list of them.
        lists.retain(|l| !matches!(l, MenuEntry::Submenu { entries, .. } if entries.is_empty()));
        lists
    }

    /// The menu of terms.
    pub(super) fn filter_menu(&self, shared: &Shared, m: &Metrics) -> Widget {
        menu(FILTER_MENU, m, &self.filter_entries(shared))
    }
}
