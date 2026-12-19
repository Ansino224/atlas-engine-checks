//! Pointer events: hover, press, capture, click, double click, drag and wheel.
//!
//! One [`PointerState`] per pointer id. Hover follows the mouse and sets the `HOVER` flag on the
//! target and on the ancestors that react (those that take focus or request a command); a press
//! sets `PRESSED` the same way. A node with `capture_on_press` takes the pointer on down and
//! keeps it, whatever is under it, until up or cancel; a removed captured node cancels. A press
//! on a descendant that takes presses itself (a command or focus) stays with that descendant.

use atlas_ui_style::component::StateFlags;

use crate::input::event::{Action, Button, EventKind, PointerEvent, PointerKind};
use crate::input::props::is_scrollable;
use crate::input::router::InputRouter;
use crate::key::WidgetKey;
use crate::UiTree;

/// A button that is down.
#[derive(Clone, Copy, Debug)]
pub(super) struct Press {
    button: Button,
    origin: [f32; 2],
    target: WidgetKey,
    drag: bool,
}

/// The last click, for the double-click test.
#[derive(Clone, Copy, Debug)]
pub(super) struct LastClick {
    button: Button,
    target: WidgetKey,
    position: [f32; 2],
    time_ms: u64,
}

/// What the router remembers of one pointer.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PointerState {
    pub(super) position: [f32; 2],
    pub(super) time_ms: u64,
    pub(super) capture: Option<WidgetKey>,
    pub(super) press: Option<Press>,
    pub(super) last_click: Option<LastClick>,
}

fn dist2(a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    dx * dx + dy * dy
}

impl InputRouter {
    /// The keys under a position, root first (empty over nothing).
    fn hit_path(&self, tree: &UiTree, pos: [f32; 2]) -> Vec<WidgetKey> {
        let mut nodes = Vec::new();
        self.hit_test_into(tree, pos, &mut nodes);
        nodes.iter().filter_map(|n| tree.key(*n)).collect()
    }

    pub(super) fn on_pointer(
        &mut self,
        tree: &mut UiTree,
        ev: &PointerEvent,
        out: &mut Vec<Action>,
    ) {
        let state = self.pointers.entry(ev.pointer_id).or_default();
        state.position = ev.position;
        state.time_ms = ev.time_ms;
        match ev.kind {
            PointerKind::Move => self.on_move(tree, ev, out),
            PointerKind::Down => self.on_down(tree, ev, out),
            PointerKind::Up => self.on_up(tree, ev, out),
            PointerKind::Wheel => self.on_wheel(tree, ev, out),
            PointerKind::Cancel => self.cancel_pointer(tree, ev.pointer_id, out),
        }
    }

    /// The path an event of this pointer goes to: the captured node, else what is under it.
    fn target_path(&self, tree: &UiTree, id: u32, pos: [f32; 2]) -> Vec<WidgetKey> {
        match self.pointers.get(&id).and_then(|p| p.capture) {
            Some(c) => Self::path_or_self(tree, c),
            None => self.hit_path(tree, pos),
        }
    }

    fn on_move(&mut self, tree: &mut UiTree, ev: &PointerEvent, out: &mut Vec<Action>) {
        let id = ev.pointer_id;
        let path = self.target_path(tree, id, ev.position);
        if self.captured(id).is_none() {
            self.update_hover(tree, &path, id, out);
        }
        Self::dispatch(out, path, EventKind::Pointer(*ev));
        let threshold = self.config.drag_threshold;
        let Some(state) = self.pointers.get_mut(&id) else {
            return;
        };
        let Some(press) = state.press.as_mut() else {
            return;
        };
        let (origin, target) = (press.origin, press.target);
        if !press.drag && dist2(origin, ev.position) >= threshold * threshold {
            press.drag = true;
            Self::dispatch(
                out,
                Self::path_or_self(tree, target),
                EventKind::DragStart { origin },
            );
        }
        if press.drag {
            Self::dispatch(
                out,
                Self::path_or_self(tree, target),
                EventKind::DragMove {
                    origin,
                    position: ev.position,
                },
            );
        }
    }

    /// Enter and leave events and hover flags for a new hovered path.
    fn update_hover(
        &mut self,
        tree: &mut UiTree,
        path: &[WidgetKey],
        id: u32,
        out: &mut Vec<Action>,
    ) {
        if self.hover == path {
            return;
        }
        let common = self
            .hover
            .iter()
            .zip(path)
            .take_while(|(a, b)| a == b)
            .count();
        let old = std::mem::take(&mut self.hover);
        for key in old[common..].iter().rev() {
            Self::dispatch(out, vec![*key], EventKind::Leave { pointer_id: id });
        }
        for key in &path[common..] {
            Self::dispatch(out, vec![*key], EventKind::Enter { pointer_id: id });
        }
        let showing = self.reacting(tree, path);
        for key in &old {
            if !showing.contains(key) {
                Self::set_flag(tree, *key, StateFlags::HOVER, false);
            }
        }
        for key in &showing {
            Self::set_flag(tree, *key, StateFlags::HOVER, true);
        }
        self.hover = path.to_vec();
    }

    fn set_pressed(&self, tree: &mut UiTree, target: WidgetKey, on: bool) {
        let path = Self::path_or_self(tree, target);
        for key in self.reacting(tree, &path) {
            Self::set_flag(tree, key, StateFlags::PRESSED, on);
        }
    }

    fn on_down(&mut self, tree: &mut UiTree, ev: &PointerEvent, out: &mut Vec<Action>) {
        let id = ev.pointer_id;
        let raw = self.hit_path(tree, ev.position);
        let captured = self.captured(id);
        let mut path = raw.clone();
        if let Some(c) = captured {
            path = Self::path_or_self(tree, c);
        } else if let Some(i) = raw
            .iter()
            .rposition(|k| self.props.get(k).is_some_and(|p| p.capture_press))
        {
            // The press goes to the deepest node that takes presses: a descendant with a
            // command or focus (a button over a viewport) keeps it, and the capturing node
            // takes it only when nothing below it does.
            let taken_below = raw[i + 1..].iter().any(|k| {
                self.props.get(k).is_some_and(|p| p.command.is_some())
                    || self.is_focusable_key(tree, *k)
            });
            if !taken_below {
                path.truncate(i + 1);
                if let Some(state) = self.pointers.get_mut(&id) {
                    state.capture = path.last().copied();
                }
            }
        }
        let Some(target) = path.last().copied() else {
            return;
        };
        Self::dispatch(out, path, EventKind::Pointer(*ev));
        let button = ev.button.unwrap_or(Button::Left);
        let started = self.pointers.get_mut(&id).is_some_and(|state| {
            let free = state.press.is_none();
            if free {
                state.press = Some(Press {
                    button,
                    origin: ev.position,
                    target,
                    drag: false,
                });
            }
            free
        });
        if started {
            self.set_pressed(tree, target, true);
        }
        if captured.is_none() {
            let focus = raw.iter().rev().copied().find(|k| self.can_focus(tree, *k));
            let keeps = focus
                .and_then(|k| self.props.get(&k))
                .is_some_and(|p| p.keeps_focus);
            // A press hides the ring also where it moves no focus.
            let to = if keeps { self.focus.focused } else { focus };
            self.set_focus(
                tree,
                to,
                false,
                crate::input::event::FocusReason::Pointer,
                out,
            );
        }
    }

    fn on_up(&mut self, tree: &mut UiTree, ev: &PointerEvent, out: &mut Vec<Action>) {
        let id = ev.pointer_id;
        let raw = self.hit_path(tree, ev.position);
        let path = match self.captured(id) {
            Some(c) => Self::path_or_self(tree, c),
            None => raw.clone(),
        };
        Self::dispatch(out, path, EventKind::Pointer(*ev));
        let button = ev.button.unwrap_or(Button::Left);
        let Some(state) = self.pointers.get_mut(&id) else {
            return;
        };
        let press = state.press.filter(|p| p.button == button);
        if press.is_some() || state.press.is_none() {
            state.press = None;
            state.capture = None;
        }
        let Some(press) = press else { return };
        self.set_pressed(tree, press.target, false);
        if press.drag {
            Self::dispatch(
                out,
                Self::path_or_self(tree, press.target),
                EventKind::DragEnd {
                    position: ev.position,
                    cancelled: false,
                },
            );
        } else if raw.contains(&press.target) {
            self.click(tree, id, press, ev, out);
        }
    }

    fn click(
        &mut self,
        tree: &UiTree,
        id: u32,
        press: Press,
        ev: &PointerEvent,
        out: &mut Vec<Action>,
    ) {
        let path = Self::path_or_self(tree, press.target);
        Self::dispatch(
            out,
            path.clone(),
            EventKind::Click {
                button: press.button,
            },
        );
        if let Some(cmd) = path
            .iter()
            .rev()
            .find_map(|k| self.props.get(k).and_then(|p| p.command.clone()))
        {
            out.push(Action::Command(cmd));
        }
        let cfg = self.config;
        let Some(state) = self.pointers.get_mut(&id) else {
            return;
        };
        let double = state.last_click.is_some_and(|last| {
            last.button == press.button
                && last.target == press.target
                && ev
                    .time_ms
                    .checked_sub(last.time_ms)
                    .is_some_and(|dt| dt <= cfg.double_click_ms)
                && dist2(last.position, ev.position)
                    <= cfg.double_click_distance * cfg.double_click_distance
        });
        if double {
            state.last_click = None;
            Self::dispatch(
                out,
                path,
                EventKind::DoubleClick {
                    button: press.button,
                },
            );
        } else {
            state.last_click = Some(LastClick {
                button: press.button,
                target: press.target,
                position: ev.position,
                time_ms: ev.time_ms,
            });
        }
    }

    /// Ends the gesture of a pointer: drag, press and capture, with the events that say so.
    pub(super) fn cancel_pointer(&mut self, tree: &mut UiTree, id: u32, out: &mut Vec<Action>) {
        let Some(state) = self.pointers.get_mut(&id) else {
            return;
        };
        let (press, capture) = (state.press.take(), state.capture.take());
        let (position, time_ms) = (state.position, state.time_ms);
        state.last_click = None;
        if let Some(press) = press {
            if press.drag {
                Self::dispatch(
                    out,
                    Self::path_or_self(tree, press.target),
                    EventKind::DragEnd {
                        position,
                        cancelled: true,
                    },
                );
            }
            self.set_pressed(tree, press.target, false);
        }
        if let Some(target) = capture.or(press.map(|p| p.target)) {
            let ev = PointerEvent::new(PointerKind::Cancel, position, time_ms).pointer(id);
            Self::dispatch(
                out,
                Self::path_or_self(tree, target),
                EventKind::Pointer(ev),
            );
        }
    }

    /// True when a pointer has a capture or a drag that `Esc` cancels.
    pub(super) fn gesture_ids(&self) -> Vec<u32> {
        self.pointers
            .iter()
            .filter(|(_, p)| p.capture.is_some() || p.press.is_some_and(|x| x.drag))
            .map(|(id, _)| *id)
            .collect()
    }

    fn on_wheel(&mut self, tree: &mut UiTree, ev: &PointerEvent, out: &mut Vec<Action>) {
        let path = self.target_path(tree, ev.pointer_id, ev.position);
        Self::dispatch(out, path.clone(), EventKind::Pointer(*ev));
        for key in path.iter().rev() {
            let Some(node) = tree.find(*key) else {
                continue;
            };
            let Some(kind) = tree.kind(node) else {
                continue;
            };
            if self.props.get(key).is_some_and(|p| p.takes_wheel) {
                return;
            }
            if !is_scrollable(kind, self.props.get(key)) {
                continue;
            }
            let (Some(max), Some(now)) = (tree.scroll_max(node), tree.scroll_offset(node)) else {
                continue;
            };
            let room = |d: f32, at: f32, hi: f32| (d > 0.0 && at < hi) || (d < 0.0 && at > 0.0);
            if room(ev.wheel[0], now[0], max[0]) || room(ev.wheel[1], now[1], max[1]) {
                if let Some(offset) = tree.scroll_by(node, ev.wheel) {
                    out.push(Action::Scrolled { node: *key, offset });
                }
                return;
            }
        }
    }

    /// The pointer state after a reconcile: a captured or pressed node that is gone cancels, the
    /// hovered path loses the nodes that are gone, and the flags are set again on what remains.
    pub(super) fn pointers_after_reconcile(&mut self, tree: &mut UiTree, out: &mut Vec<Action>) {
        let lost: Vec<u32> = self
            .pointers
            .iter()
            .filter(|(_, p)| {
                p.capture.is_some_and(|k| tree.find(k).is_none())
                    || p.press.is_some_and(|x| tree.find(x.target).is_none())
            })
            .map(|(id, _)| *id)
            .collect();
        for id in lost {
            self.cancel_pointer(tree, id, out);
        }
        self.hover.retain(|k| tree.find(*k).is_some());
        let hover = self.hover.clone();
        for key in self.reacting(tree, &hover) {
            Self::set_flag(tree, key, StateFlags::HOVER, true);
        }
        let pressed: Vec<WidgetKey> = self
            .pointers
            .values()
            .filter_map(|p| p.press.map(|x| x.target))
            .collect();
        for target in pressed {
            self.set_pressed(tree, target, true);
        }
    }
}
