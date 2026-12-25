//! The autosave settings, declared once through `atlas-config` (typed, ranged, documented; they
//! appear in the generated settings reference), and the viewport's snap state and gizmo size,
//! person settings saved in the person's layer (studio-ux-v2 TT-2 and TT-6). Two layers are read: the project's
//! `studio.config.atl` (the `Project` layer, shared with the team) and the person's
//! `.atlas/studio.config.atl` (the `User` layer, never committed); the person's layer wins.

use std::path::Path;
use std::time::Duration;

use atlas_config::{Apply, Config, Configurable, Layer, Scope, Spec};
use atlas_core::Result;

use crate::viewport::snap::Snap;

/// The project layer file.
pub const PROJECT_FILE: &str = atlas_project::STUDIO_CONFIG_FILE; // fixed: written by `project.create` too
/// The person's layer file.
pub const USER_FILE: &str = ".atlas/studio.config.atl"; // fixed: the person's layer of the project folder

/// When autosave writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutosaveSettings {
    /// A snapshot at least this often while there are changes.
    pub interval: Duration,
    /// A snapshot after the person has been idle this long with changes.
    pub idle: Duration,
    /// The journal is flushed at most this long after a change.
    pub flush: Duration,
    /// Snapshots kept.
    pub ring: usize,
}

impl Default for AutosaveSettings {
    fn default() -> Self {
        Self {
            interval: Duration::from_mins(1),
            idle: Duration::from_secs(5),
            flush: Duration::from_secs(1),
            ring: 10,
        }
    }
}

impl Configurable for AutosaveSettings {
    const PREFIX: &'static str = "studio.autosave";

    fn specs() -> Vec<Spec> {
        let d = Self::default();
        let secs = |v: Duration| i64::try_from(v.as_secs()).unwrap_or(i64::MAX);
        let ms = |v: Duration| i64::try_from(v.as_millis()).unwrap_or(i64::MAX);
        vec![
            Spec::new("studio.autosave.interval", secs(d.interval))
                .range(5.0, 600.0)
                .unit("s")
                .scope(Scope::Presentation)
                .apply(Apply::Live)
                .doc("A snapshot of the unsaved documents at least this often while the person keeps editing"),
            Spec::new("studio.autosave.idle", secs(d.idle))
                .range(1.0, 120.0)
                .unit("s")
                .scope(Scope::Presentation)
                .apply(Apply::Live)
                .doc("A snapshot once the person has not edited for this long"),
            Spec::new("studio.autosave.flush", ms(d.flush))
                .range(100.0, 10_000.0)
                .unit("ms")
                .scope(Scope::Presentation)
                .apply(Apply::Live)
                .doc("The edit journal reaches the disk at most this long after a change (the most work a crash can lose)"),
            Spec::new("studio.autosave.ring", i64::try_from(d.ring).unwrap_or(10))
                .range(1.0, 100.0)
                .scope(Scope::Presentation)
                .apply(Apply::Live)
                .doc("Snapshots kept, so an earlier one can be used when the latest is damaged"),
        ]
    }

    fn read(config: &Config) -> Self {
        let d = Self::default();
        let int = |key: &str| config.get_int(key).and_then(|v| u64::try_from(v).ok());
        Self {
            interval: int("studio.autosave.interval").map_or(d.interval, Duration::from_secs),
            idle: int("studio.autosave.idle").map_or(d.idle, Duration::from_secs),
            flush: int("studio.autosave.flush").map_or(d.flush, Duration::from_millis),
            ring: int("studio.autosave.ring")
                .and_then(|v| usize::try_from(v).ok())
                .unwrap_or(d.ring),
        }
    }
}

/// The person's gizmo size, percent of the default handle length (studio-ux-v2 TT-6): a person
/// setting saved in the person's layer like the snap state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GizmoSize(pub u16);

impl GizmoSize {
    /// The setting.
    pub const KEY: &'static str = "studio.gizmo.size"; // fixed: a setting key
    /// The default, percent.
    pub const DEFAULT: u16 = 100; // fixed: the handle length of SIZE_FRACTION
    /// The smallest size, percent.
    pub const MIN: u16 = 60; // fixed: the design's range (studio-ux-v2 4, item 13)
    /// The largest size, percent.
    pub const MAX: u16 = 200; // fixed: the design's range
    /// The change of one press of keypad plus or minus, percent.
    pub const STEP: u16 = 10; // fixed: ten steps from the smallest to the default and back

    /// This size moved by `steps` presses, kept in the range.
    #[must_use]
    pub fn stepped(self, steps: i32) -> Self {
        let next = i32::from(self.0) + steps * i32::from(Self::STEP);
        let kept = next.clamp(i32::from(Self::MIN), i32::from(Self::MAX));
        Self(u16::try_from(kept).unwrap_or(Self::DEFAULT))
    }

    /// The factor of the handle length (1 at 100 percent).
    #[must_use]
    pub fn factor(self) -> f64 {
        f64::from(self.0) / 100.0
    }

    /// The size of the factor `f`, to the nearest percent within the range.
    #[must_use]
    pub fn of_factor(f: f64) -> Self {
        let percent = (f * 100.0)
            .round()
            .clamp(f64::from(Self::MIN), f64::from(Self::MAX));
        Self(percent as u16)
    }
}

impl Default for GizmoSize {
    fn default() -> Self {
        Self(Self::DEFAULT)
    }
}

impl Configurable for GizmoSize {
    const PREFIX: &'static str = "studio.gizmo";

    fn specs() -> Vec<Spec> {
        vec![Spec::new(Self::KEY, i64::from(Self::DEFAULT))
            .range(f64::from(Self::MIN), f64::from(Self::MAX))
            .unit("%")
            .scope(Scope::Presentation)
            .apply(Apply::Live)
            .doc("The size of the viewport's transform handles; keypad plus and minus change it while the viewport has the focus")]
    }

    fn read(config: &Config) -> Self {
        config
            .get_int(Self::KEY)
            .and_then(|v| u16::try_from(v).ok())
            .map_or_else(Self::default, Self)
    }
}

/// Whether the project places what is added by kind (hierarchy-organisation 3.3): a project
/// setting, off until a new project's template or Organise by Kind writes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sections(pub bool);

impl Sections {
    const KEY: &'static str = "studio.hierarchy.sections"; // fixed: a setting key
}

impl Configurable for Sections {
    const PREFIX: &'static str = "studio.hierarchy";

    fn specs() -> Vec<Spec> {
        vec![Spec::new(Self::KEY, false)
            .scope(Scope::Presentation)
            .apply(Apply::Live)
            .doc("What the Studio adds goes in the section of its kind (World, Lighting, Cameras, Interface, Audio), made when it is missing; a new project has it on and Organise by Kind turns it on in the project's `studio.config.atl`")]
    }

    fn read(config: &Config) -> Self {
        Self(config.get_bool(Self::KEY) == Some(true))
    }
}

/// Every Studio setting these files hold: autosave, the viewport's snap ([`Snap`]), the gizmo
/// size ([`GizmoSize`]) and the placement by kind ([`load_sections`]).
fn studio_config() -> Result<Config> {
    let mut config = Config::new(Vec::new())?;
    config.register(AutosaveSettings::specs())?;
    config.register(Snap::specs())?;
    config.register(GizmoSize::specs())?;
    config.register(Sections::specs())?;
    Ok(config)
}

/// Reads `file` of `root`, if there is one, into `layer`.
fn read_layer(config: &mut Config, root: &Path, file: &str, layer: Layer) -> Result<()> {
    let Ok(text) = std::fs::read_to_string(root.join(file)) else {
        return Ok(());
    };
    atlas_format::load_config(config, layer, file, &text, &atlas_format::Limits::default())
}

/// The settings of a project folder: the declared defaults, then the project file, then the
/// person's file; with the first file that does not read.
fn layered(root: &Path) -> (Option<Config>, Option<atlas_core::AtlasError>) {
    let mut config = match studio_config() {
        Ok(c) => c,
        Err(e) => return (None, Some(e)),
    };
    let mut problem = None;
    for (file, layer) in [(PROJECT_FILE, Layer::Project), (USER_FILE, Layer::User)] {
        if let Err(e) = read_layer(&mut config, root, file, layer) {
            problem.get_or_insert(e);
        }
    }
    (Some(config), problem)
}

/// The settings of a project folder: the declared defaults, then the project file, then the
/// person's file. A file that does not read is returned as an error with the settings of the
/// layers that did.
///
/// # Errors
/// The first file that does not read (`ATL-FORMAT-*` or `ATL-CFG-*`); the other layers still
/// apply.
pub fn load(root: &Path) -> (AutosaveSettings, Option<atlas_core::AtlasError>) {
    let (config, problem) = layered(root);
    (
        config.map_or_else(AutosaveSettings::default, |c| AutosaveSettings::read(&c)),
        problem,
    )
}

/// The snap state of a project folder, read like [`load`] (a file that does not read is
/// reported there, when the project opens).
#[must_use]
pub fn load_snap(root: &Path) -> Snap {
    layered(root)
        .0
        .map_or_else(Snap::default, |c| Snap::read(&c))
}

/// Saves `snap` in the person's layer of the project at `root` (`.atlas/studio.config.atl`),
/// keeping what else that file says. Returns whether the file was written.
///
/// # Errors
/// `ATL-CFG-*` for a step outside its range; the error of the person's file when it does not
/// read (it is not overwritten); `ATL-FORMAT-0017` when it cannot be written.
pub fn save_snap(root: &Path, snap: &Snap) -> Result<bool> {
    save_user(root, &snap.entries())
}

/// The gizmo size of a project folder, percent, read like [`load_snap`].
#[must_use]
pub fn load_gizmo_size(root: &Path) -> u16 {
    layered(root)
        .0
        .map_or_else(GizmoSize::default, |c| GizmoSize::read(&c))
        .0
}

/// Saves the gizmo size in the person's layer of the project at `root`, like [`save_snap`].
///
/// # Errors
/// As [`save_snap`]; `ATL-CFG-*` for a size outside 60 to 200.
pub fn save_gizmo_size(root: &Path, size: GizmoSize) -> Result<bool> {
    save_user(root, &[(GizmoSize::KEY, i64::from(size.0).into())])
}

/// Whether the project at `root` places what is added by kind, read like [`load_snap`].
#[must_use]
pub fn load_sections(root: &Path) -> bool {
    layered(root).0.is_some_and(|c| Sections::read(&c).0)
}

/// Saves whether the project at `root` places what is added by kind, in the project's layer
/// (`studio.config.atl`), keeping what else that file says.
///
/// # Errors
/// As [`save_snap`], of the project's file.
pub fn save_sections(root: &Path, on: bool) -> Result<bool> {
    let entries = [(Sections::KEY, on.into())];
    save_layer(root, PROJECT_FILE, Layer::Project, &entries)
}

/// Sets `entries` in the person's layer of the project at `root` ([`save_layer`]).
fn save_user(root: &Path, entries: &[(&str, atlas_config::Value)]) -> Result<bool> {
    save_layer(root, USER_FILE, Layer::User, entries)
}

/// Sets `entries` in the `file` of one layer of the project at `root`, keeping what else that
/// file says. Returns whether the file was written.
fn save_layer(
    root: &Path,
    file: &str,
    layer: Layer,
    entries: &[(&str, atlas_config::Value)],
) -> Result<bool> {
    let mut config = studio_config()?;
    read_layer(&mut config, root, file, layer)?;
    for (key, value) in entries {
        config.set(layer, key, value.clone())?;
    }
    let path = root.join(file);
    if let Some(folder) = path.parent() {
        // A folder that cannot be made shows as the write error below.
        let _ = std::fs::create_dir_all(folder);
    }
    atlas_format::save_config(&config, layer, &path)
}
