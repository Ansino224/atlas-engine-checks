//! Loading a project for a run: the manifest and its settings, and the entry scene spawned into
//! a new simulation, read through the run's [`ContentSource`]. Nothing is written.

use atlas_core::{err, Result};
use atlas_input::Input;
use atlas_math::Seed;
use atlas_project::errors::NO_MANIFEST;
use atlas_project::{
    format_limits_of, profile_budgets_of, Manifest, INPUT_MAP_FILE, MANIFEST_FILE,
};
use atlas_reflect::Value;
use atlas_scene::{spawn_flat_registered, FlattenCache, FlattenLimits, Prefab, PrefabLibrary};
use atlas_scene_render::Shading;
use atlas_sim::SimConfig;

use super::{Project, RATE_HZ, RUN_SEED};
use crate::content::{io_error, read_text, read_text_or_missing, utf8, ContentSource};

/// The manifest of a project and the settings a run reads from it, in the order they are read
/// (the first that fails is the error of the run).
pub(super) struct Settings {
    pub(super) manifest: Manifest,
    pub(super) limits: atlas_format::Limits,
    pub(super) budgets: Vec<(String, f64)>,
    pub(super) reports: atlas_project::ProjectReports,
    pub(super) render: atlas_render::RenderSettings,
    /// The `render.*` settings as read: the sun's cascades of the scene's shading.
    pub(super) project_render: atlas_project::ProjectRender,
    pub(super) input: Input,
    /// The sounds loaded with the scene besides those it names.
    #[cfg(feature = "audio")]
    pub(super) preload: Vec<String>,
    /// The keys of the input map that show and hide the debug overlay.
    #[cfg(feature = "debug-overlay")]
    pub(super) overlay_toggles: Vec<atlas_input::Binding>,
    #[cfg(feature = "physics")]
    pub(super) physics: atlas_project::ProjectPhysics,
}

impl Settings {
    /// Reads the manifest of the project in `source` and its settings (the settings file is
    /// read once; a missing one gives the defaults).
    pub(super) fn read(source: &dyn ContentSource) -> Result<Self> {
        let manifest_text = read_text_or_missing(source, MANIFEST_FILE)?
            .ok_or_else(|| err!(NO_MANIFEST, path = source.name()))?;
        let manifest = Manifest::parse(MANIFEST_FILE, &manifest_text)?;
        let file = manifest.settings.as_str();
        let text = read_text_or_missing(source, file)?;
        let text = text.as_deref();
        let limits = text.map_or_else(
            || Ok(atlas_format::Limits::project()),
            |t| format_limits_of(file, t),
        )?;
        let budgets = text.map_or_else(|| Ok(Vec::new()), |t| profile_budgets_of(file, t))?;
        let reports = text.map_or_else(
            || Ok(atlas_project::ProjectReports::default()),
            |t| atlas_project::report_settings_of(file, t),
        )?;
        #[cfg(feature = "audio")]
        let preload = text.map_or_else(
            || Ok(Vec::new()),
            |t| atlas_project::preload_sounds_of(file, t),
        )?;
        let (render, project_render) = project_render(file, text)?;
        let map = input_map(source, file, text)?;
        let input = map.build()?;
        #[cfg(feature = "physics")]
        let physics = text.map_or_else(
            || Ok(atlas_project::ProjectPhysics::default()),
            |t| atlas_project::physics_settings_of(file, t),
        )?;
        Ok(Self {
            manifest,
            limits,
            budgets,
            reports,
            render,
            project_render,
            input,
            #[cfg(feature = "audio")]
            preload,
            #[cfg(feature = "debug-overlay")]
            overlay_toggles: crate::overlay::toggles_of(&map),
            #[cfg(feature = "physics")]
            physics,
        })
    }
}

/// The project's input map: the document the settings name (`input.map`), else
/// `input.atl` when it exists, else the defaults; with the interface's default actions
/// (as `atlas_project::input_map` reads it from a folder).
fn input_map(
    source: &dyn ContentSource,
    file: &str,
    settings: Option<&str>,
) -> Result<atlas_input::InputMap> {
    let named = match settings {
        Some(text) => atlas_project::input_map_file_of(file, text)?,
        None => None,
    };
    let relative = named.as_deref().unwrap_or(INPUT_MAP_FILE);
    let map = match source.read(relative) {
        Ok(bytes) => atlas_project::input_map_of(relative, &utf8(source, relative, bytes)?)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && named.is_none() => {
            atlas_input::InputMap::defaults()
        }
        Err(e) => return Err(io_error(source, relative, &e)),
    };
    atlas_project::with_ui_actions(map)
}

/// The scene value with what the registry spawns: per entity its `id`, `transform` and the
/// fields named like a registered component, and the `entities`, `relations` and `instances`
/// lists. Every other field is data the run does not interpret.
fn runnable(value: &Value, names: &[&str]) -> Value {
    let Value::Struct(fields) = value else {
        return value.clone();
    };
    let keep_field = |k: &str| k == "id" || k == "transform" || names.contains(&k);
    let fields = fields
        .iter()
        .filter(|(name, _)| matches!(name.as_str(), "entities" | "relations" | "instances"))
        .map(|(name, field)| match (name.as_str(), field) {
            ("entities", Value::List(items)) => {
                let items = items
                    .iter()
                    .map(|item| match item {
                        Value::Struct(f) => Value::Struct(
                            f.iter().filter(|(k, _)| keep_field(k)).cloned().collect(),
                        ),
                        other => other.clone(),
                    })
                    .collect();
                (name.clone(), Value::List(items))
            }
            _ => (name.clone(), field.clone()),
        })
        .collect();
    Value::Struct(fields)
}

/// The project's `render.*` settings: as the renderer's settings, and as read (the sun's
/// cascades go on the scene's shading, [`project_sun_shadow`]).
fn project_render(
    file: &str,
    settings: Option<&str>,
) -> Result<(atlas_render::RenderSettings, atlas_project::ProjectRender)> {
    let r = settings.map_or_else(
        || Ok(atlas_project::ProjectRender::default()),
        |t| atlas_project::render_settings_of(file, t),
    )?;
    let renderer = atlas_render::RenderSettings::from_names(
        (r.aa_mode, r.msaa_samples),
        (r.sharpen, r.scale),
        r.shadow_filter,
    );
    Ok((renderer, r))
}

/// `base` with the sun's cascades of the project's `render.shadow.directional.*` settings
/// (LG-3a); the biases and the filter spacing stay those of `base`. The defaults of
/// [`atlas_project::ProjectRender`] are those of [`atlas_render::SunShadow::default`], so a
/// project that sets no key draws the default sun.
#[must_use]
pub fn project_sun_shadow(
    render: &atlas_project::ProjectRender,
    base: atlas_render::SunShadow,
) -> atlas_render::SunShadow {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the settings reader keeps them in small ranges"
    )]
    let narrow = |v: f64| v as f32;
    atlas_render::SunShadow {
        cascades: render.shadow_cascades,
        distance: narrow(render.shadow_distance),
        first_far: narrow(render.shadow_first_far),
        overlap: narrow(render.shadow_overlap),
        lambda: narrow(render.shadow_lambda),
        resolution: render.shadow_resolution,
        ..base
    }
}

/// The sun's contact shadows of the project's `render.shadow.contact.*` settings (LG-3b): `None`
/// when `render.shadow.contact` is off. On by default, with the defaults of
/// [`atlas_render::ContactShadow::default`]; the renderer draws them only in frames that draw the
/// sun's shadow.
#[must_use]
pub fn project_contact_shadow(
    render: &atlas_project::ProjectRender,
) -> Option<atlas_render::ContactShadow> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the settings reader keeps them in small ranges"
    )]
    let narrow = |v: f64| v as f32;
    render.shadow_contact.then(|| atlas_render::ContactShadow {
        length: narrow(render.shadow_contact_length),
        steps: render.shadow_contact_steps,
        thickness: narrow(render.shadow_contact_thickness),
    })
}

/// `shading` with its sun's shadow (when it casts one) following the project's cascades.
fn with_project_sun(shading: Shading, render: &atlas_project::ProjectRender) -> Shading {
    Shading {
        shadow: shading.shadow.map(|s| project_sun_shadow(render, s)),
        ..shading
    }
}

/// The entry scene of a run: its path, its document value and its shading.
pub(super) struct Scene {
    pub(super) path: String,
    pub(super) document: Value,
    pub(super) shading: Option<Shading>,
}

/// Reads the entry scene (refusing a newer version) and builds the run's simulation with the
/// scene's entities spawned.
pub(super) fn scene_simulation(
    source: &dyn ContentSource,
    settings: &Settings,
    project: &Project,
) -> Result<(Scene, atlas_sim::Simulation)> {
    let path = settings.manifest.entry_scene.clone();
    let document = atlas_format::parse(&path, &read_text(source, &path)?, &settings.limits)?;
    document.expect_version(&path, atlas_project::SCENE_VERSION)?;
    let shading = atlas_scene_render::scene_shading(&document.value)?
        .map(|s| with_project_sun(s, &settings.project_render));
    let prefab = Prefab::from_value(&path, &runnable(&document.value, &project.names))?;
    let mut cache = FlattenCache::new();
    let flat = cache.flatten(&prefab, &PrefabLibrary::new(), &FlattenLimits::default())?;
    let mut sim = atlas_sim::Simulation::new(SimConfig {
        seed: Seed::new(RUN_SEED),
        rate_hz: RATE_HZ,
        threads: project.threads.max(1),
    })?;
    spawn_flat_registered(&mut sim.world, flat, &project.registry)?;
    let scene = Scene {
        path,
        document: document.value,
        shading,
    };
    Ok((scene, sim))
}
