//! The Game panel (`atlas.game`, studio-ux-v2 sections 3.2 and 3.3, PT-3): the run's frames at
//! the panel's size and a stats bar at its foot. The picture is not painted by the panel: its
//! `view` node is a hole in the interface image, and the frame goes **under** it like the
//! viewport's 3D layer (`viewport/composite.rs`), so menus and popups stay on top. Play opens the
//! panel as a tab beside the viewport (the shell, `shell/play.rs`); it is closed in the built-in
//! layout until the first Game run. A click on the picture gives the run the keyboard and mouse
//! until `Shift+F1` (PT-4, `Studio::game_input`); the play frame takes the focus colour meanwhile.

use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len};
use atlas_ui::widgets::Widget;
use atlas_ui::{Decl, NodeKind, UiNode, UiTree};
use atlas_ui_style::Component;

use crate::panel::{path_from, Panel, PanelCx, PanelDecl, PanelEvent, PanelView, Shared, CONTENT};

/// The slot id.
pub const ID: &str = "atlas.game";
/// The name of the picture node (the hole the frame shows through).
pub const VIEW: &str = "view";
/// The name of the stats bar.
pub const STATS: &str = "stats";
/// The height of the stats bar in logical pixels.
const STATS_H: f32 = 24.0; // fixed: the status bar's height, one caption row

/// The picture node of the panel's content in `tree`.
#[must_use]
pub fn view_node(tree: &UiTree, content: UiNode) -> Option<UiNode> {
    path_from(tree, content, &[VIEW.to_owned()])
}

/// The Game panel. It holds nothing: what it shows is the run's, in [`Shared::play`].
#[derive(Debug, Default)]
pub struct Game;

fn badge(name: &str, text: &str) -> Widget {
    let mut s = LayoutStyle::for_kind(NodeKind::Label);
    s.shrink = 0.0;
    Widget::new(
        Decl::named(name, NodeKind::Label)
            .text(text)
            .component(Component::Badge),
    )
    .with_layout(s)
}

/// The stats bar: frames a second, frame time and tick, numbers and units only.
fn stats(shared: &Shared) -> Option<Widget> {
    let game = shared.play.game();
    let frame = game.frame()?;
    let mut style = LayoutStyle::row();
    style.shrink = 0.0;
    style.height = Len::Px(STATS_H);
    style.padding = Edges::xy(Len::Px(8.0), Len::Px(2.0));
    if let Container::Stack(s) = &mut style.container {
        s.gap = Len::Px(8.0);
        s.align = Align::Center;
    }
    let mut bar =
        Widget::new(Decl::named(STATS, NodeKind::Container).component(Component::StatusBar))
            .with_layout(style);
    if let Some(fps) = game.fps() {
        let fps_text = fps.to_string();
        bar = bar.child(badge("fps", &shared.text("game.fps", &[("n", &fps_text)])));
        if fps > 0 {
            let ms = format!("{:.1}", 1000.0 / f64::from(fps));
            bar = bar.child(badge("ms", &shared.text("game.ms", &[("n", &ms)])));
        }
    }
    let tick = frame.tick.to_string();
    Some(bar.child(badge("tick", &shared.text("game.tick", &[("n", &tick)]))))
}

impl Panel for Game {
    fn id(&self) -> &'static str {
        ID
    }

    fn title_key(&self) -> &'static str {
        "panel.game"
    }

    fn declare(&mut self, view: &PanelView<'_>) -> PanelDecl {
        let mut fill = LayoutStyle::column();
        fill.grow = 1.0;
        fill.basis = Len::Px(0.0);
        fill.min_height = Len::Px(0.0);
        fill.min_width = Len::Px(0.0);
        // A window onto the run's frame below the interface once there is one; before the first
        // frame the panel shows its background.
        let mut decl = Decl::named(VIEW, NodeKind::Container);
        if view.shared.play.game().frame().is_some() {
            decl = decl.see_through();
        }
        let picture = Widget::new(decl).with_layout(fill.clone());
        let mut widget = Widget::new(Decl::named(CONTENT, NodeKind::Container))
            .with_layout(fill)
            .child(picture);
        if let Some(bar) = stats(view.shared) {
            widget = widget.child(bar);
        }
        PanelDecl {
            widget,
            fields: Vec::new(),
            scroll: None,
        }
    }

    fn on_event(&mut self, _cx: &mut PanelCx<'_>, _event: &PanelEvent<'_>) {}
}
