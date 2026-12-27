//! The marks over the 3D picture of the viewport: the readout of a drag at the pointer, the name
//! label above the hovered and the selected entities (studio-ux-v2 5.1) and the box of a box
//! selection. Each is in the view's layer: blended over the picture, clipped to it, and under
//! every popup, menu and tooltip of the interface. The readout is a plain child of the see-through
//! view node; the labels and the box are stamps of its canvas (UIA-7). None may be a `Popup` or
//! `Tooltip` node: those are the top layer.

use atlas_ui::input::HitMode;
use atlas_ui::layout::{Edges, LayoutStyle, Len, Position, Rect};
use atlas_ui::paint::Stamp;
use atlas_ui::widgets::Widget;
use atlas_ui::{Decl, NodeKind, NodeProps, StyleContext};

use atlas_math::Vec3;

use super::bridge::frames;
use super::gizmo::{pick_handle, project, Hud};
use super::overlay::plate;
use super::panel::HUD;
use super::pick::bounds_of;
use crate::panel::{label_size, PanelView, Shared};

/// The kind of a mark: an in-place node of the view's layer, never an overlay kind.
pub(super) const MARK: NodeKind = NodeKind::Container; // fixed: the overlay kinds are the popups' layer

/// How far the drag label sits from the pointer, logical pixels.
const HUD_OFFSET: f64 = 16.0; // fixed: clear of the cursor
/// The side of the magnet of a snapped readout, logical pixels.
const HUD_ICON: f32 = 14.0; // fixed: the height of the readout's text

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
            fg: atlas_ui_style::viewport::axis_text(axis.index(), theme),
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
/// The padding of the plate of a name label, logical pixels.
const LABEL_PAD: [f32; 2] = [6.0, 2.0]; // fixed: the tooltip plate's

/// The name of the label of `entity` among the marks of the view.
#[must_use]
pub fn label_name(entity: &str) -> String {
    format!("label_{entity}")
}

/// The looks of the plate and of the name of an entity behind something: the plate lets the
/// picture through like the view's other plates, and the name is in the text tone, which reads on
/// that plate over any picture. An opacity of the label would fade the name with it.
fn behind_look(theme: &atlas_ui_style::Theme) -> [atlas_ui::StyleOverrides; 2] {
    use atlas_ui_style::{ColorRole, Rgba};
    let none = atlas_ui::StyleOverrides::NONE;
    let fill = plate(theme);
    let edge = Rgba {
        a: fill.a,
        ..theme.color(ColorRole::Border)
    };
    [
        atlas_ui::StyleOverrides {
            bg: Some(fill),
            border: Some(edge),
            ..none
        },
        atlas_ui::StyleOverrides {
            fg: Some(theme.color(ColorRole::Text)),
            ..none
        },
    ]
}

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
/// its axis gizmo, in the view's own pixels); none without such a place. `at` is the rectangle of
/// the view on the surface.
pub(super) fn name_labels(on: &PanelView<'_>, at: Rect, taken: &[Box4]) -> Vec<Stamp> {
    let (shared, styles) = (on.shared, on.tree.style_context());
    let origin = [at.x, at.y];
    let size = (f64::from(at.w), f64::from(at.h));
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
        let component = NodeKind::Label.default_component();
        let text = label_size(component, &name, on.text, on.tree);
        let (lw, lh) = (text.w + 2.0 * LABEL_PAD[0], text.h + 2.0 * LABEL_PAD[1]);
        let base = (at[0] as f32 - lw / 2.0, at[1] as f32 - LABEL_GAP - lh);
        let free =
            |r: Box4| !placed.iter().any(|p| overlap(*p, r)) && !over_handle(shared, r, size);
        let Some(rect) = free_place(base, (lw, lh), room, &free) else {
            continue;
        };
        placed.push(rect);
        let outer = Rect {
            x: origin[0] + rect.0,
            y: origin[1] + rect.1,
            w: lw,
            h: lh,
        };
        let inner = Rect {
            x: outer.x + LABEL_PAD[0],
            y: outer.y + LABEL_PAD[1],
            w: text.w,
            h: text.h,
        };
        let [shade, ink] = if behind {
            behind_look(styles.theme())
        } else {
            [atlas_ui::StyleOverrides::NONE; 2]
        };
        let label = Decl::named("name", NodeKind::Label).text(&name);
        let decl = Decl::named(&label_name(id), MARK)
            .component(atlas_ui_style::Component::Tooltip)
            .overrides(shade);
        let label = Stamp::new(&label.overrides(ink), inner, styles);
        out.push(Stamp::new(&decl, outer, styles).with(label));
    }
    out
}

/// The `viewport.selection` token (`#ff9a3c`, studio-visual-language 5.5) as the box's edge.
const BOX_EDGE: atlas_ui_style::Rgba = atlas_ui_style::Rgba::rgb(0xff, 0x9a, 0x3c); // fixed: the token
/// The alpha of the box's fill, so the scene shows through it.
const BOX_FILL_ALPHA: u8 = 0x2e; // fixed: about a sixth, a tint

/// The box of a box selection between the window points `a` and `b` (either order), a mark named
/// [`super::panel::MARQUEE`]: the selection colour as a square edge and a faint fill of it over
/// the picture, with no shadow (the flat, square `Panel` component).
pub(super) fn marquee(a: [f32; 2], b: [f32; 2], styles: &StyleContext) -> Stamp {
    let rect = Rect {
        x: a[0].min(b[0]),
        y: a[1].min(b[1]),
        w: (a[0] - b[0]).abs(),
        h: (a[1] - b[1]).abs(),
    };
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
    Stamp::new(&decl, rect, styles)
}
