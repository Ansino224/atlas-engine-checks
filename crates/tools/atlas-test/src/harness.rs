//! The headless runner of scenarios: a project loaded through `atlas_runtime::run_project` with
//! the project's own setup, its input given by the scenario's input steps (as a recording, so
//! the ticks see exactly the scripted actions), run tick by tick as fast as it can.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use atlas_core::{err, AtlasError};
use atlas_project::MAX_RATE_HZ;
use atlas_reflect::{Describe, Reflect, TypeRegistry, Value};
use atlas_runtime::capture::{adapter_key, is_no_adapter, Adapter, Capturer, Gpu};
use atlas_runtime::project::{Project, ProjectRun};
use atlas_scene::{engine_components, ComponentSink};

use crate::check::{check_value, shown};
use crate::errors::{
    BLESS_REASON, CHECK_FAILED, PICTURE_DIFFERS, PICTURE_MISSING, QUERY_FAILED, REPLAY_DIVERGED,
    RUN_SETTINGS, TEST_IO,
};
use crate::picture::{bless_picture, check_picture, Capture};
use crate::replay_step::{golden_step, GoldenStep, Tracer};
use crate::report::{Case, Report, Status};
use crate::scenario::{Scenario, StepKind, Subject, SCENARIO_SUFFIX};
use crate::state::{read_field, Readable};

/// A registration of a component whose fields tests may read.
type Registration = fn(&mut TypeRegistry) -> atlas_core::Result<()>;

/// The folder of a project's tests.
const TESTS_DIR: &str = "tests"; // fixed: where `atlas test` looks for scenarios

/// Where the pictures of a mismatch go when the options name no folder: under the project's own
/// working folder, which its version control ignores.
const IMAGES_FOLDER: &str = ".atlas/test-images"; // fixed: never among the references

/// Where each scenario run keeps its save slots, one folder per case and thread count, emptied
/// before the run: under the project's working folder, never the project's own saves.
const SAVES_FOLDER: &str = ".atlas/test-saves"; // fixed: apart from `.atlas/saves`, which a person's play fills

/// How a run treats golden replays and which scenarios it runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Record every golden replay and picture again instead of comparing with it.
    pub bless: bool,
    /// Run only the scenarios whose name or file contains this text.
    pub filter: Option<String>,
    /// Why the goldens are recorded again (kept in each golden file; a picture needs one).
    pub reason: Option<String>,
    /// The device the pictures are drawn on (the software adapter unless asked otherwise).
    pub adapter: Adapter,
    /// Where the pictures of a mismatch are written (`.atlas/test-images` of the project when
    /// `None`); `atlas test` gives the folder of its report.
    pub images: Option<PathBuf>,
}

impl Options {
    /// The options `atlas test` passes to a native project's `cargo test`: `ATLAS_TEST_BLESS`
    /// (`1` or `true`), `ATLAS_TEST_FILTER`, `ATLAS_TEST_REASON`,
    /// `ATLAS_TEST_ADAPTER` (`software` or `card`) and `ATLAS_TEST_IMAGES` (a folder).
    #[must_use]
    pub fn from_env() -> Self {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        Self {
            bless: matches!(var("ATLAS_TEST_BLESS").as_deref(), Some("1" | "true")),
            filter: var("ATLAS_TEST_FILTER"),
            reason: var("ATLAS_TEST_REASON"),
            adapter: var("ATLAS_TEST_ADAPTER")
                .and_then(|word| Adapter::parse(&word).ok())
                .unwrap_or_default(),
            images: var("ATLAS_TEST_IMAGES").map(PathBuf::from),
        }
    }
}

/// Why a case stopped.
pub(crate) enum Stop {
    /// A check, a query or a golden replay failed.
    Failed(AtlasError),
    /// The case could not run.
    Error(AtlasError),
}

/// The state hash of a run after each tick (`ProjectRun::state_hash`: the world, and what a save
/// keeps beside it), compared with the first run of the scenario at another thread count.
#[derive(Default)]
pub(crate) struct States {
    /// The hashes of the first run, once it ended.
    first: Option<Vec<u64>>,
    /// The hashes of this run.
    taken: Vec<u64>,
}

impl States {
    /// Takes the state hash of the run after a tick of `case`.
    fn take(&mut self, hash: u64, case: &Case) -> Result<(), Stop> {
        let first = self.first.as_ref().and_then(|f| f.get(self.taken.len()));
        self.taken.push(hash);
        match first {
            Some(first) if *first != hash => Err(Stop::Failed(err!(
                REPLAY_DIVERGED,
                file = case.name,
                tick = case.ticks,
                field = "the state hash",
                entity = "the run",
                actual = format!("{hash:016x}"),
                expected = format!("{first:016x} (the first thread count)")
            ))),
            _ => Ok(()),
        }
    }

    /// The run ended: the next one is compared with the first.
    fn next(&mut self) {
        let taken = std::mem::take(&mut self.taken);
        self.first.get_or_insert(taken);
    }
}

/// What looks at a run after every tick.
pub(crate) struct Watch<'a> {
    /// The fields the scenario traces.
    pub(crate) trace: Option<Tracer<'a>>,
    /// The state, when the scenario runs at more than one thread count.
    pub(crate) states: Option<&'a mut States>,
}

/// Registers the engine's components, keeping the first error.
struct Register<'a>(&'a mut TypeRegistry, atlas_core::Result<()>);

impl ComponentSink for Register<'_> {
    fn component<T: Describe + Default + Reflect>(&mut self) {
        let registered = self.0.register_component::<T>();
        if self.1.is_ok() {
            self.1 = registered;
        }
    }
}

/// The runner: the project's setup (its components and systems) and the components whose
/// fields scenarios may read.
pub struct Harness {
    setup: Box<dyn Fn(&mut Project)>,
    components: Vec<(&'static str, Registration)>,
    open: Box<dyn Fn(Adapter) -> atlas_core::Result<Gpu>>,
    /// The device of the pictures, kept from the first picture on.
    gpu: RefCell<Option<(Adapter, Arc<Gpu>)>>,
}

impl std::fmt::Debug for Harness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Harness")
            .field("components", &self.components.len())
            .finish_non_exhaustive()
    }
}

/// The name of a case from its file: the file name without `.scenario.atl`.
fn stem(file: &str) -> String {
    let name = file.rsplit('/').next().unwrap_or(file);
    name.strip_suffix(SCENARIO_SUFFIX)
        .unwrap_or(name)
        .to_owned()
}

/// The scenario files under `dir`, relative to `root` with forward slashes, sorted.
fn scenario_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            scenario_files(root, &path, out)?;
        } else {
            let relative = path.strip_prefix(root).unwrap_or(&path);
            let relative = relative.to_string_lossy().replace('\\', "/");
            if relative.ends_with(SCENARIO_SUFFIX) {
                out.push(relative);
            }
        }
    }
    out.sort();
    Ok(())
}

impl Harness {
    /// The runner of a data project: no project code.
    #[must_use]
    pub fn data() -> Self {
        Self::new(|_| {})
    }

    /// The runner of a project whose `setup` registers its components and systems (the same
    /// function its `main` passes to `project_main`).
    #[must_use]
    pub fn new(setup: impl Fn(&mut Project) + 'static) -> Self {
        Self {
            setup: Box::new(setup),
            components: Vec::new(),
            open: Box::new(Adapter::open),
            gpu: RefCell::new(None),
        }
    }

    /// Lets scenarios read the fields of `T` (`<Name>.<field>`) and golden steps compare them. The
    /// engine's own components are read without it; with it, golden steps compare theirs too.
    #[must_use]
    pub fn component<T: Describe + Default>(mut self) -> Self {
        self.components
            .push((T::type_info().name, TypeRegistry::register_component::<T>));
        self
    }

    /// Opens the device of the pictures with `open` (instead of [`Adapter::open`]): a test shares
    /// one device.
    #[must_use]
    pub fn graphics(mut self, open: impl Fn(Adapter) -> atlas_core::Result<Gpu> + 'static) -> Self {
        self.open = Box::new(open);
        self
    }

    /// The device of the pictures on `adapter`, opened by the first picture.
    fn device(&self, adapter: Adapter) -> atlas_core::Result<Arc<Gpu>> {
        let mut kept = self.gpu.borrow_mut();
        if let Some((_, gpu)) = kept.as_ref().filter(|(of, _)| *of == adapter) {
            return Ok(Arc::clone(gpu));
        }
        let gpu = Arc::new((self.open)(adapter)?);
        *kept = Some((adapter, Arc::clone(&gpu)));
        Ok(gpu)
    }

    /// Runs one scenario on the project in `dir` (`file` names it in the report).
    #[must_use]
    pub fn run(&self, dir: &Path, file: &str, scenario: &Scenario, options: &Options) -> Case {
        let mut case = Case {
            name: scenario.name.clone().unwrap_or_else(|| stem(file)),
            file: file.to_owned(),
            status: Status::Passed,
            message: None,
            ticks: 0,
            log: Vec::new(),
        };
        let (threads, stop) = match self.execute_counts(dir, scenario, options, &mut case) {
            Ok(()) => return case,
            Err(stopped) => stopped,
        };
        let (status, error) = match stop {
            Stop::Failed(error) => (Status::Failed, error),
            Stop::Error(error) => (Status::Error, error),
        };
        case.status = status;
        case.message = Some(match threads {
            Some(threads) => format!("threads {threads}: {error}"),
            None => error.to_string(),
        });
        case
    }

    /// Runs one scenario on the project in `dir` and returns its log (with the notice of every
    /// picture that could not be compared: `ATL-TEST-0010`, `ATL-TEST-0011`), or the error of the step
    /// that stopped it (the form a Rust test uses with `?`).
    ///
    /// # Errors
    /// The coded error of the failing step (`ATL-TEST-0002` to `0009`, `0012`), or of a project that
    /// cannot run.
    pub fn check(
        &self,
        dir: &Path,
        scenario: &Scenario,
        options: &Options,
    ) -> atlas_core::Result<Vec<String>> {
        let mut case = Case {
            name: scenario.name.clone().unwrap_or_default(),
            file: String::new(),
            status: Status::Passed,
            message: None,
            ticks: 0,
            log: Vec::new(),
        };
        match self.execute_counts(dir, scenario, options, &mut case) {
            Ok(()) => Ok(case.log),
            Err((_, Stop::Failed(error) | Stop::Error(error))) => Err(error),
        }
    }

    /// Runs every scenario under `<dir>/tests` (files ending `.scenario.atl`, sorted by path).
    #[must_use]
    pub fn run_folder(&self, dir: &Path, options: &Options) -> Report {
        let mut files = Vec::new();
        let tests = dir.join(TESTS_DIR);
        let mut report = Report::default();
        let broken = |file: &str, error: AtlasError| Case {
            name: stem(file),
            file: file.to_owned(),
            status: Status::Error,
            message: Some(error.to_string()),
            ticks: 0,
            log: Vec::new(),
        };
        if let Err(e) = scenario_files(dir, &tests, &mut files) {
            let error = err!(TEST_IO, action = "list", path = tests.display(), reason = e);
            report.cases.push(broken(TESTS_DIR, error));
            return report;
        }
        let wanted = |text: &str| {
            options
                .filter
                .as_ref()
                .is_none_or(|f| text.contains(f.as_str()))
        };
        for file in files {
            let text = match std::fs::read_to_string(dir.join(&file)) {
                Ok(text) => text,
                Err(e) => {
                    let error = err!(TEST_IO, action = "read", path = file, reason = e);
                    report.cases.push(broken(&file, error));
                    continue;
                }
            };
            match Scenario::from_atl(&file, &text) {
                Ok(scenario) => {
                    let name = scenario.name.clone().unwrap_or_else(|| stem(&file));
                    if wanted(&file) || wanted(&name) {
                        report.cases.push(self.run(dir, &file, &scenario, options));
                    }
                }
                Err(error) if wanted(&file) => report.cases.push(broken(&file, error)),
                Err(_) => {}
            }
        }
        report
    }

    /// The registry of the readable components and the names of those the harness registers.
    fn readable(&self) -> atlas_core::Result<(TypeRegistry, Vec<&'static str>)> {
        let mut registry = TypeRegistry::default();
        let mut engine = Register(&mut registry, Ok(()));
        engine_components(&mut engine);
        engine.1?;
        for (_, register) in &self.components {
            register(&mut registry)?;
        }
        Ok((registry, self.components.iter().map(|(n, _)| *n).collect()))
    }

    /// Runs the case once per thread count of the scenario (once at the run's own count when it
    /// names none), each run from the start with the log line `threads <n>`; a golden replay is
    /// recorded by the first run and compared by the others. The error names the count.
    fn execute_counts(
        &self,
        dir: &Path,
        scenario: &Scenario,
        options: &Options,
        case: &mut Case,
    ) -> Result<(), (Option<usize>, Stop)> {
        if scenario.threads.is_empty() {
            return self
                .execute(dir, scenario, options, (None, None), case)
                .map_err(|stop| (None, stop));
        }
        let mut options = options.clone();
        let mut states = States::default();
        for &threads in &scenario.threads {
            case.log.push(format!("threads {threads}"));
            case.ticks = 0;
            let at = (Some(threads), Some(&mut states));
            self.execute(dir, scenario, &options, at, case)
                .map_err(|stop| (Some(threads), stop))?;
            states.next();
            options.bless = false;
        }
        Ok(())
    }

    fn execute(
        &self,
        dir: &Path,
        scenario: &Scenario,
        options: &Options,
        (threads, states): (Option<usize>, Option<&mut States>),
        case: &mut Case,
    ) -> Result<(), Stop> {
        run_settings(scenario)?;
        let mut shots = Shots::of(dir, scenario, options, &case.name)?;
        let tick = scenario.total_ticks();
        let (registry, names) = self.readable().map_err(Stop::Error)?;
        let readable = Readable {
            registry: &registry,
            names: &names,
        };
        let saves = no_saves(dir, &case.name, threads)?;
        let mut run = atlas_runtime::run_project(dir, |p| {
            (self.setup)(p);
            if let Some(threads) = threads {
                p.threads(threads);
            }
            p.saves_folder(saves);
            p.run_at(scenario.seed, scenario.rate_hz);
        })
        .map_err(Stop::Error)?;
        let at = run.values();
        let recording = scenario
            .recording_at(at.seed, at.rate_hz)
            .map_err(Stop::Error)?;
        run.replay(&recording).map_err(Stop::Error)?;
        let name = case.name.clone();
        let trace = scenario
            .trace
            .as_ref()
            .map(|t| Tracer::open(dir, t, &name, tick, &readable, options))
            .transpose()?;
        let mut watch = Watch { trace, states };
        let mut queries: BTreeMap<String, Value> = BTreeMap::new();
        for (index, step) in scenario.steps.iter().enumerate() {
            let label = step.label(index);
            let query_failed = |what: String, reason: String, tick: u64| {
                Stop::Failed(err!(
                    QUERY_FAILED,
                    step = label,
                    tick = tick,
                    what = what,
                    reason = reason
                ))
            };
            match &step.kind {
                StepKind::Input { .. } => {}
                StepKind::Capture(capture) => shots.take(self, &run, capture, case)?,
                StepKind::Wait { ticks } => advance(&mut run, *ticks, case, &mut watch)?,
                StepKind::Log { text } => case.log.push(text.clone()),
                StepKind::Query { target, name } => {
                    let value = read_field(&mut run, &readable, target).map_err(|reason| {
                        query_failed(describe(&target.field, &target.entity), reason, case.ticks)
                    })?;
                    case.log.push(format!("{name} = {}", shown(&value)));
                    queries.insert(name.clone(), value);
                }
                StepKind::Check {
                    subject,
                    equals,
                    within,
                } => {
                    let (what, actual) = match subject {
                        Subject::Query(name) => {
                            let what = format!("the query `{name}`");
                            let value = queries.get(name).cloned().ok_or_else(|| {
                                let reason = "no earlier query step has this name".to_owned();
                                query_failed(what.clone(), reason, case.ticks)
                            })?;
                            (what, value)
                        }
                        Subject::Field(target) => {
                            let what = describe(&target.field, &target.entity);
                            let value = read_field(&mut run, &readable, target)
                                .map_err(|r| query_failed(what.clone(), r, case.ticks))?;
                            (what, value)
                        }
                    };
                    compare(&label, case.ticks, &what, &actual, equals, *within)?;
                }
                StepKind::Golden { file, ticks, every } => golden_step(
                    &mut run,
                    &readable,
                    GoldenStep {
                        dir,
                        file,
                        ticks: *ticks,
                        every: *every,
                        scenario: &name,
                    },
                    options,
                    case,
                    &mut watch,
                )?,
            }
        }
        match watch.trace {
            Some(trace) => trace.finish(options, case),
            None => Ok(()),
        }
    }
}

/// The pictures of one run of a scenario.
struct Shots<'a> {
    dir: &'a Path,
    options: &'a Options,
    /// Why the references are recorded.
    reason: &'a str,
    /// The run's pictures on its device, the adapter's key and its name.
    capturer: Option<(Capturer, String, String)>,
}

impl<'a> Shots<'a> {
    /// The pictures of a run of `scenario`; a bless of pictures without a reason is refused.
    fn of(
        dir: &'a Path,
        scenario: &Scenario,
        options: &'a Options,
        case: &str,
    ) -> Result<Self, Stop> {
        let is_picture = |s: &crate::scenario::Step| matches!(s.kind, StepKind::Capture(_));
        let reason = options.reason.as_deref().map_or("", str::trim);
        if options.bless && reason.is_empty() && scenario.steps.iter().any(is_picture) {
            return Err(Stop::Error(err!(BLESS_REASON, scenario = case)));
        }
        Ok(Self {
            dir,
            options,
            reason,
            capturer: None,
        })
    }

    /// Takes the picture `capture` of `run` and compares it with its reference, or records it. A
    /// picture with no adapter or no reference leaves its notice in the case, which goes on.
    fn take(
        &mut self,
        harness: &Harness,
        run: &ProjectRun,
        capture: &Capture,
        case: &mut Case,
    ) -> Result<(), Stop> {
        if self.capturer.is_none() {
            match harness.device(self.options.adapter) {
                Ok(gpu) => {
                    let (key, adapter) = (adapter_key(&gpu), gpu.adapter_info().name.clone());
                    let capturer = Capturer::new(run, gpu).map_err(Stop::Error)?;
                    self.capturer = Some((capturer, key, adapter));
                }
                Err(error) if is_no_adapter(&error) => {
                    case.notice(&capture.not_drawn(&error));
                    return Ok(());
                }
                Err(error) => return Err(Stop::Error(error)),
            }
        }
        let Some((capturer, key, adapter)) = self.capturer.as_mut() else {
            return Ok(());
        };
        let [width, height] = capture.size;
        let image = capturer
            .picture(run, (width, height))
            .map_err(Stop::Error)?;
        if self.options.bless {
            let comment = format!(
                "{}: {} at tick {} on {adapter} ({key}), engine {}; {}",
                case.name,
                capture.name,
                capture.tick,
                env!("CARGO_PKG_VERSION"),
                self.reason
            );
            let line = bless_picture(self.dir, capture, key, &image, &comment);
            case.log.push(line.map_err(Stop::Error)?);
            return Ok(());
        }
        let folder = self.dir.join(IMAGES_FOLDER);
        let images = self.options.images.as_deref().unwrap_or(&folder);
        match check_picture(self.dir, capture, key, &image, images) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == PICTURE_MISSING.code => {
                case.notice(&error);
                Ok(())
            }
            Err(error) if error.code() == PICTURE_DIFFERS.code => Err(Stop::Failed(error)),
            Err(error) => Err(Stop::Error(error)),
        }
    }
}

/// The saves folder of a run of the case `name` in `dir`, emptied: each run starts with no save,
/// never the slots of an earlier run or of a person playing.
fn no_saves(dir: &Path, name: &str, threads: Option<usize>) -> Result<PathBuf, Stop> {
    let saves = dir
        .join(SAVES_FOLDER)
        .join(format!("{name}-{}", threads.unwrap_or(0)));
    match std::fs::remove_dir_all(&saves) {
        Ok(()) => Ok(saves),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(saves),
        Err(e) => Err(Stop::Error(AtlasError::Io(e))),
    }
}

/// Refuses a rate no run has; the scenario's seed and rate win over those of the project.
fn run_settings(scenario: &Scenario) -> Result<(), Stop> {
    let Some(rate_hz) = scenario.rate_hz else {
        return Ok(());
    };
    if (1..=MAX_RATE_HZ).contains(&rate_hz) {
        return Ok(());
    }
    Err(Stop::Error(err!(
        RUN_SETTINGS,
        what = "rate",
        asked = rate_hz,
        actual = format!("a rate from 1 to {MAX_RATE_HZ} ticks a second")
    )))
}

/// The check of one value: `ATL-TEST-0002` naming the step, the tick and the difference.
fn compare(
    step: &str,
    tick: u64,
    what: &str,
    actual: &Value,
    expected: &Value,
    within: f64,
) -> Result<(), Stop> {
    check_value(actual, expected, within).map_err(|difference| {
        Stop::Failed(err!(
            CHECK_FAILED,
            step = step,
            tick = tick,
            what = what,
            actual = shown(actual),
            expected = shown(expected),
            within = within,
            difference = difference
        ))
    })
}

/// What a field check names: the field, then the entity in backticks.
pub(crate) fn describe(field: &str, entity: &str) -> String {
    format!("{field} of `{entity}`")
}

/// Runs `ticks` ticks, watching each, and keeps the run's diagnostic lines in the log.
pub(crate) fn advance(
    run: &mut ProjectRun,
    ticks: u64,
    case: &mut Case,
    watch: &mut Watch<'_>,
) -> Result<(), Stop> {
    for _ in 0..ticks {
        run.step().map_err(Stop::Failed)?;
        case.ticks += 1;
        if let Some(trace) = &mut watch.trace {
            trace.tick(run, case.ticks)?;
        }
        if let Some(states) = &mut watch.states {
            states.take(run.state_hash().map_err(Stop::Error)?, case)?;
        }
    }
    let lines = run.diagnostic_lines().map_err(Stop::Failed)?;
    case.log.extend(lines);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_that_depends_on_the_thread_count_fails_at_its_tick() {
        let case = Case {
            name: "walk".to_owned(),
            file: "walk.scenario.atl".to_owned(),
            status: Status::Passed,
            message: None,
            ticks: 2,
            log: Vec::new(),
        };
        let mut states = States::default();
        for hash in [5, 6, 7] {
            assert!(states.take(hash, &case).is_ok(), "nothing to compare with");
        }
        states.next();
        assert!(states.take(5, &case).is_ok());
        let Err(Stop::Failed(error)) = states.take(9, &case) else {
            panic!("the second tick differs");
        };
        let text = error.to_string();
        assert!(text.contains("ATL-TEST-0004"), "{text}");
        assert!(text.contains("tick 2"), "{text}");
        assert!(text.contains("0000000000000009"), "{text}");
        // The first run stays the one to compare with.
        states.next();
        assert!(states.take(5, &case).is_ok());
        assert!(states.take(9, &case).is_err());
    }
}
