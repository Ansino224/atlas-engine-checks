//! The shell's part of the view's fly (studio-ux section 8): the keys and the raw pointer motion
//! of a look come from the window's events, before the shortcuts, so none acts meanwhile; the
//! camera moves once a frame and the look ends with the focus, `Escape`, a menu or the picture.

use std::time::Duration;

use atlas_platform::{ButtonState, Key, MouseButton, PlatformEvent};
use atlas_ui::UiTree;

use super::Studio;
use crate::viewport::navigate::Navigator;

impl Studio {
    /// The view's look at a frame's window events: returns the events the rest of the interface
    /// gets (the keys that fly, what they type and `Escape` are the look's while it lasts), or
    /// `None` for all.
    pub(super) fn fly_events(&mut self, events: &[PlatformEvent]) -> Option<Vec<PlatformEvent>> {
        if self.game_has_input() {
            self.shared.view.nav_op(Navigator::lose_keys);
            return None;
        }
        let mut kept = Vec::with_capacity(events.len());
        for event in events {
            let view = &mut self.shared.view;
            let looking = view.nav().looking();
            let take = match event {
                PlatformEvent::Key { key, state, .. } => {
                    let down = *state == ButtonState::Pressed;
                    view.nav_op(|n| n.key(*key, down));
                    let escape = *key == Key::Escape;
                    if looking && down && escape {
                        view.nav_op(Navigator::stop);
                    }
                    looking && (escape || Navigator::is_fly_key(*key))
                }
                PlatformEvent::Text(_) => looking,
                PlatformEvent::MouseDelta { dx, dy } if view.nav().pointer_held() => {
                    view.look_by(*dx, *dy);
                    self.redeclare.busy = true;
                    false
                }
                // Also when another node of the interface gets the release.
                PlatformEvent::MouseButton {
                    button: MouseButton::Right,
                    state: ButtonState::Released,
                } => {
                    view.nav_op(Navigator::stop);
                    false
                }
                PlatformEvent::FocusLost => {
                    view.nav_op(Navigator::lose_keys);
                    false
                }
                _ => false,
            };
            if !take {
                kept.push(event.clone());
            }
        }
        (kept.len() < events.len()).then_some(kept)
    }

    /// Every frame: the camera's movement; a look ends when a menu or a question is open or the
    /// picture is not shown.
    pub(super) fn fly_frame(&mut self, tree: &UiTree, dt: Duration) {
        if self.shared.view.nav().looking() {
            let menu = self.widgets.open_popups().next().is_some() || self.leaving.asks();
            if menu || self.viewport_rect(tree).is_none() {
                self.shared.view.nav_op(Navigator::stop);
            }
        }
        // The axis marks over the picture turn with it: the view is declared again.
        self.redeclare.busy |= self.shared.view.advance(dt);
    }

    /// Whether the pointer should be hidden and held in place: the view is looked around, or the
    /// game has the input and its last frame says its scripts hold the pointer.
    #[must_use]
    pub fn wants_pointer(&self) -> bool {
        let game = self.shared.play.game().frame().is_some_and(|f| f.pointer);
        self.shared.view.nav().looking() || (self.game_has_input() && game)
    }

    /// The window holds the pointer (`held`) or could not.
    pub fn set_pointer_held(&mut self, held: bool) {
        self.shared.view.nav_op(|n| n.set_pointer_held(held));
    }
}
