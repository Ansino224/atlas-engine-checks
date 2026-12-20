//! One frame of the shell: the work every frame does (history, the run, the project's revision
//! notice, the viewport sync) and the declaration, built only when something it shows may have
//! changed (performance audit AP-01, AP-02): an input, a change of the model, a new surface size
//! or tooltip, and once more after such a frame (a virtual list reads its viewport from the
//! layout that frame made). An idle frame builds nothing and the host keeps the tree.

use atlas_ui::widgets::Widget;
use atlas_ui::{Decl, NodeKind, WidgetKey};
use atlas_ui_host::View;
use atlas_ui_style::ColorRole;

use super::Studio;
use crate::chrome::{BODY, DOCK};
use crate::panel::Diagnostic;

/// How long the status bar's line about a refused drop stays, milliseconds.
const NOTICE_SHOWN_MS: u64 = 6_000; // fixed: twice the save time of studio-ux-v2 5.2, it is a sentence

/// What the declaration reads besides the model and the input.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Inputs {
    /// The surface size in logical pixels, as bits (an exact comparison).
    size: [u32; 2],
    tip: Option<(WidgetKey, String)>,
}

/// Whether the shell declares this frame, and why.
#[derive(Clone, Debug, Default)]
pub(super) struct Redeclare {
    /// Something happened that the declaration may show (an input, a command, a change).
    pub(super) dirty: bool,
    /// The last frame declared because of a change: declare once more over its layout.
    settle: bool,
    /// This frame had input or a declaration (the fields are placed again after its layout).
    pub(super) busy: bool,
    /// The inputs of the last declaration.
    last: Inputs,
}

impl Studio {
    /// Gives the status bar the editor's own frame rate; it shows when the interface next
    /// declares, so a resting Studio stays at rest.
    pub fn set_frame_rate(&mut self, rate: crate::chrome::FrameRate) {
        self.shared.frame = Some(rate);
    }

    /// Gives the stats plate what the viewport's last 3D pass drew; like the frame rate, it
    /// shows when the interface next declares.
    pub fn set_scene_stats(&mut self, stats: atlas_render::FrameStats) {
        self.shared.scene_stats = Some(stats);
    }

    /// Calls `wake` when a thread has something for the next frame.
    pub fn set_wake(&mut self, wake: &crate::wake::Wake) {
        self.shared.play.set_wake(wake.clone());
        self.shared.check.set_wake(wake.clone());
        self.shared.wake = Some(wake.clone());
    }

    /// Launches and checks work on threads of their own from now on, as in the window; a Studio
    /// over a script waits for them at the frame that asks, so its frames are the same on every
    /// machine.
    pub fn set_background(&mut self, on: bool) {
        self.shared.play.set_background(on);
        self.shared.check.set_background(on);
    }

    /// The panels, to open and close them as their commands do (the window's tests).
    #[cfg(all(test, feature = "window"))]
    pub(crate) fn panels_for_tests(&mut self) -> &mut crate::panel::PanelHost {
        &mut self.panels
    }

    /// Whether the next frame declares whatever happens (the interface changed, or follows the
    /// layout of a change). A Studio command queued from outside a frame comes through
    /// [`Studio::shared_mut`], which marks the shell dirty, so the window runs the frame that
    /// carries it out at once.
    #[must_use]
    pub fn unsettled(&self) -> bool {
        self.redeclare.dirty || self.redeclare.settle || self.shared.changed
    }

    /// Whether something moves that no event wakes the window for: a run that starts or stops, a
    /// look around the view, the caret of a focused field, a save on its way, a drag that waits
    /// or scrolls.
    #[must_use]
    pub fn restless(&self, router: &atlas_ui::input::InputRouter) -> bool {
        let typing = || {
            router
                .focused()
                .is_some_and(|k| self.fields.text(k).is_some())
        };
        self.shared.play.in_change()
            || self.shared.view.nav().looking()
            || self.save_view().saving
            || self.panels.dragging().waits
            || typing()
    }

    /// The work of every frame, declared or not.
    pub(super) fn frame_work(&mut self, view: &View<'_>) {
        let dt = std::time::Duration::from_millis(view.time_ms.saturating_sub(self.time_ms));
        self.time_ms = view.time_ms;
        if self.marks.take_due() {
            self.save();
        }
        if self.shared.check.poll() {
            self.shared.changed = true;
            self.checked();
        }
        atlas_profile::zone!("studio.history", self.history_frame(dt));
        let out = self.shared.play.tick(dt);
        if !out.is_empty() {
            self.shared.report_play(out);
            self.shared.changed = true;
        }
        self.play_frame_work(dt);
        self.fly_frame(view.tree, dt);
        if let Some(p) = self.shared.project.as_mut() {
            if atlas_profile::zone!("studio.poll", p.poll()) != crate::project::Poll::Same {
                self.shared.changed = true;
            }
        }
        let now = std::time::Duration::from_millis(self.time_ms);
        atlas_profile::zone!("studio.files", crate::live::frame(&mut self.shared, now));
        if self.shared.changed {
            let scene = self.shared.project.as_ref().and_then(|p| p.scene());
            let exists: Vec<String> = self
                .shared
                .selection
                .ids()
                .iter()
                .filter(|id| scene.is_some_and(|s| s.entity(id).is_some()))
                .cloned()
                .collect();
            self.shared
                .selection
                .retain(|id| exists.iter().any(|e| e == id));
        }
        let scene = self.shared.project.as_ref().and_then(|p| p.scene());
        let problems = atlas_profile::zone!(
            "studio.view_sync",
            self.shared.view.sync(scene, self.shared.selection.ids())
        );
        let primary = self.shared.selection.primary().map(str::to_owned);
        self.shared.view.set_primary(primary.as_deref());
        let edge = self.look.color(ColorRole::BorderStrong);
        self.shared.view.set_edge(crate::look::linear(edge));
        for (entity, error) in problems {
            self.shared.report(Diagnostic::of(&error, Some(&entity)));
            self.redeclare.dirty = true;
        }
        atlas_profile::zone!("studio.publish", self.publish());
        let old = |at: u64| self.time_ms.saturating_sub(at) >= NOTICE_SHOWN_MS;
        let gone = self.shared.notice.take_if(|(at, _)| old(*at)).is_some();
        if gone || self.panels.dragging().waits || self.marks.changed(&self.save_view()) {
            self.redeclare.dirty = true;
        }
    }

    /// Whether this frame declares: something changed, the inputs moved, or the last frame
    /// declared because of a change. Records the inputs of a frame that declares.
    pub(super) fn wants_declare(&mut self, view: &View<'_>) -> bool {
        let tip = self.widgets.tooltip();
        let size = view.size.map(f32::to_bits);
        let state = &mut self.redeclare;
        let same_tip = match (&state.last.tip, tip) {
            (None, None) => true,
            (Some((was, was_text)), Some((now, now_text))) => *was == now && was_text == now_text,
            _ => false,
        };
        let changed = state.dirty || self.shared.changed || !same_tip || state.last.size != size;
        if !changed && !state.settle {
            return false;
        }
        state.settle = changed;
        state.dirty = false;
        state.busy = true;
        state.last = Inputs {
            size,
            tip: tip.map(|(k, t)| (k, t.to_owned())),
        };
        true
    }

    /// The declaration of the whole shell; the widget keeps only what binding needs (the tree
    /// itself is moved to the host, not copied).
    pub(super) fn build(&mut self, view: &View<'_>) -> Decl {
        let dock_root = Self::node(view.tree, &[BODY, DOCK]);
        let dock = atlas_profile::zone!(
            "studio.panels",
            self.panels.declare(
                &self.shared,
                view.tree,
                dock_root,
                view.time_ms,
                DOCK,
                &self.text
            )
        );
        // The cards of the dock sit on the app tone (studio-ux-v2 section 6, row 3).
        let theme = self.look;
        let body = Decl::named(BODY, NodeKind::Container)
            .overrides(crate::look::app_fill(&theme))
            .children(dock);
        let mut widget: Widget = atlas_profile::zone!(
            "studio.shell",
            self.shell_widget(view.tree, view.size[0], body)
        );
        let decl = std::mem::replace(&mut widget.decl, Decl::named(BODY, NodeKind::Container));
        self.marks.declared(&self.save_view());
        self.built = Some(widget);
        self.shared.changed = false;
        decl
    }
}
