//! One drag of a gizmo handle, on one entity or a group. While the pointer moves, each entity and
//! everything under it are drawn from the new value (the viewport preview, nothing is written),
//! so the children of a parent follow it; on release the result is written as one command (one
//! `scene.entity.set`, or one `cmd.batch` of them for a group or several fields), so a drag is
//! one undo step.
//!
//! The handles stand in the gizmo's frame (world axes, or the last selected entity's axes in
//! local space and for the scale tool). A group moves, turns and scales about the gizmo's pivot
//! (the last selected entity's origin, or the centre of the selection); with `Alt` held a turn or
//! a scale acts on each entity about its own origin instead.
//!
//! Keys during a drag (studio-ux-v2 TT-3): a typed value (digits, `.` or `,`, a minus) replaces
//! the pointer's exactly, unsnapped; `X`, `Y`, `Z` lock that axis (again: the other space's, a
//! third time: free), `Shift` with one locks the plane across it; `Enter` confirms, `Escape`
//! cancels. The keyboard transform commands start the same drag without a handle.
//!
//! While the pivot of a group is edited (*Edit Pivot*, [`super::pivot`]) the drag moves the gizmo
//! alone and writes `scene.group.pivot`, which leaves the parts where they are.

use atlas_command::Step;
use atlas_math::{Mat4, Quat, Transform, Vec3};
use atlas_project::SceneDoc;
use atlas_reflect::Value;
use atlas_ui::input::Key;

use super::bridge::{frames, has_transform, parent_matrix, world_turn, TRANSFORM};
use super::gizmo::{
    hud_text, move_distance, move_in_plane, rotate_angle, rotate_view_angle, scale_factor,
    scale_free_factor, Axis, Delta, Frame, Handle, Hud, Space, Tool,
};
use super::gizmo_typed::{axis_of, typed_axes, typed_move, Typed};
use super::pivot;
use super::state::ViewState;
use super::surface::{Body, Place, PlaceMode, Placement};
use crate::project::{obj, text};
use crate::shared::{arg_text, Shared};

/// One entity a drag changes.
#[derive(Clone, Debug)]
struct Target {
    entity: String,
    /// The parent's world matrix, and its inverse.
    parent: Mat4,
    inverse: Mat4,
    /// The local transform at the press.
    local: Transform,
    has_transform: bool,
    /// The new local transform, once the pointer moved.
    edit: Option<Transform>,
}

impl Target {
    fn world_rotation(&self) -> Quat {
        world_turn(&self.parent, self.local.rotation)
    }

    fn origin(&self) -> Vec3 {
        self.parent.transform_point3(self.local.translation)
    }

    /// The local position after the origin moved by `world` (exactly the old one for a zero
    /// move).
    fn moved(&self, world: Vec3) -> Vec3 {
        self.local.translation + self.inverse.transform_vector3(world)
    }

    /// The local rotation after the world turn `by`: about the same axis seen from the parent's
    /// frame, the other way round in a mirrored one.
    fn turned(&self, by: Quat) -> Quat {
        let axis = Vec3::new(by.x, by.y, by.z);
        let seen = self.inverse.transform_vector3(axis).normalize_or_zero();
        let seen = seen * (axis.length() * self.parent.determinant().signum());
        (Quat::from_xyzw(seen.x, seen.y, seen.z, by.w) * self.local.rotation).normalize()
    }

    /// The transform fields the edit changed, with their new values.
    fn changes(&self) -> Vec<(&'static str, Value)> {
        let Some(e) = self.edit else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if e.translation != self.local.translation {
            let p = e.translation;
            out.push(("position", list(&[p.x, p.y, p.z])));
        }
        if e.rotation != self.local.rotation {
            let q = e.rotation;
            out.push(("rotation", list(&[q.x, q.y, q.z, q.w])));
        }
        if e.scale != self.local.scale {
            let s = e.scale;
            out.push(("scale", list(&[s.x, s.y, s.z])));
        }
        out
    }
}

/// A gizmo drag in progress.
#[derive(Clone, Debug)]
pub struct GizmoDrag {
    targets: Vec<Target>,
    tool: Tool,
    handle: Handle,
    space: Space,
    /// The frame of the handles at the press.
    frame: Frame,
    from: [f64; 2],
    size: (f64, f64),
    /// The pointer and the keys held at the last move.
    to: [f64; 2],
    snap: bool,
    each: bool,
    /// The axis or plane the axis keys locked the drag to.
    lock: Option<Lock>,
    /// The value typed, which replaces the pointer's.
    typed: Option<Typed>,
    /// What a placement moves (the selection as drawn at the press), and the placement mode
    /// held, which replaces the handle's move (studio-ux-v2 TT-5).
    body: Body,
    place: Option<Place>,
    /// Only the pivot of the one target moves, a group.
    pivot_only: bool,
}

/// An axis, or the plane across it, that the axis keys lock a drag to, in global or local axes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lock {
    axis: Axis,
    plane: bool,
    space: Space,
}

/// What a key pressed during a drag did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragKey {
    /// The key changed the drag (a typed character, an axis).
    Used,
    /// `Enter`: write the result.
    Confirm,
    /// `Escape`: put the start back.
    Cancel,
    /// Not a key of the drag.
    Unused,
}

/// The least factor a typed scale gives (a zero or negative scale would fold the entity).
const TYPED_SCALE_MIN: f64 = 0.01; // fixed: the least factor of a scale drag

fn list(v: &[f64]) -> Value {
    Value::List(v.iter().map(|f| Value::Float(*f)).collect())
}

/// Which axes of the frame a handle scales: one axis, the two of a plane square, or all three.
fn scaled_axes(handle: Handle) -> [bool; 3] {
    match handle {
        Handle::Axis(a) => Axis::ALL.map(|b| a == b),
        Handle::Plane(normal) => Axis::ALL.map(|b| normal != b),
        Handle::Center | Handle::View => [true; 3],
    }
}

/// The local axis of an entity turned by `rotation` that lies nearest to the world `dir`.
fn nearest_axis(rotation: Quat, dir: Vec3) -> usize {
    let mut best = (0, f64::MIN);
    for axis in Axis::ALL {
        let d = (rotation * axis.dir()).dot(dir).abs();
        if d > best.1 {
            best = (axis.index(), d);
        }
    }
    best.0
}

/// `v` scaled by `f` along the frame's axes in `by`, `v` being a world offset.
fn scale_in_frame(v: Vec3, orient: Quat, by: [bool; 3], f: f64) -> Vec3 {
    let local = orient.inverse() * v;
    let k = |i: usize| if by[i] { f } else { 1.0 };
    orient * Vec3::new(local.x * k(0), local.y * k(1), local.z * k(2))
}

/// The world move of a move drag on `handle` of `frame` (`by`: the snap step) and its readout:
/// the distance and the coordinate reached along an axis, or the vector and the point reached.
fn moved_by(
    camera: &super::camera::ViewportCamera,
    frame: Frame,
    handle: Handle,
    (span, size): (([f64; 2], [f64; 2]), (f64, f64)),
    by: Option<f64>,
) -> (Vec3, Delta) {
    if let Handle::Axis(axis) = handle {
        let d = move_distance(camera, frame, axis, span, size, by);
        let world = frame.dir(axis) * d;
        let reached = (frame.orient.inverse() * (frame.at + world)).to_array()[axis.index()];
        (world, Delta::MoveAxis(d, reached))
    } else {
        let world = move_in_plane(camera, frame, handle, span, size, by);
        (world, Delta::Move(world, frame.at + world))
    }
}

/// The entities of `ids` that are not under another of them (a child moves with its parent).
/// A folder never moves, so it is none of them and what is under it moves by itself.
fn roots<'a>(view: &ViewState, scene: &SceneDoc, ids: &'a [String]) -> Vec<&'a String> {
    let is_folder = |id: &str| view.draw.groups().is_folder(id);
    let under_another = |id: &str| {
        let mut up = scene.entity(id).and_then(|e| e.parent.as_deref());
        // A walk longer than the scene is a cycle: stop there.
        for _ in 0..scene.entities().len() {
            let Some(p) = up else { return false };
            if !is_folder(p) && ids.iter().any(|i| i == p) {
                return true;
            }
            up = scene.entity(p).and_then(|e| e.parent.as_deref());
        }
        false
    };
    ids.iter()
        .filter(|id| !is_folder(id) && !under_another(id))
        .collect()
}

impl GizmoDrag {
    /// Takes `handle` of `tool` on the selection `ids` (the last one carries the gizmo), with the
    /// pointer at `from` in a view of `size` logical pixels; none when no selected entity is in
    /// the scene or the gizmo has no pivot.
    #[must_use]
    pub fn begin(
        view: &mut ViewState,
        scene: &SceneDoc,
        ids: &[String],
        tool: Tool,
        handle: Handle,
        from: [f64; 2],
        size: (f64, f64),
    ) -> Option<Self> {
        let frame = view.gizmo().frame()?;
        let targets: Vec<Target> = roots(view, scene, ids)
            .into_iter()
            .filter_map(|id| {
                let (_, local) = frames(scene, id)?;
                let parent = parent_matrix(scene, id);
                Some(Target {
                    entity: id.clone(),
                    parent,
                    inverse: parent.inverse(),
                    local,
                    has_transform: has_transform(scene, id),
                    edit: None,
                })
            })
            .collect();
        if targets.is_empty() {
            return None;
        }
        let space = view.gizmo().space;
        let entities: Vec<String> = targets.iter().map(|t| t.entity.clone()).collect();
        let pivot_only = matches!(entities.as_slice(), [id] if view.pivot_edit() == Some(id));
        let mut body = Body::of(view, scene, &entities);
        if pivot_only {
            body = Body {
                up: body.up,
                point: Some(targets[0].origin()),
                ..Body::default()
            };
        }
        view.gizmo_op(|g| g.active = Some(handle));
        Some(Self {
            targets,
            tool,
            handle,
            space,
            frame,
            from,
            size,
            to: from,
            snap: false,
            each: false,
            lock: None,
            typed: None,
            body,
            place: None,
            pivot_only,
        })
    }

    /// A keyboard transform with `tool` started with the pointer at `point` of a view of `size`,
    /// on the centre (the view ring for a turn); none when nothing is selected. With `{ axis,
    /// local, value }` (an agent's) the axis is locked and the value written at once as one undo
    /// step, and none is returned either.
    #[must_use]
    pub fn keyboard(
        shared: &mut Shared,
        tool: Tool,
        args: &Value,
        (point, size): ([f64; 2], (f64, f64)),
    ) -> Option<Self> {
        let scene = shared.project.as_ref().and_then(|p| p.scene())?;
        let handle = if tool == Tool::Rotate {
            Handle::View
        } else {
            Handle::Center
        };
        let ids = shared.selection.ids();
        let mut drag = Self::begin(&mut shared.view, scene, ids, tool, handle, point, size)?;
        if let Some(axis) = arg_text(args, "axis").and_then(|a| a.chars().next().and_then(axis_of))
        {
            let local = matches!(args.field("local"), Some(Value::Bool(true)));
            let space = if local { Space::Local } else { Space::Global };
            drag.lock_to(axis, space);
        }
        let value = match args.field("value") {
            Some(Value::Float(v)) => Some(*v),
            #[expect(
                clippy::cast_precision_loss,
                reason = "a typed value is a small number"
            )]
            Some(Value::Int(v)) => Some(*v as f64),
            _ => None,
        };
        if let Some(v) = value.filter(|v| v.is_finite()) {
            drag.set_value(shared, v);
            drag.finish(shared);
            return None;
        }
        Some(drag)
    }

    /// The handle taken.
    #[must_use]
    pub fn handle(&self) -> Handle {
        self.handle
    }

    /// What a placement of this drag moves.
    #[must_use]
    pub fn body(&self) -> &Body {
        &self.body
    }

    /// Takes the placement `mode` the keys held ask for (none: the handle's move); a move drag
    /// then places the selection instead of following the handle. A turn or a scale has none.
    pub fn set_place(&mut self, shared: &mut Shared, mode: Option<PlaceMode>) {
        let mode = mode.filter(|_| matches!(self.tool, Tool::Move | Tool::Select));
        if mode == self.place.as_ref().map(Place::mode) {
            return;
        }
        self.place = mode.map(|m| Place::new(m, &self.body, &shared.view, self.from, self.size));
        self.apply(shared);
    }

    /// Moves (and turns) every entity of the drag by `placement`, from where it was at the
    /// press.
    pub fn put(&mut self, placement: Placement) {
        for t in &mut self.targets {
            let p = t.origin();
            // Without a turn the move is the offset itself (exact, not a difference of points).
            let (translation, rotation) = if placement.turn == Quat::IDENTITY {
                (t.moved(placement.offset), t.local.rotation)
            } else {
                (t.moved(placement.apply(p) - p), t.turned(placement.turn))
            };
            t.edit = Some(Transform {
                translation,
                rotation,
                scale: t.local.scale,
            });
        }
    }

    /// Whether the drag so far would change nothing (a press and release is a click).
    #[must_use]
    pub fn is_click(&self) -> bool {
        self.targets.iter().all(|t| t.changes().is_empty())
    }

    /// Shows the result of the pointer being at `to`; `snap` rounds it to the person's step of
    /// the tool, `each` turns or scales every entity about its own origin. Each entity and
    /// everything under it are drawn from the new value (the preview of the inspector), so the
    /// children of a moved, turned or scaled parent follow it. The readout at the pointer shows
    /// the axis, the delta and the value reached.
    pub fn update(&mut self, shared: &mut Shared, to: [f64; 2], snap: bool, each: bool) {
        (self.to, self.snap, self.each) = (to, snap, each);
        self.apply(shared);
    }

    /// Takes a key pressed during the drag (studio-ux-v2 TT-3): digits, a decimal mark (`.` or
    /// `,`) and a minus type a value that replaces the pointer's (`Backspace` takes a character
    /// back, `Tab` moves to the next axis of a plane or a free move); `x`, `y` and `z` lock that
    /// axis (with `shift` the plane across it), again the axis of the other space, a third time
    /// the drag is free again; `Enter` confirms and `Escape` cancels.
    pub fn key(&mut self, shared: &mut Shared, key: Key, shift: bool) -> DragKey {
        let parts = self.parts();
        match key {
            Key::Enter => return DragKey::Confirm,
            Key::Escape => return DragKey::Cancel,
            Key::Char(c) => {
                if let Some(axis) = axis_of(c) {
                    self.lock(axis, shift);
                } else {
                    let t = self.typed.get_or_insert_with(Typed::default);
                    t.at = t.at.min(parts - 1);
                    if !t.push(c) {
                        if t.is_empty() {
                            self.typed = None;
                        }
                        return DragKey::Unused;
                    }
                }
            }
            Key::Backspace => {
                let Some(t) = self.typed.as_mut() else {
                    return DragKey::Unused;
                };
                t.pop();
                if t.is_empty() {
                    self.typed = None;
                }
            }
            Key::Tab => {
                let t = self.typed.get_or_insert_with(Typed::default);
                t.at = (t.at + 1) % parts;
            }
            _ => return DragKey::Unused,
        }
        self.apply(shared);
        DragKey::Used
    }

    /// Locks the drag to `axis` (`plane`: the plane across it) in the gizmo's space; the same
    /// lock again takes the other space, a third time frees the drag.
    pub fn lock(&mut self, axis: Axis, plane: bool) {
        self.lock = match self.lock {
            Some(l) if l.axis == axis && l.plane == plane => {
                (l.space == self.space).then_some(Lock {
                    space: self.space.other(),
                    ..l
                })
            }
            _ => Some(Lock {
                axis,
                plane,
                space: self.space,
            }),
        };
    }

    /// Locks the drag to `axis` in `space`, whatever it was locked to.
    pub fn lock_to(&mut self, axis: Axis, space: Space) {
        self.lock = Some(Lock {
            axis,
            plane: false,
            space,
        });
    }

    /// Types `value` as the drag's value (an agent's exact transform) and shows the result.
    pub fn set_value(&mut self, shared: &mut Shared, value: f64) {
        let mut t = Typed::default();
        t.parts[0] = value.to_string();
        self.typed = Some(t);
        self.apply(shared);
    }

    /// How many parts a typed value has: one per axis of a move, one for a turn or a scale.
    fn parts(&self) -> usize {
        match self.tool {
            Tool::Move | Tool::Select => typed_axes(self.constrained().1).len(),
            Tool::Rotate | Tool::Scale => 1,
        }
    }

    /// The frame and the handle the drag acts on: the handle taken, or the axis or plane the keys
    /// locked it to, in world axes or the entity's own (the last one, which carries the gizmo).
    fn constrained(&self) -> (Frame, Handle) {
        let Some(l) = self.lock else {
            return (self.frame, self.handle);
        };
        let orient = match l.space {
            Space::Global => Quat::IDENTITY,
            Space::Local => self
                .targets
                .last()
                .map_or(Quat::IDENTITY, Target::world_rotation),
        };
        let handle = if l.plane {
            Handle::Plane(l.axis)
        } else {
            Handle::Axis(l.axis)
        };
        let frame = Frame {
            at: self.frame.at,
            orient,
            ..self.frame
        };
        (frame, handle)
    }

    /// Shows the result of the pointer, or of the value typed, as of the last move or key.
    fn apply(&mut self, shared: &mut Shared) {
        let camera = *shared.view.camera();
        let steps = shared.view.snap();
        let typed = self.typed.clone();
        // A typed value is exact: never snapped.
        let snap = self.snap && typed.is_none();
        let each = self.each;
        let step = |s: f64| snap.then_some(s);
        let span = (self.from, self.to);
        let (frame, handle) = self.constrained();
        let size = self.size;
        let center = frame.at;
        let mut shown = center;
        let placed = self.placed(shared, typed.is_some());
        let delta = match (self.tool, placed) {
            (Tool::Move | Tool::Select, Some((_, at))) => {
                self.put(at);
                shown = at.apply(center);
                Delta::Move(shown - center, shown)
            }
            // A drag never has the select tool (it has no handles); it reads as a move.
            (Tool::Move | Tool::Select, None) => {
                let by = step(steps.step_move);
                let (world, delta) = match &typed {
                    Some(t) => typed_move(frame, handle, t),
                    None => moved_by(&camera, frame, handle, (span, size), by),
                };
                for t in &mut self.targets {
                    t.edit = Some(Transform {
                        translation: t.moved(world),
                        ..t.local
                    });
                }
                shown = center + world;
                delta
            }
            (Tool::Rotate, _) => {
                let by = step(steps.rotate_radians());
                let angle = match (&typed, handle) {
                    (Some(t), _) => t.value(0).to_radians(),
                    (None, Handle::Axis(axis)) => {
                        rotate_angle(&camera, frame, axis, span, size, by)
                    }
                    (None, _) => rotate_view_angle(&camera, frame, span, size, by),
                };
                let common = match handle {
                    Handle::Axis(axis) => frame.dir(axis),
                    _ => camera.toward_eye(center),
                };
                self.turn(handle, (common, angle), center, each);
                Delta::Rotate(angle)
            }
            (Tool::Scale, _) => {
                let by = step(steps.step_scale);
                let f = match (&typed, handle) {
                    (Some(t), _) => t.number(0).map_or(1.0, |v| v.max(TYPED_SCALE_MIN)),
                    (None, Handle::Axis(axis)) => {
                        scale_factor(&camera, frame, axis, span, size, by)
                    }
                    (None, _) => scale_free_factor(span, size.1, by),
                };
                let by = scaled_axes(handle);
                for t in &mut self.targets {
                    // Each frame axis scaled scales the entity's own axis nearest to it (the
                    // same index for the entity that carries the gizmo).
                    let mut own = [false; 3];
                    for axis in Axis::ALL.into_iter().filter(|a| by[a.index()]) {
                        own[nearest_axis(t.world_rotation(), frame.dir(axis))] = true;
                    }
                    let s = t.local.scale;
                    let k = |i: usize| if own[i] { f } else { 1.0 };
                    let p = t.origin();
                    let to = if each {
                        p
                    } else {
                        center + scale_in_frame(p - center, frame.orient, by, f)
                    };
                    t.edit = Some(Transform {
                        translation: t.moved(to - p),
                        rotation: t.local.rotation,
                        scale: Vec3::new(s.x * k(0), s.y * k(1), s.z * k(2)),
                    });
                }
                Delta::Scale(f, self.reached_scale())
            }
        };
        self.preview(shared);
        let first = self.targets.first().filter(|_| self.pivot_only);
        let edited = first.and_then(|t| Some(world_turn(&t.parent, t.edit?.rotation)));
        shared.view.gizmo_op(|g| {
            g.pivot = Some(shown);
            // Nothing else shows the turn of an edited pivot.
            if let Some(turn) = edited.filter(|_| g.follows_entity()) {
                g.orient = turn;
            }
        });
        shared
            .view
            .set_hud(Some(self.readout(handle, delta, snap, placed)));
    }

    /// Turns every target by `angle` about the `common` axis through `center` (`each`: about its
    /// own origin, and in local space about its own axis of the handle).
    fn turn(&mut self, handle: Handle, (common, angle): (Vec3, f64), center: Vec3, each: bool) {
        for t in &mut self.targets {
            // With `Alt` in local space each turns about its own axis.
            let axis = match handle {
                Handle::Axis(a) if each && self.space == Space::Local => {
                    t.world_rotation() * a.dir()
                }
                _ => common,
            };
            let q = Quat::from_axis_angle(axis, angle);
            let p = t.origin();
            let to = if each { p } else { center + q * (p - center) };
            t.edit = Some(Transform {
                translation: t.moved(to - p),
                rotation: t.turned(q),
                scale: t.local.scale,
            });
        }
    }

    /// The placement of the mode held for the pointer, which replaces the handle's move; none
    /// when no mode is held, nothing is under the pointer or a value is `typed` (it wins).
    fn placed(&self, shared: &Shared, typed: bool) -> Option<(PlaceMode, Placement)> {
        let p = self.place.as_ref().filter(|_| !typed)?;
        let at = p.placement(&self.body, &shared.view, self.to, self.size)?;
        Some((p.mode(), at))
    }

    /// The readout at the pointer: the axis letter of an axis drag, then the value typed as typed
    /// (with either decimal mark) and its unit, or the delta and the value reached; a placement
    /// is snapped and names its mode.
    fn readout(
        &self,
        handle: Handle,
        delta: Delta,
        snapped: bool,
        placed: Option<(PlaceMode, Placement)>,
    ) -> Hud {
        let place = placed.map(|(mode, _)| mode);
        let axis = match handle {
            Handle::Axis(axis) => Some(axis),
            _ => None,
        };
        let text = match (&self.typed, self.tool) {
            (Some(t), Tool::Move | Tool::Select) => {
                format!("{} m", t.text(typed_axes(handle).len()))
            }
            (Some(t), Tool::Rotate) => format!("{}\u{b0}", t.text(1)),
            (Some(t), Tool::Scale) => format!("x{}", t.text(1)),
            (None, _) => hud_text(delta),
        };
        Hud {
            axis,
            text,
            snapped: snapped || place.is_some(),
            place,
            at: self.to,
        }
    }

    /// The scale the last entity of the drag reached along the dragged axis (its own axis
    /// nearest to it); none for a drag on a plane or the centre.
    fn reached_scale(&self) -> Option<f64> {
        let (frame, handle) = self.constrained();
        let Handle::Axis(axis) = handle else {
            return None;
        };
        let t = self.targets.last()?;
        let e = t.edit?;
        Some(e.scale.to_array()[nearest_axis(t.world_rotation(), frame.dir(axis))])
    }

    /// Draws every target from its new transform (nothing is written); an edited pivot moves
    /// nothing.
    fn preview(&self, shared: &mut Shared) {
        if self.pivot_only {
            return;
        }
        let Some(scene) = shared.project.as_ref().and_then(|p| p.scene()) else {
            return;
        };
        for t in &self.targets {
            if let Some(e) = t.edit {
                let (p, q, s) = (e.translation, e.rotation, e.scale);
                let value = obj(&[
                    ("position", list(&[p.x, p.y, p.z])),
                    ("rotation", list(&[q.x, q.y, q.z, q.w])),
                    ("scale", list(&[s.x, s.y, s.z])),
                ]);
                shared.view.preview(scene, &t.entity, TRANSFORM, &value);
            }
        }
    }

    /// Puts the picture back as it was before the drag.
    pub fn cancel(self, shared: &mut Shared) {
        if let Some(scene) = shared.project.as_ref().and_then(|p| p.scene()) {
            shared.view.end_preview(scene);
        }
        shared.view.gizmo_op(|g| g.active = None);
        shared.view.set_hud(None);
    }

    /// Writes the result as one command: one `scene.entity.set` when one field of one entity
    /// changed, else one atomic `cmd.batch` of them (one undo step). A drag that changed nothing
    /// writes nothing; a refused write puts the picture back.
    pub fn finish(self, shared: &mut Shared) {
        shared.view.gizmo_op(|g| g.active = None);
        shared.view.set_hud(None);
        // The scene draws the written value; the preview ends first either way.
        if let Some(scene) = shared.project.as_ref().and_then(|p| p.scene()) {
            shared.view.end_preview(scene);
        }
        let mut steps = Vec::new();
        for t in &self.targets {
            let changes = t.changes();
            if changes.is_empty() {
                continue;
            }
            if self.pivot_only {
                let scene = shared.project.as_ref().and_then(|p| p.scene());
                let row = scene.and_then(|s| s.entity(&t.entity));
                let to = row.map(|row| pivot::transform_with(row, changes));
                return to
                    .into_iter()
                    .for_each(|to| pivot::write(shared, &t.entity, to));
            }
            let set = |path: &str, value: Value| {
                let args = obj(&[
                    ("id", text(&t.entity)),
                    ("path", text(path)),
                    ("value", value),
                ]);
                Step::new("scene.entity.set", args)
            };
            if t.has_transform {
                for (field, value) in changes {
                    steps.push(set(&format!("{TRANSFORM}.{field}"), value));
                }
            } else {
                steps.push(set(TRANSFORM, obj(&changes)));
            }
        }
        // A refusal is reported; the picture already shows the scene. A live run does not refuse:
        // edits during a run go to the edit state (studio-ux-v2 PT-3).
        let _ = shared.run_batch(&steps);
    }
}
