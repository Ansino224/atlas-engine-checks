//! The language-conformance suite (SHC-1): the same cases for every script host, so a project
//! sees one behaviour whatever language it writes.
//!
//! Test support only, behind the feature `conformance`, which no normal build turns on. A case
//! is a set of sources, each written in every language, and one expected outcome. The suite
//! knows a host by its [`Language`] and drives its scripts through [`ScriptHost`], as a run does.
//! What a host cannot do yet is in [`GAPS`] with its limitation and the exact failure: any other
//! failure fails the suite, and so does a listed case that passes.

use std::collections::BTreeSet;

use atlas_core::{line_of, AtlasError, Diagnostic, Result};
use atlas_ecs::{Entity, JobSystem, World, CHUNK_CAPACITY};
use atlas_math::det;
use atlas_reflect::{reflect, Reflect, TypeRegistry, WordDigest};

use crate::{
    ActionState, Bindings, Budgets, EntitySinks, Frame, Language, ScriptFailure, ScriptHost,
};

/// The languages every source is written in, by the extension of its file.
pub const LANGUAGES: [&str; 3] = ["as", "ats", "lua"]; // fixed: the built hosts (SHC-1)
/// The steps one call may run, in the unit of the host.
const STEPS: u64 = 10_000; // fixed: far above what a case needs, small enough to spend at once
/// The length of a tick, in seconds.
const DT: f64 = 0.1; // fixed: not exact in binary, so a wrong order of operations shows
/// What marks the line of a source that fails.
const MARK: &str = "fails here"; // fixed: the comment the sources of the cases carry

/// Where an entity is, and a count.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    /// Metres along x.
    pub x: f64,
    /// Metres along y.
    pub y: f64,
    /// A count the script keeps.
    pub count: i32,
}
reflect!(Place {
    x: f64,
    y: f64,
    count: i32
});

/// How fast an entity moves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drift {
    /// Metres per second along x.
    pub x: f64,
    /// Metres per second along y.
    pub y: f64,
}
reflect!(Drift { x: f64, y: f64 });

/// What a case expects a host to refuse, each with the host's own code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A source that does not parse.
    Syntax,
    /// A write to a component declared only to read.
    ReadOnly,
    /// A call over its step budget.
    Budget,
    /// An integer divided by zero.
    Division,
}

/// The components a script declares, in name order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    /// Those it only reads.
    pub reads: BTreeSet<String>,
    /// Those it writes.
    pub writes: BTreeSet<String>,
}

impl Access {
    /// The access of these component names.
    #[must_use]
    pub fn new(reads: &[&str], writes: &[&str]) -> Self {
        let set = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
        Self {
            reads: set(reads),
            writes: set(writes),
        }
    }
}

/// A script host, as the suite knows it.
#[derive(Clone, Copy, Debug)]
pub struct Conformance {
    /// Its language: the extension is one of [`LANGUAGES`].
    pub language: &'static Language,
    /// The code the host gives each refusal.
    pub code: fn(Refusal) -> &'static str,
}

/// One source of the suite: `<name>.<language>`.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    /// The name of its file.
    pub name: &'static str,
    /// Its text.
    pub text: &'static str,
}

macro_rules! sources {
    ($($stem:literal),* $(,)?) => {
        &[$(
            Source {
                name: concat!($stem, ".as"),
                text: include_str!(concat!("../tests/samples/conformance/", $stem, ".as")),
            },
            Source {
                name: concat!($stem, ".ats"),
                text: include_str!(concat!("../tests/samples/conformance/", $stem, ".ats")),
            },
            Source {
                name: concat!($stem, ".lua"),
                text: include_str!(concat!("../tests/samples/conformance/", $stem, ".lua")),
            },
        )*]
    };
}

/// Every source of the folder `tests/samples/conformance`.
pub const SOURCES: &[Source] = sources![
    "counter",
    "counter_broken",
    "counter_next",
    "drift",
    "endless",
    "read_only",
    "runtime_error",
    "wave",
    "words",
]; // fixed: the files of the folder

/// A case of the suite.
#[derive(Clone, Copy, Debug)]
pub struct Case {
    /// Its name: what a host does.
    pub name: &'static str,
    /// The sources it runs, without their extension.
    pub sources: &'static [&'static str],
    /// What it checks.
    check: Check,
}

/// The check of a case.
#[derive(Clone, Copy, Debug)]
enum Check {
    Access,
    Syntax,
    Moves,
    ReadOnly,
    Budget,
    RuntimeError,
    RuntimeLine,
    ReloadKeeps,
    ReloadRollsBack,
    Threads,
    Words,
}

const fn case(name: &'static str, sources: &'static [&'static str], check: Check) -> Case {
    Case {
        name,
        sources,
        check,
    }
}

/// Every case, in the order the suite runs them.
pub const CASES: [Case; 11] = [
    case("loads_and_declares_its_access", &["drift"], Check::Access),
    case(
        "a_syntax_error_names_its_file_and_line",
        &["counter_broken"],
        Check::Syntax,
    ),
    case("moves_an_entity", &["drift"], Check::Moves),
    case(
        "a_write_to_a_read_only_component_is_refused",
        &["read_only"],
        Check::ReadOnly,
    ),
    case("the_step_budget_stops_a_loop", &["endless"], Check::Budget),
    case(
        "a_runtime_error_is_a_failure_of_its_entity",
        &["runtime_error"],
        Check::RuntimeError,
    ),
    case(
        "a_runtime_error_names_its_line",
        &["runtime_error"],
        Check::RuntimeLine,
    ),
    case(
        "reload_keeps_a_field",
        &["counter", "counter_next"],
        Check::ReloadKeeps,
    ),
    case(
        "a_refused_reload_rolls_back",
        &["counter", "counter_broken"],
        Check::ReloadRollsBack,
    ),
    case("same_world_on_1_and_4_threads", &["wave"], Check::Threads),
    case("builds_and_reads_a_text", &["words"], Check::Words),
]; // fixed: the contract every host keeps

/// A case a host does not pass yet.
#[derive(Clone, Copy, Debug)]
pub struct Gap {
    /// The language of the host.
    pub language: &'static str,
    /// The name of the case.
    pub case: &'static str,
    /// The limitation that says why, in `docs/limitations`.
    pub limitation: &'static str,
    /// The failure of the case, word for word: another one is not this gap.
    pub because: &'static str,
}

/// The cases a host does not pass yet.
pub const GAPS: &[Gap] = &[
    Gap {
        language: "lua",
        case: "reload_keeps_a_field",
        limitation: "L-script-lua-11",
        because: "after the reload the count is 100, not 400",
    },
    Gap {
        language: "ats",
        case: "same_world_on_1_and_4_threads",
        limitation: "L-script-ats-02",
        because: "refused: ATL-ATS-0033: An angle is not built yet: package ATS-4 brings it",
    },
    Gap {
        language: "ats",
        case: "builds_and_reads_a_text",
        limitation: "L-script-ats-02",
        because: "refused: ATL-ATS-0041: A `text` has no `length`",
    },
]; // fixed: true for today's hosts; the suite fails when it is not

/// What a run of the suite found.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// The cases that passed.
    pub passed: Vec<&'static str>,
    /// The cases that failed as [`GAPS`] says.
    pub gaps: Vec<&'static str>,
    /// Everything else, one line each: the suite passes when there is none.
    pub failures: Vec<String>,
}

/// A check that failed, in words.
type Checked<T = ()> = std::result::Result<T, String>;

/// Runs every case on `host`.
pub fn run_suite(host: &Conformance) -> Report {
    run_cases(host, SOURCES, GAPS)
}

/// [`run_suite`] with these `sources` and `gaps`, to test the suite itself.
pub fn run_cases(host: &Conformance, sources: &[Source], gaps: &[Gap]) -> Report {
    let language = host.language.extension;
    let mut report = Report::default();
    for gap in gaps.iter().filter(|g| g.language == language) {
        if !CASES.iter().any(|c| c.name == gap.case) {
            let (case, id) = (gap.case, gap.limitation);
            let line = format!("{language}: the gap {id} names {case}, which is not a case");
            report.failures.push(line);
        }
    }
    for case in &CASES {
        let gap = gaps
            .iter()
            .find(|g| g.language == language && g.case == case.name);
        let outcome = twins(case, sources).and_then(|()| {
            let stage = Stage::new(host, case, sources)?;
            stage.check(case.check)
        });
        match (outcome, gap) {
            (Ok(()), None) => report.passed.push(case.name),
            (Err(why), Some(gap)) if why == gap.because => report.gaps.push(case.name),
            (Ok(()), Some(gap)) => report.failures.push(format!(
                "{language}: {} passes: take it out of the gaps and close {}",
                case.name, gap.limitation
            )),
            (Err(why), _) => report
                .failures
                .push(format!("{language}: {}: {why}", case.name)),
        }
    }
    report
}

/// Whether every source of `case` is there in every language.
fn twins(case: &Case, sources: &[Source]) -> Checked {
    let missing: Vec<String> = case
        .sources
        .iter()
        .flat_map(|stem| LANGUAGES.map(|language| format!("{stem}.{language}")))
        .filter(|name| !sources.iter().any(|s| s.name == name))
        .collect();
    ensure(missing.is_empty(), || {
        format!("a case has a source in each language: {missing:?} missing")
    })
}

fn ensure(holds: bool, why: impl FnOnce() -> String) -> Checked {
    if holds {
        Ok(())
    } else {
        Err(why())
    }
}

/// `what` is `expected`, or the words that say it is not.
fn same<T: PartialEq + std::fmt::Debug>(what: &str, found: &T, expected: &T) -> Checked {
    ensure(found == expected, || {
        format!("{what} is {found:?}, not {expected:?}")
    })
}

fn told(error: &AtlasError) -> String {
    format!("refused: {error}")
}

/// The registry of the components of the suite.
///
/// # Errors
/// The refusals of the registry (none).
pub fn types() -> Result<TypeRegistry> {
    let mut types = TypeRegistry::new();
    types.register_component::<Place>()?;
    types.register_component::<Drift>()?;
    Ok(types)
}

fn at_rest(_: &str) -> ActionState {
    ActionState::default()
}

/// What `diagnostic` says of `key`, in its context or its arguments.
fn said(diagnostic: &Diagnostic, key: &str) -> Option<String> {
    let mut all = diagnostic.context.iter().chain(&diagnostic.args);
    all.find(|(k, _)| k == key).map(|(_, v)| v.clone())
}

/// The file and the line (from 1) `error` names in the source `text`.
fn place_of(error: &AtlasError, text: &str) -> (Option<String>, Option<usize>) {
    let d = error.to_diagnostic();
    if let Some(span) = &d.span {
        return (Some(span.file.clone()), Some(line_of(text, span.start).0));
    }
    let line = said(&d, "line").and_then(|l| l.parse().ok());
    (said(&d, "script"), line)
}

/// The line of `text` that carries [`MARK`].
fn marked(text: &str) -> Option<usize> {
    text.lines().position(|l| l.contains(MARK)).map(|i| i + 1)
}

/// The digest of every entity's values, in entity order.
fn digest(world: &World, types: &TypeRegistry) -> u64 {
    let mut entities: Vec<Entity> = world.iter_entities().collect();
    entities.sort_unstable();
    let mut digest = WordDigest::new(0);
    for entity in entities {
        digest.word(u64::from(entity.index()));
        types.for_each_component(world, entity, |_, value: &dyn Reflect| {
            value.visit(&mut digest);
        });
    }
    digest.finish()
}

fn count(world: &World, entity: Entity) -> i32 {
    world.get::<Place>(entity).map_or(-1, |p| p.count)
}

/// The one failure of `failures`, which must be of `entity`.
fn only(failures: &[ScriptFailure], entity: Entity) -> Checked<&AtlasError> {
    match failures {
        [one] if one.entity == Some(entity) => Ok(&one.error),
        _ => Err(format!("expected one failure, of {entity:?}: {failures:?}")),
    }
}

/// A case on a host: its sources in the host's language and what a run needs.
struct Stage<'a> {
    host: &'a Conformance,
    /// The file name and the text of each source of the case, in its order.
    files: Vec<(String, &'static str)>,
    types: TypeRegistry,
    bindings: Bindings,
    jobs: JobSystem,
}

impl<'a> Stage<'a> {
    fn new(host: &'a Conformance, case: &Case, sources: &[Source]) -> Checked<Self> {
        let files = case
            .sources
            .iter()
            .map(|stem| {
                let name = format!("{stem}.{}", host.language.extension);
                let source = sources.iter().find(|s| s.name == name);
                let source = source.ok_or_else(|| format!("{name} is missing"))?;
                Ok((name, source.text))
            })
            .collect::<Checked<Vec<_>>>()?;
        let types = types().map_err(|e| told(&e))?;
        let bindings = Bindings::from_registry(&types);
        Ok(Self {
            host,
            files,
            types,
            bindings,
            jobs: JobSystem::new(1).map_err(|e| told(&e))?,
        })
    }

    fn check(&self, check: Check) -> Checked {
        match check {
            Check::Access => self.access(),
            Check::Syntax => self.syntax(),
            Check::Moves => self.moves(),
            Check::ReadOnly => self.read_only(),
            Check::Budget => self.budget(),
            Check::RuntimeError => self.runtime_error(),
            Check::RuntimeLine => self.runtime_line(),
            Check::ReloadKeeps => self.reload_keeps(),
            Check::ReloadRollsBack => self.reload_rolls_back(),
            Check::Threads => self.threads(),
            Check::Words => self.words(),
        }
    }

    /// The source `at` of the case.
    fn file(&self, at: usize) -> Checked<(&str, &'static str)> {
        let file = self.files.get(at);
        let (name, text) = file.ok_or_else(|| format!("the case has no source {at}"))?;
        Ok((name, text))
    }

    fn try_load(&self) -> Checked<Result<Box<dyn ScriptHost>>> {
        let (name, text) = self.file(0)?;
        let budgets = Budgets {
            steps: Some(STEPS),
            ..Budgets::default()
        };
        let load = self.host.language.load;
        Ok(load(name, text, &self.bindings, &budgets))
    }

    /// The script made again from the new `text` of its file, as a live reload does.
    fn reload(&self, old: &dyn ScriptHost, text: &str) -> Result<Box<dyn ScriptHost>> {
        let load = self.host.language.load;
        let mut new = load(old.file(), text, &self.bindings, &old.budgets())?;
        new.take_over(old)?;
        Ok(new)
    }

    fn load(&self) -> Checked<Box<dyn ScriptHost>> {
        self.try_load()?.map_err(|e| told(&e))
    }

    fn tick(
        &self,
        script: &mut dyn ScriptHost,
        jobs: &JobSystem,
        world: &mut World,
    ) -> Vec<ScriptFailure> {
        let frame = Frame {
            dt: DT,
            actions: &at_rest,
            screens: None,
            sounds: None,
            saves: None,
        };
        let sinks = EntitySinks::default();
        let failures = script.run_tick(jobs, world, &self.types, &frame, sinks);
        world.advance_tick();
        failures
    }

    /// Runs one tick that must not fail.
    fn step(&self, script: &mut dyn ScriptHost, world: &mut World) -> Checked {
        let failures = self.tick(script, &self.jobs, world);
        ensure(failures.is_empty(), || {
            format!("a call failed: {failures:?}")
        })
    }

    /// Whether `error` has the host's code for `refusal`.
    fn coded(&self, error: &AtlasError, refusal: Refusal) -> Checked {
        let code = error.to_diagnostic().code.to_string();
        same("the code", &code.as_str(), &(self.host.code)(refusal))
    }

    /// Whether the refusal `error` of `text` is a syntax error at its marked line.
    fn refused_at_mark(&self, error: &AtlasError, file: &str, text: &str) -> Checked {
        self.coded(error, Refusal::Syntax)?;
        let (named, line) = place_of(error, text);
        same("the file", &named.as_deref(), &Some(file))?;
        same("the line", &line, &marked(text))
    }

    fn access(&self) -> Checked {
        let script = self.load()?;
        let access = Access::new(&script.reads(), &script.writes());
        same("the access", &access, &Access::new(&["Drift"], &["Place"]))
    }

    fn syntax(&self) -> Checked {
        let (name, text) = self.file(0)?;
        match self.try_load()? {
            Ok(_) => Err("a source that does not parse was loaded".to_owned()),
            Err(error) => self.refused_at_mark(&error, name, text),
        }
    }

    fn moves(&self) -> Checked {
        let mut script = self.load()?;
        let mut world = World::new();
        let start = Place {
            x: 1.0,
            y: -2.0,
            count: 4,
        };
        let drift = Drift { x: 3.0, y: 0.7 };
        let moving = world.spawn((start, drift)).map_err(|e| told(&e))?;
        let still = world.spawn((start,)).map_err(|e| told(&e))?;
        self.step(&mut *script, &mut world)?;
        let moved = Place {
            x: 1.0 + 3.0 * DT,
            y: -2.0 + 0.7 * DT,
            count: 5,
        };
        same("its place", &world.get::<Place>(moving), &Some(&moved))?;
        same("its drift", &world.get::<Drift>(moving), &Some(&drift))?;
        same(
            "the place of one without a drift",
            &world.get::<Place>(still),
            &Some(&start),
        )
    }

    /// A host may refuse the write when it loads the script or when the call makes it.
    fn read_only(&self) -> Checked {
        let mut world = World::new();
        let row = (Place::default(), Drift::default());
        let entity = world.spawn(row).map_err(|e| told(&e))?;
        match self.try_load()? {
            Err(error) => self.coded(&error, Refusal::ReadOnly)?,
            Ok(mut script) => {
                let failures = self.tick(&mut *script, &self.jobs, &mut world);
                self.coded(only(&failures, entity)?, Refusal::ReadOnly)?;
            }
        }
        same("its drift", &world.get::<Drift>(entity), &Some(&row.1))?;
        same("its place", &world.get::<Place>(entity), &Some(&row.0))
    }

    fn budget(&self) -> Checked {
        let mut script = self.load()?;
        let mut world = World::new();
        let mut spawn = |x| {
            let row = (Place::default(), Drift { x, y: 0.0 });
            world.spawn(row).map_err(|e| told(&e))
        };
        let (endless, next) = (spawn(-1.0)?, spawn(1.0)?);
        // Twice: the budget is one of each call, and a stopped call leaves the script usable.
        for calls in 1..=2 {
            let failures = self.tick(&mut *script, &self.jobs, &mut world);
            let error = only(&failures, endless)?;
            self.coded(error, Refusal::Budget)?;
            let limit = said(&error.to_diagnostic(), "limit");
            same("the budget it names", &limit, &Some(STEPS.to_string()))?;
            same("the count of a stopped call", &count(&world, endless), &0)?;
            same("the count of the next entity", &count(&world, next), &calls)?;
        }
        Ok(())
    }

    /// Runs `runtime_error` over an entity whose call divides by zero and one after it; gives
    /// the failure.
    fn divide(&self) -> Checked<AtlasError> {
        let mut script = self.load()?;
        let mut world = World::new();
        let mut spawn = |count| {
            let place = Place {
                count,
                ..Place::default()
            };
            world.spawn((place,)).map_err(|e| told(&e))
        };
        let (zero, two) = (spawn(0)?, spawn(2)?);
        let mut failures = self.tick(&mut *script, &self.jobs, &mut world);
        only(&failures, zero)?;
        same(
            "the place after a failed call",
            &world.get::<Place>(zero),
            &Some(&Place::default()),
        )?;
        same("the count of the next entity", &count(&world, two), &5)?;
        let failure = failures.pop().ok_or("the failure is gone")?;
        Ok(failure.error)
    }

    fn runtime_error(&self) -> Checked {
        let (name, text) = self.file(0)?;
        let error = self.divide()?;
        self.coded(&error, Refusal::Division)?;
        let (file, _) = place_of(&error, text);
        same("the file", &file.as_deref(), &Some(name))
    }

    fn runtime_line(&self) -> Checked {
        let (_, text) = self.file(0)?;
        let (_, line) = place_of(&self.divide()?, text);
        ensure(line.is_some(), || "the failure names no line".to_owned())?;
        same("the line", &line, &marked(text))
    }

    /// The counter after three ticks over one entity.
    fn counted(&self) -> Checked<(Box<dyn ScriptHost>, World, Entity)> {
        let mut script = self.load()?;
        let mut world = World::new();
        let entity = world.spawn((Place::default(),)).map_err(|e| told(&e))?;
        for _ in 0..3 {
            self.step(&mut *script, &mut world)?;
        }
        same("the count", &count(&world, entity), &3)?;
        Ok((script, world, entity))
    }

    /// A text a script keeps, whose length and places are bytes.
    fn words(&self) -> Checked {
        let mut script = self.load()?;
        let mut world = World::new();
        let entity = world.spawn((Place::default(),)).map_err(|e| told(&e))?;
        // Two bytes, then `0;`, then `431;`.
        for expected in [431, 831] {
            self.step(&mut *script, &mut world)?;
            same("the count", &count(&world, entity), &expected)?;
        }
        Ok(())
    }

    fn reload_keeps(&self) -> Checked {
        let (old, mut world, entity) = self.counted()?;
        let (_, text) = self.file(1)?;
        let new = self.reload(&*old, text);
        let mut new = new.map_err(|e| told(&e))?;
        self.step(&mut *new, &mut world)?;
        same("after the reload the count", &count(&world, entity), &400)
    }

    fn reload_rolls_back(&self) -> Checked {
        let (mut old, mut world, entity) = self.counted()?;
        // The refusal names the file of the script, not a file of its own.
        let ((name, _), (_, text)) = (self.file(0)?, self.file(1)?);
        match self.reload(&*old, text) {
            Ok(_) => return Err("a source that does not parse was reloaded".to_owned()),
            Err(error) => self.refused_at_mark(&error, name, text)?,
        }
        self.step(&mut *old, &mut world)?;
        same("after the refusal the count", &count(&world, entity), &4)
    }

    /// Three ticks over several chunks: the world the same numbers give in Rust.
    fn threads(&self) -> Checked {
        const TICKS: usize = 3; // fixed: enough for the ticks to build on each other
        let crowd = || -> Checked<(World, Vec<Entity>)> {
            let mut world = World::new();
            let rows = (0..2 * CHUNK_CAPACITY + 7).map(|i| {
                let i = i as f64;
                let place = Place {
                    x: i * 0.37 - 400.0,
                    ..Place::default()
                };
                let y = 1.0 + i / 64.0;
                (place, Drift { x: i * 0.013, y })
            });
            let entities = world.spawn_batch(rows).map_err(|e| told(&e))?;
            Ok((world, entities))
        };
        let (mut native, entities) = crowd()?;
        for entity in entities {
            let drift = native.get::<Drift>(entity).copied().unwrap_or_default();
            let Some(p) = native.get_mut::<Place>(entity) else {
                return Err(format!("{entity:?} is gone"));
            };
            for _ in 0..TICKS {
                p.x += drift.x * DT;
                p.y = det::sin(p.x) * drift.y;
                p.count += 1;
            }
        }
        let expected = digest(&native, &self.types);
        for threads in [1, 4] {
            let jobs = JobSystem::new(threads).map_err(|e| told(&e))?;
            let (mut script, (mut world, _)) = (self.load()?, crowd()?);
            for _ in 0..TICKS {
                let failures = self.tick(&mut *script, &jobs, &mut world);
                ensure(failures.is_empty(), || {
                    format!("a call failed: {failures:?}")
                })?;
            }
            let found = digest(&world, &self.types);
            same(
                &format!("the world on {threads} threads"),
                &found,
                &expected,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn every_source_of_the_folder_is_in_the_suite_and_used() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples/conformance");
        let on_disk: BTreeSet<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect();
        let listed: BTreeSet<String> = SOURCES.iter().map(|s| s.name.to_owned()).collect();
        assert_eq!(on_disk, listed);
        let used: BTreeSet<String> = CASES
            .iter()
            .flat_map(|c| c.sources)
            .flat_map(|s| LANGUAGES.map(|language| format!("{s}.{language}")))
            .collect();
        assert_eq!(used, listed);
    }
}
