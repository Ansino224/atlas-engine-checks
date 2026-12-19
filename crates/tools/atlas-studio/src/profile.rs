//! `--profile`: where the time of a frame goes, with no window.
//!
//! Runs the demo session through four cases (first frame, idle, list scroll, divider drag) and
//! splits each frame into the interface passes, the paint pass and the rows of the software
//! painter and of the text bridge. The upload and the present need a window: `--stats` gives
//! them. The numbers depend on the machine; the pixels do not.
//!
//! With `--project` it measures the Studio over that project instead: the open and the first
//! frame (the start of T-15), idle, a hierarchy scroll and an inspector scroll (T-30). The
//! generated flat projects of `atlas-scene/benches/flat.rs -- --write` give the scale steps.
//! After the table it prints the profiler zones of the idle frame as a tree (in a build with the
//! `profile` feature), the zones over the budgets of the project's settings (`profile.budgets`)
//! and the last idle frames over budget with their zones.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use atlas_platform::PlatformEvent;
use atlas_profile::{Budgets, Capture, HitchRing, Trace};
use atlas_ui::paint::Phase;
use atlas_ui_host::script::frames;
use atlas_ui_host::{FrameReport, UiApp};
use atlas_ui_text::TextBridge;

use crate::demo::{DIVIDER_0, LIST, ROWS};
use crate::session::{Session, SessionOptions};
use crate::shell::Studio;

/// The time of a profiled frame on the input clock.
const STEP: Duration = Duration::from_millis(16); // fixed: the step of a scripted frame
/// Frames of scroll in one direction before turning back.
const SCROLL_LEG: usize = 40; // fixed: stays inside the 500 rows at any window height
/// Logical pixels scrolled per frame.
const SCROLL_PX: f32 = 40.0; // fixed: one wheel line per frame
/// Logical pixels the divider moves per frame, and frames per direction.
const DRAG_PX: f32 = 4.0; // fixed: a slow hand drag
const DRAG_LEG: usize = 20; // fixed: 80 logical pixels each way
/// Events each thread may record in one profiled frame.
const EVENTS_PER_FRAME: usize = 65_536; // fixed: far above the zones of one frame
/// Idle frames over budget kept with their zones.
const HITCHES: usize = 4; // fixed: enough to tell a pattern from a one-off
/// Runs of each Hierarchy measurement; the fastest is reported (T-166).
const HIERARCHY_RUNS: usize = 3; // fixed: the fastest of three, as speed claims are taken

/// The profile command.
#[derive(Clone, Debug)]
pub struct ProfileOptions {
    /// The session (size, scale, language, theme).
    pub session: SessionOptions,
    /// Frames measured per case.
    pub frames: usize,
    /// Measure the Studio over this project instead of the demo panel.
    pub project: Option<std::path::PathBuf>,
}

/// The rows of one frame, in nanoseconds (the last two are counts).
#[derive(Clone, Debug, Default)]
struct Sample {
    values: Vec<u64>,
}

const HEAD: [&str; 7] = [
    "frame total",
    "ui passes (events, declare, reconcile, style, layout)",
    "  text measure (inside the ui passes)",
    "paint pass (draw list and damage)",
    "software paint",
    "  glyph source: layout",
    "  glyph source: glyph cache and rasterise",
]; // fixed: the first rows of the table
const TAIL: [&str; 9] = [
    "  glyph source: compose",
    "pixel writes",
    "damage rectangles",
    "draw commands",
    "  outside the damage (replayed for nothing)",
    "glyph bitmap requests",
    "  answered by the run cache",
    "text measure calls",
    "  answered by the layout cache",
]; // fixed: the last rows of the table

fn ns(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

fn sample(report: &FrameReport, total: Duration) -> Sample {
    let mut values = vec![
        ns(total),
        ns(report.ui_time),
        report.text.measure_ns,
        ns(report.pass_time),
        ns(report.paint_time.saturating_sub(report.pass_time)),
        report.text.layout_ns,
        report.text.raster_ns,
    ];
    values.extend(Phase::ALL.iter().map(|p| report.profile.ns[*p as usize]));
    values.extend([
        report.text.compose_ns,
        report.paint.pixels_written,
        report.paint.damage_rects as u64,
        report.paint.commands as u64,
        report.profile.calls[Phase::Replay as usize],
        report.text.bitmaps,
        report.text.bitmap_hits,
        report.text.measures,
        report.text.measure_hits,
    ]);
    Sample { values }
}

fn names() -> Vec<String> {
    let mut out: Vec<String> = HEAD.iter().map(|s| (*s).to_owned()).collect();
    out.extend(Phase::ALL.iter().map(|p| format!("  {}", p.name())));
    out.extend(TAIL.iter().map(|s| (*s).to_owned()));
    out
}

/// Fastest and median of each row over the samples.
fn summary(samples: &[Sample]) -> Vec<(u64, u64)> {
    let rows = samples.first().map_or(0, |s| s.values.len());
    (0..rows)
        .map(|r| {
            let mut column: Vec<u64> = samples.iter().map(|s| s.values[r]).collect();
            column.sort_unstable();
            (
                column.first().copied().unwrap_or(0),
                column.get(column.len() / 2).copied().unwrap_or(0),
            )
        })
        .collect()
}

fn events(script: &str, scale: f64) -> Result<Vec<PlatformEvent>, String> {
    Ok(frames(script, scale)
        .map_err(|e| e.to_string())?
        .into_iter()
        .flat_map(|f| f.events)
        .collect())
}

fn timed<A: UiApp>(session: &mut Session<A>, events: &[PlatformEvent]) -> Sample {
    let started = Instant::now();
    let report = session.frame(events, STEP);
    sample(&report, started.elapsed())
}

fn centre(session: &Session, path: &[&str]) -> Result<(f32, f32), String> {
    let node = session
        .node(path)
        .ok_or_else(|| format!("the demo has no node {path:?}"))?;
    let r = session
        .host()
        .tree()
        .layout_abs_rect(node)
        .ok_or_else(|| format!("the node {path:?} has no layout"))?;
    Ok((r.x + r.w / 2.0, r.y + r.h / 2.0))
}

fn fresh(options: &ProfileOptions, text: &TextBridge) -> Session {
    let mut session = Session::new(text.clone(), &options.session);
    session.set_profiling(true);
    session
}

/// Runs the four cases (or, with a project, the Studio cases) and returns the table as text.
///
/// # Errors
/// The demo lacks a node the cases drive (a bug), a script is refused, or the project cannot
/// be opened.
pub fn run(options: &ProfileOptions, text: &TextBridge) -> Result<String, String> {
    if let Some(dir) = &options.project {
        return run_studio(options, dir, text);
    }
    let scale = options.session.scale;
    let count = options.frames.max(1);

    // First frame: a new session each time (the text system keeps its glyph cache after the
    // first one, so the fastest is a warm start and the slowest a cold one).
    let first: Vec<Sample> = (0..count.min(8))
        .map(|_| timed(&mut fresh(options, text), &[]))
        .collect();

    let mut session = fresh(options, text);
    session.settle();
    let idle: Vec<Sample> = (0..count).map(|_| timed(&mut session, &[])).collect();

    let (x, y) = centre(&session, &["dock", "p0", LIST, ROWS])?;
    let list_at = (x, y);
    session.frame(&events(&format!("move {x} {y}"), scale)?, STEP);
    let down = events(&format!("wheel 0 {SCROLL_PX}"), scale)?;
    let up = events(&format!("wheel 0 -{SCROLL_PX}"), scale)?;
    let scroll: Vec<Sample> = (0..count)
        .map(|i| {
            let leg = if (i / SCROLL_LEG).is_multiple_of(2) {
                &down
            } else {
                &up
            };
            timed(&mut session, leg)
        })
        .collect();

    let (x, y) = centre(&session, &["dock", DIVIDER_0])?;
    let divider_at = (x, y);
    session.frame(&events(&format!("move {x} {y}; down left"), scale)?, STEP);
    let mut at = x;
    let mut drag = Vec::with_capacity(count);
    // The first move only starts the drag (the threshold); it is not measured.
    at += DRAG_PX * 2.0;
    session.frame(&events(&format!("move {at} {y}"), scale)?, STEP);
    for i in 0..count {
        at += if (i / DRAG_LEG).is_multiple_of(2) {
            DRAG_PX
        } else {
            -DRAG_PX
        };
        let moved = events(&format!("move {at} {y}"), scale)?;
        drag.push(timed(&mut session, &moved));
    }
    session.frame(&events("up left", scale)?, STEP);

    let header = format!(
        "list centre {:.0} {:.0}, divider centre {:.0} {:.0} (logical, for --script)\n",
        list_at.0, list_at.1, divider_at.0, divider_at.1
    );
    Ok(table(
        options,
        &header,
        &[
            ("first frame", summary(&first)),
            ("idle", summary(&idle)),
            ("scroll", summary(&scroll)),
            ("drag", summary(&drag)),
        ],
    ))
}

fn table(options: &ProfileOptions, header: &str, cases: &[(&str, Vec<(u64, u64)>)]) -> String {
    let scale = options.session.scale;
    let count = options.frames.max(1);
    let (w, h) = options.session.size;
    let mut out = format!(
        "atlas-studio profile: {w}x{h} physical, scale {scale}, {count} frames per case; milliseconds, fastest / median\n{header}"
    );
    let _ = write!(out, "{:<56}", "");
    for (name, _) in cases {
        let _ = write!(out, "{name:>19}");
    }
    out.push('\n');
    let names = names();
    let counts = names.len() - 8;
    for (r, name) in names.iter().enumerate() {
        let _ = write!(out, "{name:<56}");
        for (_, rows) in cases {
            let (fast, median) = rows.get(r).copied().unwrap_or((0, 0));
            let cell = if r >= counts {
                format!("{fast} / {median}")
            } else {
                format!("{:.3} / {:.3}", fast as f64 / 1e6, median as f64 / 1e6)
            };
            let _ = write!(out, "{cell:>19}");
        }
        out.push('\n');
    }
    out
}

/// Scrolls the node under `at` by one wheel line per frame, turning back every `SCROLL_LEG`
/// frames.
fn scroll_case(
    session: &mut Session<Studio>,
    at: (f32, f32),
    count: usize,
    scale: f64,
) -> Result<Vec<Sample>, String> {
    session.frame(&events(&format!("move {} {}", at.0, at.1), scale)?, STEP);
    let down = events(&format!("wheel 0 {SCROLL_PX}"), scale)?;
    let up = events(&format!("wheel 0 -{SCROLL_PX}"), scale)?;
    Ok((0..count)
        .map(|i| {
            let leg = if (i / SCROLL_LEG).is_multiple_of(2) {
                &down
            } else {
                &up
            };
            timed(session, leg)
        })
        .collect())
}

fn panel_centre(session: &Session<Studio>, panel: &str, part: &str) -> Result<(f32, f32), String> {
    let tree = session.host().tree();
    let content = session
        .node(&["studio", crate::chrome::BODY, crate::chrome::DOCK])
        .and_then(|dock| {
            let mut stack = vec![dock];
            while let Some(n) = stack.pop() {
                if tree.local_key(n) == Some(atlas_ui::LocalKey::named(panel)) {
                    return tree.children(n).find(|c| {
                        tree.local_key(*c) == Some(atlas_ui::LocalKey::named(crate::panel::CONTENT))
                    });
                }
                stack.extend(tree.children(n));
            }
            None
        })
        .ok_or_else(|| format!("the Studio shows no panel {panel}"))?;
    let node = crate::panel::path_from(tree, content, &[part.to_owned()])
        .ok_or_else(|| format!("the panel {panel} has no {part}"))?;
    let r = tree
        .layout_abs_rect(node)
        .ok_or_else(|| format!("the {part} of {panel} has no layout"))?;
    Ok((r.x + r.w / 2.0, r.y + r.h / 2.0))
}

/// The Studio over a project: the open and the first frame (the start of T-15), idle, a
/// hierarchy scroll and an inspector scroll with the entity of the most fields selected.
fn run_studio(
    options: &ProfileOptions,
    dir: &std::path::Path,
    text: &TextBridge,
) -> Result<String, String> {
    let scale = options.session.scale;
    let count = options.frames.max(1);
    let opening = Instant::now();
    let mut session = crate::cli::studio_session(text.clone(), &options.session, Some(dir), None)?;
    let open = opening.elapsed();
    session.set_profiling(true);
    let first = vec![timed(&mut session, &[])];
    let scene = session
        .app()
        .shared()
        .project
        .as_ref()
        .and_then(|p| p.scene());
    let entities = scene.map_or(0, |s| s.entities().len());
    let widest = scene
        .and_then(|s| s.entities().iter().max_by_key(|e| field_count(&e.fields)))
        .map(|e| e.id.clone());
    if let Some(id) = widest {
        session.app_mut().shared_mut().selection.set(&id);
    }
    session.settle();
    session.settle();
    let budgets = project_budgets(dir)?;
    let mut ring = HitchRing::new(HITCHES);
    let capture = Capture::start(EVENTS_PER_FRAME).ok();
    let mut zones = Trace::default();
    let mut idle = Vec::with_capacity(count);
    for frame in 0..count {
        idle.push(timed(&mut session, &[]));
        if let Some(capture) = &capture {
            let trace = capture.drain();
            ring.push(frame as u64, &trace, &budgets);
            zones.extend(trace);
        }
    }
    let zones = capture.map(|capture| {
        zones.extend(capture.finish());
        zones
    });
    let tree_at = panel_centre(
        &session,
        crate::panels::hierarchy::ID,
        crate::panels::hierarchy::LIST,
    )?;
    let tree_scroll = scroll_case(&mut session, tree_at, count, scale)?;
    let grid_at = panel_centre(
        &session,
        crate::panels::inspector::ID,
        crate::panels::inspector::GRID,
    )?;
    let grid_scroll = scroll_case(&mut session, grid_at, count, scale)?;
    let header = format!(
        "project {}, {entities} entities, project open {:.1} ms (first frame in the table)\nhierarchy centre {:.0} {:.0}, inspector centre {:.0} {:.0} (logical, for --script)\n",
        dir.display(),
        open.as_secs_f64() * 1e3,
        tree_at.0,
        tree_at.1,
        grid_at.0,
        grid_at.1
    );
    let mut out = table(
        options,
        &header,
        &[
            ("first frame", summary(&first)),
            ("idle", summary(&idle)),
            ("hierarchy scroll", summary(&tree_scroll)),
            ("inspector scroll", summary(&grid_scroll)),
        ],
    );
    if let Some(scene) = session
        .app()
        .shared()
        .project
        .as_ref()
        .and_then(|p| p.scene())
    {
        out.push_str(&hierarchy_section(scene.entities()));
    }
    out.push_str(&zone_section(zones.as_ref(), count, &budgets, &ring));
    Ok(out)
}

/// Runs `work` [`HIERARCHY_RUNS`] times and gives the fastest time.
fn fastest<T>(mut work: impl FnMut() -> T) -> Duration {
    (0..HIERARCHY_RUNS)
        .map(|_| {
            let started = Instant::now();
            std::hint::black_box(work());
            started.elapsed()
        })
        .min()
        .unwrap_or_default()
}

/// The work of the Hierarchy before its list over the scene's entities (T-166), each the fastest of
/// [`HIERARCHY_RUNS`]: the tree index built from nothing, then as an edit builds it (in the buffers
/// of the one before, the rows on screen still there); the rows after a fold of the first root read
/// from it; a filter keystroke (`4` then `42`, the second narrowing the first); and the terms with
/// a key: a kind and a component over every entity, a letter typed beside them, and a refresh of
/// the panel while it asks for a state.
fn hierarchy_section(entities: &[atlas_project::EntityRow]) -> String {
    use crate::panels::hierarchy::index::{IndexCache, TreeIndex};
    use crate::panels::hierarchy::query::{Finder, Query};
    use std::collections::{BTreeMap, BTreeSet};
    let none = BTreeMap::new();
    let first = entities.first().map(|e| e.id.clone());
    let folded: BTreeSet<String> = first.into_iter().collect();
    let build = fastest(|| TreeIndex::build(entities, &none));
    let mut cache = IndexCache::default();
    let text = atlas_history::Hash::of(b"profile");
    let mut screen = None;
    for revision in 0..2 {
        let _ = cache.index(entities, revision, text, &none);
        screen = Some(cache.rows(&BTreeSet::new(), ""));
    }
    let mut revision = 2;
    let edit = fastest(|| {
        revision += 1;
        let _ = cache.index(entities, revision, text, &none);
        // The rows that read the index before are gone before the next edit.
        screen = None;
    });
    drop(screen);
    let fold = fastest(|| cache.rows(&folded, ""));
    let unfold = fastest(|| cache.rows(&BTreeSet::new(), ""));
    let key = (0..HIERARCHY_RUNS)
        .map(|_| {
            let _ = cache.rows(&BTreeSet::new(), "4");
            let started = Instant::now();
            std::hint::black_box(cache.rows(&BTreeSet::new(), "42"));
            started.elapsed()
        })
        .min()
        .unwrap_or_default();
    // Each text asked after the one before it.
    let index = cache.current();
    let after = |before: &str, text: &str| {
        let (before, query) = (Query::parse(before), Query::parse(text));
        let asked = (0..HIERARCHY_RUNS).map(|_| {
            let mut finder = Finder::default();
            let no = |_, _: &str| false;
            let _ = finder.find(&before, entities, index, 1, &no);
            let started = Instant::now();
            std::hint::black_box(finder.find(&query, entities, index, 1, &no));
            started.elapsed()
        });
        asked.min().unwrap_or_default().as_secs_f64() * 1e3
    };
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    format!(
        "hierarchy over {} entities, fastest of {HIERARCHY_RUNS}: index build {:.3} ms, index after an edit {:.3} ms, fold {:.3} ms, unfold {:.3} ms, filter keystroke {:.3} ms
terms with a key: t:physics {:.3} ms, c:rigid {:.3} ms, c:rigid with 4 then 42 {:.3} ms, is:hidden refresh {:.3} ms
",
        entities.len(),
        ms(build),
        ms(edit),
        ms(fold),
        ms(unfold),
        ms(key),
        after("4", "t:physics"),
        after("4", "c:rigid"),
        after("c:rigid 4", "c:rigid 42"),
        after("is:hidden", "is:hidden"),
    )
}

/// The budget table of the project's settings.
fn project_budgets(dir: &std::path::Path) -> Result<Budgets, String> {
    let text = std::fs::read_to_string(dir.join(atlas_project::MANIFEST_FILE))
        .map_err(|e| e.to_string())?;
    let manifest = atlas_project::Manifest::parse(atlas_project::MANIFEST_FILE, &text)
        .map_err(|e| e.to_string())?;
    let mut budgets = Budgets::default();
    for (name, ms) in atlas_project::profile_budgets(dir, &manifest).map_err(|e| e.to_string())? {
        budgets.insert(
            name,
            Duration::try_from_secs_f64(ms / 1000.0).unwrap_or(Duration::MAX),
        );
    }
    Ok(budgets)
}

/// The zones of the idle frame per frame over `frames` frames (`None`: the build records no
/// zones), the zones over their budget on average, and the hitch ring.
fn zone_section(
    zones: Option<&Trace>,
    frames: usize,
    budgets: &Budgets,
    ring: &HitchRing,
) -> String {
    let Some(zones) = zones else {
        return "zones not compiled in (build with --features profile)
"
        .to_owned();
    };
    let frames = frames.max(1) as u64;
    let mut out = format!(
        "zones of the idle frame, milliseconds per frame over {frames} frames
"
    );
    out.push_str(&zones.breakdown(frames));
    let average: Vec<atlas_profile::ZoneStat> = zones
        .zone_stats()
        .into_iter()
        .map(|mut stat| {
            stat.total_ns /= frames;
            stat
        })
        .collect();
    for over in budgets.over(&average) {
        let _ = writeln!(
            out,
            "over budget: {} {:.3} ms a frame, budget {:.3} ms",
            over.name,
            over.spent_ns as f64 / 1e6,
            over.budget_ns as f64 / 1e6
        );
    }
    out.push_str(&ring.dump());
    out
}

fn field_count(fields: &[(String, atlas_reflect::Value)]) -> usize {
    fields
        .iter()
        .map(|(_, v)| match v {
            atlas_reflect::Value::Struct(inner) => 1 + inner.len(),
            _ => 1,
        })
        .sum()
}

// The flat scale scenes of `atlas-scene` (standard library only), so the Studio is measured
// over the same generated scenes the load benchmark reads.
#[cfg(test)]
#[path = "../../../framework/atlas-scene/benches/scale/flat.rs"]
pub(crate) mod scale_flat;

#[cfg(test)]
mod scale_tests {
    use std::path::PathBuf;

    use atlas_reflect::Value;

    use super::scale_flat as flat;
    use super::ProfileOptions;
    use crate::session::ThemeChoice;
    use crate::strings::Lang;
    use crate::tests::bridge;

    /// The rows of the split of one frame (the passes of the interface host), in pass order.
    const FRAME_ZONES: [&str; 4] = [
        "frame total",
        "ui passes (events, declare, reconcile, style, layout)",
        "paint pass (draw list and damage)",
        "software paint",
    ];

    /// A new project in its own folder with a generated flat scene of `entities` entities.
    fn project(test: &str, entities: usize) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("atlas-studio-scale-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        atlas_project::create_project(&dir).unwrap();
        flat::write_scene(&dir, entities, flat::SEED).unwrap();
        dir
    }

    fn options(dir: PathBuf, frames: usize) -> ProfileOptions {
        ProfileOptions {
            session: crate::studio_support::options((800, 600), Lang::En, ThemeChoice::Dark),
            frames,
            project: Some(dir),
        }
    }

    #[test]
    fn profile_project_case_reports_frame_zones_for_generated_project() {
        let dir = project("profile", flat::SCALES[0]);
        let table = super::run(&options(dir.clone(), 3), &bridge());
        let _ = std::fs::remove_dir_all(&dir);
        let table = table.unwrap();
        for row in [
            "1000 entities",
            "project open",
            "first frame",
            "idle",
            "hierarchy scroll",
            "inspector scroll",
        ] {
            assert!(table.contains(row), "no {row} in\n{table}");
        }
        for zone in FRAME_ZONES {
            assert!(table.contains(zone), "no row {zone} in\n{table}");
        }
        // The project open is a time in milliseconds on the header line.
        let open = table.lines().find(|l| l.contains("project open")).unwrap();
        assert!(open.contains(" ms"), "{open}");
        if atlas_profile::ENABLED {
            for zone in ["ui.frame", "ui.declare", "ui.layout", "ui.paint_pass"] {
                assert!(
                    table.contains(zone),
                    "no zone {zone} in
{table}"
                );
            }
        } else {
            assert!(table.contains("zones not compiled in"), "{table}");
        }
    }

    /// The Hierarchy measurements of T-166 over the generated scenes of 10 000 and 100 000
    /// entities; run in release with `--ignored --nocapture` to read the numbers.
    #[test]
    #[ignore = "a measurement: run in release with --ignored --nocapture (T-166)"]
    fn hierarchy_goals_at_scale() {
        for entities in [flat::SCALES[1], flat::SCALES[2]] {
            let dir = project(&format!("hierarchy-{entities}"), entities);
            let mut opened = atlas_project::Session::open(&dir).unwrap();
            let scene = opened.open_scene(flat::SCENE_PATH).unwrap();
            assert_eq!(scene.entities().len(), entities);
            let line = super::hierarchy_section(scene.entities());
            let _ = std::fs::remove_dir_all(&dir);
            println!("{line}");
            // The same tree as a person makes it: named entities with components.
            let mut named = scene.entities().to_vec();
            for (i, e) in named.iter_mut().enumerate() {
                let channel = |c: &str| (c.to_owned(), Value::Float((i % 9) as f64 / 8.0));
                let look = ["r", "g", "b"].map(channel).to_vec();
                e.name = Some(format!("Crate {i}"));
                e.fields.push(("Look".to_owned(), Value::Struct(look)));
                let body = ("RigidBody".to_owned(), Value::Struct(Vec::new()));
                e.fields.push(body);
            }
            println!(
                "named, with components: {}",
                super::hierarchy_section(&named)
            );
        }
    }

    #[test]
    fn studio_profile_prints_zone_breakdown() {
        use std::time::Duration;

        use atlas_profile::{Budgets, Event, EventKind, HitchRing, Trace};

        let zone = |name, depth, start_ms: u64, ms: u64| Event {
            name,
            thread: 1,
            start_ns: start_ms * 1_000_000,
            depth,
            kind: EventKind::Zone {
                duration_ns: ms * 1_000_000,
            },
        };
        // Two idle frames of 72 ms, almost all of it in the layout.
        let trace = Trace::from_parts(
            vec![
                zone("ui.frame", 0, 0, 72),
                zone("ui.layout", 1, 0, 60),
                zone("ui.declare", 1, 60, 10),
                zone("ui.frame", 0, 100, 72),
                zone("ui.layout", 1, 100, 60),
                zone("ui.declare", 1, 160, 10),
            ],
            0,
            vec![(1, "main".to_owned())],
        );
        let mut budgets = Budgets::default();
        budgets.insert("ui.layout", Duration::from_millis(2));
        let mut ring = HitchRing::new(4);
        assert!(ring.push(7, &trace, &budgets));
        let text = super::zone_section(Some(&trace), 2, &budgets, &ring);
        assert!(text.contains("zones of the idle frame"), "{text}");
        let frame = text.lines().find(|l| l.contains("ui.frame")).unwrap();
        assert!(frame.contains("72.000"), "per frame: {text}");
        let layout = text.lines().find(|l| l.contains("ui.layout")).unwrap();
        assert!(
            layout.starts_with("    ui.layout") && layout.contains("60.000"),
            "{text}"
        );
        assert!(text.contains("over budget: ui.layout"), "{text}");
        assert!(text.contains("hitch frame 7"), "{text}");
        let off = super::zone_section(None, 2, &budgets, &HitchRing::new(4));
        assert!(off.contains("zones not compiled in"), "{off}");
    }
}
