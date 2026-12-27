//! The run of a script by batches (languages-for-game-logic 3.2): the columns are filled, the
//! module is called once for up to [`MAX_ROWS`] entities, and what it wrote is stored back.
//!
//! Three rules keep the result the same as one call for each entity:
//!
//! 1. A row that fails ends the call. Its columns and requests are dropped, and the module is
//!    called again from the next row: no row runs twice.
//! 2. A request waits with its row until every row before it is stored.
//! 3. A call that others can see ([`Kind::Single`]) ends the batch after its row: the rows before
//!    it are stored and their requests sent, then it runs, and the next batch is filled after it.

use std::ops::Range;

use atlas_core::{err, AtlasError, Diagnostic, Result};
use atlas_ecs::Entity;
use atlas_lang::Value;
use atlas_reflect::{ColumnMut, ColumnRef, Leaf, LeafError};
use atlas_script::errors::{refused as may_not, DOES_NOT_FIT};
use atlas_script::{Call, Kind, Permissions};

use crate::calls::{arguments, call_at, refused, Given};
use crate::errors::{MODULE_BROKE_THE_RULES, NEEDS_ONE_THREAD, NO_SUCH_CALL, SCRIPT_FAILED};
use crate::pack::{part, settled, Column, Columns, Settled};
use crate::sheet::{LeafType, ScriptSheet};

/// The most entities of one call of a module.
pub const MAX_ROWS: usize = 256; // fixed: the border costs 0.2 ns an entity there, and 16 columns fit in the fastest cache

/// The entity of a script that runs once, for none.
pub const NO_ENTITY: i64 = -1; // fixed: what the engine calls answer for no entity

/// Which function of a script runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// `tick`.
    Tick,
    /// `tick_paused`.
    Paused,
}

/// What a module gets to run.
#[derive(Debug)]
pub struct Batch<'b> {
    /// The entity of each row, as the engine calls name it; [`NO_ENTITY`] for a script without
    /// components.
    pub entities: &'b [i64],
    /// The row to begin at.
    pub first: usize,
    /// Seconds of simulated time since the script last ran.
    pub dt: f64,
    /// The columns, in the order of the sheet.
    pub columns: &'b mut [Column],
}

/// Why a script failed, in its own words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Failure {
    /// What it says; empty when an engine call it made was refused and it adds nothing.
    pub message: String,
    /// The file of the place; empty for the file of the script.
    pub file: String,
    /// The line of the place, from 1; 0 when it is not known.
    pub line: u32,
}

/// How a call of a module ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Every row ran.
    Well,
    /// This row failed; those before it ended well and those after it did not run.
    Failed(usize, Failure),
    /// The module did what the interface forbids, so none of its rows can be trusted.
    Broken(String),
}

/// What a module may ask while it runs.
pub trait Host {
    /// Makes the engine call `number` ([`find_call`](crate::find_call)) for the entity of `row`.
    /// `held` are the columns as the module has them now.
    ///
    /// # Errors
    /// The refusal of the call, which is also why the row fails when the module says no more.
    fn call(
        &mut self,
        row: usize,
        number: u32,
        given: &[Given<'_>],
        held: &dyn Columns,
    ) -> std::result::Result<Option<Given<'_>>, &AtlasError>;

    /// A call for the entity of `row` that never became one, because what the module gave could
    /// not be read: `error` is then the newest refusal of the row, as one of [`call`](Self::call)
    /// is.
    fn refused(&mut self, row: usize, error: AtlasError) -> &AtlasError;

    /// How many rows the module may run now: a call can lower it.
    fn count(&self) -> usize;
}

/// A loaded module.
pub trait Module: std::fmt::Debug + Send + Sync {
    /// What it says of its scripts.
    fn scripts(&self) -> &[ScriptSheet];

    /// Runs `entry` of the script at `script` for the rows of `batch` from its first one to
    /// [`Host::count`]. Several threads may call it at once for a script that says it is
    /// [parallel](ScriptSheet::parallel).
    fn run(&self, script: usize, entry: Entry, batch: &mut Batch<'_>, host: &mut dyn Host)
        -> Ended;
}

/// A column of a script and the leaf it stands for.
#[derive(Debug)]
pub(crate) struct Linked {
    /// The place of its component among those of the script.
    pub(crate) component: usize,
    pub(crate) leaf: Leaf,
    pub(crate) of: LeafType,
    pub(crate) write: bool,
    /// `Component.path`, for a refusal.
    pub(crate) name: String,
}

/// A script about to run.
#[derive(Clone, Copy)]
pub(crate) struct Job<'a> {
    pub(crate) module: &'a dyn Module,
    /// The place of the script in the module.
    pub(crate) script: usize,
    pub(crate) entry: Entry,
    pub(crate) file: &'a str,
    pub(crate) allowed: Permissions,
    pub(crate) dt: f64,
    pub(crate) columns: &'a [Linked],
    /// The most rows of a batch.
    pub(crate) rows: usize,
}

/// The entities a run goes over, and where its requests go.
pub(crate) trait Side {
    /// Whether the entities may share something: one thread, in entity order.
    const SINGLE: bool;

    /// Takes the next rows, `most` at most; how many there are.
    fn enter(&mut self, most: usize) -> usize;

    /// The rows before `end` of those taken are done.
    fn leave(&mut self, end: usize);

    /// The entity of a row.
    fn entity(&self, row: usize) -> Option<Entity>;

    /// Adds the number of the entity of each of the first `count` rows, as the engine calls name
    /// it, or [`NO_ENTITY`].
    fn ids(&self, count: usize, out: &mut Vec<i64>);

    /// Fills the first rows of the column at `at`.
    fn fill(&mut self, at: usize, out: ColumnMut<'_>) -> std::result::Result<(), LeafError>;

    /// Stores the rows `rows` of the columns `values`, each with its place, but for the rows
    /// `left_out`, counted from the first of `rows`.
    fn store(
        &mut self,
        rows: Range<usize>,
        values: &[(usize, ColumnRef<'_>)],
        left_out: &[usize],
    ) -> Result<()>;

    /// Answers a call for `row` and keeps what it asks for until the row is sent.
    fn ask(
        &mut self,
        row: usize,
        call: &'static Call,
        names: &[String],
        values: &[Value],
    ) -> Result<Option<Value>>;

    /// Sends what the rows before `end` asked for, in order, but for those that `failed`, whose
    /// requests are dropped; gives the refusals.
    fn send(&mut self, end: usize, failed: &[usize]) -> Vec<(usize, AtlasError)>;
}

/// The dense columns of a script, kept from run to run.
#[derive(Debug, Default)]
pub(crate) struct Pack {
    columns: Vec<Column>,
    entities: Vec<i64>,
}

impl Pack {
    pub(crate) fn new(columns: &[Linked], rows: usize) -> Self {
        let column = |of: &Linked| Column::new(of.of, rows);
        Self {
            columns: columns.iter().map(column).collect(),
            entities: Vec::with_capacity(rows),
        }
    }

    /// The bytes it holds.
    pub(crate) fn bytes(&self) -> usize {
        let columns: usize = self.columns.iter().map(Column::bytes).sum();
        columns + self.entities.capacity() * size_of::<i64>()
    }
}

/// The calls that failed, in the order of the entities of the side.
pub(crate) type Failures = Vec<(Option<Entity>, AtlasError)>;

/// Runs `job` over every entity of `side`.
pub(crate) fn drive<S: Side>(job: &Job<'_>, side: &mut S, pack: &mut Pack) -> Failures {
    let mut failures = Failures::new();
    let mut most = job.rows;
    loop {
        let count = side.enter(most);
        if count == 0 {
            return failures;
        }
        let count = match filled(job, side, pack, count) {
            Ok(count) => count,
            Err(error) => {
                failures.push((side.entity(0), error));
                side.leave(1);
                continue;
            }
        };
        pack.entities.clear();
        side.ids(count, &mut pack.entities);
        let mut run = Run {
            job,
            side,
            count,
            at: 0,
            stored: 0,
            single: None,
            failed: Vec::new(),
            errors: Vec::new(),
            refusal: None,
            answer: None,
            names: Vec::new(),
            values: Vec::new(),
        };
        run.all(pack);
        let (end, cut, mut errors) = (run.count, run.single.is_some(), run.errors);
        errors.sort_by_key(|(row, _)| *row);
        let of = |(row, error)| (side.entity(row), error);
        failures.extend(errors.into_iter().map(of));
        side.leave(end);
        // A script that ends its batches early is not given columns it does not come to use.
        most = if cut { end } else { (most * 2).min(job.rows) };
    }
}

/// Fills the columns with as many of `count` rows as can be given to the module; the refusal of
/// the first one when it cannot.
fn filled<S: Side>(
    job: &Job<'_>,
    side: &mut S,
    pack: &mut Pack,
    mut count: usize,
) -> Result<usize> {
    for (at, (of, column)) in job.columns.iter().zip(&mut pack.columns).enumerate() {
        while let Err(error) = side.fill(at, column.first(count)) {
            count = match error {
                LeafError::DoesNotFit { place } | LeafError::NoRow { place } if place > 0 => place,
                LeafError::DoesNotFit { .. } => {
                    let what = format!("the column of `{}` in the script", of.name);
                    return Err(err!(DOES_NOT_FIT, value = "the number", what = what));
                }
                other => {
                    let (name, why) = (&of.name, other.to_string());
                    return Err(AtlasError::Internal(format!("`{name}`: {why}")));
                }
            };
        }
        column.settle(count);
    }
    Ok(count)
}

/// One batch, while the module has it and until it is stored.
struct Run<'r, 'a, S> {
    job: &'r Job<'a>,
    side: &'r mut S,
    /// The rows the module may run.
    count: usize,
    /// The newest row that ran, as far as the host knows.
    at: usize,
    /// The rows before it are in the world and their requests sent.
    stored: usize,
    /// The row whose call ended the batch.
    single: Option<usize>,
    /// The rows that failed, in order.
    failed: Vec<usize>,
    errors: Vec<(usize, AtlasError)>,
    /// The last call the row at `at` made that was refused.
    refusal: Option<AtlasError>,
    answer: Option<Value>,
    names: Vec<String>,
    values: Vec<Value>,
}

impl<S: Side> Run<'_, '_, S> {
    /// Calls the module until every row had its turn, and stores what they left.
    fn all(&mut self, pack: &mut Pack) {
        let Job {
            module,
            script,
            entry,
            dt,
            ..
        } = *self.job;
        let mut first = 0;
        while first < self.count {
            let count = self.count;
            let mut batch = Batch {
                entities: &pack.entities[..count],
                first,
                dt,
                columns: &mut pack.columns,
            };
            self.at = first;
            self.refusal = None;
            match module.run(script, entry, &mut batch, self) {
                Ended::Well => break,
                Ended::Failed(row, why) if row >= self.at && row < self.count => {
                    let refusal = self.refusal.take().filter(|_| self.at == row);
                    let error = failure(self.job.file, &why, refusal);
                    self.fail(row, error);
                    first = row + 1;
                }
                Ended::Failed(row, _) => {
                    self.broken(
                        first,
                        &format!("it says row {row} failed, which did not run"),
                    );
                    break;
                }
                Ended::Broken(what) => {
                    self.broken(first, &what);
                    break;
                }
            }
        }
        self.flush(self.count, &pack.columns[..]);
    }

    /// Row `row` failed: nothing of it is stored nor sent.
    fn fail(&mut self, row: usize, error: AtlasError) {
        if let Err(place) = self.failed.binary_search(&row) {
            self.failed.insert(place, row);
            self.errors.push((row, error));
        }
    }

    /// No row from `first` on can be trusted: the first one fails for all of them.
    #[cold]
    fn broken(&mut self, first: usize, what: &str) {
        let first = first.max(self.stored);
        self.fail(
            first,
            err!(MODULE_BROKE_THE_RULES, script = self.job.file, what = what),
        );
        self.failed.extend(first + 1..self.count);
        self.failed.sort_unstable();
        self.failed.dedup();
    }

    /// Stores the rows before `end` that are not in the world yet, and sends their requests.
    fn flush(&mut self, end: usize, held: &(impl Columns + ?Sized)) {
        let rows = self.stored..end;
        if rows.is_empty() {
            return;
        }
        self.stored = end;
        let written = |(at, of): (usize, &Linked)| {
            let numbers = part(held.column(at).filter(|_| of.write)?, rows.clone());
            Some((at, numbers, settled(numbers)))
        };
        let written = self.job.columns.iter().enumerate().filter_map(written);
        let written: Vec<(usize, ColumnRef<'_>, Option<Settled>)> = written.collect();
        let written: Vec<(usize, ColumnRef<'_>)> = written
            .iter()
            .map(|(at, numbers, settled)| (*at, settled.as_ref().map_or(*numbers, Settled::get)))
            .collect();
        let place = |row: &usize| row.checked_sub(rows.start).filter(|p| *p < rows.len());
        let mut left_out: Vec<usize> = self.failed.iter().filter_map(place).collect();
        // Every number of a row is looked at before the first one is stored.
        for (at, numbers) in &written {
            let Some(of) = self.job.columns.get(*at) else {
                continue;
            };
            while let Err(error) = of.leaf.takes(*numbers, &left_out) {
                let LeafError::DoesNotFit { place } = error else {
                    return self.lost(rows, &error.into());
                };
                let (value, what) = (shown(*numbers, place), format!("`{}`", of.name));
                let error = err!(DOES_NOT_FIT, value = value, what = what);
                self.fail(rows.start + place, with_place(error, self.job.file, "", 0));
                let at = left_out.partition_point(|out| *out < place);
                left_out.insert(at, place);
            }
        }
        if left_out.len() < rows.len() && !written.is_empty() {
            if let Err(error) = self.side.store(rows.clone(), &written, &left_out) {
                return self.lost(rows, &error);
            }
        }
        let refused = self.side.send(end, &self.failed);
        for (row, error) in refused {
            self.fail(row, error);
        }
    }

    /// The columns could not be stored, which no script can cause: every row says so.
    #[cold]
    fn lost(&mut self, rows: Range<usize>, why: &AtlasError) {
        for row in rows.clone() {
            self.fail(row, AtlasError::Internal(why.to_string()));
        }
        self.side.send(rows.end, &self.failed);
    }

    /// The module makes a call for `row`; `false` when that row is not one it may run now.
    fn reach(&mut self, row: usize) -> bool {
        if !(self.at..self.count).contains(&row) {
            return false;
        }
        if row > self.at {
            self.at = row;
            self.refusal = None;
        }
        true
    }

    fn ask(
        &mut self,
        row: usize,
        number: u32,
        given: &[Given<'_>],
        held: &dyn Columns,
    ) -> Result<()> {
        // First, so that the row has the reason when the call does not exist.
        let runs = self.reach(row);
        let Some(call) = call_at(number) else {
            return Err(err!(NO_SUCH_CALL, number = number));
        };
        if !runs {
            let what = format!("row {row} is not the one that runs");
            return Err(refused(call.name, what));
        }
        if let Some((info, args)) = may_not(self.job.allowed, self.job.file, call) {
            return Err(AtlasError::coded(Diagnostic::new(info, &args)));
        }
        // The answer of the call before may be an argument of this one: it is let go after.
        arguments(call, given, &mut self.names, &mut self.values)?;
        self.answer = None;
        if call.kind() == Kind::Single && self.single != Some(row) {
            if !S::SINGLE {
                return Err(err!(
                    NEEDS_ONE_THREAD,
                    script = self.job.file,
                    call = call.name
                ));
            }
            self.flush(row, held);
            self.single = Some(row);
            self.count = row + 1;
        }
        self.answer = self.side.ask(row, call, &self.names, &self.values)?;
        Ok(())
    }
}

impl<S: Side> Host for Run<'_, '_, S> {
    fn call(
        &mut self,
        row: usize,
        number: u32,
        given: &[Given<'_>],
        held: &dyn Columns,
    ) -> std::result::Result<Option<Given<'_>>, &AtlasError> {
        match self.ask(row, number, given, held) {
            Ok(()) => Ok(self.answer.as_ref().map(Given::of)),
            Err(error) => Err(self.refusal.insert(error)),
        }
    }

    fn refused(&mut self, row: usize, error: AtlasError) -> &AtlasError {
        self.reach(row);
        self.refusal.insert(error)
    }

    fn count(&self) -> usize {
        self.count
    }
}

/// The number at `place` of `numbers`, as a refusal shows it.
fn shown(numbers: ColumnRef<'_>, place: usize) -> String {
    fn at<T: ToString>(numbers: &[T], place: usize) -> String {
        numbers.get(place).map(T::to_string).unwrap_or_default()
    }
    match numbers {
        ColumnRef::F64(numbers) => at(numbers, place),
        ColumnRef::F32(numbers) => at(numbers, place),
        ColumnRef::I32(numbers) => at(numbers, place),
        ColumnRef::U32(numbers) => at(numbers, place),
        ColumnRef::I64(numbers) => at(numbers, place),
        ColumnRef::U64(numbers) => at(numbers, place),
        ColumnRef::U8(numbers) => at(numbers, place),
    }
}

/// The error of a row of the script `file` that failed as `why` says: the call that was
/// `refused`, or the words of the script.
fn failure(file: &str, why: &Failure, refused: Option<AtlasError>) -> AtlasError {
    let error = match refused.filter(|_| why.message.is_empty()) {
        Some(error) => error,
        None if why.message.is_empty() => err!(SCRIPT_FAILED, message = "it does not say why"),
        None => err!(SCRIPT_FAILED, message = why.message),
    };
    with_place(error, file, &why.file, why.line)
}

/// Adds the script to a refusal and, when the place is known, the file and the line in front of
/// its words, as `scripts/a.cpp:3: `: the form of the other languages, which the console of the
/// Studio opens.
pub(crate) fn with_place(error: AtlasError, script: &str, file: &str, line: u32) -> AtlasError {
    let AtlasError::Coded(diagnostic) = error else {
        return error;
    };
    let mut diagnostic = diagnostic.with_context("script", script);
    if line > 0 {
        let file = if file.is_empty() { script } else { file };
        diagnostic.message = format!("{file}:{line}: {}", diagnostic.message);
        diagnostic = diagnostic.with_context("line", line.to_string());
    }
    AtlasError::coded(diagnostic)
}
