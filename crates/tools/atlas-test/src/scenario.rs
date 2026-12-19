//! The scenario document (`//! atlas scenario 1`): a game-level test written as data, so a
//! designer, a scripter or an agent writes it without a build.
//!
//! ```text
//! //! atlas scenario 1
//! {
//!   name: "walker_moves",
//!   tags: ["fast"],
//!   steps: [
//!     { id: "forward", input: { action: "move", value: [0.0, 1.0] } },
//!     { id: "walk", wait: { ticks: 30 } },
//!     { id: "place", query: { entity: "ent_player1", field: "position.z", name: "z" } },
//!     { id: "moved", check: { query: "z", equals: -1.0, within: 0.001 } },
//!     { id: "note", log: { text: "the walker moved one metre" } },
//!     { id: "replay", golden: { file: "tests/replays/walk.atl", ticks: 60, every: 10 } },
//!   ],
//! }
//! ```
//!
//! A step `capture: { name: "jump", tick: 330, size: [320, 180], class: "stable_3d" }` takes a
//! picture of the run at the tick it is reached at (which it states) and compares it with
//! `tests/images/jump.<adapter>.png`; `size` and `class` are optional.
//!
//! Every step is one struct with an optional stable `id` and exactly one kind. Input is given in
//! the project's input actions (a number for a button or an axis, two numbers for a vector), held
//! from the tick the step is reached until another input step changes it. Waits count ticks,
//! never wall time, and the whole scenario is bounded by [`MAX_TICKS`].
//!
//! The optional key `trace` keeps the fields it names through the whole run in a golden replay of
//! its own, every `every` ticks and after the last one:
//!
//! ```text
//! trace: { file: "tests/replays/pose.atl", every: 1, fields: [
//!   { entity: "ent_player1", field: "Animator.pose_hash" },
//! ] },
//! ```

use atlas_core::Result;
use atlas_format::{to_text, Document};
use atlas_reflect::Value;

use crate::check::number;
use crate::picture::{Capture, Class, DEFAULT_SIZE, MAX_SIDE};
use crate::read::{self, invalid, Fields};

/// The version of the scenario format this build reads and writes.
pub const SCENARIO_VERSION: u32 = 1; // fixed: version of the scenario format
/// The document type of a scenario.
pub const SCENARIO_TYPE: &str = "scenario"; // fixed: the header word of the format
/// The end of the name of a scenario file under `tests/`.
pub const SCENARIO_SUFFIX: &str = ".scenario.atl"; // fixed: how the runner finds scenarios
/// The most ticks one scenario may run (an hour and a half at 60 Hz): a scenario cannot hang.
pub const MAX_TICKS: u64 = 324_000; // fixed: the tick limit of a scenario, 90 minutes at 60 Hz
/// The most simulation threads a scenario may ask for.
pub const MAX_THREADS: usize = 64; // fixed: far above any machine the tests run on; a typo is refused

/// The keys of a scenario.
const SCENARIO_KEYS: &[&str] = &[
    "name", "seed", "rate_hz", "tags", "threads", "trace", "steps",
]; // fixed: the format

/// A scenario: optional run settings and the steps.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scenario {
    /// The name in reports; the file name when `None`.
    pub name: Option<String>,
    /// The seed the scenario's run has instead of the project's.
    pub seed: Option<u64>,
    /// The tick rate the scenario expects the run to use (checked the same way).
    pub rate_hz: Option<u32>,
    /// Tags for selection (`fast`, `gameplay`).
    pub tags: Vec<String>,
    /// The simulation thread counts the case runs at, each from the start, all against the same
    /// checks and golden replays (empty: once, at the run's own count). A golden is recorded
    /// with the first count and compared at the others.
    pub threads: Vec<usize>,
    /// The fields compared with a golden replay through the whole run.
    pub trace: Option<Trace>,
    /// The steps, in order.
    pub steps: Vec<Step>,
}

/// One step.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// The stable id of the step (reports name it); `step <n>` when `None`.
    pub id: Option<String>,
    /// What the step does.
    pub kind: StepKind,
}

/// The value of an input step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputValue {
    /// A button or an axis: `0` is at rest, any other value holds it.
    Button(f64),
    /// A two-axis value (`[x, y]`).
    Vector([f64; 2]),
}

/// A field of an entity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// The entity's scene id.
    pub entity: String,
    /// `position`, `position.x` (`y`, `z`) or `<Component>.<field>[.<field>...]`.
    pub field: String,
}

/// The fields a scenario keeps in a golden replay while it runs, whatever its steps do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace {
    /// The golden file, relative to the project folder.
    pub file: String,
    /// Ticks between checkpoints (the last tick has one too).
    pub every: u64,
    /// The fields, at least one.
    pub fields: Vec<Target>,
}

/// What a check compares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    /// The value an earlier query step stored under this name.
    Query(String),
    /// A field read when the check runs.
    Field(Target),
}

/// The kinds of step.
#[derive(Clone, Debug, PartialEq)]
pub enum StepKind {
    /// Holds an action at a value from this tick on.
    Input {
        /// The input action of the project.
        action: String,
        /// Its value.
        value: InputValue,
    },
    /// Runs this many ticks.
    Wait {
        /// Ticks to run.
        ticks: u64,
    },
    /// Reads a field and stores it under a name (and in the log).
    Query {
        /// What to read.
        target: Target,
        /// The name a later check uses.
        name: String,
    },
    /// Compares a value with the expected one.
    Check {
        /// What to compare.
        subject: Subject,
        /// The expected value (numbers are read as floats).
        equals: Value,
        /// The largest difference a number may have (0 compares exactly).
        within: f64,
    },
    /// Writes a line to the case's log.
    Log {
        /// The line.
        text: String,
    },
    /// Runs `ticks` ticks and compares the world every `every` ticks with a recorded golden
    /// replay (or records it with `--bless`).
    Golden {
        /// The golden file, relative to the project folder.
        file: String,
        /// Ticks to run.
        ticks: u64,
        /// Ticks between checkpoints.
        every: u64,
    },
    /// Takes a picture of the run and compares it with its reference (or records it with
    /// `--bless`).
    Capture(Capture),
}

impl Step {
    /// The id reports use: the step's own id, or `step <n>` (from 1) when it has none.
    #[must_use]
    pub fn label(&self, index: usize) -> String {
        self.id
            .clone()
            .unwrap_or_else(|| format!("step {}", index + 1))
    }
}

/// The kinds of step, as their keys.
const KINDS: &[&str] = &[
    "input", "wait", "query", "check", "log", "golden", "capture",
]; // fixed: the format

/// A number of an expected value, as a float; a list of numbers element by element.
fn expected(value: &Value) -> Value {
    match value {
        Value::Int(_) | Value::UInt(_) => Value::Float(number(value).unwrap_or_default()),
        Value::List(items) => Value::List(items.iter().map(expected).collect()),
        other => other.clone(),
    }
}

/// Whether a project-relative path stays inside the project: relative, forward slashes, no
/// `.` or `..` part, no drive.
fn inside(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains(':')
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn input_value(fields: &Fields<'_>) -> Result<InputValue> {
    let bad = || fields.bad("value", "a number, or a list of two numbers");
    match fields.required("value", "a number, or a list of two numbers")? {
        Value::List(items) => match items.as_slice() {
            [x, y] => Ok(InputValue::Vector([
                number(x).ok_or_else(bad)?,
                number(y).ok_or_else(bad)?,
            ])),
            _ => Err(bad()),
        },
        value => number(value).map(InputValue::Button).ok_or_else(bad),
    }
}

/// The thread counts of a scenario: none when `threads` is not given, else 1 to `MAX_THREADS`
/// counts of 1 to `MAX_THREADS` each.
fn thread_counts(fields: &Fields<'_>) -> Result<Vec<usize>> {
    if fields.get("threads").is_none() {
        return Ok(Vec::new());
    }
    let what = format!("a list of 1 to {MAX_THREADS} thread counts, each 1 to {MAX_THREADS}");
    let counts = fields
        .list("threads")
        .map_err(|_| fields.bad("threads", &what))?;
    if counts.is_empty() || counts.len() > MAX_THREADS {
        return Err(fields.bad("threads", &what));
    }
    counts
        .iter()
        .map(|count| {
            read::whole(count)
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| (1..=MAX_THREADS).contains(n))
                .ok_or_else(|| fields.bad("threads", &what))
        })
        .collect()
}

/// The golden file a struct names.
fn golden_file(fields: &Fields<'_>) -> Result<String> {
    let path = fields.text("file")?;
    if inside(&path) {
        return Ok(path);
    }
    Err(invalid(
        fields.file(),
        format!("the golden file `{path}` must be a path inside the project, with forward slashes"),
    ))
}

/// The trace of a scenario.
fn trace(file: &str, value: &Value) -> Result<Trace> {
    let f = Fields::of(file, "the `trace`", value, &["file", "every", "fields"])?;
    let items = f.list("fields")?;
    if items.is_empty() {
        return Err(f.bad("fields", "a list of at least one entity and field"));
    }
    let fields = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let place = format!("field {} of the `trace`", i + 1);
            target(&Fields::of(file, place, item, &["entity", "field"])?)
        })
        .collect::<Result<_>>()?;
    Ok(Trace {
        file: golden_file(&f)?,
        every: f.whole("every", 1)?,
        fields,
    })
}

fn target(fields: &Fields<'_>) -> Result<Target> {
    Ok(Target {
        entity: fields.text("entity")?,
        field: fields.text("field")?,
    })
}

/// A picture: its name, its tick, and optionally its size and class.
fn capture(f: &Fields<'_>) -> Result<Capture> {
    let name = f.text("name")?;
    if !Capture::valid_name(&name) {
        return Err(f.bad("name", "1 to 64 lowercase letters, digits, `_` or `-`"));
    }
    let size = match f.get("size") {
        None => DEFAULT_SIZE,
        Some(Value::List(sides)) => {
            let sides: Vec<u32> = sides
                .iter()
                .filter_map(|v| u32::try_from(read::whole(v)?).ok())
                .filter(|side| (1..=MAX_SIDE).contains(side))
                .collect();
            <[u32; 2]>::try_from(sides).map_err(|_| bad_size(f))?
        }
        Some(_) => return Err(bad_size(f)),
    };
    let class = match f.opt_text("class")? {
        None => Class::default(),
        Some(word) => Class::parse(&word).ok_or_else(|| {
            let words = Class::ALL.map(Class::word).join(", ");
            f.bad("class", &format!("one of {words}"))
        })?,
    };
    Ok(Capture {
        name,
        tick: f.whole("tick", 0)?,
        size,
        class,
    })
}

fn bad_size(f: &Fields<'_>) -> atlas_core::AtlasError {
    f.bad("size", &format!("two sides of 1 to {MAX_SIDE} pixels"))
}

fn kind(file: &str, place: &str, key: &str, body: &Value) -> Result<StepKind> {
    let place = format!("the `{key}` of {place}");
    let keys: &[&str] = match key {
        "input" => &["action", "value"],
        "wait" => &["ticks"],
        "query" => &["entity", "field", "name"],
        "check" => &["query", "entity", "field", "equals", "within"],
        "log" => &["text"],
        "capture" => &["name", "tick", "size", "class"],
        _ => &["file", "ticks", "every"],
    };
    let f = Fields::of(file, place, body, keys)?;
    Ok(match key {
        "input" => StepKind::Input {
            action: f.text("action")?,
            value: input_value(&f)?,
        },
        "wait" => StepKind::Wait {
            ticks: f.whole("ticks", 1)?,
        },
        "query" => StepKind::Query {
            target: target(&f)?,
            name: f.text("name")?,
        },
        "check" => {
            let subject = match (f.opt_text("query")?, f.get("entity"), f.get("field")) {
                (Some(name), None, None) => Subject::Query(name),
                (None, Some(_), Some(_)) => Subject::Field(target(&f)?),
                _ => {
                    return Err(invalid(
                        file,
                        format!(
                            "{} must name a `query` or `entity` and `field`, not both",
                            f.place()
                        ),
                    ))
                }
            };
            let within = match f.get("within") {
                None => 0.0,
                Some(value) => match number(value) {
                    Some(w) if w >= 0.0 => w,
                    _ => return Err(f.bad("within", "a number of at least 0")),
                },
            };
            StepKind::Check {
                subject,
                equals: expected(f.required("equals", "the expected value")?),
                within,
            }
        }
        "log" => StepKind::Log {
            text: f.text("text")?,
        },
        "capture" => StepKind::Capture(capture(&f)?),
        _ => StepKind::Golden {
            file: golden_file(&f)?,
            ticks: f.whole("ticks", 1)?,
            every: f.whole("every", 1)?,
        },
    })
}

fn step(file: &str, index: usize, value: &Value) -> Result<Step> {
    let place = format!("step {}", index + 1);
    let mut known = vec!["id"];
    known.extend_from_slice(KINDS);
    let Value::Struct(pairs) = value else {
        return Err(invalid(file, format!("{place} must be a struct")));
    };
    if let Some((key, _)) = pairs.iter().find(|(k, _)| !known.contains(&k.as_str())) {
        return Err(invalid(
            file,
            format!(
                "`{key}` is not a kind of step ({place}); the kinds are: {}",
                KINDS.join(", ")
            ),
        ));
    }
    let f = Fields::of(file, place.clone(), value, &known)?;
    let id = f.opt_text("id")?;
    let place = id.as_ref().map_or(place, |id| format!("step `{id}`"));
    let kinds: Vec<&(String, Value)> = pairs.iter().filter(|(k, _)| k != "id").collect();
    match kinds.as_slice() {
        [(key, body)] => Ok(Step {
            id,
            kind: kind(file, &place, key, body)?,
        }),
        [] => Err(invalid(
            file,
            format!("{place} has no kind: give it one of {}", KINDS.join(", ")),
        )),
        _ => Err(invalid(file, format!("{place} has two kinds: give it one"))),
    }
}

impl Scenario {
    /// Reads a scenario from its text (`file` names it in errors).
    ///
    /// # Errors
    /// The parse error of the document; `ATL-FORMAT-0007` for a newer version;
    /// `ATL-TEST-0001` naming what is wrong (another document type, an unknown key, a step with
    /// no kind or two kinds, a value of the wrong type, a negative tolerance, a golden path that
    /// leaves the project, more ticks than [`MAX_TICKS`]).
    pub fn from_atl(file: &str, text: &str) -> Result<Self> {
        let document = read::document(file, text, SCENARIO_TYPE, SCENARIO_VERSION)?;
        let f = Fields::of(file, "the scenario", &document.value, SCENARIO_KEYS)?;
        let rate_hz = match f.opt_whole("rate_hz", 1)? {
            None => None,
            Some(rate) => Some(
                u32::try_from(rate)
                    .map_err(|_| f.bad("rate_hz", "a whole number of ticks a second"))?,
            ),
        };
        let tags = match f.get("tags") {
            None => Vec::new(),
            Some(_) => f
                .list("tags")?
                .iter()
                .map(|tag| match tag {
                    Value::Str(s) => Ok(s.clone()),
                    _ => Err(f.bad("tags", "a list of text")),
                })
                .collect::<Result<_>>()?,
        };
        let threads = thread_counts(&f)?;
        let steps = f
            .list("steps")?
            .iter()
            .enumerate()
            .map(|(i, value)| step(file, i, value))
            .collect::<Result<Vec<_>>>()?;
        let scenario = Self {
            name: f.opt_text("name")?,
            seed: f.opt_whole("seed", 0)?,
            rate_hz,
            tags,
            threads,
            trace: f.get("trace").map(|v| trace(file, v)).transpose()?,
            steps,
        };
        if let Some(trace) = &scenario.trace {
            let golden =
                |s: &Step| matches!(&s.kind, StepKind::Golden { file, .. } if *file == trace.file);
            if scenario.steps.iter().any(golden) {
                return Err(invalid(
                    file,
                    format!("the trace and a golden step both name `{}`", trace.file),
                ));
            }
        }
        scenario.check_pictures(file)?;
        if scenario.total_ticks() > MAX_TICKS {
            return Err(invalid(
                file,
                format!(
                    "it runs {} ticks, more than the limit of {MAX_TICKS} ticks",
                    scenario.total_ticks()
                ),
            ));
        }
        Ok(scenario)
    }

    /// Refuses a picture whose tick is not the one its step is reached at, and two pictures of
    /// one name (they would share a reference).
    fn check_pictures(&self, file: &str) -> Result<()> {
        let mut tick = 0_u64;
        let mut names = std::collections::BTreeSet::new();
        for step in &self.steps {
            match &step.kind {
                StepKind::Wait { ticks } | StepKind::Golden { ticks, .. } => {
                    tick = tick.saturating_add(*ticks);
                }
                StepKind::Capture(c) if c.tick != tick => {
                    return Err(invalid(
                        file,
                        format!(
                            "the picture `{}` is of tick {}, but its step is reached at tick {tick}",
                            c.name, c.tick
                        ),
                    ));
                }
                StepKind::Capture(c) if !names.insert(&c.name) => {
                    return Err(invalid(
                        file,
                        format!("two pictures are named `{}`", c.name),
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The scenario as a document value.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let text = |s: &str| Value::Str(s.to_owned());
        let mut fields = Vec::new();
        if let Some(name) = &self.name {
            fields.push(("name".to_owned(), text(name)));
        }
        if let Some(seed) = self.seed {
            fields.push(("seed".to_owned(), Value::UInt(seed)));
        }
        if let Some(rate) = self.rate_hz {
            fields.push(("rate_hz".to_owned(), Value::UInt(u64::from(rate))));
        }
        if !self.tags.is_empty() {
            let tags = self.tags.iter().map(|t| text(t)).collect();
            fields.push(("tags".to_owned(), Value::List(tags)));
        }
        if !self.threads.is_empty() {
            let counts = self
                .threads
                .iter()
                .map(|&n| Value::UInt(u64::try_from(n).unwrap_or(u64::MAX)))
                .collect();
            fields.push(("threads".to_owned(), Value::List(counts)));
        }
        if let Some(trace) = &self.trace {
            let targets = trace
                .fields
                .iter()
                .map(|t| Value::Struct(t.pairs().to_vec()));
            let body = vec![
                ("file".to_owned(), text(&trace.file)),
                ("every".to_owned(), Value::UInt(trace.every)),
                ("fields".to_owned(), Value::List(targets.collect())),
            ];
            fields.push(("trace".to_owned(), Value::Struct(body)));
        }
        let steps = self.steps.iter().map(Step::to_value).collect();
        fields.push(("steps".to_owned(), Value::List(steps)));
        Value::Struct(fields)
    }

    /// The scenario as `.atl` text that [`Scenario::from_atl`] reads back to the same value.
    ///
    /// # Errors
    /// The writer's error (a value the format cannot hold).
    pub fn to_atl(&self) -> Result<String> {
        to_text(&Document::new(
            SCENARIO_TYPE,
            SCENARIO_VERSION,
            self.to_value(),
        ))
    }

    /// The scripted input of the scenario as a recording, for `ProjectRun::replay`, at its own seed
    /// and rate or the defaults of a project.
    ///
    /// # Errors
    /// The recorder's error.
    pub fn recording(&self) -> Result<atlas_replay::Recording> {
        let d = atlas_runtime::RunValues::default();
        self.recording_at(
            self.seed.unwrap_or(d.seed),
            self.rate_hz.unwrap_or(d.rate_hz),
        )
    }

    /// [`Scenario::recording`] for a run of `seed` at `rate_hz` ticks a second
    /// (`ProjectRun::values`).
    ///
    /// # Errors
    /// The recorder's error.
    pub fn recording_at(&self, seed: u64, rate_hz: u32) -> Result<atlas_replay::Recording> {
        let mut script = crate::input::InputScript::new();
        let mut tick = 0_u64;
        for step in &self.steps {
            match &step.kind {
                StepKind::Input { action, value } => {
                    script.set(tick, action, *value);
                }
                StepKind::Wait { ticks } | StepKind::Golden { ticks, .. } => {
                    tick = tick.saturating_add(*ticks);
                }
                _ => {}
            }
        }
        script.recording_at(tick, seed, rate_hz)
    }

    /// The ticks the scenario runs in all (waits and golden steps).
    #[must_use]
    pub fn total_ticks(&self) -> u64 {
        self.steps
            .iter()
            .map(|step| match step.kind {
                StepKind::Wait { ticks } | StepKind::Golden { ticks, .. } => ticks,
                _ => 0,
            })
            .fold(0, u64::saturating_add)
    }
}

impl Target {
    /// The target as the fields of a document value.
    fn pairs(&self) -> [(String, Value); 2] {
        [
            ("entity".to_owned(), Value::Str(self.entity.clone())),
            ("field".to_owned(), Value::Str(self.field.clone())),
        ]
    }
}

impl Step {
    /// The step as a document value: its id, then its one kind.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let text = |s: &str| Value::Str(s.to_owned());
        let pair = |k: &str, v: Value| (k.to_owned(), v);
        let (key, body) = match &self.kind {
            StepKind::Input { action, value } => {
                let value = match value {
                    InputValue::Button(v) => Value::Float(*v),
                    InputValue::Vector([x, y]) => {
                        Value::List(vec![Value::Float(*x), Value::Float(*y)])
                    }
                };
                (
                    "input",
                    vec![pair("action", text(action)), pair("value", value)],
                )
            }
            StepKind::Wait { ticks } => ("wait", vec![pair("ticks", Value::UInt(*ticks))]),
            StepKind::Query { target: t, name } => {
                let mut body = t.pairs().to_vec();
                body.push(pair("name", text(name)));
                ("query", body)
            }
            StepKind::Check {
                subject,
                equals,
                within,
            } => {
                let mut body = match subject {
                    Subject::Query(name) => vec![pair("query", text(name))],
                    Subject::Field(t) => t.pairs().to_vec(),
                };
                body.push(pair("equals", equals.clone()));
                if *within > 0.0 {
                    body.push(pair("within", Value::Float(*within)));
                }
                ("check", body)
            }
            StepKind::Log { text: line } => ("log", vec![pair("text", text(line))]),
            StepKind::Golden { file, ticks, every } => (
                "golden",
                vec![
                    pair("file", text(file)),
                    pair("ticks", Value::UInt(*ticks)),
                    pair("every", Value::UInt(*every)),
                ],
            ),
            StepKind::Capture(c) => (
                "capture",
                vec![
                    pair("name", text(&c.name)),
                    pair("tick", Value::UInt(c.tick)),
                    pair(
                        "size",
                        Value::List(c.size.map(|n| Value::UInt(n.into())).to_vec()),
                    ),
                    pair("class", text(c.class.word())),
                ],
            ),
        };
        let mut fields = Vec::new();
        if let Some(id) = &self.id {
            fields.push(pair("id", text(id)));
        }
        fields.push(pair(key, Value::Struct(body)));
        Value::Struct(fields)
    }
}
