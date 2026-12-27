//! The declaration roots of the shell (UIA-1): one for the dock's frame, the bars, the menus and
//! the popups, which declares the whole interface, and one for the status bar, whose numbers move
//! on their own; each shown panel has its two in [`PanelHost`]. A frame declares the parts that
//! are stale, and the whole when something outside the panels changed.
//!
//! What the shell keeps to itself (the palette, the questions, the start screen, the catalog) is
//! in no cell: whatever changes it marks the shell dirty, and so does every action but the few of
//! [`light`], which reach nothing but the panels.

use atlas_ui::input::{EventKind, PointerKind};
use atlas_ui::widgets::{tooltip_host, Metrics, Widget, WidgetEvent};
use atlas_ui::{Action, Decl, LocalKey, NodeKind, UiTree, WidgetKey};
use atlas_ui_host::{Input, Model, Root, Seen, Ui, View};

use super::Studio;
use crate::chrome::{self, BODY, DOCK, STATUS, TIPS};
use crate::panel::{take_decl, Around, PanelHost, Shared};

/// The name of the root of the interface.
const STUDIO: &str = "studio"; // fixed: the first name of every path

/// The roots of the shell.
#[derive(Debug, Default)]
pub(super) struct ShellRoots {
    whole: Root,
    status: Root,
    /// The parts of this frame, for the host.
    parts: Vec<(WidgetKey, Decl)>,
    /// The status bar declared on its own, to bind.
    status_due: Option<Widget>,
    /// A root waits for the frame after this one.
    waits: bool,
    /// The whole is declared in every frame: what the parts are compared with.
    #[cfg(test)]
    always: bool,
}

impl ShellRoots {
    /// Something the shell shows changed that is in no cell.
    pub(super) fn mark(&mut self) {
        self.whole.mark();
    }

    pub(super) fn waits(&self) -> bool {
        self.waits
    }

    /// Whether everything is declared and drawn in every frame: what the parts are compared with.
    #[cfg(test)]
    pub(super) fn every_frame(&self) -> bool {
        self.always
    }

    /// Only a test declares and draws everything in every frame.
    #[cfg(not(test))]
    #[expect(clippy::unused_self, reason = "the form a test has reads its field")]
    pub(super) fn every_frame(&self) -> bool {
        false
    }

    pub(super) fn take_parts(&mut self) -> Vec<(WidgetKey, Decl)> {
        std::mem::take(&mut self.parts)
    }
}

/// What the shell's own declaration reads.
struct Whole<'a> {
    shared: &'a Shared,
    panels: &'a PanelHost,
}

impl Model for Whole<'_> {
    fn inputs(&self, each: &mut dyn FnMut(&dyn Input)) {
        let Self { shared, panels } = self;
        shared.inputs(each);
        panels.inputs(each);
    }
}

/// Whether `action` reaches nothing but the panel under it: the pointer comes, goes, moves or
/// turns its wheel, and a drag goes on. A panel that reacts is declared again, and what it changes
/// of the model declares whoever shows it.
pub(super) fn light(action: &Action) -> bool {
    match action {
        Action::Event(d) => match &d.event {
            EventKind::Enter { .. } | EventKind::Leave { .. } | EventKind::DragMove { .. } => true,
            EventKind::Pointer(p) => matches!(p.kind, PointerKind::Move | PointerKind::Wheel),
            _ => false,
        },
        Action::Scrolled { .. } => true,
        Action::Command(_) | Action::FocusChanged { .. } => false,
    }
}

/// [`light`] for what the widgets say of the actions; the tooltip is compared by itself.
pub(super) fn light_widget(event: &WidgetEvent) -> bool {
    matches!(
        event,
        WidgetEvent::Scrolled { .. }
            | WidgetEvent::Resized { .. }
            | WidgetEvent::Changed { .. }
            | WidgetEvent::TooltipShown(_)
            | WidgetEvent::TooltipHidden
    )
}

fn status_key() -> WidgetKey {
    WidgetKey::root(LocalKey::named(STUDIO), NodeKind::Panel)
        .child(LocalKey::named(STATUS), NodeKind::Container)
}

impl Studio {
    /// Whether the shell's own root is stale: the whole is declared.
    pub(super) fn whole_stale(&self, tree: &UiTree) -> bool {
        self.roots.every_frame() || self.roots.whole.stale(&self.whole(), tree)
    }

    fn whole(&self) -> Whole<'_> {
        Whole {
            shared: &self.shared,
            panels: &self.panels,
        }
    }

    /// Declares the whole interface in every frame from now on.
    #[cfg(test)]
    pub(crate) fn declare_always(&mut self) {
        self.roots.always = true;
    }

    /// The declaration of the whole shell; the widget keeps only what binding needs (the tree
    /// itself is moved to the host, not copied).
    pub(super) fn build(&mut self, view: &View<'_>) -> Decl {
        let (tree, time_ms) = (view.tree, view.time_ms);
        let mut roots = std::mem::take(&mut self.roots);
        let mut widget = atlas_profile::zone!("studio.shell", {
            let bar = roots.status.declare(&self.shared, tree, time_ms, |seen| {
                self.status_widget(seen, view.size[0])
            });
            roots.whole.declare(&self.whole(), tree, time_ms, |seen| {
                // The cards of the dock sit on the app tone (studio-ux-v2 section 6, row 3).
                let body = Decl::named(BODY, NodeKind::Container)
                    .overrides(crate::look::app_fill(&self.look))
                    .children(self.panels.frame(DOCK, seen.style_context().theme()));
                self.shell_widget(seen, view.size[0], body, bar)
            })
        });
        roots.status_due = None;
        roots.parts.clear();
        self.roots = roots;
        let at = Around {
            tree,
            time_ms,
            text: &self.text,
        };
        let mut children = widget.decl.children.iter_mut();
        let body = children.find(|c| c.local == LocalKey::named(BODY));
        atlas_profile::zone!("studio.panels", self.panels.declare(&self.shared, body, at));
        self.marks.declared(&self.save_view());
        let decl = take_decl(&mut widget);
        self.built = Some(widget);
        self.shared.changed = false;
        decl
    }

    /// Declares the parts that are stale, for [`ShellRoots::take_parts`]; `false` when one has no
    /// node yet, so the whole has to be declared.
    pub(super) fn build_parts(&mut self, view: &View<'_>) -> bool {
        let tree = view.tree;
        let panels = self.panels.stale(&self.shared, tree, true);
        // The live numbers come with what is declared anyway, and never ask for a frame: a Studio
        // at rest stays at rest.
        if panels && self.redeclare.busy && std::mem::take(&mut self.redeclare.readings) {
            self.shared.show_readings();
        }
        let mut parts = Vec::new();
        let mut placed = true;
        if panels {
            let at = Around {
                tree,
                time_ms: view.time_ms,
                text: &self.text,
            };
            placed = atlas_profile::zone!(
                "studio.panels",
                self.panels.declare_stale(&self.shared, at, &mut parts)
            );
        }
        let mut status = std::mem::take(&mut self.roots.status);
        if status.stale(&self.shared, tree) {
            let bar = status.declare(&self.shared, tree, view.time_ms, |seen| {
                self.status_widget(seen, view.size[0])
            });
            // With no project there is none, now as in the last whole declaration.
            if let Some(mut bar) = bar {
                parts.push((status_key(), take_decl(&mut bar)));
                placed &= tree.find(status_key()).is_some();
                self.roots.status_due = Some(bar);
            }
        }
        self.roots.status = status;
        self.redeclare.busy |= !parts.is_empty();
        self.roots.parts = parts;
        placed
    }

    /// After the reconcile of a frame of parts: the status bar's widgets.
    pub(super) fn bind_status(&mut self, ui: &mut Ui<'_>) {
        let due = self.roots.status_due.take();
        let Some((bar, node)) = due.zip(ui.tree.find(status_key())) else {
            return;
        };
        let bound = self
            .widgets
            .bind(ui.tree, ui.router, node, &bar, Some(&mut self.bridge));
        if let Err(e) = bound {
            self.fault = Some(e.to_string());
        }
    }

    /// After the layout of a frame: whether a root waits for the next one (it read something of
    /// the layout that the frame changed, or a change came after its declaration).
    pub(super) fn roots_wait(&mut self, tree: &UiTree) {
        self.roots.waits = self.roots.whole.unsettled(&self.whole(), tree)
            || self.roots.status.unsettled(&self.shared, tree)
            || self.panels.stale(&self.shared, tree, false);
    }

    fn status_widget(&self, seen: &Seen<'_>, width: f32) -> Option<Widget> {
        let ruler = chrome::Ruler {
            text: &self.text,
            tree: seen,
            width,
        };
        chrome::status(&self.shared, &self.save_view(), &ruler, &self.look)
    }

    /// The whole shell over the dock `body`, with the status bar.
    fn shell_widget(
        &self,
        seen: &Seen<'_>,
        width: f32,
        body: Decl,
        status: Option<Widget>,
    ) -> Widget {
        let m = Metrics::default();
        let tip = self
            .widgets
            .tooltip()
            .map_or_else(String::new, |(_, t)| self.tip_text(t));
        let mut tips = tooltip_host(TIPS, &m);
        if let Some(t) = tips.decl.children.first_mut() {
            t.text = tip;
        }
        let open = self.shared.project.is_some();
        let refused = self.leaving.refused.as_deref();
        let mut root =
            Widget::new(Decl::named(STUDIO, NodeKind::Panel)).with_layout(chrome::root_style(open));
        root = if open {
            let mut body = Widget::new(body).with_layout(chrome::body_style());
            if body.decl.children.is_empty() {
                body = body.child(chrome::reopen(&self.shared, &m));
            }
            root.child(body)
        } else {
            root.child(self.start_widget(seen, &m).unwrap_or_else(|| {
                chrome::empty_state(&self.shared, self.body_reason(), &self.look, &m)
            }))
        };
        let theme = self.look;
        let ruler = chrome::Ruler {
            text: &self.text,
            tree: seen,
            width,
        };
        root = root
            .children(status)
            .child(chrome::palette(
                &self.shared,
                &self.catalog,
                &self.shortcuts.table,
                &self.ctx,
                chrome::PaletteView {
                    results: &self.palette.results,
                    highlighted: self.palette.index,
                    all_keys: self.palette.keys,
                },
                &m,
            ))
            .child(chrome::open_popup(&self.shared, refused, &theme, &m))
            .child(self.panels.menu(&self.shared))
            .child(chrome::name_popup(&self.shared, &m));
        let layouts = chrome::Menus {
            shared: &self.shared,
            panels: &self.panels,
            catalog: &self.catalog,
            table: &self.shortcuts.table,
            ctx: &self.ctx,
            recent: self.start.screen.as_ref(),
        };
        // The bars after the body: the menus they hold, which overflow them, are hit first.
        if open {
            root = root
                .child(chrome::toolbar(&layouts, &ruler, &theme, &m))
                .child(layouts.layout_popup())
                .child(layouts.target_popup());
        }
        root = root.child(chrome::header(&layouts, &ruler, &theme, &m));
        if let Some(dialog) = self.leave_widget() {
            root = root.child(dialog);
        }
        // The preview of a panel's drop over everything.
        root.children(self.panels.drag_preview(&self.shared, &theme))
            .child(tips)
    }
}

#[cfg(test)]
mod tests {
    use atlas_ui::input::{Button, Dispatch, FocusReason, KeyEvent};

    use super::*;

    /// A new kind of action is heavy until somebody finds it reaches nothing but a panel.
    #[test]
    fn only_the_pointer_and_a_drag_going_on_are_light() {
        let target = status_key();
        let event = |event| {
            light(&Action::Event(Dispatch {
                target,
                path: vec![target],
                event,
            }))
        };
        let at = [1.0, 2.0];
        assert!(event(EventKind::Enter { pointer_id: 0 }));
        assert!(event(EventKind::DragMove {
            origin: at,
            position: at
        }));
        assert!(light(&Action::Scrolled {
            node: target,
            offset: at
        }));
        let button = Button::Left;
        assert!(!event(EventKind::Click { button }));
        assert!(!event(EventKind::DragStart { origin: at }));
        assert!(!event(EventKind::Text("a".to_owned())));
        let key = KeyEvent::press(atlas_ui::input::Key::Enter);
        assert!(!event(EventKind::Key(key)));
        assert!(!light(&Action::Command("studio.help".to_owned())));
        assert!(!light(&Action::FocusChanged {
            from: None,
            to: Some(target),
            visible: true,
            reason: FocusReason::Keyboard,
        }));
    }
}
