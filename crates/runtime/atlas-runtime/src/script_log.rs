//! The log lines of `.as` and Lua scripts (LOG-6, [log levels](../../../../docs/design/foundations/log-levels.md)
//! section 7). The run keeps a [`ScriptLogs`] resource: the filter it shares with its
//! [`LogRoute`](crate::log_route::LogRoute) and the lines waiting for the run's output. While
//! one script system runs, [`ScriptLines`] is the [`ScriptLog`] its calls reach: it routes a
//! line before it copies the text (a dropped line costs one route and no copy), keeps
//! [`LINES_PER_TICK`](atlas_script_as::LINES_PER_TICK) lines of the script in the tick, and
//! reports the rest once as `ATL-SCR-0017`. A line comes out of
//! [`ProjectRun::diagnostic_lines`](crate::project::ProjectRun::diagnostic_lines) before the
//! diagnostics of its tick, as
//! `info[game.ai]: tick 3 script scripts/a.as entity ent_door: text`, which the log tail reads
//! with its level and category. Nothing here reaches the simulation, so no world hash changes.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, PoisonError, RwLock};

use atlas_core::{Diagnostics, LogFilter, Resources, Route, Severity};
use atlas_ecs::Entity;
use atlas_script_as::{LogCap, ScriptLog};
use atlas_sim::SimContext;

use crate::log_route::SharedFilter;

/// Lines waiting for the run's output; the oldest go first when nothing reads them.
const KEPT_LINES: usize = 4096; // fixed: sixteen ticks of a script at its cap, then the oldest go
/// The bytes of a line's text; a longer text is cut at a character.
const MAX_TEXT: usize = 1024; // fixed: a log line, not a document

/// One line a script wrote.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ScriptLine {
    level: Severity,
    category: String,
    tick: u64,
    file: String,
    entity: Option<Entity>,
    text: String,
}

impl ScriptLine {
    /// The line of the run's output, the entity by its scene id in `names` (by slot).
    pub(crate) fn text(&self, names: &BTreeMap<String, String>) -> String {
        let mut line = format!(
            "{}[{}]: tick {} script {}",
            self.level.name(),
            self.category,
            self.tick,
            self.file
        );
        if let Some(entity) = self.entity {
            let slot = format!("{}v{}", entity.index(), entity.generation());
            line.push_str(" entity ");
            line.push_str(names.get(&slot).unwrap_or(&slot));
        }
        line.push_str(": ");
        line.push_str(&self.text);
        line
    }
}

/// The scripts' log of a run (a resource).
#[derive(Debug)]
pub(crate) struct ScriptLogs {
    filter: SharedFilter,
    lines: VecDeque<ScriptLine>,
    /// The lines whose text was copied, since the run began.
    formatted: u64,
}

impl ScriptLogs {
    /// The log of a run deciding with `filter`.
    pub(crate) fn new(filter: LogFilter) -> Self {
        Self {
            filter: Arc::new(RwLock::new(Arc::new(filter))),
            lines: VecDeque::new(),
            formatted: 0,
        }
    }

    /// Decides with `filter` from now on, the one the run's log route uses.
    pub(crate) fn share(&mut self, filter: SharedFilter) {
        self.filter = filter;
    }

    /// The lines written since the last call, oldest first.
    pub(crate) fn drain(&mut self) -> Vec<ScriptLine> {
        self.lines.drain(..).collect()
    }
}

/// A line's text on one line of output: a line break or another control character is a
/// space, and the text stops at [`MAX_TEXT`] bytes.
fn one_line(text: &str) -> String {
    let mut end = text.len().min(MAX_TEXT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end]
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// The scripts' log while one script system runs.
pub(crate) struct ScriptLines<'a> {
    logs: RefCell<ScriptLogs>,
    filter: Arc<LogFilter>,
    file: String,
    system: String,
    tick: u64,
    cap: Cell<LogCap>,
    diagnostics: &'a Diagnostics,
}

impl<'a> ScriptLines<'a> {
    /// The log of the run of `ctx` (none in a run without it) for the script system `system`;
    /// it goes back with [`ScriptLines::put`].
    pub(crate) fn take(ctx: &mut SimContext<'a>, system: &str) -> Option<Self> {
        let logs = ctx.resources.remove::<ScriptLogs>()?;
        let filter = Arc::clone(&logs.filter.read().unwrap_or_else(PoisonError::into_inner));
        Some(Self {
            logs: RefCell::new(logs),
            filter,
            file: system.strip_prefix("script:").unwrap_or(system).to_owned(),
            system: system.to_owned(),
            tick: ctx.tick,
            cap: Cell::new(LogCap::default()),
            diagnostics: ctx.diagnostics,
        })
    }

    /// Puts the log taken (if any) back in the run, after the warning of the lines the script
    /// wrote past its cap.
    pub(crate) fn put(taken: Option<Self>, resources: &mut Resources) {
        let Some(taken) = taken else { return };
        if let Some(warning) = taken.cap.get().warning(&taken.file) {
            let warning = warning
                .with_context("tick", taken.tick.to_string())
                .with_context("system", taken.system.clone());
            taken.diagnostics.report(warning);
        }
        resources.insert(taken.logs.into_inner());
    }
}

impl ScriptLog for ScriptLines<'_> {
    fn enabled(&self, level: Severity, category: &str) -> bool {
        !self.cap.get().full() && self.filter.route(level, category, None) != Route::Drop
    }

    fn write(&self, level: Severity, category: &str, entity: Option<Entity>, text: &str) {
        if self.filter.route(level, category, None) == Route::Drop {
            return;
        }
        let mut cap = self.cap.get();
        let kept = cap.take();
        self.cap.set(cap);
        if !kept {
            return;
        }
        let mut logs = self.logs.borrow_mut();
        logs.formatted += 1;
        if logs.lines.len() >= KEPT_LINES {
            logs.lines.pop_front();
        }
        logs.lines.push_back(ScriptLine {
            level,
            category: category.to_owned(),
            tick: self.tick,
            file: self.file.clone(),
            entity,
            text: one_line(text),
        });
    }
}

/// The lines whose text a run's scripts copied so far.
#[cfg(test)]
pub(crate) fn formatted(run: &crate::project::ProjectRun) -> u64 {
    run.host()
        .sim()
        .resources
        .get::<ScriptLogs>()
        .map_or(0, |logs| logs.formatted)
}

#[cfg(test)]
#[cfg(all(feature = "scripts", feature = "lua"))]
#[path = "script_log_tests.rs"]
mod tests;
