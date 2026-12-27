//! Small programs that each provoke one error code. They are compiled and run by the tests, and
//! the body of each function is copied into the page of its code (`docs/errors/codes`), so an
//! example on a page cannot go stale: if the code or the API changes, the test fails.
//!
//! Rules: one function per code, named after the code; the body is self-contained (the page shows
//! the body only); the function returns the error the program ends with.

use atlas_assets::{AssetEntry, AssetIndex, Project, ProjectLimits, ProjectPath};
use atlas_cli::{create_from_template, decode_table, parse_args, Summary};
use atlas_collision::{
    fit_ball, Broadphase, Collider, CollisionWorld, ConvexHull, Cylinder, Heightfield, Polygon,
    ResponseMatrix, Rotation, Shape, TriangleMesh,
};
use atlas_command as command;
use atlas_config::{Config, Layer, Scope, Spec};
use std::time::Duration;

use atlas_core::{
    apply_edits, AppBuilder, AtlasError, BootConfig, Context, Edit, FixedTime, Module, Result, Span,
};
use std::path::Path;

use atlas_determinism::{check_golden, Golden, GoldenMode};
use atlas_ecs::{Access, SimLod, World};
use atlas_format::{
    check_references, index_ids, join_path, parse as format_parse, resolve, to_text, ComposeLimits,
    Document, Limits as FormatLimits, MemorySource, Migrations, StableId,
};
use atlas_handles::HandleTable;
use atlas_history::{Hash, Repo, Store, Tree};
use atlas_image::{compare, Image, ReferenceSet, Tolerance};
use atlas_import::{
    GltfImporter, GltfLimits, ImportSettings, Importer, ImporterSet, TextureImporter,
};
use atlas_input::{ActionMap, InputBuilder};
use atlas_l10n::{Locale, Message, StringTable, Translator};
use atlas_math::{Mat4, Transform, Vec3};
use atlas_mcp::{parse, parse_with, write, DocsRoot, DocsTools, Json, JsonLimits, ToolSet};
use atlas_project::{
    create_project, register as register_project_commands, EngineApi, Manifest, ProjectHost,
    Session,
};
use atlas_reflect::{reflect, TypeRegistry, Value};
use atlas_render::{
    Camera, Capabilities, DeviceCaps, DrawItem, FrameGraph, Light, MeshData, NullRenderer,
    RenderBackend, Size, TexDesc, Tier,
};
use atlas_replay::{Recorder, Recording, Replayer};
use atlas_rhi::TextureFormat;
use atlas_scene::{
    flatten, propagate, spawn_flat_registered, FlattenLimits, LocalTransform, Parent, Prefab,
    PrefabLibrary, Registry,
};
use atlas_sim::{FidelityPolicy, SimConfig, Simulation, System};
use atlas_spatial::{BoxN, SpatialHash, UniformGrid};
use atlas_ui::layout::Len;
use atlas_ui::{Decl, LayoutStyle, NodeKind, UiTree};
use atlas_ui_style::serial::{theme_from_text, theme_to_text, NamedTheme};
use atlas_ui_style::Theme;
use atlas_wire::{
    decode as wire_decode, decode_with as wire_decode_with, quantize, Delta, Limits as WireLimits,
    Snapshot,
};

/// A program and what it is for.
pub struct Sample {
    /// The code the program provokes.
    pub code: &'static str,
    /// One line for the page.
    pub title: &'static str,
    /// The name of the function in this file (the page copies its body).
    pub function: &'static str,
    /// Runs the program.
    pub run: fn() -> AtlasError,
}

// Samples write folders with fixed names inside the temporary folder (the pages show them), so two
// samples must never run at once, in one process or across the threads of a test run.
static SAMPLE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Sample {
    /// Runs the program alone: no other sample runs while it does.
    pub fn execute(&self) -> AtlasError {
        let _alone = SAMPLE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (self.run)()
    }
}

/// One entry of the table: the code, a one-line title and the function that provokes it.
macro_rules! sample {
    ($code:literal, $title:literal, $function:ident) => {
        Sample {
            code: $code,
            title: $title,
            function: stringify!($function),
            run: $function,
        }
    };
}

/// The programs, one group per error domain (`samples/rows_<domain>.rs`, rows in code order),
/// domains in order: a package adds its rows in the file of its own domain.
pub const SAMPLE_GROUPS: &[&[Sample]] = &[
    rows_anim::ROWS,
    rows_asset::ROWS,
    rows_ats::ROWS,
    rows_audio::ROWS,
    rows_camera::ROWS,
    rows_capi::ROWS,
    rows_cfg::ROWS,
    rows_cli::ROWS,
    rows_cmd::ROWS,
    rows_coll::ROWS,
    rows_collab::ROWS,
    rows_core::ROWS,
    rows_determ::ROWS,
    rows_draw::ROWS,
    rows_ecs::ROWS,
    rows_export::ROWS,
    rows_format::ROWS,
    rows_handle::ROWS,
    rows_hist::ROWS,
    rows_image::ROWS,
    rows_import::ROWS,
    rows_input::ROWS,
    rows_install::ROWS,
    rows_l10n::ROWS,
    rows_lang::ROWS,
    rows_level::ROWS,
    rows_lua::ROWS,
    rows_material::ROWS,
    rows_mcp::ROWS,
    rows_nav::ROWS,
    rows_net::ROWS,
    rows_pack::ROWS,
    rows_phys::ROWS,
    rows_platform::ROWS,
    rows_project::ROWS,
    rows_render::ROWS,
    rows_replay::ROWS,
    rows_run::ROWS,
    rows_save::ROWS,
    rows_scene::ROWS,
    rows_scr::ROWS,
    rows_shader::ROWS,
    rows_sim::ROWS,
    rows_spatial::ROWS,
    rows_studio::ROWS,
    rows_test::ROWS,
    rows_text::ROWS,
    rows_ui::ROWS,
    rows_uir::ROWS,
    rows_uis::ROWS,
    rows_wire::ROWS,
];

/// Every program of the table.
pub fn samples() -> impl Iterator<Item = &'static Sample> {
    SAMPLE_GROUPS.iter().flat_map(|group| group.iter())
}
mod rows_anim;
mod rows_asset;
mod rows_ats;
mod rows_audio;
mod rows_camera;
mod rows_capi;
mod rows_cfg;
mod rows_cli;
mod rows_cmd;
mod rows_coll;
mod rows_collab;
mod rows_core;
mod rows_determ;
mod rows_draw;
mod rows_ecs;
mod rows_export;
mod rows_format;
mod rows_handle;
mod rows_hist;
mod rows_image;
mod rows_import;
mod rows_input;
mod rows_install;
mod rows_l10n;
mod rows_lang;
mod rows_level;
mod rows_lua;
mod rows_material;
mod rows_mcp;
mod rows_nav;
mod rows_net;
mod rows_pack;
mod rows_phys;
mod rows_platform;
mod rows_project;
mod rows_render;
mod rows_replay;
mod rows_run;
mod rows_save;
mod rows_scene;
mod rows_scr;
mod rows_shader;
mod rows_sim;
mod rows_spatial;
mod rows_studio;
mod rows_test;
mod rows_text;
mod rows_ui;
mod rows_uir;
mod rows_uis;
mod rows_wire;

mod programs_a;
mod programs_anim;
mod programs_ats;
mod programs_audio;
mod programs_b;
mod programs_c;
mod programs_capi;
mod programs_d;
mod programs_e;
mod programs_export;
mod programs_f;
mod programs_g;
mod programs_group;
mod programs_h;
mod programs_i;
mod programs_install;
mod programs_level;
mod programs_lua;
mod programs_mcp;
mod programs_nav;
mod programs_net;
mod programs_pack;
mod programs_platform;
mod programs_save;
mod programs_scene;
mod programs_shader;
mod programs_test;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of 60 names would hide the rows"
    )
)]
use programs_a::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_anim::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_ats::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_audio::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of 60 names would hide the rows"
    )
)]
use programs_b::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of 60 names would hide the rows"
    )
)]
use programs_c::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_capi::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of 60 names would hide the rows"
    )
)]
use programs_d::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of 60 names would hide the rows"
    )
)]
use programs_e::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_export::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_f::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_g::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_group::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_h::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_i::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_install::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_level::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_lua::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_mcp::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_nav::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_net::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_pack::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_platform::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_save::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_scene::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_shader::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the table names every program of the group and a list of names would hide the rows"
    )
)]
use programs_test::*;

/// Shared setup of the command samples: a registry over a counter with a read, an edit, a build and a dangerous command.
fn cmd_dispatcher(editor: bool) -> command::Dispatcher<i64> {
    let none = || Value::Struct(vec![]);
    let spec = |id: &str, tier: command::Tier| {
        command::CommandSpec::new(
            id,
            "A demo command",
            tier,
            command::Schema::Object(vec![]),
            command::Schema::Any,
            none(),
        )
    };
    let mut registry = command::Registry::<i64>::new();
    let done = |_: &mut i64, _: &Value| Ok(command::Done::new(Value::Null));
    let _ = registry.register(spec("demo.read", command::Tier::Read), done);
    let _ = registry.register(spec("demo.build", command::Tier::Run), done);
    let _ = registry.register(spec("demo.wipe", command::Tier::Dangerous), done);
    let _ = registry.register(spec("demo.focus", command::Tier::Read).editor_only(), done);
    let edit = spec("demo.edit", command::Tier::Edit).undoable();
    let _ = registry.register(edit, |_, _| {
        Ok(command::Done::with_inverse(Value::Null, |_: &mut i64| {
            Ok(())
        }))
    });
    let host = if editor {
        command::HostKind::Editor
    } else {
        command::HostKind::Headless
    };
    command::Dispatcher::new(registry, host)
}

fn cmd_run(grants: command::Grants, id: &str, args: Value, approved: bool) -> AtlasError {
    let mut commands = cmd_dispatcher(false);
    commands.set_default_grants(grants);
    let Ok(actor) = command::Actor::agent("agent-1") else {
        return unexpected();
    };
    let mut request = command::Request::new(id, args);
    request.approved = approved;
    commands
        .run(&mut 0, &actor, &request)
        .err()
        .unwrap_or_else(unexpected)
}

fn asset_entry(id: &str, path: &str) -> Option<AssetEntry> {
    Some(AssetEntry {
        id: StableId::parse(id).ok()?,
        path: ProjectPath::new(path).ok()?,
        hash: Hash::of(path.as_bytes()),
    })
}

/// The first problem of checking the references of `body` in an empty project folder.
fn reference_problem(body: &str) -> AtlasError {
    let folder = std::env::temp_dir().join("atlas-sample-asset-refs");
    let text = format!(
        "//! atlas scene 1
{{ {body} }}
"
    );
    let (Ok(()), Ok(project), Ok(index), Ok(document)) = (
        std::fs::create_dir_all(&folder).map_err(|_| ()),
        Project::open(&folder).map_err(|_| ()),
        AssetIndex::from_entries(asset_entry("tex_9q2x8", "textures/rock.atl")).map_err(|_| ()),
        format_parse("main.scene.atl", &text, &FormatLimits::default()).map_err(|_| ()),
    ) else {
        return unexpected();
    };
    atlas_assets::check_references(&project, Some(&index), "main.scene.atl", &document.value)
        .ok()
        .and_then(|checked| checked.problems.into_iter().next())
        .unwrap_or_else(unexpected)
}

fn project_host() -> (command::Dispatcher<ProjectHost>, ProjectHost) {
    let mut registry = command::Registry::new();
    let _ = register_project_commands(&mut registry);
    (
        command::Dispatcher::new(registry, command::HostKind::Headless),
        ProjectHost::default(),
    )
}

/// Spawns the one-entity scene `fields` through a registry that knows `Crate`.
fn scene_spawn(fields: &str, relations: &str) -> AtlasError {
    #[derive(Default)]
    struct Crate {
        weight: f64,
    }
    reflect!(Crate { weight: f64 });
    let text = format!(
        "//! atlas prefab 1
{{ entities: [ {{ id: \"ent_crate1\", {fields} }}, {{ id: \"ent_crate2\" }} ], relations: [{relations}] }}
"
    );
    let mut registry = Registry::new();
    if registry.register::<Crate>().is_err() {
        return unexpected();
    }
    let flat = Prefab::from_text("crates.scene.atl", &text)
        .and_then(|root| flatten(&root, &PrefabLibrary::new(), &FlattenLimits::default()));
    match flat {
        Ok(flat) => spawn_flat_registered(&mut World::new(), &flat, &registry)
            .err()
            .unwrap_or_else(unexpected),
        Err(_) => unexpected(),
    }
}

/// Why RUNNER: the code is raised by the scene components of the runner.
const RUNNER: &str = "it is raised by the scene components `RigidBody` and `Collider` of `atlas-runtime`, the runner above this crate, when a scene names a body kind or a collider shape that does not exist; the example is the runtime test `a_bad_body_kind_has_its_own_code`";

/// Why `QUARANTINE`: a body is taken out of the step by the physics bridge of the runner.
const QUARANTINE: &str = "it is raised by the physics bridge of `atlas-runtime`, the runner above this crate, when a body's state is no longer finite after a step (the Rapier backend resets an overflowing velocity itself, so the example needs a backend that reports a non-finite state); the example is the runtime test `a_body_that_becomes_non_finite_is_quarantined_and_named`";

/// Why `AUDIO_RUNNER`: the sound path of an `AudioSource` is checked by the project runner.
const AUDIO_RUNNER: &str = "it is raised by the `AudioSource` component of `atlas-runtime`, the runner above this crate, when a scene names a sound outside its project folder; the example is the runtime test `runtime_plays_audio_source_on_start_with_null_backend`";

/// Why `SOUND_DEVICE`: it needs a sound output that fails to open.
const SOUND_DEVICE: &str = "it needs a machine whose sound output is missing or refuses the stream, which a test cannot cause the same way on every machine, and CI never opens a sound device";

/// Why CAPABLE: every physics backend compiled in today (Rapier) has every capability, so no program can be refused one.
const CAPABLE: &str = "every physics backend compiled in today (Rapier) has every capability of the trait, so no program can be refused one";

fn unexpected() -> AtlasError {
    AtlasError::Internal("the sample did not fail".to_owned())
}

/// Why DEVICE: it needs a graphics adapter, and a machine without one could not run the example.
const DEVICE: &str =
    "it needs a graphics adapter, and a machine without one could not run the example";

/// Why DIAG: it is a warning or a note reported through the diagnostics while the program keeps running, not an error that is returned.
const DIAG: &str = "it is a warning or a note reported through the diagnostics while the program keeps running, not an error that is returned";

/// Why `NO_ADAPTER`: the machine would have to have no graphics adapter at all.
const NO_ADAPTER: &str = "it needs a machine with no graphics adapter, software adapter included, and a program cannot remove an adapter from the machine it runs on";

/// Why `NO_DEVICE`: the adapter would have to refuse the device Atlas asks for.
const NO_DEVICE: &str = "it needs an adapter that refuses the features and limits Atlas asks for, which depends on the driver of the machine";

/// Why LOST: the GPU would have to be lost while a read-back is running.
const LOST: &str = "it needs a graphics device that is lost while its memory is read back, which no program can cause on purpose";

/// Why SURFACE: it needs a window on a display.
const SURFACE: &str = "it needs a window surface on a real display that is destroyed or changed, and a headless test has no window";

/// Why VALIDATION: the graphics API has to report an error that Atlas itself should have prevented.
const VALIDATION: &str = "it needs a graphics device, and it is raised only when the graphics API finds an error that Atlas's own checks should have caught, so a correct example cannot reach it";

/// Why DISPLAY: it needs a desktop session.
const DISPLAY: &str = "it needs a machine without a desktop session, and the example would open a real window on one that has it";

/// Why PAD: the controller service of the operating system would have to fail.
const PAD: &str = "it needs the `gamepad` feature of `atlas-platform` and an operating system whose controller service cannot be opened";

/// Why OS TEXT: the message ends with the words of the operating system.
const OS_TEXT: &str = "its message ends with the operating system's own words for the missing file, which differ in text and language on every machine, so it could not be kept on a page";

/// Why `PROFILE_OFF`: it is raised only by a build without the `enabled` feature of `atlas-profile`.
const PROFILE_OFF: &str = "it is raised only when `atlas-profile` is built without its `enabled` feature, which other crates of the workspace switch on, so the example would raise it in one build and not in another";

/// Why `PROFILE_ON`: it exists only in a build with the `enabled` feature of `atlas-profile`.
const PROFILE_ON: &str = "it needs a second capture to start while one runs, which exists only when `atlas-profile` is built with its `enabled` feature, and a build without it returns `ATL-PROFILE-0001` instead";

/// Why BUG: it reports a bug in Atlas, and no correct program causes it.
const BUG: &str = "it reports a bug in Atlas, and no correct program causes it";

/// Why BORDER: the shell refuses it before any safe code sees it.
const BORDER: &str = "only compiled code that calls the C interface through its pointers can cause it, and an example would need `unsafe`; the test is in `atlas-capi` (`hostile.rs`)";

/// Why PATHS: its message names files in a temporary directory, which differ on every machine, so the text could not be kept on a page.
const PATHS: &str = "its message names files in a temporary directory, which differ on every machine, so the text could not be kept on a page";

/// Why SYMLINK: the example needs a link that leaves the project, and a link cannot be made the same way everywhere.
const SYMLINK: &str = "it needs a symbolic link that leaves the project, which a normal user may not create on Windows and which a test cannot make the same way on every system";

/// Why `IO_TEXT`: its message is the operating system's own words.
const IO_TEXT: &str = "it carries the operating system's own words for a failed file operation, which differ in text and language on every machine, and no function of Atlas returns it without a path that also differs";

/// Why DISK: the disk would have to fail.
const DISK: &str = "it needs a disk that fails while Atlas writes to it (full, read-only or removed), which a headless test cannot cause the same way on every machine";

/// Why `LIVE_RUNNER`: only a replay with live reload raises it.
const LIVE_RUNNER: &str = "only a project run built with live reload (feature `live-reload` of atlas-runtime) raises it, while it replays a recording whose reloaded file changed since, and this tool does not build that runner";

/// Why `TODO_SAMPLE`: `atlas-ci new-error-code` added the code and its example is still to be written. The error registry step of the CI warns for every code that has this reason; replace it by a sample or a real reason.
pub const TODO_SAMPLE: &str = "a compiled example is still to be written (TODO)";

/// Codes that have no sample, with the reason. Every code has a sample or an entry here (a test
/// checks it), so a new code forces a decision instead of being forgotten.
pub const NO_SAMPLE: &[(&str, &str)] = &[
    ("ATL-ASSET-0004", SYMLINK),
    ("ATL-ASSET-0011", LIVE_RUNNER),
    ("ATL-AUDIO-0006", AUDIO_RUNNER),
    ("ATL-AUDIO-0007", IO_TEXT),
    ("ATL-AUDIO-0008", SOUND_DEVICE),
    ("ATL-CAPI-0007", BORDER),
    ("ATL-CAPI-0008", BORDER),
    ("ATL-CAPI-0012", IO_TEXT),
    ("ATL-CAPI-0013", "it takes a library built on this machine without the entry of a module"),
    ("ATL-CLI-0007", "the message names the path of the explanation program on this machine"),
    ("ATL-CLI-0008", "the message names a path"),
    ("ATL-CLI-0009", "only an installed engine, or one whose source folder is gone, has no source"),
    ("ATL-CMD-0008", BUG),
    ("ATL-CMD-0009", BUG),
    ("ATL-CMD-0013", "it only appears as the cause inside ATL-CMD-0010, which wraps every failure of an atomic batch, so no program ends with it"),
    ("ATL-CMD-0014", BUG),
    ("ATL-CORE-0006", IO_TEXT),
    ("ATL-CORE-0007", BUG),
    ("ATL-CORE-0012", DIAG),
    ("ATL-DETERM-0002", PATHS),
    ("ATL-EXPORT-0002", "the message names the path of the runner or of the project's binary on this machine"),
    ("ATL-EXPORT-0005", "its message names the project folder and the cargo command for it, and a folder path differs on every machine and run"),
    ("ATL-EXPORT-0006", "the cargo command it names holds the cache folder of the project, a path of this machine"),
    ("ATL-EXPORT-0008", "the message names a path of the output folder and the operating system's own text for the failed write"),
    ("ATL-EXPORT-0012", "it runs an exported executable, which a sample has none of, and the message can carry its path"),
    ("ATL-FORMAT-0017", "the message carries the operating system's own localized text for the failed write, with the machine's temporary folder in the path, so it cannot be kept on a page that must read the same on every machine"),
    ("ATL-FORMAT-0022", DIAG),
    ("ATL-HIST-0006", DISK),
    ("ATL-IMAGE-0005", PATHS),
    ("ATL-IMPORT-0006", "its message carries the operating system's own text for the failed write"),
    ("ATL-IMPORT-0014", "the message names a file as the model wrote it, which a page must not carry"),
    ("ATL-INSTALL-0007", IO_TEXT),
    ("ATL-MCP-0008", "the message names a folder path"),
    ("ATL-MCP-0009", "the message names a folder path"),
    ("ATL-NAV-0005", "it is a warning of the path follower of atlas-runtime, the runner above this crate, when a follower has no controller or stands in no area; the example is the runtime test a_follower_that_cannot_walk_is_named_once"),
    ("ATL-NET-0010", "it needs an operating system that refuses a socket, and a sample opens none; the example is the test a_used_port_is_a_coded_error of atlas-net"),
    ("ATL-PHYS-0003", CAPABLE),
    ("ATL-PHYS-0006", RUNNER),
    ("ATL-PHYS-0007", QUARANTINE),
    ("ATL-PHYS-0018", "it is raised by the physics bridge of atlas-runtime, the runner above this crate, when a body's shape cannot follow the scale of its entity; the example is the runtime test a_round_collider_stays_round_and_says_so"),
    ("ATL-PHYS-0020", "it is raised by the physics bridge of atlas-runtime, the runner above this crate, when a Joint names no entity with a body; the example is the runtime test joint_to_an_unknown_entity_is_a_coded_error"),
    ("ATL-PLATFORM-0001", DISPLAY),
    ("ATL-PLATFORM-0002", DISPLAY),
    ("ATL-PLATFORM-0003", PAD),
    ("ATL-PLATFORM-0004", "the message carries the operating-system text"),
    ("ATL-PROFILE-0001", PROFILE_OFF),
    ("ATL-PROFILE-0002", PROFILE_ON),
    ("ATL-PROJECT-0003", "its message carries the process id of the other session, which differs on every run"),
    ("ATL-PROJECT-0005", IO_TEXT),
    ("ATL-PROJECT-0007", "its message names the project folder, and a folder path differs on every machine and run"),
    ("ATL-PROJECT-0008", "its message names the project folder, and a folder path differs on every machine and run"),
    ("ATL-PROJECT-0036", "it is raised by the physics bridge of atlas-runtime, the runner above this crate, when a dynamic body goes past the project's world bounds; the example is the runtime test a_body_below_the_kill_height_is_reported_and_removed"),
    ("ATL-RENDER-0010", OS_TEXT),
    ("ATL-RHI-0001", NO_ADAPTER),
    ("ATL-RHI-0002", NO_DEVICE),
    ("ATL-RHI-0003", DEVICE),
    ("ATL-RHI-0004", LOST),
    ("ATL-RHI-0005", VALIDATION),
    ("ATL-RHI-0006", SURFACE),
    ("ATL-RHI-0007", DEVICE),
    ("ATL-RHI-0008", DEVICE),
    ("ATL-RHI-0009", DEVICE),
    ("ATL-RHI-0010", "it needs a graphics device that the driver resets or removes while the program runs, which no example can cause on purpose"),
    ("ATL-RHI-0011", DEVICE),
    ("ATL-RHI-0014", DEVICE),
    ("ATL-RUN-0005", "the message names the path of the runner on this machine"),
    ("ATL-RUN-0006", "its message names the project folder and the cargo command for it, and a folder path differs on every machine and run"),
    ("ATL-SAVE-0008", IO_TEXT),
    ("ATL-SAVE-0011", "the state of the scripts is put in a save by atlas-runtime, the runner above this crate; the example is the runtime test a_lua_function_in_a_table_refuses_the_save_and_keeps_the_slot"),
    ("ATL-SAVE-0012", "it is a warning of the load of a save in atlas-runtime, the runner above this crate; the example is the runtime test a_save_without_a_section_of_the_run_says_what_starts_afresh"),
    ("ATL-SAVE-0013", "it is a warning of a replay in atlas-runtime, the runner above this crate; the example is the runtime test an_old_recording_starts_with_empty_slots_and_a_warning"),
    ("ATL-SAVE-0015", "the save kinds of a project are used by atlas-runtime, the runner above this crate; the example is the runtime test an_unknown_kind_answers_false_and_warns_once"),
    ("ATL-SAVE-0016", "it is a warning of the load of a chosen save in atlas-runtime, the runner above this crate; the example is the runtime test a_save_that_differs_from_the_list_loads_the_rest_with_one_warning"),
    ("ATL-SIM-0001", DIAG),
    ("ATL-SIM-0003", DIAG),
    ("ATL-SIM-0004", DIAG),
    ("ATL-SIM-0005", DIAG),
    ("ATL-SIM-0009", DIAG),
    ("ATL-STUDIO-0009", "the reason can carry an operating-system text (a refused loopback socket)"),
    ("ATL-STUDIO-0013", "the message names a path of the person's state folder"),
    ("ATL-STUDIO-0015", "the message names a path of the project's folder"),
    ("ATL-STUDIO-0016", "the message names the project's folder and the operating system's reason a process did not start"),
    ("ATL-TEST-0007", IO_TEXT),
    ("ATL-STUDIO-0008", "the message names a path of the person's state folder"),
];
