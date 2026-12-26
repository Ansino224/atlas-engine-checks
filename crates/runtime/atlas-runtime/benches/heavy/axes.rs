//! The figures of the heavy scene, axis by axis. The scene is loaded twice: the pile is stepped
//! in a run of its own, so its ticks and their hash never depend on when a file ends loading;
//! the lights, the instances and the spawn are measured in a second run.

use std::time::{Duration, Instant};

use atlas_core::{AtlasError, Result};
use atlas_math::Vec3;
use atlas_profile::{Budgets, Event, EventKind, Hitch, HitchRing, Trace, ZoneNode};
use atlas_render::{select_lights, Camera, DrawItem, NullRenderer, RenderBackend};
use atlas_rhi::TextureFormat;
use atlas_runtime::physics::PHYSICS_SYSTEM;
use atlas_runtime::{run_project, Physics, ProjectRun};

use super::card::{Card, Presenter};
use super::scene::{half_field, Folder, Sizes, Spawner, BODY};

/// Hitches the record keeps, as `--stats` of a run does.
const HITCHES: usize = 8;
/// Waiting for a load that must end: only a guard against a hang.
const HANG: Duration = Duration::from_mins(5);
/// Frames after the model is drawn that still count: the device may end its uploads late.
const AFTER: usize = 10;

/// The times of one thing measured many times.
#[derive(Clone, Copy, Debug)]
pub struct Times {
    /// How many there are.
    pub samples: usize,
    /// The shortest.
    pub fastest: Duration,
    /// The middle one.
    pub median: Duration,
    /// The one that 99 in a hundred do not pass.
    pub p99: Duration,
    /// The longest.
    pub worst: Duration,
}

impl Times {
    fn of(mut all: Vec<Duration>) -> Self {
        all.sort_unstable();
        let at = |i: usize| all.get(i).copied().unwrap_or_default();
        let n = all.len();
        Self {
            samples: n,
            fastest: at(0),
            median: at(n / 2),
            p99: at((n * 99).div_ceil(100).saturating_sub(1)),
            worst: at(n.saturating_sub(1)),
        }
    }
}

/// What a row says.
#[derive(Clone, Debug)]
pub enum Value {
    /// How long it took.
    Times(Times),
    /// How many there are.
    Count(u64),
    /// Words.
    Text(String),
}

/// One figure of an axis.
#[derive(Clone, Debug)]
pub struct Row {
    /// The goal it is a baseline of.
    pub goal: &'static str,
    /// What was measured.
    pub what: &'static str,
    /// The figure.
    pub value: Value,
}

/// The rows of one goal.
struct Rows<'r>(&'static str, &'r mut Vec<Row>);

impl Rows<'_> {
    fn put(&mut self, what: &'static str, value: Value) {
        let goal = self.0;
        self.1.push(Row { goal, what, value });
    }

    fn times(&mut self, what: &'static str, all: Vec<Duration>) {
        self.put(what, Value::Times(Times::of(all)));
    }

    fn count(&mut self, what: &'static str, n: usize) {
        self.put(what, Value::Count(n as u64));
    }
}

/// Measures every axis of the scene in `folder`; the frames on a card only with one.
pub fn measure(folder: &Folder, sizes: &Sizes, card: Option<&Card>) -> Result<Vec<Row>> {
    let mut out = Vec::new();
    bodies(folder, sizes, &mut Rows("T-195", &mut out))?;
    let spawner = Spawner::default();
    let mut run = run_project(folder.path(), |project| spawner.add_to(project))?;
    for _ in 0..sizes.settle {
        run.step()?;
    }
    let mut presenter = match card {
        Some(card) => Some(Presenter::new(card, &run, sizes.frame)?),
        None => None,
    };
    lights(&run, sizes, &mut Rows("T-196", &mut out));
    instances(&run, sizes, &mut Rows("T-197", &mut out))?;
    if let Some(presenter) = presenter.as_mut() {
        frames(&run, sizes, presenter, &mut out)?;
    }
    let none = "nothing breaks yet; its pieces would be the bodies of T-195".to_owned();
    Rows("T-198", &mut out).put("destruction", Value::Text(none));
    let run = run.loading_in_background();
    let rows = &mut Rows("T-199", &mut out);
    spawn(run, sizes, &spawner, presenter.as_mut(), rows)?;
    Ok(out)
}

/// A camera above the field that sees all of it, `step` steps of a slow flight away.
fn above(sizes: &Sizes, step: usize) -> Camera {
    let (half, x) = (half_field(sizes).max(10.0), step as f64 * 0.1);
    Camera::looking_at(
        Vec3::new(x, half * 2.2, 1.0),
        Vec3::new(x, 0.0, 0.0),
        Vec3::Y,
    )
}

/// The pile: a tick and its physics system. One step more of the solver, not timed, gives the
/// counts.
fn bodies(folder: &Folder, sizes: &Sizes, rows: &mut Rows<'_>) -> Result<()> {
    let missing = || AtlasError::Internal("the run has no physics".into());
    let mut host = run_project(folder.path(), |_| {})?.into_host();
    let sim = host.sim_mut();
    for _ in 0..sizes.settle {
        sim.step()?;
    }
    let (mut ticks, mut systems) = (Vec::new(), Vec::new());
    for _ in 0..sizes.ticks {
        let start = Instant::now();
        let (mut at, mut physics) = (start, Duration::ZERO);
        sim.step_observed_named(&mut |system, _| {
            if system == PHYSICS_SYSTEM {
                physics = at.elapsed();
            }
            at = Instant::now();
        })?;
        ticks.push(start.elapsed());
        systems.push(physics);
    }
    let world = sim.resources.get_mut::<Physics>().ok_or_else(missing)?;
    let hash = format!("{:016x}", world.state_hash());
    let report = world.backend_mut().step()?;
    // The ground is a body too.
    rows.count("bodies", report.bodies.saturating_sub(1));
    rows.count("touching pairs", report.contact_pairs);
    rows.times("physics system", systems);
    rows.times("whole tick", ticks);
    rows.put("state at the end", Value::Text(hash));
    Ok(())
}

/// The choice of the lights of a frame.
fn lights(run: &ProjectRun, sizes: &Sizes, rows: &mut Rows<'_>) {
    let (mut times, mut drawn) = (Vec::new(), 0);
    for step in 0..sizes.samples {
        let camera = above(sizes, step);
        let at = Instant::now();
        let (kept, _) = select_lights(run.lights(), camera.position);
        times.push(at.elapsed());
        drawn = kept.len();
    }
    rows.count("lights", run.lights().len());
    rows.count("lights dropped", run.lights().len() - drawn);
    rows.times("choice of the lights", times);
}

/// The processor side of a frame of the static instances alone, the camera moving: the picture
/// taken from the run, its items, and the renderer without a device.
fn instances(run: &ProjectRun, sizes: &Sizes, rows: &mut Rows<'_>) -> Result<()> {
    let (width, height) = sizes.frame;
    let mut null = NullRenderer::with_size(TextureFormat::Rgba8UnormSrgb, width, height);
    // The boxes and the spheres have neither a picture nor a material of their own.
    for mesh in &run.uploads().0 {
        null.add_mesh(mesh)?;
    }
    let (mut extracts, mut lists, mut calls) = (Vec::new(), Vec::new(), Vec::new());
    let (mut items, mut seen) = (Vec::new(), 0);
    for step in 0..sizes.samples {
        let at = Instant::now();
        let snapshot = run.extract();
        extracts.push(at.elapsed());
        let at = Instant::now();
        snapshot.fill_draw_items(&mut items);
        lists.push(at.elapsed());
        items.retain(is_instance);
        let camera = above(sizes, step);
        let at = Instant::now();
        let stats = null.render(&camera, &snapshot.light, &items, snapshot.clear)?;
        calls.push(at.elapsed());
        seen = stats.instances;
    }
    rows.count("instances in view", seen);
    rows.times("frame without a device", calls);
    rows.times("picture taken from the run", extracts);
    rows.times("list of its items", lists);
    Ok(())
}

/// Whether `item` is one of the static instances: not a body and not a part of a model.
fn is_instance(item: &DrawItem) -> bool {
    let [r, g, b, _] = item.color;
    item.material.is_none() && [r, g, b] != BODY
}

/// Frames of the whole scene on the card: the bodies, the lights and the instances.
fn frames(
    run: &ProjectRun,
    sizes: &Sizes,
    presenter: &mut Presenter<'_>,
    out: &mut Vec<Row>,
) -> Result<()> {
    let snapshot = run.extract();
    let items = snapshot.draw_items();
    let (mut calls, mut whole) = (Vec::new(), Vec::new());
    // The first frames make the pipelines and are not counted.
    for step in 0..sizes.samples + 3 {
        let camera = above(sizes, step);
        let drawn = presenter.draw(run, (&camera, &snapshot.light), &items)?;
        if step >= 3 {
            calls.push(drawn.call);
            whole.push(drawn.whole);
        }
    }
    let rows = &mut Rows("T-196", out);
    if let Some(warning) = presenter.light_warning() {
        rows.put("the renderer says", Value::Text(warning));
    }
    rows.times("frame on the card, read back", whole);
    Rows("T-197", out).times("draw call of that frame", calls);
    Ok(())
}

/// A stage of a frame of the spawn: its name in the record and how long it took.
type Stage = (&'static str, Duration);

/// The frames of a run before and while a model it spawned loads, and the record of those over
/// the budget.
fn spawn(
    mut run: ProjectRun,
    sizes: &Sizes,
    spawner: &Spawner,
    mut presenter: Option<&mut Presenter<'_>>,
    rows: &mut Rows<'_>,
) -> Result<()> {
    let mut budgets = Budgets::default();
    budgets.insert("frame", sizes.budget);
    let mut ring = HitchRing::new(HITCHES);
    let on_card = presenter.is_some();
    let mut number = 0;
    let mut items = Vec::new();
    // One frame: whether it went over the budget, and its stages, the whole of it last.
    let mut frame = |run: &mut ProjectRun| -> Result<(bool, [Stage; 5])> {
        let at = Instant::now();
        run.step()?;
        let tick = at.elapsed();
        let at = Instant::now();
        let snapshot = run.extract();
        snapshot.fill_draw_items(&mut items);
        let extract = at.elapsed();
        let (mut upload, mut draw) = (Duration::ZERO, Duration::ZERO);
        if let Some(presenter) = presenter.as_deref_mut() {
            upload = presenter.follow(run)?;
            let camera = above(sizes, 0);
            draw = presenter
                .draw(run, (&camera, &snapshot.light), &items)?
                .whole;
        }
        let stages = [
            ("tick", tick),
            ("extract", extract),
            ("upload", upload),
            ("draw", draw),
            ("frame", tick + extract + upload + draw),
        ];
        number += 1;
        Ok((ring.push(number, &trace_of(&stages), &budgets), stages))
    };
    let mut before = [Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    let mut during = before.clone();
    let mut over = [0, 0];
    let mut note =
        |of: &mut [Vec<Duration>; 5], phase: usize, (late, stages): (bool, [Stage; 5])| {
            over[phase] += usize::from(late);
            for (all, (_, took)) in of.iter_mut().zip(stages) {
                all.push(took);
            }
        };
    for _ in 0..sizes.ticks {
        note(&mut before, 0, frame(&mut run)?);
    }
    spawner.ask();
    let start = Instant::now();
    note(&mut during, 1, frame(&mut run)?);
    while run.loading() != (0, 0) {
        if start.elapsed() > HANG {
            return Err(AtlasError::Internal("the model never came".into()));
        }
        note(&mut during, 1, frame(&mut run)?);
    }
    let came = during[0].len();
    for _ in 0..AFTER {
        note(&mut during, 1, frame(&mut run)?);
    }
    if let Some(line) = run.diagnostic_lines()?.first() {
        return Err(AtlasError::Internal(line.clone()));
    }
    let [ticks_before, _, _, draws_before, frames_before] = before;
    let [ticks, _, uploads, draws, frames_during] = during;
    rows.times("frame before the spawn", frames_before);
    rows.times("frame while it loads", frames_during);
    rows.times("tick before the spawn", ticks_before);
    rows.times("tick while it loads", ticks);
    if on_card {
        rows.times("draw before the spawn", draws_before);
        rows.times("draw while it loads", draws);
        rows.times("uploads while it loads", uploads);
    }
    rows.count("frames until the model is drawn", came);
    rows.count("frames over budget before", over[0]);
    rows.count("frames over budget while it loads", over[1]);
    rows.count("hitches kept", ring.hitches().count());
    rows.put("the record", Value::Text(lines(&ring)));
    Ok(())
}

/// The hitches of the record, a line each: the frame and its stages, the longest first.
fn lines(ring: &HitchRing) -> String {
    let line = |hitch: &Hitch| {
        let ms = |zone: &ZoneNode| format!("{} {:.1}", zone.name, zone.total_ns as f64 / 1.0e6);
        let zones: Vec<String> = hitch.zones.iter().map(ms).collect();
        format!("{}: {}", hitch.frame, zones.join(", "))
    };
    ring.hitches().map(line).collect::<Vec<_>>().join("\n")
}

/// The stages of one frame as the zones of a trace, the last around the others: what the
/// profiler gives in a build with its zones, for the engine's own hitch record.
fn trace_of(stages: &[Stage; 5]) -> Trace {
    let nanos = |d: Duration| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
    let [inner @ .., whole] = stages;
    let zone = |(name, took): Stage, start_ns, depth| Event {
        name,
        thread: 0,
        start_ns,
        depth,
        kind: EventKind::Zone {
            duration_ns: nanos(took),
        },
    };
    let mut events = vec![zone(*whole, 0, 0)];
    let mut start = 0;
    for stage in inner {
        events.push(zone(*stage, start, 1));
        start += nanos(stage.1);
    }
    Trace::from_parts(events, 0, Vec::new())
}
