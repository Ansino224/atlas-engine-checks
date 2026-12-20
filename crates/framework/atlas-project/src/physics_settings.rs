//! The physics settings of a project: which backend steps its bodies (`physics.backend`, today
//! only `rapier`) and the gravity of its world (`physics.gravity`, metres per second squared, by
//! default `-9.81` on `Y`), so a project changes its own physics and never the engine's or
//! another project's. The collision layers its bodies use are the ones of `atlas-collision`
//! (one layer model): their names (`collision.layer_names`) and the response of each pair
//! (`collision.response`), kept here as text and read by the run that builds the world. The
//! contact solver ([`ProjectSolver`]: `physics.substeps`, `physics.contact_hertz`,
//! `physics.depenetration_speed`, `physics.deep_contact`) is declared through `atlas-config`,
//! so it appears in the generated settings reference, and a value outside its range is refused
//! here, at the boundary.
//!
//! ```text
//! //! atlas settings 1
//! { physics: { backend: "rapier", gravity: [0.0, -1.62, 0.0], substeps: 4 },
//!   collision: { layer_names: "solid, ghost", response: "solid:ghost=ignore" } }
//! ```

use std::path::Path;

use atlas_config::{Apply, Config, Configurable, Scope, Spec};
use atlas_core::{err, AtlasError, Result};

use atlas_reflect::Value;

use crate::errors::BAD_PHYSICS_SETTING;
use crate::manifest::Manifest;
use crate::settings::{parse_settings, read_settings};

/// The section of the settings that holds the physics settings.
const SECTION: &str = "physics"; // fixed: the settings key prefix of the physics
/// The key of the backend, under [`SECTION`].
const BACKEND: &str = "backend"; // fixed: the settings key of the physics backend
/// The key of the gravity, under [`SECTION`].
const GRAVITY: &str = "gravity"; // fixed: the settings key of the gravity
/// The section of the collision settings (`atlas-collision`'s prefix).
const COLLISION: &str = "collision"; // fixed: the settings key prefix of atlas-collision
/// The key of the layer names, under [`COLLISION`].
const LAYER_NAMES: &str = "layer_names"; // fixed: the settings key of atlas-collision's layer names
/// The key of the response matrix, under [`COLLISION`].
const RESPONSE: &str = "response"; // fixed: the settings key of atlas-collision's response matrix
/// The key of the solver substeps, under [`SECTION`].
const SUBSTEPS: &str = "substeps"; // fixed: the settings key of the solver substeps
/// The solver keys under [`SECTION`] with their ranges (inclusive) and units, in the order of
/// the fields of [`ProjectSolver`].
const SOLVER_KEYS: [(&str, f64, f64, &str); 4] = [
    (SUBSTEPS, 1.0, 64.0, ""),
    ("contact_hertz", 1.0, 10_000.0, "Hz"),
    ("depenetration_speed", 0.01, 100.0, "m/s"),
    ("deep_contact", 0.0, 1.0, "m"),
]; // fixed: the ranges a project may set; atlas-physics refuses only zero or negative values

/// A physics backend a project can choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysicsEngine {
    /// The Rapier backend of `atlas-physics`.
    Rapier,
}

impl PhysicsEngine {
    /// Every backend this engine has, in the order the error message lists them.
    pub const ALL: [Self; 1] = [Self::Rapier]; // fixed: the backends of atlas-physics

    /// The name the settings use.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Rapier => "rapier",
        }
    }
}

/// The physics settings of a project.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectPhysics {
    /// The backend.
    pub backend: PhysicsEngine,
    /// Gravity, metres per second squared.
    pub gravity: [f64; 3],
    /// `collision.layer_names`: the names of the collision layers, separated by commas (name
    /// `k` is layer `k`); empty by default. Checked by `atlas_collision::ResponseMatrix::parse`.
    pub layer_names: String,
    /// `collision.response`: what pairs of layers do (`a:b=collide|sense|ignore`, separated by
    /// commas); empty by default (every pair collides).
    pub response: String,
    /// The contact solver.
    pub solver: ProjectSolver,
}

impl Default for ProjectPhysics {
    /// Rapier, the gravity of the Earth along `-Y`, no layer names (every pair collides) and the
    /// solver defaults.
    fn default() -> Self {
        Self {
            backend: PhysicsEngine::Rapier,
            gravity: [0.0, -9.81, 0.0],
            layer_names: String::new(),
            response: String::new(),
            solver: ProjectSolver::default(),
        }
    }
}

/// The contact solver settings of a project, those of the `SolverSettings` of `atlas-physics`:
/// more substeps and stiffer contacts hold a stack better and cost more.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectSolver {
    /// `physics.substeps`: solver substeps per step, 1 to 64.
    pub substeps: u32,
    /// `physics.contact_hertz`: contact stiffness as a spring frequency (Hz), 1 to 10 000.
    pub contact_hertz: f64,
    /// `physics.depenetration_speed`: the fastest a contact pushes two overlapping bodies apart
    /// (m/s), 0.01 to 100.
    pub depenetration_speed: f64,
    /// `physics.deep_contact`: a contact deeper than this (m) pushes at one point; 0 pushes at
    /// every point. 0 to 1.
    pub deep_contact: f64,
}

impl Default for ProjectSolver {
    /// The defaults of the `SolverSettings` of `atlas-physics` (EP-1, PH-1): 10 substeps,
    /// 150 Hz, 0.5 m/s, 2 cm.
    fn default() -> Self {
        Self {
            substeps: 10,
            contact_hertz: 150.0,
            depenetration_speed: 0.5,
            deep_contact: 0.02,
        }
    }
}

impl Configurable for ProjectSolver {
    const PREFIX: &'static str = SECTION;

    fn specs() -> Vec<Spec> {
        let d = Self::default();
        let docs = [
            "Contact solver substeps per step: more hold stacks and stiff contacts better and cost more",
            "Contact stiffness as a spring frequency; a contact with a fixed body is twice as stiff, and a value above a quarter of the substep rate is clamped",
            "The fastest a contact pushes two overlapping bodies apart",
            "A contact deeper than this pushes at one point, so a body spawned inside another rises straight; 0 pushes at every point",
        ];
        let defaults: [atlas_config::Value; 4] = [
            i64::from(d.substeps).into(),
            d.contact_hertz.into(),
            d.depenetration_speed.into(),
            d.deep_contact.into(),
        ];
        SOLVER_KEYS
            .iter()
            .zip(defaults)
            .zip(docs)
            .map(|((&(key, min, max, unit), default), doc)| {
                Spec::new(format!("{SECTION}.{key}"), default)
                    .range(min, max)
                    .unit(unit)
                    .scope(Scope::Simulation)
                    .apply(Apply::Restart)
                    .doc(doc)
            })
            .collect()
    }

    fn read(config: &Config) -> Self {
        let d = Self::default();
        let float = |key: &str, default: f64| {
            config
                .get_float(&format!("{SECTION}.{key}"))
                .unwrap_or(default)
        };
        Self {
            substeps: config
                .get_int(&format!("{SECTION}.{SUBSTEPS}"))
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(d.substeps),
            contact_hertz: float("contact_hertz", d.contact_hertz),
            depenetration_speed: float("depenetration_speed", d.depenetration_speed),
            deep_contact: float("deep_contact", d.deep_contact),
        }
    }
}

/// Reads the solver keys of the `physics` section into `out`, each checked against its range
/// (`physics.substeps` a whole number).
fn solver(
    section: &Value,
    out: &mut ProjectSolver,
    bad: impl Fn(&str, &str) -> AtlasError,
) -> Result<()> {
    for (at, (key, min, max, unit)) in SOLVER_KEYS.into_iter().enumerate() {
        let Some(value) = section.field(key) else {
            continue;
        };
        let whole = key == SUBSTEPS;
        let read = match value {
            Value::Float(_) if whole => None,
            other => number(other),
        };
        let unit = if unit.is_empty() {
            String::new()
        } else {
            format!(" {unit}")
        };
        let what = if whole { "a whole number" } else { "a number" };
        let x = read.filter(|x| (min..=max).contains(x)).ok_or_else(|| {
            bad(
                &format!("{SECTION}.{key}"),
                &format!("it must be {what} from {min} to {max}{unit}"),
            )
        })?;
        match at {
            0 => out.substeps = x as u32,
            1 => out.contact_hertz = x,
            2 => out.depenetration_speed = x,
            _ => out.deep_contact = x,
        }
    }
    Ok(())
}

/// Reads `collision.layer_names` and `collision.response` of the settings `document` into
/// `out`; the other keys of the section belong to the collision world.
fn collision_layers(
    document: &Value,
    out: &mut ProjectPhysics,
    bad: impl Fn(&str, &str) -> AtlasError,
) -> Result<()> {
    let Some(section) = document.field(COLLISION) else {
        return Ok(());
    };
    if !matches!(section, Value::Struct(_)) {
        return Err(bad(COLLISION, "it must be a struct of settings"));
    }
    for (key, into) in [
        (LAYER_NAMES, &mut out.layer_names),
        (RESPONSE, &mut out.response),
    ] {
        if let Some(value) = section.field(key) {
            let Value::Str(text) = value else {
                return Err(bad(&format!("{COLLISION}.{key}"), "it must be a text"));
            };
            into.clone_from(text);
        }
    }
    Ok(())
}

/// A number of the settings (a whole number counts).
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Float(x) => Some(*x),
        Value::Int(n) => Some(*n as f64),
        Value::UInt(n) => Some(*n as f64),
        _ => None,
    }
}

/// Three numbers.
fn vector(value: &Value) -> Option<[f64; 3]> {
    let Value::List(items) = value else {
        return None;
    };
    let [x, y, z] = items.as_slice() else {
        return None;
    };
    Some([number(x)?, number(y)?, number(z)?])
}

/// The physics settings of the settings text `text` (read from `file`): the defaults
/// ([`ProjectPhysics::default`]) with `physics.backend`, `physics.gravity` and the solver keys
/// ([`ProjectSolver`]) where they are set, and `collision.layer_names` and `collision.response`
/// as text. The settings text is read with the strict [`atlas_format::Limits::default`].
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0025` naming the key when `physics`
/// or `collision` is not a struct, `physics.backend` is not the name of a backend of this
/// engine, `physics.gravity` is not three numbers, a solver key is not a number in its range
/// (`physics.substeps` a whole one), or a layer setting is not a text.
pub fn physics_settings_of(file: &str, text: &str) -> Result<ProjectPhysics> {
    let bad = |key: &str, reason: &str| -> AtlasError {
        err!(BAD_PHYSICS_SETTING, key = key, file = file, reason = reason)
    };
    let mut out = ProjectPhysics::default();
    let document = parse_settings(file, text)?;
    collision_layers(&document.value, &mut out, bad)?;
    let Some(section) = document.value.field(SECTION) else {
        return Ok(out);
    };
    if !matches!(section, Value::Struct(_)) {
        return Err(bad(SECTION, "it must be a struct of settings"));
    }
    if let Some(value) = section.field(BACKEND) {
        let known: Vec<&str> = PhysicsEngine::ALL.iter().map(|b| b.name()).collect();
        let known = known.join(", ");
        let key = format!("{SECTION}.{BACKEND}");
        let Value::Str(name) = value else {
            return Err(bad(&key, &format!("it must be a backend name: {known}")));
        };
        out.backend = PhysicsEngine::ALL
            .into_iter()
            .find(|b| b.name() == name)
            .ok_or_else(|| {
                bad(
                    &key,
                    &format!(
                        "`{name}` is not a backend of this engine; the known ones are: {known}"
                    ),
                )
            })?;
    }
    if let Some(value) = section.field(GRAVITY) {
        out.gravity = vector(value).ok_or_else(|| {
            bad(
                &format!("{SECTION}.{GRAVITY}"),
                "it must be three numbers, metres per second squared, such as [0, -9.81, 0]",
            )
        })?;
    }
    solver(section, &mut out.solver, bad)?;
    Ok(out)
}

/// The physics settings of the project in `dir`: [`physics_settings_of`] over its settings
/// document, or the defaults when the project has no settings file.
///
/// # Errors
/// `ATL-PROJECT-0005` when the settings file exists but cannot be read; the errors of
/// [`physics_settings_of`].
pub fn physics_settings(dir: &Path, manifest: &Manifest) -> Result<ProjectPhysics> {
    match read_settings(dir, manifest)? {
        Some(text) => physics_settings_of(&manifest.settings, &text),
        None => Ok(ProjectPhysics::default()),
    }
}
