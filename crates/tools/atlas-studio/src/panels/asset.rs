//! An asset in the inspector (SH-7, `asset-inspector.md` section 3): a material or a shader of
//! the project with its name, kind and state, the picture of the last version that could be
//! made, the error of the last one that could not, and what is known of it. The picture, the
//! state and the facts are [`crate::shaders`]'s; this only shows them.

use atlas_command::CommandSpec;
use atlas_ui::input::HitMode;
use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len};
use atlas_ui::widgets::{button, ButtonStyle, Metrics, Widget};
use atlas_ui::{Decl, NodeKind, NodeProps, StyleOverrides};
use atlas_ui_style::{ColorRole, Component, StudioIcon, Theme};

use super::inspector::{label_column, row_padding, ROW_H, TILE};
use super::inspector_head::{centred, TILE_ICON, TILE_SIDE};
use crate::commands::spec;
use crate::look::{icon_color, icon_in, ICON_LIST};
use crate::panel::{cut, label_width, Diagnostic, PanelDecl, PanelView, Shared, CONTENT};
use crate::project::obj;
use crate::shaders::{Asset, Kind, State};

/// Writes the build error of the inspected asset as a console line (once) and selects it.
pub const SHOW_ERROR: &str = "inspector.show_build_error";
/// The name of the file name.
pub const NAME: &str = "asset_name";
/// The name of the state mark.
pub const STATE: &str = "asset_state";
/// The name of the picture.
pub const PREVIEW: &str = "asset_preview";
/// The name of the error row.
pub const ERROR: &str = "asset_error";
/// The name of its button.
pub const SHOW: &str = "show";

const PAD: f32 = 12.0; // fixed: the inspector header's padding of the approved canvas
const GAP: f32 = 8.0; // fixed: the gap of the inspector header of the approved canvas
const NAME_TEXT: u8 = 15; // fixed: asset-inspector.md section 3, the name
const CAPTION: u8 = 11; // fixed: the caption size of the approved canvas
/// The part of the panel's height a picture takes at most.
const TALLEST: f32 = 0.4; // fixed: asset-inspector.md section 3

/// The command of the error row.
pub(super) fn spec_of() -> CommandSpec {
    spec(
        SHOW_ERROR,
        "Write the build error of the inspected asset as a console line and select it",
    )
    .title(&format!("cmd.{SHOW_ERROR}"))
    .category("view")
    .when(crate::commands::PROJECT_OPEN)
}

/// Selects the console line of the build error, written now when the console has none.
pub(super) fn show_error(shared: &mut Shared) {
    let error = shared.shaders.asset().and_then(Asset::error);
    let Some(line) = error.map(|e| Diagnostic::of(e, None)) else {
        return;
    };
    // The line of a version kept says the cause in its own words.
    let same = |d: &Diagnostic| d.message.contains(&line.message);
    let mut found = shared.diagnostics.iter().rfind(|d| same(d)).map(|d| d.id);
    if found.is_none() {
        shared.report(line);
        found = shared.diagnostics.last().map(|d| d.id);
    }
    if let Some(id) = found {
        shared.focus_line(id);
    }
    shared.changed = true;
}

fn row(gap: f32) -> LayoutStyle {
    let mut style = LayoutStyle::row();
    style.shrink = 0.0;
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(gap);
    }
    style
}

/// A label that gives way; `over` is its tone and size.
fn label(name: &str, component: Component, shown: &str, over: StyleOverrides) -> Widget {
    let mut style = LayoutStyle::for_kind(NodeKind::Label);
    style.min_width = Len::Px(0.0);
    let decl = Decl::named(name, NodeKind::Label).component(component);
    Widget::new(decl.text(shown).overrides(over))
        .with_layout(style)
        .with_props(NodeProps::new().hit(HitMode::Pass))
}

fn plain(tone: ColorRole, size: u8, theme: &Theme) -> StyleOverrides {
    StyleOverrides {
        fg: Some(theme.color(tone)),
        font_size: Some(size),
        ..StyleOverrides::NONE
    }
}

/// The tile, the name with the kind under it, and the state mark.
fn head(asset: &Asset, shared: &Shared, theme: &Theme) -> Widget {
    let (icon, kind) = match asset.kind() {
        Kind::Material => (StudioIcon::Material, "asset.kind.material"),
        Kind::Shader => (StudioIcon::Shader, "asset.kind.shader"),
    };
    let (mark, state) = match asset.state() {
        State::Building => (StudioIcon::Spinner, "asset.state.building"),
        State::Built => (StudioIcon::Success, "asset.state.built"),
        State::Failed => (StudioIcon::Error, "asset.state.failed"),
    };
    let raised = theme.color(ColorRole::BgRaised);
    let tile = Decl::named(TILE, NodeKind::Panel)
        .component(Component::ColorSwatch)
        .overrides(StyleOverrides {
            bg: Some(raised),
            border: Some(raised),
            ..StyleOverrides::NONE
        });
    let mut words = LayoutStyle::column();
    words.grow = 1.0;
    words.basis = Len::Px(0.0);
    words.min_width = Len::Px(0.0);
    let file = crate::chrome::file_name(asset.path());
    let words = Widget::new(Decl::named("words", NodeKind::Container))
        .with_layout(words)
        .child(label(
            NAME,
            Component::Text,
            file,
            plain(ColorRole::Text, NAME_TEXT, theme),
        ))
        .child(label(
            "kind",
            Component::FieldLabel,
            &shared.text(kind, &[]),
            plain(ColorRole::TextTertiary, CAPTION, theme),
        ));
    let mark = icon_in("icon", mark, ICON_LIST, icon_color(theme, mark));
    let mark = Widget::new(Decl::named(STATE, NodeKind::Container))
        .with_layout(centred(ICON_LIST, ICON_LIST))
        .child(mark);
    Widget::new(Decl::named("asset_head", NodeKind::Container))
        .with_layout(row(GAP))
        .child(
            Widget::new(tile)
                .with_layout(centred(TILE_SIDE, TILE_SIDE))
                .child(icon_in("icon", icon, TILE_ICON, icon_color(theme, icon))),
        )
        .child(words)
        .child(atlas_ui::widgets::with_tooltip(
            mark,
            &shared.text(state, &[]),
        ))
}

/// The picture, or its empty place while the first one is made.
fn picture(asset: &Asset, width: f32, tallest: f32, theme: &Theme) -> Widget {
    let mut style = LayoutStyle::column();
    style.height = Len::Px((width * 9.0 / 16.0).min(tallest));
    style.shrink = 0.0;
    let kind = if asset.numbered_picture().is_some() {
        NodeKind::Image
    } else {
        NodeKind::Container
    };
    let bg = theme.color(ColorRole::BgInput);
    let decl = Decl::named(PREVIEW, kind).overrides(StyleOverrides {
        bg: Some(bg),
        border: Some(bg),
        ..StyleOverrides::NONE
    });
    Widget::new(decl)
        .with_layout(style)
        .with_props(NodeProps::new().hit(HitMode::Pass))
}

/// The code with the way to its console line, and the message under them, cut to `width` (the
/// tooltip has it all).
fn error_rows(
    error: &atlas_core::AtlasError,
    width: f32,
    view: &PanelView<'_>,
    theme: &Theme,
) -> Widget {
    let line = Diagnostic::of(error, None);
    let tone = StyleOverrides {
        fg: Some(theme.color(ColorRole::TextDanger)),
        ..StyleOverrides::NONE
    };
    let mut rest = LayoutStyle::for_kind(NodeKind::Label);
    rest.grow = 1.0;
    rest.basis = Len::Px(0.0);
    rest.min_width = Len::Px(0.0);
    let mut fits = LayoutStyle::for_kind(NodeKind::Button);
    fits.shrink = 0.0;
    fits.height = Len::Px(ROW_H - 2.0);
    let show = button(
        SHOW,
        &Metrics::default(),
        ButtonStyle::Ghost,
        &view.shared.text("asset.show_in_console", &[]),
        None,
        Some((SHOW_ERROR, obj(&[]))),
    );
    let mut top = row(GAP);
    top.height = Len::Px(ROW_H);
    let top = Widget::new(Decl::named("top", NodeKind::Container))
        .with_layout(top)
        .child(label("code", Component::MonoText, &line.code, tone).with_layout(rest))
        .child(show.with_layout(fits));
    let whole = label_width(Component::Text, &line.message, view.text, view.tree) <= width;
    let shown = if whole {
        line.message.clone()
    } else {
        cut(&line.message, width, view.text, view.tree)
    };
    let mut message = label("message", Component::Text, &shown, StyleOverrides::NONE);
    if !whole {
        message = atlas_ui::widgets::with_tooltip(message, &line.message);
    }
    let mut style = LayoutStyle::column();
    style.shrink = 0.0;
    Widget::new(Decl::named(ERROR, NodeKind::Container))
        .with_layout(style)
        .child(top)
        .child(message)
}

/// The band and the rows of what is known.
fn facts(asset: &Asset, shared: &Shared) -> Vec<Widget> {
    let Some(facts) = asset.facts() else {
        return Vec::new();
    };
    let rows = match asset.kind() {
        Kind::Material => vec![
            ("shader", facts.shader.clone()),
            ("textures", Some(facts.textures.to_string())),
        ],
        Kind::Shader => vec![("variants", Some(facts.variants.to_string()))],
    };
    let line = || {
        let mut style = row(GAP);
        style.height = Len::Px(ROW_H);
        style.padding = row_padding();
        style
    };
    let title = shared.text("asset.section.facts", &[]);
    let band = Decl::named("facts", NodeKind::Panel).component(Component::GroupHeader);
    let band = Widget::new(band).with_layout(line()).child(label(
        "label",
        Component::FieldLabel,
        &title,
        StyleOverrides::NONE,
    ));
    let rows = rows.into_iter().filter_map(|(name, value)| {
        let shown = shared.text(&format!("asset.fact.{name}"), &[]);
        let key = Decl::named("label", NodeKind::Label).component(Component::FieldLabel);
        let decl = Decl::named(name, NodeKind::Panel).component(Component::PropertyRow);
        Some(
            Widget::new(decl)
                .with_layout(line())
                .child(Widget::new(key.text(shown.as_str())).with_layout(label_column()))
                .child(label(
                    "value",
                    Component::Text,
                    &value?,
                    StyleOverrides::NONE,
                )),
        )
    });
    std::iter::once(band).chain(rows).collect()
}

/// The inspector of `asset`.
pub(super) fn declare(asset: &Asset, view: &PanelView<'_>) -> PanelDecl {
    let theme = view.tree.style_context().theme();
    let size = view.node.and_then(|n| view.tree.layout_rect(n));
    let (width, height) = size.map_or((0.0, 0.0), |r| (r.w, r.h));
    let mut content = LayoutStyle::column();
    content.grow = 1.0;
    content.min_height = Len::Px(0.0);
    content.padding = Edges::all(Len::Px(PAD));
    if let Container::Stack(s) = &mut content.container {
        s.gap = Len::Px(GAP);
    }
    let mut widget = Widget::new(Decl::named(CONTENT, NodeKind::Container))
        .with_layout(content)
        .child(head(asset, view.shared, theme));
    let inner = (width - 2.0 * PAD).max(0.0);
    if view.shared.shaders.draws() {
        widget = widget.child(picture(asset, inner, height * TALLEST, theme));
    }
    if let Some(error) = asset.error() {
        widget = widget.child(error_rows(error, inner, view, theme));
    }
    PanelDecl {
        widget: widget.children(facts(asset, view.shared)),
        fields: Vec::new(),
        scroll: None,
    }
}
