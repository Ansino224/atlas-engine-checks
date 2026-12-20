//! The viewport panel (`atlas.viewport`): one node the 3D picture is composited over, and the
//! camera and selection input of that node (studio-ux section 8). The right button held looks
//! around from the eye and `W A S D Q E` fly meanwhile (`Shift` faster, the wheel sets the speed:
//! [`super::navigate`]); middle drag (or `Alt` and left drag) orbits the selection, else the point
//! under the pointer; `Shift` and middle drag pans the point under the pointer; the wheel dollies
//! toward it; `F` ([`FRAME`]) frames the selection, `Home` resets the view, a left click selects (`Ctrl` toggles, `Shift` adds, empty space clears; a second click
//! on entities in the same place selects the next of them), and a left drag off the handles draws
//! a box that selects what it covers (`Shift` adds, `Ctrl` removes). `Q` is the select tool (no
//! handles); `W`, `E` and `R` pick the move, rotate and scale gizmo of the selection, whose handle
//! under the pointer takes the hover colour and whose size keypad `+` and `-` change (studio-ux-v2
//! TT-6); a left drag that starts on one of its
//! handles edits the selection (`Ctrl` inverts the snap state, `Alt` held turns or scales each
//! entity about its own origin, `Escape` cancels) instead of selecting, and a readout at the
//! pointer shows the axis, the delta and the value reached, with a magnet when snapped. `T` and
//! the toolbar row switch global and local axes; the row switches the pivot between the last
//! selected entity and the centre of the selection. `Y` and the row's magnet turn snapping on
//! or off; a click on a step of the row takes the next preset (studio-ux-v2 TT-2). During a
//! drag, typed values, `X` `Y` `Z` and `Enter` are the drag's ([`GizmoDrag::key`]) and a right
//! click cancels it; *Grab* (`G`), *Turn* and *Resize* start a drag at the pointer without a
//! handle, which a left click confirms (studio-ux-v2 TT-3). Over the picture, the view bar and
//! the axis gizmo of [`super::overlay`] switch the projection, shading and grid and align the
//! view (CG-4).

use atlas_command::CommandSpec;
use atlas_math::Vec3;
use atlas_reflect::Value;
use atlas_ui::input::{Button, EventKind, HitMode, Key, Modifiers, PointerKind};
use atlas_ui::layout::{LayoutStyle, Len, Rect};
use atlas_ui::widgets::{menu, Metrics, Widget};
use atlas_ui::{Action, Decl, NodeKind, NodeProps, UiNode, UiTree};
use atlas_ui_host::WHEEL_LINE_PX;

use super::navigate::Navigator;
use super::camera::ViewportCamera;
use super::environment::{add_environment, ENVIRONMENT_ADD};
use super::gizmo::{pick_handle, Handle, Tool};
use super::gizmo_drag::{DragKey, GizmoDrag};
use super::icons;
pub use super::labels::label_name;
use super::labels::{hud_label, marquee, name_labels, Box4};
use super::overlay::{self as bar, axis_gizmo, in_overlay, unhover, view_bar};
use super::pick::{box_pick, click, covered, next_in_level, pick_level};
use super::snap::{Snap, SNAP_STEP, SNAP_TOGGLE};
use super::state::ViewState;
use super::strip::{set_gizmo_size, set_snap, stepped};
use super::surface;
use crate::panel::{
    arg_text, path_from, Panel, PanelCx, PanelDecl, PanelEvent, PanelView, Shared, CONTENT,
};
use crate::panels::hierarchy;

/// The commands that pick a tool, with their `Q`, `W`, `E` and `R` shortcuts (`Q`: select only,
/// no handles).
pub const TOOLS: [(&str, Tool, &str, &str); 4] = [
    (
        "viewport.tool.select",
        Tool::Select,
        "Q",
        "cmd.viewport.tool.select",
    ),
    (
        "viewport.tool.move",
        Tool::Move,
        "W",
        "cmd.viewport.tool.move",
    ),
    (
        "viewport.tool.rotate",
        Tool::Rotate,
        "E",
        "cmd.viewport.tool.rotate",
    ),
    (
        "viewport.tool.scale",
        Tool::Scale,
        "R",
        "cmd.viewport.tool.scale",
    ),
]; // fixed: the usual tool keys

/// The command that frames the selection, or the whole scene with nothing selected (`F`).
pub const FRAME: &str = "viewport.frame"; // fixed: a command id
/// The command that switches the gizmo between global and local axes (`T`, as in Godot).
pub const SPACE_TOGGLE: &str = "viewport.space.toggle"; // fixed: a command id
/// The command that switches the gizmo between the pivot and the centre of the selection.
pub const PIVOT_TOGGLE: &str = "viewport.pivot.toggle"; // fixed: a command id

/// The commands of a transform started from the keyboard at the pointer, without a handle
/// (studio-ux-v2 TT-3, Blender's grab, rotate and scale): move, turn, scale, with their keys. `G`
/// is free; `R` and `S` stay the scale tool and a fly key, so turn and resize have none.
pub const KEYBOARD: [(&str, Tool, Option<&str>, &str); 3] = [
    ("viewport.grab", Tool::Move, Some("G"), "cmd.viewport.grab"),
    ("viewport.turn", Tool::Rotate, None, "cmd.viewport.turn"),
    ("viewport.resize", Tool::Scale, None, "cmd.viewport.resize"),
]; // fixed: the keyboard transform commands

/// The commands that make the gizmo larger and smaller by one step, with their keypad keys
/// (studio-ux-v2 TT-6; the main block's minus acts too, it reads as the same character).
pub const GIZMO_SIZE: [(&str, i32, &str, &str); 2] = [
    (
        "viewport.gizmo.larger",
        1,
        "Plus",
        "cmd.viewport.gizmo.larger",
    ),
    (
        "viewport.gizmo.smaller",
        -1,
        "-",
        "cmd.viewport.gizmo.smaller",
    ),
]; // fixed: the gizmo size commands

/// The command that selects what a screen box covers: `{ from: [x, y], to: [x, y], mode }` in
/// pixels of the view, `mode` `add` or `remove` (none replaces).
pub const BOX_SELECT: &str = "viewport.select.box"; // fixed: a command id

/// Whether `id` is a viewport command whose key acts only while the viewport has the focus: a
/// transform that starts at the pointer, what places the selection, the snap and the keypad. The
/// tools, [`FRAME`] and the axes act from any panel (finding 7 of the Studio audit): a text
/// field, an open menu and a game that has the input take their keys first.
#[must_use]
pub fn is_view_key(id: &str) -> bool {
    id == SNAP_TOGGLE
        || id == bar::VIEW_STATS
        || GIZMO_SIZE.iter().any(|g| g.0 == id)
        || KEYBOARD.iter().any(|k| k.0 == id)
        || surface::is_view_key(id)
}

/// When the keys of [`is_view_key`] act: only while the viewport has the focus. The commands
/// themselves act whenever a project is open.
pub const VIEW_KEYS_WHEN: &str = "panel.focused == 'atlas.viewport'"; // fixed: the slot id below

/// The slot id.
pub const ID: &str = "atlas.viewport";
/// The node the picture covers.
pub const VIEW: &str = "view";
/// The drag label under the view node while a handle is dragged.
pub const HUD: &str = "hud";
/// The context menu of the picture.
pub const CONTEXT: &str = "context";
/// The box of a box selection under the view node while it is dragged.
pub const MARQUEE: &str = "marquee";

/// A press that moved less than this (logical pixels) is a click.
const CLICK_SLOP: f32 = 3.0; // fixed: the usual drag threshold

/// The cosine of the turn and the move (metres) of the camera a right click may have: the hand's
/// tremor.
const STILL: (f64, f64) = (0.9998, 1.0e-6); // fixed: about a degree, three pixels of a look

#[derive(Clone, Copy, Debug)]
struct Press {
    button: Button,
    modifiers: Modifiers,
    grab: Grab,
    travel: f32,
    /// Where the button went down, window pixels.
    from: [f32; 2],
    /// Where the camera was then: a right press that looked around or flew is no click.
    camera: ViewportCamera,
}

impl Press {
    /// A left drag that started off the handles and went past a click: a box selection.
    fn boxes(self) -> bool {
        self.button == Button::Left
            && !self.modifiers.contains(Modifiers::ALT)
            && self.travel >= CLICK_SLOP
    }
}

/// The viewport panel.
#[derive(Debug, Default)]
pub struct Viewport {
    /// Where the picture was last shown.
    rect: Option<Rect>,
    press: Option<Press>,
    last: [f32; 2],
    drag: Option<GizmoDrag>,
    /// The drag was started by a keyboard command: it follows the pointer with no button held,
    /// a left click confirms it and a right click cancels it.
    modal: bool,
    /// `V` is held: a move drag snaps a vertex (studio-ux-v2 TT-5).
    vertex: bool,
    /// The stats plate shows ([`bar::VIEW_STATS`], `F3`); off, nothing of it is declared.
    stats: bool,
}

/// The view node under a panel's content node.
#[must_use]
pub fn view_node(tree: &UiTree, content: UiNode) -> Option<UiNode> {
    path_from(tree, content, &[VIEW.to_owned()])
}

/// What a press in the picture does to the camera while it is held.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    /// Looks around from the eye.
    Look,
    /// Orbits this point.
    Orbit(Vec3),
    /// Pans: the point this far ahead follows the pointer.
    Pan(f64),
    /// Nothing.
    None,
}

/// Selects what the box between the view points `a` and `b` covers in a view of `size`
/// ([`covered`], [`box_pick`]: `Shift` adds, `Ctrl` removes); the hierarchy shows the row of the
/// primary selection.
fn box_select(
    shared: &mut Shared,
    span: ([f64; 2], [f64; 2]),
    size: (f64, f64),
    modifiers: Modifiers,
) {
    let view = &shared.view;
    let mut ids = covered(view.camera(), view.draw.items(), &view.meshes, span, size);
    ids.extend(icons::covered(shared, span, size));
    box_pick(&mut shared.selection, &ids, modifiers);
    if let Some(id) = shared.selection.primary().map(str::to_owned) {
        shared.reveal(&id);
    }
}

impl Viewport {
    /// The view's rectangle in logical pixels, as of the last declaration.
    #[must_use]
    pub fn rect(&self) -> Option<Rect> {
        self.rect
    }

    fn aspect(&self) -> f64 {
        self.rect
            .filter(|r| r.h > 0.0)
            .map_or(1.0, |r| f64::from(r.w) / f64::from(r.h))
    }

    /// What a press of `button` at `at` does to the camera.
    fn grab(
        &self,
        shared: &mut Shared,
        button: Button,
        modifiers: Modifiers,
        at: [f32; 2],
    ) -> Grab {
        let Some((point, size)) = self.local(at) else {
            return Grab::None;
        };
        let view = &mut shared.view;
        // What an orbit turns about: the selection, else the point under the pointer.
        let pivot = |view: &ViewState| {
            view.selected_bounds()
                .map_or_else(|| view.point_under(point, size), |b| b.center())
        };
        match button {
            Button::Right => {
                view.start_look();
                Grab::Look
            }
            Button::Middle if modifiers.contains(Modifiers::SHIFT) => {
                Grab::Pan(view.camera().depth(view.point_under(point, size)))
            }
            Button::Middle => Grab::Orbit(pivot(view)),
            Button::Left if modifiers.contains(Modifiers::ALT) => Grab::Orbit(pivot(view)),
            _ => Grab::None,
        }
    }

    /// The entities under `at`, nearest first (a level of overlapping ones).
    fn level_at(&self, shared: &Shared, at: [f32; 2]) -> Vec<String> {
        let Some((point, (w, h))) = self.local(at) else {
            return Vec::new();
        };
        let over = icons::level_at(shared, point, (w, h));
        if !over.is_empty() {
            return over;
        }
        let view = &shared.view;
        let ray = view.camera().ray(point[0], point[1], w, h);
        pick_level(&ray, view.draw.items(), &view.meshes)
    }

    fn select_at(&self, cx: &mut PanelCx<'_>, at: [f32; 2], modifiers: Modifiers) {
        let level = self.level_at(cx.shared, at);
        let hit = if modifiers.contains(Modifiers::CTRL) || modifiers.contains(Modifiers::SHIFT) {
            level.first().map(String::as_str)
        } else {
            next_in_level(&level, cx.shared.selection.ids())
        };
        let hit = hit.map(str::to_owned);
        click(&mut cx.shared.selection, hit.as_deref(), modifiers);
        // The hierarchy shows the row of what was picked (studio-ux-v2 5.1).
        if let Some(id) = hit.filter(|h| cx.shared.selection.contains(h)) {
            cx.shared.reveal(&id);
        }
    }

    /// A right click in the picture: what is under it is selected, as in the hierarchy, and the
    /// menu opens. A press that turned or moved the camera (`before` it) was not a click.
    fn open_context(&self, cx: &mut PanelCx<'_>, at: [f32; 2], before: &ViewportCamera) {
        let now = cx.shared.view.camera();
        let turned = now.axes().2.dot(before.axes().2) < STILL.0;
        if turned || (now.eye() - before.eye()).length() > STILL.1 {
            return;
        }
        let level = self.level_at(cx.shared, at);
        let held = |id: &String| cx.shared.selection.contains(id);
        match level.iter().find(|id| held(id)).or(level.first()) {
            Some(hit) if !held(hit) => {
                let hit = hit.clone();
                cx.shared.selection.set(&hit);
                cx.shared.reveal(&hit);
            }
            _ => {}
        }
        cx.open_menu = Some((vec![CONTEXT.to_owned()], at));
    }

    /// Selects what the box between the window points `a` and `b` covers ([`box_select`]).
    fn select_box(&self, shared: &mut Shared, a: [f32; 2], b: [f32; 2], modifiers: Modifiers) {
        if let (Some((a, size)), Some((b, _))) = (self.local(a), self.local(b)) {
            box_select(shared, (a, b), size, modifiers);
        }
    }

    /// The entity under the pointer becomes the hovered one (its row and outline show it).
    fn hover_at(&self, shared: &mut Shared, at: [f32; 2]) {
        let level = self.level_at(shared, at);
        shared.view.set_hovered(level.first().map(String::as_str));
    }

    /// The pointer in the view's own pixels, with the view's size.
    fn local(&self, at: [f32; 2]) -> Option<([f64; 2], (f64, f64))> {
        let r = self.rect?;
        Some((
            [f64::from(at[0] - r.x), f64::from(at[1] - r.y)],
            (f64::from(r.w), f64::from(r.h)),
        ))
    }

    /// The handle of the gizmo under `at`, if the selection has one.
    fn handle_at(&self, shared: &Shared, at: [f32; 2]) -> Option<Handle> {
        let g = shared.view.gizmo();
        let (point, (w, h)) = self.local(at)?;
        pick_handle(shared.view.camera(), g.tool, g.frame()?, point, w, h)
    }

    fn begin_drag(&mut self, cx: &mut PanelCx<'_>, at: [f32; 2]) -> bool {
        let Some(handle) = self.handle_at(cx.shared, at) else {
            return false;
        };
        let Some((point, size)) = self.local(at) else {
            return false;
        };
        let shared = &mut *cx.shared;
        let Some(scene) = shared.project.as_ref().and_then(|p| p.scene()) else {
            return false;
        };
        let ids = shared.selection.ids();
        let tool = shared.view.gizmo().tool;
        self.drag = GizmoDrag::begin(&mut shared.view, scene, ids, tool, handle, point, size);
        if self.drag.is_some() {
            // A drag shows what it moves, not what the pointer passes over.
            shared.view.set_hovered(None);
        }
        self.drag.is_some()
    }

    /// Ends the drag: writes it as one command, or puts the start back.
    fn end_drag(&mut self, shared: &mut Shared, confirm: bool) {
        self.modal = false;
        match self.drag.take() {
            Some(d) if confirm => d.finish(shared),
            Some(d) => d.cancel(shared),
            None => {}
        }
    }

    /// Starts a keyboard transform with `tool` at the pointer ([`GizmoDrag::keyboard`]).
    fn keyboard(&mut self, shared: &mut Shared, tool: Tool, args: &Value) {
        if self.drag.is_some() {
            return;
        }
        let Some(at) = self.local(self.last) else {
            return;
        };
        self.drag = GizmoDrag::keyboard(shared, tool, args, at);
        self.modal = self.drag.is_some();
        if self.modal {
            shared.view.set_hovered(None);
        }
    }

    /// The pointer moved: the gizmo drag, the camera of a press, or what is hovered follows.
    fn moved(&mut self, cx: &mut PanelCx<'_>, p: &atlas_ui::input::PointerEvent) {
        let d = [p.position[0] - self.last[0], p.position[1] - self.last[1]];
        self.last = p.position;
        let placed = self.local(p.position);
        if let Some(drag) = self.drag.as_mut() {
            if let Some((point, _)) = placed {
                drag.set_place(cx.shared, surface::held(p.modifiers, self.vertex));
                let ctrl = p.modifiers.contains(Modifiers::CTRL);
                let snap = cx.shared.view.snap().active(ctrl);
                let each = p.modifiers.contains(Modifiers::ALT);
                drag.update(cx.shared, point, snap, each);
            }
            return;
        }
        // The look may end without its release (`Escape`, the focus, a menu).
        let looking = cx.shared.view.nav().looking();
        self.press = self.press.filter(|q| q.grab != Grab::Look || looking);
        let Some(press) = self.press.as_mut() else {
            let hover = self.handle_at(cx.shared, p.position);
            cx.shared.view.set_hover(hover);
            self.hover_at(cx.shared, p.position);
            return;
        };
        press.travel += d[0].abs() + d[1].abs();
        let height = self.rect.map_or(1.0, |r| f64::from(r.h));
        let (dx, dy) = (f64::from(d[0]), f64::from(d[1]));
        let view = &mut cx.shared.view;
        match press.grab {
            // The raw motion turns the view while the pointer is held.
            Grab::Look if view.nav().pointer_held() => {}
            Grab::Look => view.look_by(dx, dy),
            Grab::Orbit(pivot) => view.camera_op(|c| c.orbit_about(pivot, dx, dy)),
            Grab::Pan(depth) => view.camera_op(|c| c.pan_at(dx, dy, height, depth)),
            Grab::None => {}
        }
    }

    fn pointer(&mut self, cx: &mut PanelCx<'_>, p: &atlas_ui::input::PointerEvent) {
        match p.kind {
            PointerKind::Down => {
                // During a drag a right click puts the start back, and a left click confirms a
                // keyboard transform; neither selects nor orbits.
                if self.drag.is_some() {
                    match p.button {
                        Some(Button::Right) => self.end_drag(cx.shared, false),
                        Some(Button::Left) if self.modal => self.end_drag(cx.shared, true),
                        _ => {}
                    }
                    self.last = p.position;
                    return;
                }
                // A press on the panel outside the picture neither selects nor drags.
                let [x, y] = p.position;
                let in_view = self
                    .rect
                    .is_some_and(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h);
                if !in_view {
                    return;
                }
                // A press holds the camera alone: another button meanwhile does nothing.
                if self.press.is_some_and(|q| Some(q.button) != p.button) {
                    return;
                }
                // Framing on its way ends where it is, so what is grabbed stays still.
                cx.shared.view.land();
                let alt = p.modifiers.contains(Modifiers::ALT);
                if p.button == Some(Button::Left) && !alt && self.begin_drag(cx, p.position) {
                    self.last = p.position;
                    return;
                }
                if let Some(button) = p.button {
                    self.press = Some(Press {
                        button,
                        modifiers: p.modifiers,
                        grab: self.grab(cx.shared, button, p.modifiers, p.position),
                        travel: 0.0,
                        from: p.position,
                        camera: *cx.shared.view.camera(),
                    });
                }
                self.last = p.position;
            }
            PointerKind::Move => self.moved(cx, p),
            PointerKind::Up => {
                // A keyboard transform ends on a press, not on a release.
                if self.modal {
                    self.last = p.position;
                    return;
                }
                if let Some(drag) = self.drag.take() {
                    // A click on the centre square (the entity itself) selects like any click.
                    let click = drag.is_click() && drag.handle() == Handle::Center;
                    drag.finish(cx.shared);
                    // A release of `V` the view did not see does not hold it for the next drag.
                    self.vertex = false;
                    if click {
                        self.select_at(cx, p.position, p.modifiers);
                    }
                    self.last = p.position;
                    return;
                }
                if let Some(press) = self.press.take_if(|q| Some(q.button) == p.button) {
                    if press.grab == Grab::Look {
                        cx.shared.view.nav_op(Navigator::stop);
                    }
                    if press.boxes() {
                        self.select_box(cx.shared, press.from, p.position, p.modifiers);
                    } else if press.button == Button::Left && press.travel < CLICK_SLOP {
                        self.select_at(cx, p.position, press.modifiers);
                    } else if press.grab == Grab::Look && press.travel < CLICK_SLOP {
                        self.open_context(cx, p.position, &press.camera);
                    }
                }
                self.last = p.position;
            }
            PointerKind::Wheel => {
                let lines = f64::from(p.wheel[1] / WHEEL_LINE_PX);
                let view = &mut cx.shared.view;
                if view.nav().looking() {
                    view.nav_op(|n| n.wheel(-lines));
                } else if let (None, Some((point, size))) = (self.press, self.local(p.position)) {
                    let point = view.point_under(point, size);
                    view.camera_op(|c| c.dolly_at(point, -lines));
                }
            }
            PointerKind::Cancel => {
                self.press = None;
                cx.shared.view.nav_op(Navigator::stop);
                self.end_drag(cx.shared, false);
            }
        }
    }

    fn key(&mut self, cx: &mut PanelCx<'_>, key: Key, modifiers: Modifiers) {
        if let Some(drag) = self.drag.as_mut() {
            match drag.key(cx.shared, key, modifiers.contains(Modifiers::SHIFT)) {
                DragKey::Used => return,
                DragKey::Confirm => return self.end_drag(cx.shared, true),
                DragKey::Cancel => return self.end_drag(cx.shared, false),
                DragKey::Unused => {}
            }
        }
        let aspect = self.aspect();
        if key == Key::Home {
            let view = &mut cx.shared.view;
            let b = view.content_bounds();
            view.camera_op(|c| c.reset(b.as_ref(), aspect));
        }
    }
}

impl Panel for Viewport {
    fn id(&self) -> &'static str {
        ID
    }

    fn title_key(&self) -> &'static str {
        "panel.viewport"
    }

    fn commands(&self) -> Vec<CommandSpec> {
        super::specs::specs()
    }

    fn menu(&self, shared: &Shared) -> Option<Vec<(&'static str, Option<bool>)>> {
        Some(vec![
            (FRAME, None),
            (bar::VIEW_PROJECTION, None),
            (bar::VIEW_SHADING, None),
            (bar::VIEW_GRID, Some(shared.view.camera().grid)),
            (bar::VIEW_SKY, Some(shared.view.camera().sky)),
            (bar::VIEW_STATS, Some(self.stats)),
            (SNAP_TOGGLE, Some(shared.view.snap().on)),
            (ENVIRONMENT_ADD, None),
        ])
    }

    fn on_command(&mut self, cx: &mut PanelCx<'_>, id: &str, args: &Value) -> bool {
        if let Some((_, tool, _, _)) = KEYBOARD.iter().find(|k| k.0 == id) {
            self.keyboard(cx.shared, *tool, args);
            return true;
        }
        if let Some((_, steps, _, _)) = GIZMO_SIZE.iter().find(|g| g.0 == id) {
            // During a drag the minus key starts a negative typed value (the shortcut route
            // takes the key first, so it goes on from here).
            if self.drag.is_some() {
                if *steps < 0 {
                    self.key(cx, Key::Char('-'), Modifiers::NONE);
                }
                return true;
            }
            set_gizmo_size(cx.shared, *steps);
            return true;
        }
        if bar::on_command(cx.shared, id, args) {
            return true;
        }
        if id == bar::VIEW_STATS {
            self.stats = !self.stats;
            return true;
        }
        if surface::is_command(id) {
            let pointer = self.local(self.last);
            let held = (&mut self.drag, &mut self.vertex);
            surface::on_command(cx.shared, held, id, args, pointer);
            return true;
        }
        if id == BOX_SELECT {
            let size = self.rect.map(|r| (f64::from(r.w), f64::from(r.h)));
            if let (Some(a), Some(b), Some(size)) = (
                surface::point(args, "from"),
                surface::point(args, "to"),
                size,
            ) {
                let modifiers = match arg_text(args, "mode").as_deref() {
                    Some("add") => Modifiers::SHIFT,
                    Some("remove") => Modifiers::CTRL,
                    _ => Modifiers::NONE,
                };
                box_select(cx.shared, (a, b), size, modifiers);
            }
            return true;
        }
        // During a drag `Y` is the Y axis (the shortcut route takes the key first), and the tool
        // keys wait for the drag to end.
        if self.drag.is_some() && (id == SNAP_TOGGLE || TOOLS.iter().any(|t| t.0 == id)) {
            if id == SNAP_TOGGLE {
                self.key(cx, Key::Char('y'), Modifiers::NONE);
            }
            return true;
        }
        if id == SNAP_TOGGLE {
            let snap = cx.shared.view.snap();
            set_snap(
                cx.shared,
                Snap {
                    on: !snap.on,
                    ..snap
                },
            );
            return true;
        }
        if id == SNAP_STEP {
            if let Some(snap) = stepped(cx.shared.view.snap(), args) {
                set_snap(cx.shared, snap);
            }
            return true;
        }
        if id == ENVIRONMENT_ADD {
            // A refusal is reported by the project command itself.
            if let Ok(result) = add_environment(cx.shared) {
                crate::panels::add::show(cx.shared, &result);
            }
            return true;
        }
        if id == FRAME {
            let aspect = self.aspect();
            let view = &mut cx.shared.view;
            if let Some(b) = view.selected_bounds().or_else(|| view.bounds()) {
                view.frame_bounds(&b, aspect);
            }
            return true;
        }
        if id == SPACE_TOGGLE {
            cx.shared.view.toggle_space();
            return true;
        }
        if id == PIVOT_TOGGLE {
            cx.shared.view.toggle_pivot_mode();
            return true;
        }
        let Some((_, tool, _, _)) = TOOLS.iter().find(|t| t.0 == id) else {
            return false;
        };
        // No tool changes while the view is looked around.
        if cx.shared.view.nav().looking() {
            return true;
        }
        cx.shared.view.set_tool(*tool);
        true
    }

    fn declare(&mut self, view: &PanelView<'_>) -> PanelDecl {
        // A look given up (`Escape`): its release is not a click.
        let looking = view.shared.view.nav().looking();
        self.press = self.press.filter(|q| q.grab != Grab::Look || looking);
        // Behind another tab the picture has no size: its bar and marks stay as they were.
        let laid = view
            .node
            .and_then(|n| view.tree.at(n, &[VIEW]))
            .and_then(|n| view.tree.layout_abs_rect(n));
        let was = self.rect;
        self.rect = laid.filter(|r| r.w > 0.0 && r.h > 0.0).or(was);
        let mut fill = LayoutStyle::column();
        fill.grow = 1.0;
        fill.basis = Len::Px(0.0);
        fill.min_height = Len::Px(0.0);
        fill.min_width = Len::Px(0.0);
        let mut props = NodeProps::new()
            .hit(HitMode::Solid)
            .focusable(true)
            .capture_on_press();
        if self.drag.is_some() {
            // `Tab` moves to the next axis of a typed value, not to the next control.
            props = props.keeps_tab();
        }
        // The window onto the 3D layer below the interface; its marks are its children.
        let mut node = Widget::new(Decl::named(VIEW, NodeKind::Container).see_through())
            .with_layout(fill.clone())
            .with_props(props);
        if let Some(hud) = view.shared.view.hud() {
            let place = hud.place.map(|m| view.shared.text(m.key(), &[]));
            node = node.child(hud_label(hud, view.tree.style_context().theme(), place));
        }
        let theme = view.tree.style_context().theme();
        let size = self.rect.map_or([f32::MAX; 2], |r| [r.w, r.h]);
        let fit = bar::view_fit(view.shared, size, view.tree.style_context());
        if let Some(r) = self.rect {
            let shown = view.node.and_then(|n| view.tree.at(n, &[VIEW]));
            let laid = |name: &str| {
                let label = view.tree.at(shown?, &[name])?;
                view.tree.layout_rect(label).map(|r| (r.w, r.h))
            };
            let size = (f64::from(r.w), f64::from(r.h));
            let taken: Vec<Box4> = [bar::BAR, bar::AXES, bar::STATS]
                .into_iter()
                .filter_map(|name| {
                    let part = view.tree.at(shown?, &[name])?;
                    let p = view.tree.layout_abs_rect(part)?;
                    Some((p.x - r.x, p.y - r.y, p.w, p.h))
                })
                .collect();
            let marks = icons::widgets(view.shared, size, theme).into_iter();
            for mark in marks.chain(name_labels(view.shared, size, &laid, &taken)) {
                node = node.child(mark);
            }
            if let Some(press) = self.press.filter(|p| p.boxes()) {
                let inside = |q: [f32; 2]| [q[0] - r.x, q[1] - r.y];
                node = node.child(marquee(inside(press.from), inside(self.last)));
            }
        }
        // Over the marks of the scene, which pass under them.
        node = node.child(view_bar(view.shared, fit, theme));
        if self.rect.is_some() && fit.axes {
            node = node.child(axis_gizmo(view.shared.view.camera(), theme));
        }
        if self.rect.is_some() && self.stats {
            node = node.child(bar::stats_plate(view.shared, fit.axes, theme));
        }
        let m = Metrics::default();
        let widget = Widget::new(Decl::named(CONTENT, NodeKind::Container))
            .with_layout(fill)
            .child(node)
            .child(bar::view_menu(view.shared, &m))
            .child(menu(CONTEXT, &m, &hierarchy::picture_entries(view.shared)));
        PanelDecl {
            widget,
            fields: Vec::new(),
            scroll: None,
        }
    }

    fn on_event(&mut self, cx: &mut PanelCx<'_>, event: &PanelEvent<'_>) {
        let PanelEvent::Action(Action::Event(d)) = event else {
            return;
        };
        match &d.event {
            EventKind::Click {
                button: Button::Left,
            } if bar::opens_menu(cx.tree, d.target) => {
                let at = cx
                    .tree
                    .find(d.target)
                    .and_then(|n| cx.tree.layout_abs_rect(n));
                if let Some(r) = at {
                    cx.open_menu = Some((vec![bar::VIEW_MENU.to_owned()], [r.x, r.y + r.h]));
                }
            }
            EventKind::Pointer(p) if !in_overlay(cx.tree, d.target) => self.pointer(cx, p),
            // Over the view's buttons, or off the picture, nothing of the scene is hovered.
            EventKind::Pointer(_) => unhover(cx.shared),
            EventKind::Leave { .. }
                if cx.tree.find(d.target).and_then(|n| cx.tree.local_key(n))
                    == Some(atlas_ui::LocalKey::named(VIEW)) =>
            {
                unhover(cx.shared);
            }
            EventKind::Key(k) if k.pressed => self.key(cx, k.key, k.modifiers),
            EventKind::Key(k) if k.key == Key::Char('v') => self.vertex = false,
            _ => {}
        }
    }
}
