//! A project run as the source of a window loop: on the window's thread, each frame feeds the
//! frame's raw input to the run, runs the fixed ticks the frame makes due (at most 8, as
//! `AppLoop`) and draws the two latest snapshots blended by the part of the next tick that has
//! passed. The input reaches the ticks the same way as in a headless run, so a windowed run and
//! its recording agree. When the run has a log tail (a watched run, or the overlay), the
//! diagnostic lines of each frame go to it. With the feature `debug-overlay` the source also
//! drives the [`DebugOverlay`](crate::overlay::DebugOverlay): it reads the toggle and the
//! command line from the frame's input, runs the entered read-only commands and publishes the
//! rows the presenter draws. While it is shown the console has the keys: the run is fed an idle
//! input and keys held through its close stay away from the game until released
//! ([`KeptKeys`](crate::kept_keys::KeptKeys), console-commands section 7.4).

use std::time::Duration;

use atlas_core::{FixedTime, LogLine, Result};
use atlas_platform::InputState;

use crate::project::ProjectRun;
use crate::{Snapshot, View, ViewSource};

/// The overlay of a source: the overlay, where copies go, and the rows shared with the
/// presenter.
#[cfg(feature = "debug-overlay")]
struct Attached {
    overlay: crate::overlay::DebugOverlay,
    clipboard: Box<dyn atlas_platform::Clipboard + Send>,
    shared: crate::overlay::SharedRows,
    /// The profiler capture while the overlay is shown (feature `profile`).
    capture: Option<atlas_profile::Capture>,
    budgets: atlas_profile::Budgets,
    /// The last tick's time.
    tick: Duration,
    /// What the console keeps from the game.
    kept: crate::kept_keys::KeptKeys,
}

/// Profiler events each thread may record in one frame while the overlay is shown.
#[cfg(feature = "debug-overlay")]
const OVERLAY_EVENTS: usize = 65_536; // fixed: far above the zones of one frame

/// A [`ProjectRun`] driven frame by frame.
pub struct ProjectSource {
    run: ProjectRun,
    time: FixedTime,
    earlier: Snapshot,
    later: Snapshot,
    /// Whether a frame was asked for.
    started: bool,
    /// Steps asked while the entry scene loaded (L-runtime-72): they run with the first frame
    /// after it, in place of its time.
    held: u32,
    #[cfg(feature = "debug-overlay")]
    overlay: Attached,
    /// The time the frames gave so far: the clock the live-reload watcher polls with.
    #[cfg(feature = "live-reload")]
    clock: Duration,
}

impl ProjectSource {
    /// A source over `run`; the first frame draws the run as it is now.
    ///
    /// # Errors
    /// Never in practice: the run rate is above 0.
    #[cfg_attr(
        not(any(feature = "debug-overlay", feature = "live-reload")),
        expect(
            unused_mut,
            reason = "the overlay takes the run's log tail; live reload starts watching"
        )
    )]
    pub fn new(mut run: ProjectRun) -> Result<Self> {
        #[cfg(feature = "live-reload")]
        if let Err(error) = run.watch() {
            run.pending.push(format!(
                "atlas run: warning: {error}; files are not reloaded"
            ));
        }
        let snapshot = run.extract();
        #[cfg(feature = "debug-overlay")]
        let overlay = {
            let tail = std::sync::Arc::clone(run.tail.get_or_insert_with(|| {
                std::sync::Arc::new(atlas_core::LogTail::new(crate::report::LOG_LINES))
            }));
            let mut budgets = atlas_profile::Budgets::default();
            for (zone, ms) in run.budgets() {
                budgets.insert(
                    zone.clone(),
                    Duration::try_from_secs_f64(ms / 1000.0).unwrap_or(Duration::MAX),
                );
            }
            Attached {
                overlay: crate::overlay::DebugOverlay::new(run.overlay_toggles.clone(), tail),
                clipboard: Box::new(atlas_platform::MemoryClipboard::default()),
                shared: crate::overlay::SharedRows::default(),
                capture: None,
                budgets,
                tick: Duration::ZERO,
                kept: crate::kept_keys::KeptKeys::default(),
            }
        };
        Ok(Self {
            time: FixedTime::new(run.values().rate_hz)?,
            run,
            earlier: snapshot.clone(),
            later: snapshot,
            started: false,
            held: 0,
            #[cfg(feature = "debug-overlay")]
            overlay,
            #[cfg(feature = "live-reload")]
            clock: Duration::ZERO,
        })
    }

    /// Keeps `steps` asked while the entry scene loads for the first frame after it.
    pub(crate) fn hold(&mut self, steps: u32) {
        self.held = self.held.saturating_add(steps);
    }

    /// The run.
    #[must_use]
    pub fn run(&self) -> &ProjectRun {
        &self.run
    }

    /// The run, to change it between frames (remap its input, read its places).
    pub fn run_mut(&mut self) -> &mut ProjectRun {
        &mut self.run
    }

    /// The debug overlay (feature `debug-overlay`).
    #[cfg(feature = "debug-overlay")]
    #[must_use]
    pub fn overlay(&self) -> &crate::overlay::DebugOverlay {
        &self.overlay.overlay
    }

    /// The debug overlay, to remap its toggle or set its filter (feature `debug-overlay`).
    #[cfg(feature = "debug-overlay")]
    pub fn overlay_mut(&mut self) -> &mut crate::overlay::DebugOverlay {
        &mut self.overlay.overlay
    }

    /// Whether the console has the keys (the overlay is shown): the game then reads an idle
    /// input and gets no pointer event, and a pointer the game holds is to be freed and shown
    /// until this is false again (console-commands section 7.4 "Capture"). Always false without
    /// the feature `debug-overlay`.
    #[must_use]
    pub fn console_has_focus(&self) -> bool {
        #[cfg(feature = "debug-overlay")]
        let focus = self.overlay.overlay.shown();
        #[cfg(not(feature = "debug-overlay"))]
        let focus = false;
        focus
    }

    /// Where the overlay copies the console (the window gives the system clipboard).
    #[cfg(feature = "debug-overlay")]
    pub fn set_clipboard(&mut self, clipboard: Box<dyn atlas_platform::Clipboard + Send>) {
        self.overlay.clipboard = clipboard;
    }

    /// The rows the presenter draws.
    #[cfg(all(feature = "debug-overlay", feature = "window"))]
    pub(crate) fn overlay_rows(&self) -> crate::overlay::SharedRows {
        std::sync::Arc::clone(&self.overlay.shared)
    }

    /// The diagnostic lines of this frame: to the loop when a controlled loop prints them (it
    /// also puts them in the log tail), else into the run's log tail, when it has one.
    fn drain_log(&mut self) -> Result<()> {
        let Some(tail) = self.run.tail.clone() else {
            return Ok(());
        };
        let lines = self.run.diagnostic_lines()?;
        for line in self.run.errors.offer(lines) {
            tail.push(LogLine::run_line(crate::report::now_s(), &line));
        }
        Ok(())
    }

    /// After the ticks of a frame: the entered commands, the stats and the rows of the overlay.
    #[cfg(feature = "debug-overlay")]
    fn overlay_frame(&mut self, dt: Duration) {
        let a = &mut self.overlay;
        let shown = a.overlay.shown();
        if !shown {
            a.capture = None;
            *crate::overlay::lock_rows(&a.shared) = None;
            return;
        }
        for line in a.overlay.take_entered() {
            a.overlay.command(&line, &mut self.run);
        }
        if atlas_profile::ENABLED && a.capture.is_none() {
            a.capture = atlas_profile::Capture::start(OVERLAY_EVENTS).ok();
        }
        let over_budget = a.capture.as_ref().map_or_else(Vec::new, |c| {
            let ms = |ns: u64| ns as f64 / 1e6;
            a.budgets
                .over(&c.drain().zone_stats())
                .into_iter()
                .map(|o| {
                    format!(
                        "{} {:.2} > {:.2} ms",
                        o.name,
                        ms(o.spent_ns),
                        ms(o.budget_ns)
                    )
                })
                .collect()
        });
        a.overlay.set_stats(crate::overlay::OverlayStats {
            frame: dt,
            tick: a.tick,
            ticks: self.run.ticks(),
            entities: self.run.host().sim().world.len(),
            draw_items: self.later.item_count(),
            over_budget,
            zones: atlas_profile::ENABLED,
        });
        *crate::overlay::lock_rows(&a.shared) = Some(a.overlay.rows());
    }
}

impl ViewSource for ProjectSource {
    fn next_view(&mut self, dt: Duration, input: &InputState) -> Result<Option<View>> {
        self.frame(dt, input, None)
    }

    /// Paused: the fixed clock does not advance, exactly `steps` ticks run, and the picture is
    /// the latest tick (no blend); the input, live reload and the overlay go on.
    fn paused_view(
        &mut self,
        dt: Duration,
        steps: u32,
        input: &InputState,
    ) -> Result<Option<View>> {
        self.frame(dt, input, Some(steps))
    }

    fn quit_at(&self) -> Option<u64> {
        self.run.quit_at()
    }

    fn between_frames(&self) {
        self.run.between_frames();
    }
}

impl ProjectSource {
    /// A frame of `dt`: the ticks the clock makes due, or `steps` when paused.
    fn frame(
        &mut self,
        dt: Duration,
        input: &InputState,
        steps: Option<u32>,
    ) -> Result<Option<View>> {
        // The console has the keys in the frames it is shown, the ones that open and close it
        // included, so its toggle never reaches the game either.
        #[cfg(feature = "debug-overlay")]
        let game = {
            let a = &mut self.overlay;
            let was = a.overlay.shown();
            let now = a.overlay.frame(input, a.clipboard.as_mut());
            // A pointer the game holds is freed and shown while the console has the keys.
            self.run.pointer().set_console(was || now);
            a.kept.game_input(was || now, input)
        };
        #[cfg(feature = "debug-overlay")]
        self.run.feed(game.as_ref().unwrap_or(input));
        #[cfg(not(feature = "debug-overlay"))]
        self.run.feed(input);
        // The first frame may compile the pipelines of the graphics card.
        if std::mem::replace(&mut self.started, true) {
            self.run.beat("runtime.frame");
        } else {
            self.run.begin_work("runtime.first-frame");
        }
        #[cfg(feature = "live-reload")]
        {
            self.clock += dt;
            if let Err(error) = self.run.poll_files(self.clock) {
                self.run
                    .pending
                    .push(format!("atlas run: warning: {error}"));
            }
        }
        self.run.begin_frame();
        // While the entry scene loads (a loading frame) the steps stay held.
        let held = if self.run.scene_loading() {
            0
        } else {
            std::mem::take(&mut self.held)
        };
        let steps = match steps {
            Some(steps) => Some(steps.saturating_add(held)),
            None => (held > 0).then_some(held),
        };
        let due = match steps {
            Some(steps) => steps,
            None => self
                .time
                .advance(crate::pace::frame_time(dt, self.time.dt())),
        };
        let mut ticks = 0;
        // A tick that logged an error ends the frame when the run pauses on errors; no tick runs
        // after the one that asked to quit (GS-2b).
        while ticks < due && !self.run.errors.waiting() && self.run.quit_at().is_none() {
            ticks += 1;
            #[cfg(feature = "debug-overlay")]
            let started = std::time::Instant::now();
            self.run.step()?;
            #[cfg(feature = "debug-overlay")]
            {
                self.overlay.tick = started.elapsed();
            }
            let newest = self.run.extract();
            self.earlier = std::mem::replace(&mut self.later, newest);
            if self.earlier.scene != self.later.scene {
                // Another scene: nothing of the one before is on its way to a pose.
                self.earlier = self.later.clone();
            }
        }
        self.drain_log()?;
        #[cfg(feature = "debug-overlay")]
        self.overlay_frame(dt);
        let alpha = match steps {
            Some(_) => 1.0,
            None => self.time.alpha().clamp(0.0, 1.0),
        };
        Ok(Some(View {
            ticks,
            alpha,
            snapshot: Snapshot::interpolate(&self.earlier, &self.later, alpha),
        }))
    }
}
