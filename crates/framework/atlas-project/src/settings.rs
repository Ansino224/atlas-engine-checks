//! What a project's settings document changes in how its documents are read: today the most
//! values a document may hold (`format.max_values`), so a large scene can raise the limit for
//! that project only and never for the engine or another project; and the profile budget
//! table (`profile.budgets`), the milliseconds the project allows each profiler zone in one
//! frame, which `atlas-studio --profile` and `atlas run --stats` report against. It also holds
//! the catalogue of every setting the document may hold ([`settings_catalogue`], CN-2).
//!
//! ```text
//! //! atlas settings 1
//! { format: { max_values: 2000000 }, profile: { budgets: { ui: { layout: 2 }, physics: 1.5 } } }
//! ```

use std::path::Path;

use atlas_collision::{CollisionSettings, ResponseMatrix};
use atlas_config::{Apply, Config, Configurable, Scope, Spec};
use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, Document, Limits};
use atlas_reflect::Value;

use crate::audio_settings::preload_sounds_of;
use crate::errors::{BAD_BUDGET, BAD_PHYSICS_SETTING, BAD_SETTING, PROJECT_IO, RETIRED_SETTING};
use crate::feedback_settings::{feedback_settings_of, ProjectFeedback};
use crate::input_map::{named_file, INPUT_MAP_FILE};
use crate::log_settings::log_settings_of;
use crate::manifest::Manifest;
use crate::pack_settings::pack_include_of;
use crate::physics_settings::{physics_settings_of, PhysicsEngine, ProjectPhysics, ProjectSolver};
use crate::player_settings::{kept_player_settings_of, player_settings_of, player_specs};
use crate::render_settings::{render_settings_of, ProjectRender};
use crate::report_settings::{report_settings_of, ProjectReports};
use crate::run_settings::{run_specs, run_values_of};
use crate::save_kinds::{
    save_ceiling_of, save_kinds_file_of, DEFAULT_SAVE_MIB, MAX_SAVE_MIB, SAVES_KINDS,
    SAVES_MAX_MIB, SAVE_KINDS_FILE,
};
use crate::scripts::script_files_of;
use crate::view_settings::{view_settings_of, ProjectView};

/// The version of the project settings document this build reads (`//! atlas settings 1`); every
/// reader of the settings refuses a newer file.
pub const SETTINGS_VERSION: u32 = 1; // fixed: the settings schema; a change is a format upgrade

/// The section of the settings that holds the format limits.
const SECTION: &str = "format"; // fixed: the settings key prefix of the document limits
/// The key of the most values a document may hold, under [`SECTION`].
const MAX_VALUES: &str = "max_values"; // fixed: the settings key of `Limits::max_items`
/// The section of the settings that holds the profiler settings.
const PROFILE: &str = "profile"; // fixed: the settings key prefix of the profiler
/// The key of the budget table, under [`PROFILE`].
const BUDGETS: &str = "budgets"; // fixed: the settings key of the budget table

fn bad(file: &str, reason: &str) -> AtlasError {
    err!(
        BAD_SETTING,
        key = format!("{SECTION}.{MAX_VALUES}"),
        file = file,
        reason = reason
    )
}

/// Reads the settings text `text` (read from `file`) with the strict [`Limits::default`] and
/// refuses a version newer than [`SETTINGS_VERSION`]; every reader of the settings starts here.
pub(crate) fn parse_settings(file: &str, text: &str) -> Result<Document> {
    let document = parse(file, text, &Limits::default())?;
    document.expect_version(file, SETTINGS_VERSION)?;
    Ok(document)
}

/// The document limits of the settings text `text` (read from `file`): the project limits
/// ([`Limits::project`], sized for one million entities) with `format.max_values` as the most
/// values in one document when it is set. The settings text itself is read with the strict
/// [`Limits::default`].
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0022` when `format` is not a struct
/// or `format.max_values` is not a whole number of at least 1.
pub fn format_limits_of(file: &str, text: &str) -> Result<Limits> {
    let mut limits = Limits::project();
    let document = parse_settings(file, text)?;
    let Some(section) = document.value.field(SECTION) else {
        return Ok(limits);
    };
    if !matches!(section, Value::Struct(_)) {
        return Err(bad(file, "`format` must be a struct of settings"));
    }
    let max = match section.field(MAX_VALUES) {
        None => return Ok(limits),
        Some(Value::UInt(n)) => usize::try_from(*n).ok(),
        Some(Value::Int(n)) => usize::try_from(*n).ok(),
        Some(_) => None,
    };
    match max {
        Some(n) if n >= 1 => {
            limits.max_items = n;
            Ok(limits)
        }
        _ => Err(bad(file, "it must be a whole number of at least 1")),
    }
}

/// The document limits of the project in `dir`: [`format_limits_of`] over its settings
/// document, or [`Limits::project`] when the project has no settings file.
///
/// # Errors
/// `ATL-PROJECT-0005` when the settings file exists but cannot be read; the errors of
/// [`format_limits_of`].
pub fn format_limits(dir: &Path, manifest: &Manifest) -> Result<Limits> {
    match read_settings(dir, manifest)? {
        Some(text) => format_limits_of(&manifest.settings, &text),
        None => Ok(Limits::project()),
    }
}

/// The settings text of the project in `dir`, or `None` when it has no settings file.
pub(crate) fn read_settings(dir: &Path, manifest: &Manifest) -> Result<Option<String>> {
    let path = dir.join(&manifest.settings);
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(err!(
            PROJECT_IO,
            action = "read",
            path = path.display(),
            reason = e
        )),
    }
}

/// The profile budget table of the settings text `text` (read from `file`): each number under
/// `profile.budgets` is the milliseconds a zone may take in one frame, named by its path with
/// dots (`{ ui: { layout: 2 } }` is the zone `ui.layout`), in the order of the document. No
/// table is an empty list.
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0023` naming the key when `profile`
/// or `profile.budgets` is not a struct or a budget is not a number above 0.
pub fn profile_budgets_of(file: &str, text: &str) -> Result<Vec<(String, f64)>> {
    let document = parse_settings(file, text)?;
    let bad = |key: &str, reason: &str| err!(BAD_BUDGET, key = key, file = file, reason = reason);
    let Some(section) = document.value.field(PROFILE) else {
        return Ok(Vec::new());
    };
    if !matches!(section, Value::Struct(_)) {
        return Err(bad(PROFILE, "it must be a struct of settings"));
    }
    let Some(table) = section.field(BUDGETS) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    let mut pending = vec![(format!("{PROFILE}.{BUDGETS}"), String::new(), table)];
    while let Some((key, zone, value)) = pending.pop() {
        let ms = match value {
            Value::Struct(fields) => {
                for (name, inner) in fields.iter().rev() {
                    let zone = if zone.is_empty() {
                        name.clone()
                    } else {
                        format!("{zone}.{name}")
                    };
                    pending.push((format!("{key}.{name}"), zone, inner));
                }
                continue;
            }
            _ if zone.is_empty() => {
                return Err(bad(&key, "it must be a struct of zone budgets"));
            }
            Value::Float(ms) => *ms,
            Value::UInt(ms) => *ms as f64,
            // A negative whole number is an `Int`: it falls here, like text.
            _ => return Err(bad(&key, "it must be a number of milliseconds above 0")),
        };
        if !(ms.is_finite() && ms > 0.0) {
            return Err(bad(&key, "it must be a number of milliseconds above 0"));
        }
        out.push((zone, ms));
    }
    Ok(out)
}

/// The profile budget table of the project in `dir`: [`profile_budgets_of`] over its settings
/// document, or an empty list when the project has no settings file.
///
/// # Errors
/// `ATL-PROJECT-0005` when the settings file exists but cannot be read; the errors of
/// [`profile_budgets_of`].
pub fn profile_budgets(dir: &Path, manifest: &Manifest) -> Result<Vec<(String, f64)>> {
    match read_settings(dir, manifest)? {
        Some(text) => profile_budgets_of(&manifest.settings, &text),
        None => Ok(Vec::new()),
    }
}

/// A setting whose value in the document is not one scalar with a default (a list, a table, or
/// a number a project may leave out): the catalogue declares it as text, with its default
/// written out, and the reader of its section checks its value.
pub(crate) struct DocumentKey {
    /// The key.
    pub(crate) key: &'static str,
    /// What it holds, as the reference and `settings.explain` name it.
    pub(crate) kind: &'static str,
    /// What a project that does not set it has; null when that is nothing.
    pub(crate) default: Value,
    unit: &'static str,
    scope: Scope,
    apply: Apply,
    doc: &'static str,
}

impl DocumentKey {
    fn spec(&self) -> Spec {
        let shown = match &self.default {
            Value::List(items) => {
                let numbers: Vec<String> = items
                    .iter()
                    .filter_map(|item| match item {
                        Value::Float(x) => Some(format!("{x:?}")),
                        _ => None,
                    })
                    .collect();
                format!("[{}]", numbers.join(", "))
            }
            Value::Struct(_) => "{}".to_owned(),
            _ => String::new(),
        };
        Spec::new(self.key, shown)
            .unit(self.unit)
            .scope(self.scope)
            .apply(self.apply)
            .doc(self.doc)
    }
}

/// The settings that are not one scalar.
pub(crate) fn document_keys() -> Vec<DocumentKey> {
    let gravity = ProjectPhysics::default().gravity;
    let key = |key, kind, default, unit, (scope, apply), doc| DocumentKey {
        key,
        kind,
        default,
        unit,
        scope,
        apply,
        doc,
    };
    let simulation = (Scope::Simulation, Apply::Restart);
    let list = || Value::List(Vec::new());
    vec![
        key(
            "audio.preload",
            "list",
            list(),
            "",
            (Scope::Presentation, Apply::Restart),
            "Sound files and sound assets loaded with the scene and packed by an export, for the sounds only code plays",
        ),
        key(
            "log.categories",
            "list",
            list(),
            "",
            (Scope::Engine, Apply::Live),
            "A level per log category, as `category=level` texts (`phys=warning`); the longest category that holds a line decides",
        ),
        key(
            "log.mute",
            "list",
            list(),
            "",
            (Scope::Engine, Apply::Live),
            "Codes whose lines are not printed; a muted error is still in the log file and the crash report",
        ),
        key(
            "pack.include",
            "list",
            list(),
            "",
            (Scope::Engine, Apply::Build),
            "Path patterns of files an export packs besides those the project's documents name",
        ),
        key(
            "physics.bounds",
            "list",
            Value::Null,
            "m",
            simulation,
            "The low and the high corner of the box the world fits in, as two lists of three numbers; unset is no limit",
        ),
        key(
            "physics.gravity",
            "list",
            Value::List(gravity.map(Value::Float).to_vec()),
            "m/s^2",
            simulation,
            "Gravity of the world, as three numbers",
        ),
        key(
            "physics.kill_height",
            "float",
            Value::Null,
            "m",
            simulation,
            "A dynamic body lower than this is removed; unset is no limit",
        ),
        key(
            "player_settings.keep",
            "list",
            Value::Null,
            "",
            (Scope::Presentation, Apply::Restart),
            "The `display.*` and `audio.volume.*` settings an exported game keeps for the person playing when `player_settings.enabled` is true; unset is every one",
        ),
        key(
            "profile.budgets",
            "table",
            Value::Struct(Vec::new()),
            "ms",
            (Scope::Engine, Apply::Restart),
            "The milliseconds each profiler zone may take in one frame, by zone name",
        ),
        key(
            "scripts.files",
            "list",
            Value::Null,
            "",
            simulation,
            "The scripts a run loads, in order; unset is every script under `scripts/`",
        ),
    ]
}

/// The scalar settings this crate reads by hand, besides the systems that declare their own.
fn scalar_specs() -> Vec<Spec> {
    let physics = ProjectPhysics::default();
    let reports = ProjectReports::default();
    let whole = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
    let backends = PhysicsEngine::ALL.map(PhysicsEngine::name);
    vec![
        Spec::new("format.max_values", whole(Limits::project().max_items))
            .range(1.0, 9e15)
            .scope(Scope::Security)
            .apply(Apply::Restart)
            .doc("The most values one document of the project may hold; raise it for a very large scene"),
        Spec::new("input.map", INPUT_MAP_FILE)
            .scope(Scope::Platform)
            .apply(Apply::Restart)
            .doc("The input map document of the project; without that file the engine's default map is used"),
        Spec::new("log.level", "info")
            .choices(&["trace", "debug", "info", "warning", "error"])
            .scope(Scope::Engine)
            .apply(Apply::Live)
            .doc("The lowest level of the lines a run prints and files; errors are never dropped"),
        Spec::new("physics.backend", physics.backend.name())
            .choices(&backends)
            .scope(Scope::Simulation)
            .apply(Apply::Restart)
            .doc("The physics backend that steps the bodies"),
        Spec::new("player_settings.enabled", false)
            .scope(Scope::Presentation)
            .apply(Apply::Restart)
            .doc("Whether an exported game keeps the window and sound settings the person playing changes, in a file of the person's data folder; off, no such file is read or made"),
        Spec::new("reports.keep", whole(reports.keep))
            .range(1.0, 1000.0)
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc("Crash and hang reports kept under `.atlas/reports/`; the oldest beyond this count are removed"),
        Spec::new("reports.log_every_run", reports.log_every_run)
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc("Whether an exported game keeps the log of a run that ended well, the last 5; the log of a run that failed, said an error or was cut is always kept"),
        Spec::new("runtime.crash_watcher", reports.crash_watcher)
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc("An exported game is watched by a small process that writes a report and shows a message when the game crashes"),
        Spec::new(SAVES_KINDS, SAVE_KINDS_FILE)
            .scope(Scope::Simulation)
            .apply(Apply::Restart)
            .doc("The document of the project's save kinds: what each kind of save keeps; without that file the game has none"),
        Spec::new(SAVES_MAX_MIB, DEFAULT_SAVE_MIB.cast_signed())
            .range(1.0, MAX_SAVE_MIB as f64)
            .unit("MiB")
            .scope(Scope::Simulation)
            .apply(Apply::Restart)
            .doc("The most one save of the game may take; a larger one is refused and the slot keeps its earlier save. It is held in memory whole: 100 000 moving bodies take about 200"),
        Spec::new("watchdog.seconds", reports.watchdog_seconds)
            .range(0.0, 3600.0)
            .unit("s")
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc("How long the main loop may stop before a hang report is written, from 0.1; 0 turns the watchdog off"),
    ]
}

/// The `render.*` settings, from the defaults of their reader ([`ProjectRender`]). The renderer
/// declares the same ones (`atlas_render::RenderSettings`), but it brings the graphics layer
/// with it and this crate runs without one, so they are stated here; a test of `atlas-explain`,
/// which sees both, holds the two lists equal.
fn render_specs() -> Vec<Spec> {
    let d = ProjectRender::default();
    let spec = |key: &str, default: atlas_config::Value, doc: &'static str| {
        Spec::new(format!("render.{key}"), default)
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc(doc)
    };
    let int = |n: u32| atlas_config::Value::from(i64::from(n));
    vec![
        spec("aa.mode", d.aa_mode.into(), "Anti-aliasing: `msaa` smooths geometry edges, `fxaa` is a cheap filter of the whole picture, `none` draws hard edges; `smaa` and `taa` use `fxaa` until they exist")
            .choices(&ProjectRender::AA_MODES),
        spec("aa.msaa_samples", int(d.msaa_samples), "Samples per pixel with `msaa` (1, 2, 4 or 8); a count the device lacks goes down to one it has, with a warning")
            .range(1.0, 8.0),
        spec("aa.sharpen", d.sharpen.into(), "Strength of the contrast-adaptive sharpener after anti-aliasing; 0 turns it off")
            .range(0.0, 1.0),
        spec("layer_names", "".into(), "Names of the render layers after layer 0, which is always `default`, separated by commas: up to 31"),
        spec("post.ao", d.ao.into(), "Ambient occlusion: `cheap` darkens the ambient light in corners and where things touch, `off` draws none")
            .choices(&ProjectRender::AO_MODES),
        spec("scale", d.scale.into(), "Render size over display size; below 1 the 3D picture is drawn smaller and scaled up")
            .range(0.25, 1.0),
        spec("shader.features", ProjectRender::EVERY_FEATURE.into(), "The features the materials of the project may use, separated by commas: `all`, or only those named; an option of a material type that needs another one is compiled out, with its variants"),
        spec("shader.pending", d.shader_pending.into(), "What an item shows while the pipelines of its material are made: `ubershader` the slower variant of the type that fits every choice once there is one, `skip` nothing, `placeholder` the plain lit model")
            .choices(&ProjectRender::SHADER_PENDING),
        spec("shader.pipeline_budget", int(d.shader_pipelines), "The most pipelines of a material type; a set of six draws one variant")
            .range(6.0, 16384.0),
        spec("shader.variant_budget", int(d.shader_variants), "The most shaders of a material type: over it its options of the highest rank become constants of the pipeline or branches")
            .range(1.0, 2048.0),
        spec("shadow.contact", d.shadow_contact.into(), "Contact shadows for the sun: a short ray toward it through a depth prepass restores the shadow where thin things touch the ground"),
        spec("shadow.contact.length", d.shadow_contact_length.into(), "How far the contact ray reaches toward the sun, metres")
            .range(0.01, 2.0),
        spec("shadow.contact.steps", int(d.shadow_contact_steps), "Depth samples along the contact ray: more find thinner contacts and cost more")
            .range(4.0, 64.0),
        spec("shadow.contact.thickness", d.shadow_contact_thickness.into(), "How deep a surface is assumed to be, metres: a ray passing farther behind it is not shadowed")
            .range(0.005, 1.0),
        spec("shadow.directional.cascades", int(d.shadow_cascades), "Cascades of the sun's shadow, 1 to 4: more keep near shadows sharp farther out; 1 is one map over the whole distance")
            .range(1.0, 4.0),
        spec("shadow.directional.distance", d.shadow_distance.into(), "How far from the camera the sun's shadow reaches, metres")
            .range(10.0, 5000.0),
        spec("shadow.directional.first_far", d.shadow_first_far.into(), "Where the first cascade ends, metres; below the distance")
            .range(1.0, 200.0),
        spec("shadow.directional.lambda", d.shadow_lambda.into(), "How the cascades after the first split the distance: 0 evenly, 1 logarithmically")
            .range(0.0, 1.0),
        spec("shadow.directional.overlap", d.shadow_overlap.into(), "The part of a cascade the next one starts before it ends, blended to hide the split")
            .range(0.0, 0.5),
        spec("shadow.directional.resolution", int(d.shadow_resolution), "Texels on the side of each cascade's map; four cascades use an atlas twice as wide")
            .range(512.0, 8192.0),
        spec("shadow.filter", d.shadow_filter.into(), "Filter of the sun's shadow edge: `hard` one tap, `pcf3x3` nine taps, `disk16` sixteen taps on a disk")
            .choices(&ProjectRender::SHADOW_FILTERS),
    ]
}

/// What a collision setting a project held says to use instead.
const COLLISION_INSTEAD: &str = "it is an option of atlas-collision for a program that builds its own collision world; the bodies of a project are stepped by physics.backend"; // fixed: boot-and-profiles section 10

/// The keys a project's settings held that no run can obey (RN-2, boot-and-profiles section
/// 10), with what to use instead: how one process starts is said on its command line, and the
/// collision world's own options belong to a program that makes one. They are not in the
/// catalogue; a file that still sets one runs, with `ATL-PROJECT-0047` per key.
pub const RETIRED_SETTINGS: [(&str, &str); 11] = [
    (
        "boot.clock",
        "a run takes its clock from how it is started (`atlas run`, `atlas run --window`)",
    ),
    (
        "boot.log_filter",
        "what a run prints is not a setting of the project",
    ),
    (
        "boot.max_ticks",
        "give the ticks of one run with `atlas run --frames <n>`",
    ),
    (
        "boot.profile",
        "start a run in a window with `atlas run --window`; without it a run is headless",
    ),
    ("collision.broadphase", COLLISION_INSTEAD),
    ("collision.grid_cell_size", COLLISION_INSTEAD),
    ("collision.history_capacity", COLLISION_INSTEAD),
    ("collision.margin_steps", COLLISION_INSTEAD),
    ("collision.max_margin", COLLISION_INSTEAD),
    ("collision.max_refits", COLLISION_INSTEAD),
    ("collision.pair_reuse", COLLISION_INSTEAD),
]; // fixed: boot-and-profiles section 10; a key leaves the catalogue only through this list

/// `ATL-PROJECT-0047` for `key` when it is a retired setting ([`RETIRED_SETTINGS`]).
pub(crate) fn retired_setting(key: &str) -> Option<AtlasError> {
    let (key, instead) = RETIRED_SETTINGS.iter().find(|(k, _)| *k == key)?;
    Some(err!(RETIRED_SETTING, key = key, instead = instead))
}

/// A coded warning (`ATL-PROJECT-0047`) for each retired setting ([`RETIRED_SETTINGS`]) the
/// settings text `text` of `file` still sets, in the order of that list; none for a file that
/// sets none. A run says them and goes on as if the keys were not there.
///
/// # Errors
/// The parse error of the settings document, or the refusal of a newer version.
pub fn retired_settings_of(file: &str, text: &str) -> Result<Vec<AtlasError>> {
    let document = parse_settings(file, text)?.value;
    let set = |key: &str| {
        key.split('.')
            .try_fold(&document, |value, part| value.field(part))
            .is_some()
    };
    Ok(RETIRED_SETTINGS
        .iter()
        .filter(|(key, _)| set(key))
        .map(|(key, instead)| err!(RETIRED_SETTING, key = key, instead = instead))
        .collect())
}

/// The one list of the settings a project's settings document may hold: the run values of a
/// project (which take the place of the boot parameters of `atlas-config`, whose other keys say
/// how one process starts) and every system of the engine a run reads, with their defaults,
/// ranges and documentation. The
/// `settings.*` commands read and write by it, and `atlas-explain --settings` writes the
/// reference from it. Add a system here when a run reads its settings; a declared key no run
/// can obey goes in [`RETIRED_SETTINGS`] instead. The Studio's `studio.*` settings belong to the
/// person and live in files of their own, so they are not in it.
///
/// # Errors
/// If two systems declare the same key or a default is invalid (a test builds it).
pub fn settings_catalogue() -> Result<Config> {
    let mut config = Config::new(run_specs())?;
    config.register(
        CollisionSettings::specs()
            .into_iter()
            .filter(|spec| retired_setting(spec.key()).is_none())
            .collect(),
    )?;
    config.register(ProjectFeedback::specs())?;
    config.register(ProjectSolver::specs())?;
    config.register(ProjectView::specs())?;
    config.register(player_specs())?;
    config.register(render_specs())?;
    config.register(scalar_specs())?;
    config.register(document_keys().iter().map(DocumentKey::spec).collect())?;
    Ok(config)
}

/// The reference page of the settings `config` declares, as Markdown: the catalogue's keys that
/// are not one scalar show the kind they hold in the document.
#[must_use]
pub fn settings_markdown(config: &Config) -> String {
    let kinds = document_keys();
    let mut out = String::new();
    for line in config.reference_markdown().lines() {
        let named = kinds.iter().find_map(|d| {
            let rest = line.strip_prefix(&format!("| `{}` | text |", d.key))?;
            Some(format!("| `{}` | {} |{rest}", d.key, d.kind))
        });
        out.push_str(named.as_deref().unwrap_or(line));
        out.push('\n');
    }
    out
}

/// Reads the section of the settings text that holds `key` as a run does.
///
/// # Errors
/// The error of the reader of that section, naming its key; a layer setting the collision world
/// refuses is `ATL-PROJECT-0025`. The `format` and `runtime` keys are held whole by their
/// declaration.
pub(crate) fn check_section(file: &str, text: &str, key: &str) -> Result<()> {
    match key.split('.').next().unwrap_or_default() {
        "audio" => {
            preload_sounds_of(file, text)?;
            player_settings_of(file, Some(text)).map(drop)
        }
        "boot" => run_values_of(file, text).map(drop),
        "camera" => view_settings_of(file, text).map(drop),
        "collision" => {
            let physics = physics_settings_of(file, text)?;
            let names = &physics.layer_names;
            for (key, response) in [("layer_names", ""), ("response", &physics.response)] {
                let key = format!("collision.{key}");
                ResponseMatrix::parse(names, response)
                    .map_err(|e| err!(BAD_PHYSICS_SETTING, key = key, file = file, reason = e))?;
            }
            Ok(())
        }
        "display" => {
            view_settings_of(file, text)?;
            player_settings_of(file, Some(text)).map(drop)
        }
        "feedback" => feedback_settings_of(file, text).map(drop),
        "input" => named_file(file, text).map(drop),
        "log" => log_settings_of(file, text).map(drop),
        "pack" => pack_include_of(file, text).map(drop),
        "physics" => physics_settings_of(file, text).map(drop),
        "player_settings" => kept_player_settings_of(file, Some(text)).map(drop),
        "profile" => profile_budgets_of(file, text).map(drop),
        "render" => render_settings_of(file, text).map(drop),
        "reports" | "watchdog" => report_settings_of(file, text).map(drop),
        "saves" => {
            save_kinds_file_of(file, text)?;
            save_ceiling_of(file, text).map(drop)
        }
        "scripts" => script_files_of(file, text).map(drop),
        _ => Ok(()),
    }
}
