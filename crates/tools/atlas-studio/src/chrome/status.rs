//! The status bar: what the project is, what is saved, what was refused, the problems and, at the
//! right end, the live numbers.

use atlas_ui::layout::{Align, Container, Edges, LayoutStyle, Len};
use atlas_ui::widgets::{button, Access, ButtonStyle, Metrics, Role, Widget};
use atlas_ui::{Decl, NodeKind};
use atlas_ui_style::{ColorRole, Component, Rgba, Theme};

use super::{label, readout, Ruler, SaveView, STATUS};
use crate::commands::PROBLEMS_SHOW;
use crate::panel::Shared;
use crate::project::obj;

/// The size of the copy's progress bar in logical pixels.
const COPY_BAR_W: f32 = 96.0; // fixed: a status bar item, about the width of the save marks
/// The height of the copy's progress bar in logical pixels.
const COPY_BAR_H: f32 = 4.0; // fixed: the slider's track height
/// The height of the status bar in logical pixels.
pub const STATUS_H: f32 = 24.0; // fixed: the height of the status bar in logical pixels

/// The mark between two numbers of one status item (`0.50 m · 15°`).
const SEPARATOR: char = '\u{b7}'; // fixed: the canvas status bar's middle dot

/// The right end of the status bar (studio-ux-v2 section 5.5): the snap steps while snapping,
/// the entity count of the open scene and the editor's frame rate. No tool or key: the bar
/// assumes no keys, a shortcut lives in its tooltip and menus (owner, 2026-12-05). Live numbers
/// keep their place ([`readout::steady`]).
fn status_end(shared: &Shared, ruler: &Ruler<'_>, mut bar: Widget) -> Widget {
    // Only for transparent fills, which are the same in every theme.
    let theme = Theme::dark();
    bar = bar.child(crate::look::spacer("fill", &theme));
    let digit = readout::widest_digit(ruler);
    if let Some(p) = &*shared.project {
        let snap = shared.view.snap();
        if snap.on {
            use crate::viewport::snap::StepKind;
            let steps = format!(
                "{} {SEPARATOR} {}",
                snap.label(StepKind::Move),
                snap.label(StepKind::Rotate)
            );
            bar = bar.child(label("snap", &shared.text("status.snap", &[("n", &steps)])));
        }
        if let Some(scene) = p.scene() {
            let n = scene.entities().len().to_string();
            let text = |n: &str| shared.text("status.entities", &[("count", n)]);
            let widest = text(&readout::widest_like(&n, digit));
            bar = bar.child(readout::steady(ruler, "entities", &text(&n), &widest));
        }
    }
    if let Some(rate) = *shared.frame {
        let text = |fps: &str, ms: &str| {
            let fps = shared.text("status.fps", &[("n", fps)]);
            format!(
                "{fps} {SEPARATOR} {}",
                shared.text("status.ms", &[("n", ms)])
            )
        };
        // The room of 999 frames a second at 999.9 ms; only a rarer value widens it.
        let wide = |n: &str| readout::widest_like(n, digit);
        let widest = text(&wide("000"), &wide("000.0"));
        let shown = text(&rate.fps.to_string(), &format!("{:.1}", rate.ms));
        bar = bar.child(readout::steady(ruler, "fps", &shown, &widest));
    }
    bar
}

/// The status bar: project name, scene revision, the save marks (saving, unsaved, the time of
/// the last save), diagnostic count; at the right end the snap, entity count and frame rate
/// ([`status_end`]). Only what exists is shown; with no project there is none (hub.md 11.4).
#[must_use]
pub fn status(
    shared: &Shared,
    save: &SaveView,
    ruler: &Ruler<'_>,
    theme: &Theme,
) -> Option<Widget> {
    let p = shared.project.as_ref()?;
    let mut style = LayoutStyle::row();
    style.shrink = 0.0;
    style.height = Len::Px(STATUS_H);
    style.padding = Edges::xy(Len::Px(8.0), Len::Px(2.0));
    if let Container::Stack(s) = &mut style.container {
        s.gap = Len::Px(12.0);
        s.align = Align::Center;
    }
    let mut bar =
        Widget::new(Decl::named(STATUS, NodeKind::Container).component(Component::StatusBar))
            .with_layout(style);
    bar = bar.child(label("name", p.name()));
    if let Some(scene) = p.scene() {
        let rev = scene.revision().to_string();
        let text = |rev: &str| shared.text("status.revision", &[("rev", rev)]);
        let widest = text(&readout::widest_like(&rev, readout::widest_digit(ruler)));
        bar = bar.child(readout::steady(ruler, "revision", &text(&rev), &widest));
    }
    if save.saving {
        // The spinner and the word (icons-and-logo section 6); the spinner does not turn.
        let mut s = LayoutStyle::row();
        if let Container::Stack(stack) = &mut s.container {
            stack.gap = Len::Px(4.0);
            stack.align = Align::Center;
        }
        let spinner = atlas_ui_style::StudioIcon::Spinner;
        let mark = Widget::new(Decl::named("saving", NodeKind::Container))
            .with_layout(s)
            .child(crate::look::icon(
                "icon",
                spinner,
                crate::look::ICON_LIST,
                theme,
            ))
            .child(label("label", &shared.text("status.saving", &[])));
        bar = bar.child(mark);
    } else if save.dirty {
        bar = bar.child(label("unsaved", &shared.text("status.unsaved", &[])));
    } else if let Some(time) = &save.saved {
        bar = bar.child(label(
            "saved",
            &shared.text("status.saved", &[("time", time)]),
        ));
    }
    if let Some((_, line)) = &*shared.notice {
        bar = bar.child(label("notice", line));
    }
    if shared.recovery.is_some() {
        bar = bar.child(label("recovery", &shared.text("status.recovery", &[])));
    }
    if shared.disk_changed.is_some() {
        bar = disk_bar(shared, bar);
    }
    if let Some(percent) = shared.play.copying() {
        bar = bar.child(copy_bar(percent, theme));
    }
    let issues = shared.issues();
    if issues > 0 {
        let tip = format!("cmd.{PROBLEMS_SHOW}");
        let count = crate::look::bar_button(
            "diagnostics",
            None,
            &shared.count_text("status.diagnostics", issues),
            Access::new(Role::Button, &tip),
            Some((PROBLEMS_SHOW, obj(&[]))),
            theme,
            STATUS_H - 4.0,
        );
        bar = bar.child(atlas_ui::widgets::with_tooltip(count, &tip));
    }
    Some(status_end(shared, ruler, bar))
}

/// The progress of the copy a starting run waits for: a bar and the percent.
fn copy_bar(percent: u8, theme: &Theme) -> Widget {
    let part = |name: &str, grow: u8, fill: Option<Rgba>| {
        let mut s = LayoutStyle::column();
        s.grow = f32::from(grow);
        s.basis = Len::Px(0.0);
        s.height = Len::Px(COPY_BAR_H);
        let over = atlas_ui::StyleOverrides {
            bg: fill,
            border: fill,
            ..atlas_ui::StyleOverrides::NONE
        };
        let decl = Decl::named(name, NodeKind::Panel).component(Component::ProgressBar);
        Widget::new(decl.overrides(over)).with_layout(s)
    };
    let row = |name: &str, gap: f32| {
        let mut s = LayoutStyle::row();
        s.shrink = 0.0;
        if let Container::Stack(stack) = &mut s.container {
            stack.gap = Len::Px(gap);
            stack.align = Align::Center;
        }
        let decl = Decl::named(name, NodeKind::Container).component(Component::Text);
        (decl.overrides(crate::look::no_fill(theme)), s)
    };
    let (decl, mut style) = row("track", 0.0);
    style.width = Len::Px(COPY_BAR_W);
    let accent = theme.color(ColorRole::Accent);
    let track = Widget::new(decl)
        .with_layout(style)
        .child(part("done", percent.min(100), Some(accent)))
        .child(part("left", 100 - percent.min(100), None));
    let (decl, style) = row("copy", 6.0);
    Widget::new(decl)
        .with_layout(style)
        .child(track)
        .child(label("percent", &format!("{percent}%")))
}

/// The changed-on-disk part of the status bar: the open scene changed on disk under unsaved
/// edits, and two buttons, Reload and Keep mine.
fn disk_bar(shared: &Shared, bar: Widget) -> Widget {
    let m = Metrics::default();
    let it = |name: &str, key: &str, style, command: &str| {
        button(
            name,
            &m,
            style,
            &shared.text(key, &[]),
            None,
            Some((command, obj(&[]))),
        )
    };
    bar.child(label("disk", &shared.text("status.disk_changed", &[])))
        .child(it(
            "disk_reload",
            "cmd.studio.disk.reload",
            ButtonStyle::Primary,
            crate::live::DISK_RELOAD,
        ))
        .child(it(
            "disk_keep",
            "cmd.studio.disk.keep",
            ButtonStyle::Secondary,
            crate::live::DISK_KEEP,
        ))
}
