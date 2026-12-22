//! A surface whose rows change all the time (a list that scrolls, a console) keeps nothing of
//! the rows that went: neither the tree, the router and the text of the nodes, nor the widgets
//! and commands bound to them.

use std::time::Duration;

use atlas_memtrack_alloc::flat_after;
use atlas_reflect::Value;
use atlas_ui::commands::CommandBridge;
use atlas_ui::layout::LayoutStyle;
use atlas_ui::widgets::{button, ButtonStyle, Metrics, Widget, Widgets};
use atlas_ui::{Action, Decl, NodeKind};

use crate::host_tests::{bridge, config};
use crate::{Ui, UiApp, UiHost, View};

/// Eight rows with a name of their own each; the oldest goes in every frame.
#[derive(Default)]
struct Rows {
    first: u32,
    built: Option<Widget>,
    widgets: Widgets,
    commands: CommandBridge,
}

impl UiApp for Rows {
    fn declare(&mut self, _view: &View<'_>) -> Decl {
        self.first += 1;
        let rows = (self.first..self.first + 8).map(|n| {
            let name = format!("row {n}");
            let command = Some(("open", Value::Null));
            button(
                &name,
                &Metrics::default(),
                ButtonStyle::Secondary,
                &name,
                None,
                command,
            )
        });
        let root = Widget::new(Decl::named("root", NodeKind::Panel))
            .with_layout(LayoutStyle::column())
            .children(rows);
        let decl = root.decl.clone();
        self.built = Some(root);
        decl
    }

    fn configure(&mut self, ui: &mut Ui<'_>) {
        let (Some(root), Some(built)) = (ui.tree.root(), self.built.take()) else {
            return;
        };
        self.widgets
            .bind(ui.tree, ui.router, root, &built, Some(&mut self.commands))
            .unwrap();
        self.commands.retain_live(ui.tree);
    }

    fn on_action(&mut self, _ui: &mut Ui<'_>, _action: &Action) {}
}

#[test]
fn rows_that_go_leave_nothing() {
    let surface = || {
        (
            UiHost::new(bridge(), &config(300, 400, 1.0)),
            Rows::default(),
        )
    };
    let frame = |(host, app): &mut (UiHost, Rows)| {
        let report = host.frame(app, &[], Duration::from_millis(16));
        assert!(report.error.is_none(), "{:?}", report.error);
        assert_eq!(host.tree().len(), 1 + 8);
    };
    // Every name is a new text, and the caches of text have room for thousands.
    let measured = flat_after(300, surface, frame, |(host, _)| host.trim()).unwrap();
    println!("rows: {measured}");
}
