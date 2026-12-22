//! One frame of the shell: the work every frame does (history, the run, the project's revision
//! notice, the viewport sync) and whether it declares (performance audit AP-01, AP-02): the whole
//! after an input that reaches more than a panel, a new surface size or tooltip, else the roots
//! whose input changed ([`super::roots`]), and each once more after such a frame (a virtual list
//! reads its viewport from the layout that frame made). An idle frame builds nothing and the host
//! keeps the tree.

use atlas_ui::WidgetKey;
use atlas_ui_host::View;
use atlas_ui_style::ColorRole;

use super::Studio;
use crate::panel::Diagnostic;
use crate::project::Poll;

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
    /// This frame had input or a declaration (the fields are placed again after its layout).
    pub(super) busy: bool,
    /// The window gave the live numbers of a newer frame.
    pub(super) readings: bool,
    /// The inputs of the last declaration.
    last: Inputs,
}

impl Studio {
    /// Gives the status bar the editor's own frame rate; it shows when the interface next
    /// declares, so a resting Studio stays at rest.
    pub fn set_frame_rate(&mut self, rate: crate::chrome::FrameRate) {
        let frame = &mut self.shared.frame;
        frame.change_if(|f| *f = Some(rate), |()| false);
        self.redeclare.readings = true;
    }

    /// Gives the stats plate what the viewport's last 3D pass drew; like the frame rate, it
    /// shows when the interface next declares.
    pub fn set_scene_stats(&mut self, stats: atlas_render::FrameStats) {
        let shown = &mut self.shared.scene_stats;
        shown.change_if(|s| *s = Some(stats), |()| false);
        self.redeclare.readings = true;
    }

    /// Calls `wake` when a thread has something for the next frame.
    pub fn set_wake(&mut self, wake: &crate::wake::Wake) {
        self.shared.play.set_wake(wake.clone());
        self.shared.check.set_wake(wake.clone());
        self.shared.wake = Some(wake.clone());
        self.load_behind();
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

    /// The mark `name` that is drawn over a panel's picture.
    #[cfg(test)]
    pub(crate) fn mark(&self, name: &str) -> Option<&atlas_ui::paint::Stamp> {
        self.panels.mark(name)
    }

    /// Whether the next frame declares whatever happens (the interface changed, or follows the
    /// layout of a change). A Studio command queued from outside a frame comes through
    /// [`Studio::shared_mut`], which marks the shell dirty, so the window runs the frame that
    /// carries it out at once.
    #[must_use]
    pub fn unsettled(&self) -> bool {
        self.redeclare.dirty || self.roots.waits() || self.shared.changed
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
        let check = &mut self.shared.check;
        if check.change_if(crate::check::ProjectCheck::poll, |new| *new) {
            self.shared.changed = true;
            self.checked();
        }
        atlas_profile::zone!("studio.history", self.history_frame(dt));
        let out = self.shared.play_op(|play| play.tick(dt));
        if !out.is_empty() {
            self.shared.report_play(out);
            self.shared.changed = true;
        }
        self.play_frame_work(dt);
        self.fly_frame(view.tree, dt);
        let moved = atlas_profile::zone!(
            "studio.poll",
            self.shared.project.change_if(
                |p| p.as_mut().is_some_and(|p| p.poll() != Poll::Same),
                |moved| *moved
            )
        );
        self.shared.changed |= moved;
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
        let problems = if self.picture_waits() {
            Vec::new()
        } else {
            atlas_profile::zone!(
                "studio.view_sync",
                self.shared.view.sync(scene, self.shared.selection.ids())
            )
        };
        let primary = self.shared.selection.primary().map(str::to_owned);
        self.shared.view.set_primary(primary.as_deref());
        let edge = self.look.color(ColorRole::BorderStrong);
        self.shared.view.set_edge(crate::look::linear(edge));
        for (entity, error) in problems {
            let of = (!entity.is_empty()).then_some(entity.as_str());
            self.shared.report(Diagnostic::of(&error, of));
            self.redeclare.dirty = true;
        }
        crate::viewport::place::frame(&mut self.shared);
        atlas_profile::zone!("studio.publish", self.publish());
        let old = |at: u64| self.time_ms.saturating_sub(at) >= NOTICE_SHOWN_MS;
        if self.shared.notice.as_ref().is_some_and(|(at, _)| old(*at)) {
            self.shared.notice.assign(None);
        }
        self.redeclare.dirty |= self.marks.changed(&self.save_view());
    }

    /// Whether this frame declares the whole: something changed outside the panels, the inputs
    /// moved, or the shell's root is stale. Records the inputs of a frame that declares.
    pub(super) fn wants_whole(&mut self, view: &View<'_>) -> bool {
        let tip = self.widgets.tooltip();
        let size = view.size.map(f32::to_bits);
        let state = &mut self.redeclare;
        let same_tip = match (&state.last.tip, tip) {
            (None, None) => true,
            (Some((was, was_text)), Some((now, now_text))) => *was == now && was_text == now_text,
            _ => false,
        };
        if state.dirty || self.shared.changed || !same_tip || state.last.size != size {
            self.roots.mark();
            state.last = Inputs {
                size,
                tip: tip.map(|(k, t)| (k, t.to_owned())),
            };
        }
        state.dirty = false;
        let whole = self.whole_stale(view.tree);
        self.redeclare.busy |= whole;
        whole
    }
}
