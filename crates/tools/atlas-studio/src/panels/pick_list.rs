//! A popup that picks one of many: a search field over a scrolling list of items, as tall as it
//! is at first while the person types.

use atlas_ui::layout::{Container, Edges, LayoutStyle, Len};
use atlas_ui::widgets::{menu_item, popup, text_field, FieldKind, MenuItemSpec, Metrics, Widget};
use atlas_ui::{Decl, NodeKind};
use atlas_ui_text::FieldSpec;

use crate::panel::{FieldDecl, Shared, CONTENT};

/// The name of the popup's column.
pub const BOX: &str = "box";
/// The name of its list.
pub const LIST: &str = "picks";
/// The rows shown at once; the rest scrolls.
const ROWS: usize = 10; // fixed: fits a 720 pixel window below or above what opened it
const PAD: f32 = 4.0; // fixed: the padding and gap of the menu box

/// A pick list of a panel.
#[derive(Clone, Copy, Debug)]
pub(super) struct PickList<'a> {
    /// The name of the popup.
    pub name: &'a str,
    /// The name and id of its search field.
    pub search: &'a str,
    /// What the person searches.
    pub query: &'a str,
    /// The items it has with no search.
    pub all: usize,
    /// Its width, logical pixels.
    pub width: f32,
}

/// Whether the search `query` (any case) finds one of `words`.
pub(super) fn found(query: &str, words: &[&str]) -> bool {
    let query = query.trim().to_lowercase();
    words.iter().any(|w| w.to_lowercase().contains(&query))
}

/// The popup of `of` with the items the search leaves.
pub(super) fn pick_list(
    of: PickList<'_>,
    items: &[MenuItemSpec],
    shared: &Shared,
    m: &Metrics,
    fields: &mut Vec<FieldDecl>,
) -> Widget {
    let mut list_style = LayoutStyle::column();
    list_style.grow = 1.0;
    list_style.basis = Len::Px(0.0);
    list_style.min_height = Len::Px(0.0);
    let list = Widget::new(Decl::named(LIST, NodeKind::Scroll))
        .with_layout(list_style)
        .children(items.iter().map(|i| menu_item(m, i)));
    let label = shared.text("inspector.search", &[]);
    let mut search_style = LayoutStyle::row();
    search_style.height = Len::Px(m.row);
    search_style.shrink = 0.0;
    let search = text_field(of.search, m, &label, &label, FieldKind::Text, false, false)
        .with_layout(search_style);
    fields.push(FieldDecl {
        id: of.search.to_owned(),
        path: [CONTENT, of.name, BOX, of.search]
            .map(str::to_owned)
            .to_vec(),
        spec: FieldSpec::default(),
        value: of.query.to_owned(),
        invalid: false,
    });
    let mut col = LayoutStyle::column();
    col.grow = 1.0;
    col.min_height = Len::Px(0.0);
    col.padding = Edges::all(Len::Px(PAD));
    if let Container::Stack(s) = &mut col.container {
        s.gap = Len::Px(PAD);
    }
    let content = Widget::new(Decl::named(BOX, NodeKind::Container))
        .with_layout(col)
        .child(search)
        .child(list);
    // A fixed height while the person types: the popup does not jump as the list narrows.
    #[expect(clippy::cast_precision_loss, reason = "at most ROWS rows")]
    let rows = of.all.clamp(1, ROWS) as f32;
    let height = m.row * (rows + 1.0) + PAD * 3.0;
    popup(of.name, content, [of.width, height])
}
