//! Placing the selection on what is around it (studio-ux-v2 TT-5), as pure functions of the draw
//! items and the commands that run them.
//!
//! - *Surface snap* (`Ctrl+Shift` during a move drag, [`SNAP_SURFACE`] for an agent): the ray
//!   under the pointer meets the nearest triangle of the other entities; the selection's boxes
//!   then rest on the plane of that face, their centre over the point met ([`rest`]); with *align
//!   to normal* ([`SNAP_ALIGN`], a setting) the selection first turns its up axis to the normal.
//! - *Vertex snap* (`V` held during a drag, [`SNAP_VERTEX`] with two points for an agent): the
//!   vertex of the selection whose picture is nearest the press moves onto the vertex of another
//!   entity whose picture is nearest the pointer.
//! - *Drop to floor* (`PageDown`, [`DROP_TO_FLOOR`]): rays straight down from the bottom of each
//!   box of the selection meet the front of the first faces below; the whole selection falls by
//!   the shortest of them, as one undo step.
//!
//! The selection never meets itself: its entities and everything under them are left out.

use std::collections::{BTreeMap, BTreeSet};

use atlas_command::CommandSpec;
use atlas_math::{Quat, Ray, Vec3};
use atlas_project::SceneDoc;
use atlas_reflect::Value;
use atlas_ui::input::Modifiers;

use super::bridge::{frames, ViewItem};
use super::camera::ViewportCamera;
use super::gizmo::{project, Handle, Tool};
use super::gizmo_drag::GizmoDrag;
use super::meshes::MeshLibrary;
use super::pick::{pick_surface, world_bounds};
use super::place::{dropped, place, PLACE};
use super::snap::Snap;
use super::state::ViewState;
use super::strip::set_snap;
use crate::commands::spec;
use crate::shared::Shared;

/// The command that drops the selection onto the first surface below it (`PageDown`).
pub const DROP_TO_FLOOR: &str = "viewport.drop_to_floor"; // fixed: a command id
/// The command that places the selection on the surface under a point of the view.
pub const SNAP_SURFACE: &str = "viewport.snap.surface"; // fixed: a command id
/// The command that joins a vertex of the selection to a vertex under a point (`V` held).
pub const SNAP_VERTEX: &str = "viewport.snap.vertex"; // fixed: a command id
/// The command that turns *align to normal* of the surface snap on or off.
pub const SNAP_ALIGN: &str = "viewport.snap.align"; // fixed: a command id

/// Rays a drop casts down along each side of a box's footprint.
const DROP_RAYS: u32 = 5; // fixed: corners, edge midpoints, quarters and the centre
/// How far above a box's bottom the drop rays start, metres (a box resting on a face meets it).
const DROP_LIFT: f64 = 1e-6; // fixed: a micrometre, far below anything placed by hand

/// How a move drag places the selection instead of following the handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceMode {
    /// On the surface under the pointer (`Ctrl+Shift`).
    Surface,
    /// A vertex of the selection on the vertex under the pointer (`V`).
    Vertex,
}

impl PlaceMode {
    /// The string key of its name in the readout.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Surface => "viewport.place.surface",
            Self::Vertex => "viewport.place.vertex",
        }
    }
}

/// A rigid change of the selection: a point `p` goes to `about + turn * (p - about) + offset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The point the turn is about.
    pub about: Vec3,
    /// The turn.
    pub turn: Quat,
    /// The move after the turn.
    pub offset: Vec3,
}

impl Placement {
    /// A move by `offset`, no turn.
    #[must_use]
    pub fn by(offset: Vec3) -> Self {
        Self {
            about: Vec3::ZERO,
            turn: Quat::IDENTITY,
            offset,
        }
    }

    /// Where the point `p` goes.
    #[must_use]
    pub fn apply(&self, p: Vec3) -> Vec3 {
        self.about + self.turn * (p - self.about) + self.offset
    }
}

/// The placement that rests a shape with `corners` on the plane through `point` across the unit
/// `normal`: the shape's lowest corner along the normal lies on the plane and the centre of its
/// box stands over `point`. With `up` the shape first turns about that centre so that `up` lies
/// along the normal (*align to normal*).
#[must_use]
pub fn rest(corners: &[Vec3], point: Vec3, normal: Vec3, up: Option<Vec3>) -> Placement {
    let Some(first) = corners.first() else {
        return Placement::by(Vec3::ZERO);
    };
    let (lo, hi) = corners
        .iter()
        .fold((*first, *first), |(lo, hi), c| (lo.min(*c), hi.max(*c)));
    let about = (lo + hi) * 0.5;
    let turn = up.map_or(Quat::IDENTITY, |u| {
        Quat::from_rotation_arc(u.normalize_or_zero(), normal)
    });
    let low = corners
        .iter()
        .map(|c| (turn * (*c - about)).dot(normal))
        .fold(f64::INFINITY, f64::min);
    Placement {
        about,
        turn,
        offset: point - normal * low - about,
    }
}

/// The world corners of the mesh box of each item, eight per item.
#[must_use]
pub fn corners(items: &[ViewItem], meshes: &MeshLibrary) -> Vec<Vec3> {
    let mut out = Vec::new();
    for item in items {
        let Some(b) = meshes.bounds(&item.shape) else {
            continue;
        };
        for i in 0..8 {
            let pick = |bit: usize, lo: f64, hi: f64| if i & bit == 0 { lo } else { hi };
            let local = Vec3::new(
                pick(1, b.min.x, b.max.x),
                pick(2, b.min.y, b.max.y),
                pick(4, b.min.z, b.max.z),
            );
            out.push(item.matrix.transform_point3(local));
        }
    }
    out
}

/// The vertex of `items` whose picture is nearest the point `at` of a view of `size` (in front of
/// the eye; equal distances: the first met).
#[must_use]
pub fn nearest_vertex<'a>(
    camera: &ViewportCamera,
    items: impl IntoIterator<Item = &'a ViewItem>,
    meshes: &MeshLibrary,
    at: [f64; 2],
    size: (f64, f64),
) -> Option<Vec3> {
    let mut best: Option<(f64, Vec3)> = None;
    for item in items {
        let Some(mesh) = meshes.mesh(&item.shape) else {
            continue;
        };
        for p in &mesh.positions {
            let world = item.matrix.transform_point3(Vec3::new(
                f64::from(p[0]),
                f64::from(p[1]),
                f64::from(p[2]),
            ));
            let Some(s) = project(camera, world, size.0, size.1) else {
                continue;
            };
            let (dx, dy) = (s[0] - at[0], s[1] - at[1]);
            let d = dx * dx + dy * dy;
            if best.is_none_or(|(b, _)| d < b) {
                best = Some((d, world));
            }
        }
    }
    best.map(|(_, v)| v)
}

/// How far the `body` falls straight down onto the front of the first faces of `others` below
/// it: the shortest of the rays cast down from the bottom of each of its boxes (a grid of
/// [`DROP_RAYS`] by [`DROP_RAYS`]); none when nothing is below.
#[must_use]
pub fn drop_distance(body: &[ViewItem], others: &[&ViewItem], meshes: &MeshLibrary) -> Option<f64> {
    let mut best: Option<f64> = None;
    let steps = f64::from(DROP_RAYS - 1);
    for item in body {
        let Some(local) = meshes.bounds(&item.shape) else {
            continue;
        };
        let b = world_bounds(item, &local);
        for i in 0..DROP_RAYS {
            for j in 0..DROP_RAYS {
                let (fx, fz) = (f64::from(i) / steps, f64::from(j) / steps);
                let origin = Vec3::new(
                    b.min.x + (b.max.x - b.min.x) * fx,
                    b.min.y + DROP_LIFT,
                    b.min.z + (b.max.z - b.min.z) * fz,
                );
                let ray = Ray::new(origin, Vec3::NEG_Y);
                let Some(hit) = pick_surface(&ray, others.iter().copied(), meshes, true) else {
                    continue;
                };
                let d = (hit.distance - DROP_LIFT).max(0.0);
                if best.is_none_or(|b| d < b) {
                    best = Some(d);
                }
            }
        }
    }
    best
}

/// What a placement moves: the entities of a selection and everything under them, their draw
/// items as they were at the press, and the up axis of the last one.
#[derive(Clone, Debug, Default)]
pub struct Body {
    /// The entities placed, which a placement never meets.
    pub skip: BTreeSet<String>,
    /// Their draw items at the press.
    pub items: Vec<ViewItem>,
    /// The world up axis of the last selected entity.
    pub up: Vec3,
    /// The pivot of a group, when that alone is placed: no entity moves, so each can be met.
    pub point: Option<Vec3>,
}

impl Body {
    /// The body of the entities `ids` of `scene` as `view` draws them.
    #[must_use]
    pub fn of(view: &ViewState, scene: &SceneDoc, ids: &[String]) -> Self {
        let parents: BTreeMap<&str, &str> = scene
            .entities()
            .iter()
            .filter_map(|e| Some((e.id.as_str(), e.parent.as_deref()?)))
            .collect();
        let mut skip = BTreeSet::new();
        for e in scene.entities() {
            let mut at = Some(e.id.as_str());
            // A walk longer than the scene is a cycle: stop there.
            for _ in 0..=scene.entities().len() {
                let Some(id) = at else { break };
                if ids.iter().any(|i| i == id) {
                    skip.insert(e.id.clone());
                    break;
                }
                at = parents.get(id).copied();
            }
        }
        let items = skip
            .iter()
            .flat_map(|id| view.draw.of(id).iter().cloned())
            .collect();
        let up = ids
            .last()
            .and_then(|id| frames(scene, id))
            .map_or(Vec3::Y, |(parent, local)| {
                parent.rotation * local.rotation * Vec3::Y
            });
        Self {
            skip,
            items,
            up,
            point: None,
        }
    }

    /// The items of `view` that are not of the body.
    fn others<'a>(&'a self, view: &'a ViewState) -> impl Iterator<Item = &'a ViewItem> {
        view.draw.items().filter(|i| !self.skip.contains(&i.entity))
    }
}

/// A placement mode taken during a drag.
#[derive(Clone, Debug)]
pub struct Place {
    mode: PlaceMode,
    /// *Align to normal*, as set when the mode was taken.
    align: bool,
    /// The corners of the body's boxes at the press.
    corners: Vec<Vec3>,
    /// The vertex of the body nearest the press (vertex snap).
    source: Option<Vec3>,
}

impl Place {
    /// `mode` for `body`, the drag pressed at `from` in a view of `size`.
    #[must_use]
    pub fn new(
        mode: PlaceMode,
        body: &Body,
        view: &ViewState,
        from: [f64; 2],
        size: (f64, f64),
    ) -> Self {
        let source = match mode {
            PlaceMode::Vertex if body.point.is_some() => body.point,
            PlaceMode::Vertex => {
                nearest_vertex(view.camera(), body.items.iter(), &view.meshes, from, size)
            }
            PlaceMode::Surface => None,
        };
        Self {
            mode,
            align: view.snap().align,
            corners: body
                .point
                .map_or_else(|| corners(&body.items, &view.meshes), |p| vec![p]),
            source,
        }
    }

    /// The mode.
    #[must_use]
    pub fn mode(&self) -> PlaceMode {
        self.mode
    }

    /// The placement of `body` for the pointer at `to`; none when nothing is under it.
    #[must_use]
    pub fn placement(
        &self,
        body: &Body,
        view: &ViewState,
        to: [f64; 2],
        size: (f64, f64),
    ) -> Option<Placement> {
        let camera = view.camera();
        match self.mode {
            PlaceMode::Surface => {
                let ray = camera.ray(to[0], to[1], size.0, size.1);
                let hit = pick_surface(&ray, body.others(view), &view.meshes, false)?;
                let up = self.align.then_some(body.up);
                Some(rest(&self.corners, hit.point, hit.normal, up))
            }
            PlaceMode::Vertex => {
                let target = nearest_vertex(camera, body.others(view), &view.meshes, to, size)?;
                Some(Placement::by(target - self.source?))
            }
        }
    }
}

/// The placement mode the keys held during a move drag ask for: `Ctrl+Shift` the surface, `V`
/// (`vertex`) the vertex.
#[must_use]
pub fn held(modifiers: Modifiers, vertex: bool) -> Option<PlaceMode> {
    if modifiers.contains(Modifiers::CTRL) && modifiers.contains(Modifiers::SHIFT) {
        Some(PlaceMode::Surface)
    } else if vertex {
        Some(PlaceMode::Vertex)
    } else {
        None
    }
}

/// Whether `id` is a placement command.
#[must_use]
pub fn is_command(id: &str) -> bool {
    [DROP_TO_FLOOR, SNAP_SURFACE, SNAP_VERTEX, SNAP_ALIGN, PLACE].contains(&id)
}

/// Whether `id` is a placement command whose key acts only while the viewport has the focus.
#[must_use]
pub fn is_view_key(id: &str) -> bool {
    id == DROP_TO_FLOOR || id == SNAP_VERTEX
}

/// The placement commands.
#[must_use]
pub fn specs() -> Vec<CommandSpec> {
    vec![
        spec(
            DROP_TO_FLOOR,
            "Drop the selection onto the first surface below it",
        )
        .title("cmd.viewport.drop_to_floor")
        .shortcut("PageDown")
        .category("edit")
        .when("project.open"),
        spec(
            SNAP_SURFACE,
            "Place the selection on the surface under a point: at is view pixels [x, y] (none: \
             the pointer)",
        )
        .title("cmd.viewport.snap.surface")
        .category("edit")
        .when("project.open"),
        spec(
            SNAP_VERTEX,
            "Join the vertex of the selection nearest from to the vertex nearest to (view pixels \
             [x, y]); held during a drag it snaps the drag",
        )
        .title("cmd.viewport.snap.vertex")
        .shortcut("V")
        .category("edit")
        .when("project.open"),
        spec(
            SNAP_ALIGN,
            "Turn on or off whether a surface snap turns the selection to the surface normal",
        )
        .title("cmd.viewport.snap.align")
        .category("view")
        .when("project.open"),
        spec(
            PLACE,
            "Put a model file on the surface under a point: path, at is view pixels [x, y]",
        )
        .title("cmd.viewport.place")
        .category("edit")
        .when("project.open"),
    ]
}

/// A point `[x, y]` of the arguments.
pub(super) fn point(args: &Value, name: &str) -> Option<[f64; 2]> {
    let Some(Value::List(v)) = args.field(name) else {
        return None;
    };
    let f = |i: usize| match v.get(i)? {
        Value::Float(f) => Some(*f),
        #[expect(clippy::cast_precision_loss, reason = "a pixel is a small number")]
        Value::Int(n) => Some(*n as f64),
        _ => None,
    };
    Some([f(0)?, f(1)?])
}

/// Runs the placement command `id` of the viewport: `drag` is the drag in progress and `vertex`
/// whether `V` is held; `pointer` is the pointer in the view and the view's size.
pub fn on_command(
    shared: &mut Shared,
    (drag, vertex): (&mut Option<GizmoDrag>, &mut bool),
    id: &str,
    args: &Value,
    pointer: Option<([f64; 2], (f64, f64))>,
) {
    match id {
        DROP_TO_FLOOR if drag.is_none() => drop_to_floor(shared),
        SNAP_ALIGN => {
            let snap = shared.view.snap();
            set_snap(
                shared,
                Snap {
                    align: !snap.align,
                    ..snap
                },
            );
        }
        PLACE => {
            if let (Some((path, at)), Some((_, size))) = (dropped(args), pointer) {
                place(shared, &path, at, size);
            }
        }
        SNAP_SURFACE if drag.is_none() => {
            if let Some((at, size)) = pointer {
                let at = point(args, "at").unwrap_or(at);
                place_once(shared, PlaceMode::Surface, (at, at), size);
            }
        }
        SNAP_VERTEX => match (point(args, "from"), point(args, "to"), pointer, drag) {
            (Some(from), Some(to), Some((_, size)), None) => {
                place_once(shared, PlaceMode::Vertex, (from, to), size);
            }
            (_, _, _, Some(d)) => {
                *vertex = true;
                d.set_place(shared, Some(PlaceMode::Vertex));
            }
            _ => *vertex = true,
        },
        _ => {}
    }
}

/// Starts a move of the selection on its centre, or none.
fn begin(shared: &mut Shared, from: [f64; 2], size: (f64, f64)) -> Option<GizmoDrag> {
    let scene = shared.project.as_ref().and_then(|p| p.scene())?;
    let ids = shared.selection.ids();
    GizmoDrag::begin(
        &mut shared.view,
        scene,
        ids,
        Tool::Move,
        Handle::Center,
        from,
        size,
    )
}

/// Places the selection at once with `mode` for a press at `from` and the pointer at `to`, as one
/// undo step; nothing when nothing is under `to`.
fn place_once(
    shared: &mut Shared,
    mode: PlaceMode,
    (from, to): ([f64; 2], [f64; 2]),
    size: (f64, f64),
) {
    let Some(mut drag) = begin(shared, from, size) else {
        return;
    };
    let place = Place::new(mode, drag.body(), &shared.view, from, size);
    match place.placement(drag.body(), &shared.view, to, size) {
        Some(p) => {
            drag.put(p);
            drag.finish(shared);
        }
        None => drag.cancel(shared),
    }
}

/// Drops the selection onto the first surface below it, as one undo step (studio-ux-v2 TT-5);
/// nothing when nothing is below.
pub fn drop_to_floor(shared: &mut Shared) {
    let Some(mut drag) = begin(shared, [0.0; 2], (1.0, 1.0)) else {
        return;
    };
    let fall = {
        let others: Vec<&ViewItem> = drag.body().others(&shared.view).collect();
        drop_distance(&drag.body().items, &others, &shared.view.meshes)
    };
    match fall {
        Some(d) if d > 0.0 => {
            drag.put(Placement::by(Vec3::NEG_Y * d));
            drag.finish(shared);
        }
        _ => drag.cancel(shared),
    }
}
