//! The marks over the 3D picture of the viewport: the readout of a drag at the pointer, the name
//! label above the hovered and the selected entities (studio-ux-v2 5.1) and the box of a box
//! selection. Each is a plain child of the see-through view node, so it is in the view's layer:
//! blended over the picture, clipped to it, and under every popup, menu and tooltip of the
//! interface. None may be a `Popup` or `Tooltip` node: those are the top layer.

use atlas_ui::input::HitMode;
use atlas_ui::layout::{Edges, LayoutStyle, Len, Position};
use atlas_ui::widgets::Widget;
use atlas_ui::{Decl, NodeKind, NodeProps};

use atlas_math::Vec3;

use super::bridge::frames;
use super::gizmo::{pick_handle, project, Hud};
use super::panel::HUD;
use super::pick::bounds_of;
use crate::panel::Shared;

/// The kind of a mark: an in-place node of the view's layer, never an overlay kind.
pub(super) const MARK: NodeKind = NodeKind::Container; // fixed: the overlay kinds are the popups' layer

/// How far the drag label sits from the pointer, logical pixels.
const HUD_OFFSET: f64 = 16.0; // fixed: clear of the cursor
/// The side of the magnet of a snapped readout, logical pixels.
const HUD_ICON: f32 = 14.0; // fixed: the height of the readout's text
/// The axis colours of the viewport tokens (studio-visual-language 5.5), as the inspector's.
const AXIS_COLOR: [atlas_ui_style::Rgba; 3] = [
    atlas_ui_style::Rgba::rgb(0xe5, 0x53, 0x4b),
    atlas_ui_style::Rgba::rgb(0x6b, 0xce, 0x54),
    atlas_ui_style::Rgba::rgb(0x4f, 0x8f, 0xe0),
]; // fixed: the axis tokens of the viewport

/// The readout of a drag beside the pointer, on an overlay plate: the axis letter in its colour,
/// the delta and the value in mono, and a magnet when the value is snapped, after the name of the
/// placement (`mode_name`: surface or vertex snap) when one moved it.
pub(super) fn hud_label(
    hud: &Hud,
    theme: &atlas_ui_style::Theme,
    mode_name: Option<String>,
) -> Widget {
    use atlas_ui::layout::{Align, Container};
    use atlas_ui_style::{ColorRole, Component, StudioIcon};
    let mut style = LayoutStyle::row();
    style.position = Position::Absolute(Edges {
        start: Len::Px((hud.at[0] + HUD_OFFSET) as f32),
        end: Len::Auto,
        top: Len::Px((hud.at[1] + HUD_OFFSET) as f32),
        bottom: Len::Auto,
    });
    style.padding = Edges::xy(Len::Px(6.0), Len::Px(2.0));
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(4.0);
    }
    let label = |name: &str, text: &str| {
        Widget::new(Decl::named(name, NodeKind::Label).text(text))
            .with_layout(LayoutStyle::for_kind(NodeKind::Label))
            .with_props(NodeProps::new().hit(HitMode::Pass))
    };
    // A mark of the view's layer: it blends over the picture and is clipped to it.
    let mut plate = Widget::new(Decl::named(HUD, MARK).component(Component::Tooltip))
        .with_layout(style)
        .with_props(NodeProps::new().hit(HitMode::Pass));
    if let Some(axis) = hud.axis {
        let mut w = label("axis", ["X", "Y", "Z"][axis.index()]);
        w.decl = w.decl.overrides(atlas_ui::StyleOverrides {
            fg: Some(AXIS_COLOR[axis.index()]),
            ..atlas_ui::StyleOverrides::NONE
        });
        plate = plate.child(w);
    }
    let mut value = label("value", &hud.text);
    value.decl = value.decl.component(Component::Keycap);
    plate = plate.child(value);
    if hud.snapped {
        let accent = theme.color(ColorRole::Accent);
        plate = plate.child(crate::look::icon_in(
            "snapped",
            StudioIcon::Snap,
            HUD_ICON,
            accent,
        ));
    }
    if let Some(name) = mode_name {
        plate = plate.child(label("place", &name));
    }
    plate
}

/// Logical pixels between a name label and the top of its entity.
const LABEL_GAP: f32 = 6.0; // fixed: clear of the outline
/// The width of a character of a name label before its first layout, logical pixels.
const LABEL_CHAR: f32 = 7.0; // fixed: an estimate of the interface font; the layout replaces it
/// The horizontal padding of a name label, logical pixels.
const LABEL_PAD: f32 = 6.0; // fixed: the tooltip plate's
/// The height of a name label before its first layout, logical pixels.
const LABEL_H: f32 = 20.0; // fixed: one line of the plate

/// The name of the label node of `entity` under the view node.
#[must_use]
pub fn label_name(entity: &str) -> String {
    format!("label_{entity}")
}

/// The opacity of the label of an entity behind something, percent.
const BEHIND_PCT: u8 = 50; // fixed: read, and behind

/// Where the label of `entity` points, in the view's own pixels, and whether something stands in
/// front of it: the top centre of its drawn items, or its origin when it draws nothing; `None`
/// behind the camera or out of the view, and for a folder, which stands nowhere.
fn anchor(shared: &Shared, entity: &str, (w, h): (f64, f64)) -> Option<([f64; 2], bool)> {
    let view = &shared.view;
    let groups = view.draw.groups();
    if groups.is_folder(entity) {
        return None;
    }
    let top = if let Some(b) = bounds_of(view.draw.with_under(entity), &view.meshes) {
        Vec3::new(b.center().x, b.max.y, b.center().z)
    } else {
        let scene = shared.project.as_ref()?.scene()?;
        let (parent, local) = frames(scene, entity)?;
        parent.transform_point(local.translation)
    };
    let camera = view.shown_camera();
    let at = project(&camera, top, w, h)
        .filter(|p| p[0] >= 0.0 && p[0] <= w && p[1] >= 0.0 && p[1] <= h)?;
    let own = [entity.to_owned()];
    let items = view.draw.items();
    let items = items.filter(|i| !groups.belongs(&i.entity, &own));
    let behind = super::pick::is_behind(&camera, top, (w, h), items, &view.meshes, entity);
    Some((at, behind))
}

/// Whether two rectangles `(x, y, w, h)` overlap.
fn overlap(a: Box4, b: Box4) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// A rectangle of the view: x, y, width, height, logical pixels.
pub(super) type Box4 = (f32, f32, f32, f32);

/// How far apart the points of a label are that are looked at for a handle under them.
const HANDLE_STEP: f32 = 10.0; // fixed: under the pick reach of a handle at both sides
/// How far a label moves out of the way in one step, and the most steps up and down.
const ASIDE: (f32, [i16; 8]) = (14.0, [0, -1, -2, -3, 2, 4, -5, -8]); // fixed: up first, clear of an icon, then below

/// The place of a label `w` by `h` near `base` in a view of `size`, the nearest of the places
/// above, beside and below it that `free` takes; none when there is no room.
fn free_place(
    base: (f32, f32),
    (w, h): (f32, f32),
    size: (f32, f32),
    free: &dyn Fn(Box4) -> bool,
) -> Option<Box4> {
    let aside = w / 2.0 + ASIDE.0;
    let mut places: Vec<(f32, f32)> = [0.0, aside, -aside, 2.0 * aside, -2.0 * aside]
        .into_iter()
        .flat_map(|dx| ASIDE.1.map(|n| (dx, f32::from(n) * ASIDE.0)))
        .collect();
    places.sort_by(|a, b| (a.0.abs() + a.1.abs()).total_cmp(&(b.0.abs() + b.1.abs())));
    places
        .into_iter()
        .map(|(dx, dy)| {
            let x = (base.0 + dx).clamp(0.0, (size.0 - w).max(0.0));
            let y = (base.1 + dy).clamp(0.0, (size.1 - h).max(0.0));
            (x, y, w, h)
        })
        .find(|r| free(*r))
}

/// Whether a handle of the gizmo is under `rect`.
fn over_handle(shared: &Shared, rect: Box4, (w, h): (f64, f64)) -> bool {
    let view = &shared.view;
    let gizmo = view.gizmo();
    let Some(frame) = gizmo.frame() else {
        return false;
    };
    let points = |from: f32, length: f32| {
        let count = (length / HANDLE_STEP).ceil().max(1.0);
        let steps = (0_u8..).take_while(move |i| f32::from(*i) <= count);
        steps.map(move |i| f64::from(from + length * f32::from(i) / count))
    };
    let camera = view.shown_camera();
    points(rect.0, rect.2).any(|x| {
        points(rect.1, rect.3)
            .any(|y| pick_handle(&camera, gizmo.tool, frame, [x, y], w, h).is_some())
    })
}

/// The name labels of the primary selected entity and the hovered one, each centred above its
/// entity (studio-ux-v2 5.1: on hover and selection only) or as near as it gets to there without
/// covering a handle of the gizmo, an icon, the other label or one of `taken` (the view's bar and
/// its axis gizmo); none without such a place. `size` is the view's in logical pixels; `laid`
/// gives a label's size in the last frame (an estimate before its first layout).
pub(super) fn name_labels(
    shared: &Shared,
    size: (f64, f64),
    laid: &dyn Fn(&str) -> Option<(f32, f32)>,
    taken: &[Box4],
) -> Vec<Widget> {
    let view = &shared.view;
    let mut ids: Vec<&str> = view.primary().into_iter().collect();
    if let Some(h) = view.hovered().filter(|h| !ids.contains(h)) {
        ids.push(h);
    }
    let scene = shared.project.as_ref().and_then(|p| p.scene());
    let mut out = Vec::new();
    let mut placed: Vec<Box4> = taken.to_vec();
    placed.extend(super::icons::plates(shared, size));
    let room = (size.0 as f32, size.1 as f32);
    for id in ids {
        let Some(entity) = scene.and_then(|s| s.entity(id)) else {
            continue;
        };
        let Some((at, behind)) = anchor(shared, id, size) else {
            continue;
        };
        let name = entity.name.clone().unwrap_or_else(|| id.to_owned());
        let key = label_name(id);
        let guess = (
            LABEL_CHAR * name.chars().count() as f32 + 2.0 * LABEL_PAD,
            LABEL_H,
        );
        let (lw, lh) = laid(&key).unwrap_or(guess);
        let base = (at[0] as f32 - lw / 2.0, at[1] as f32 - LABEL_GAP - lh);
        let free =
            |r: Box4| !placed.iter().any(|p| overlap(*p, r)) && !over_handle(shared, r, size);
        let Some(rect) = free_place(base, (lw, lh), room, &free) else {
            continue;
        };
        placed.push(rect);
        let mut style = LayoutStyle::row();
        style.position = Position::Absolute(Edges {
            start: Len::Px(rect.0),
            end: Len::Auto,
            top: Len::Px(rect.1),
            bottom: Len::Auto,
        });
        style.padding = Edges::xy(Len::Px(LABEL_PAD), Len::Px(2.0));
        let shade = atlas_ui::StyleOverrides {
            opacity_pct: behind.then_some(BEHIND_PCT),
            ..atlas_ui::StyleOverrides::NONE
        };
        let label = Decl::named("name", NodeKind::Label).text(&name);
        let text = Widget::new(label.overrides(shade))
            .with_layout(LayoutStyle::for_kind(NodeKind::Label))
            .with_props(NodeProps::new().hit(HitMode::Pass));
        // A mark of the view's layer, like the readout.
        out.push(
            Widget::new(
                Decl::named(&key, MARK)
                    .component(atlas_ui_style::Component::Tooltip)
                    .overrides(shade),
            )
            .with_layout(style)
            .with_props(NodeProps::new().hit(HitMode::Pass))
            .child(text),
        );
    }
    out
}

/// The `viewport.selection` token (`#ff9a3c`, studio-visual-language 5.5) as the box's edge.
const BOX_EDGE: atlas_ui_style::Rgba = atlas_ui_style::Rgba::rgb(0xff, 0x9a, 0x3c); // fixed: the token
/// The alpha of the box's fill, so the scene shows through it.
const BOX_FILL_ALPHA: u8 = 0x2e; // fixed: about a sixth, a tint

/// The box of a box selection between the view points `a` and `b` (either order), a mark named
/// [`super::panel::MARQUEE`]: the selection colour as a square edge and a faint fill of it over
/// the picture, with no shadow (the flat, square `Panel` component).
pub(super) fn marquee(a: [f32; 2], b: [f32; 2]) -> Widget {
    let mut style = LayoutStyle::row();
    style.position = Position::Absolute(Edges {
        start: Len::Px(a[0].min(b[0])),
        end: Len::Auto,
        top: Len::Px(a[1].min(b[1])),
        bottom: Len::Auto,
    });
    style.width = Len::Px((a[0] - b[0]).abs());
    style.height = Len::Px((a[1] - b[1]).abs());
    style.padding = Edges::all(Len::Px(0.0));
    let fill = atlas_ui_style::Rgba {
        a: BOX_FILL_ALPHA,
        ..BOX_EDGE
    };
    let decl = Decl::named(super::panel::MARQUEE, MARK)
        .component(atlas_ui_style::Component::Panel)
        .overrides(atlas_ui::StyleOverrides {
            bg: Some(fill),
            border: Some(BOX_EDGE),
            ..atlas_ui::StyleOverrides::NONE
        });
    Widget::new(decl)
        .with_layout(style)
        .with_props(NodeProps::new().hit(HitMode::Pass))
}
