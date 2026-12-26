//! The cost of the widget layer: opening a menu of 200 items (declare, reconcile, bind, open the
//! popup, layout) and the lookup of a shortcut among 1 000 bindings. One item is one call.

use atlas_ui::commands::{BindingTable, Chord, Context, Layer, Resolution, Sequence};
use atlas_ui::layout::{LayoutStyle, LayoutSurface, Len, NoMeasure, Rect};
use atlas_ui::widgets::{menu, MenuEntry, MenuItemSpec, Metrics, Output, Side, Widget, Widgets};
use atlas_ui::{Decl, InputRouter, NodeKind, UiTree};

const ITEMS: usize = 200; // fixed: the menu size of the brief
const BINDINGS: u32 = 1_000; // fixed: the table size of the brief

fn main() {
    divan::main();
}

fn nth_chord(k: u32) -> String {
    let letter = char::from(b'a' + (k % 26) as u8);
    format!("{}+{letter}", if k < 26 { "Ctrl" } else { "Alt" })
}

/// Declares the menu on a fresh tree, binds it, opens it and lays it out.
fn open_menu(root: &Decl, widget: &Widget) -> UiTree {
    let mut tree = UiTree::new();
    let _ = tree.reconcile(root);
    let _ = tree.set_layout_surface(LayoutSurface {
        width: 800.0,
        height: 600.0,
        ..LayoutSurface::default()
    });
    let mut router = InputRouter::new();
    let mut widgets = Widgets::new();
    if let Some(top) = tree.root() {
        let _ = tree.set_layout_style(
            top,
            LayoutStyle::column().sized(Len::Px(800.0), Len::Px(600.0)),
        );
        if let Some(at) = tree.children(top).next() {
            let _ = widgets.bind(&mut tree, &mut router, at, widget, None);
            if let Some(key) = tree.key(at) {
                let anchor = Rect {
                    x: 10.0,
                    y: 10.0,
                    w: 40.0,
                    h: 10.0,
                };
                let mut out = Output::default();
                let _ = widgets.open_popup(
                    &mut tree,
                    &mut router,
                    key,
                    anchor,
                    Side::Below,
                    None,
                    &mut out,
                );
            }
        }
    }
    let _ = tree.layout_pass(&mut NoMeasure);
    tree
}

#[divan::bench]
fn open_a_menu_of_200_items(bencher: divan::Bencher<'_, '_>) {
    let entries: Vec<MenuEntry> = (0..ITEMS)
        .map(|i| MenuEntry::Item(MenuItemSpec::new(&format!("i{i}"), "menu.item")))
        .collect();
    let widget = menu("ctx", &Metrics::default(), &entries);
    let root = Decl::named("root", NodeKind::Panel).child(widget.decl.clone());
    bencher.bench_local(|| divan::black_box(open_menu(&root, &widget)));
}

#[divan::bench]
fn shortcut_lookup_among_1000_bindings(bencher: divan::Bencher<'_, '_>) {
    let mut table = BindingTable::new();
    for i in 0..BINDINGS {
        let text = format!("{} {}", nth_chord(i % 52), nth_chord(i / 52));
        if let Ok(sequence) = Sequence::parse(&text) {
            table.bind(Layer::Default, sequence, &format!("cmd.n{i}"), None, None);
        }
    }
    let ctx = Context::new();
    let chords: Vec<Chord> = [7, 7]
        .iter()
        .filter_map(|k| Chord::parse(&nth_chord(*k)).ok())
        .collect();
    bencher.bench_local(|| {
        let hit = table.resolve(divan::black_box(&chords), &ctx);
        divan::black_box(matches!(hit, Resolution::Run(_)))
    });
}
