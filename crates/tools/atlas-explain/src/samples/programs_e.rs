//! Sample programs, group e: domains run and studio, the JPEG, skin and animation codes of image
//! and import, and the game input and camera codes. The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file, and a list of 60 names would hide each program"
    )
)]
use super::*;
use atlas_camera::{Follow, FollowRig, Lens};
use atlas_input::{Binding, InputMap};
use atlas_platform::Key;
use atlas_studio::play::{Exit, Launcher, Play, PlayEvent, PlayOutput, RunChild};
use std::path::PathBuf;

/// Shared setup of the run samples: a run process that never stops by itself and, once killed
/// or after `exit` is set, ends with that exit.
struct StubRun {
    exit: Option<Exit>,
}

impl RunChild for StubRun {
    fn send(&mut self, _: &str) -> bool {
        true
    }
    fn close_input(&mut self) {}
    fn lines(&mut self) -> Vec<String> {
        Vec::new()
    }
    fn exit(&mut self) -> Option<Exit> {
        self.exit
    }
    fn kill(&mut self) {
        self.exit = Some(Exit::Killed);
    }
}

struct StubLauncher(Option<Exit>);

impl Launcher for StubLauncher {
    fn launch(&mut self, _: &Path) -> Result<Box<dyn RunChild>> {
        Ok(Box::new(StubRun { exit: self.0 }))
    }
}

fn first_problem(out: Vec<PlayOutput>) -> AtlasError {
    out.into_iter()
        .find_map(|o| match o {
            PlayOutput::Problem(e) => Some(e),
            PlayOutput::Line(_) | PlayOutput::Progress(_) | PlayOutput::PausedOnError(_) => None,
        })
        .unwrap_or_else(unexpected)
}

pub(super) fn run_0001() -> AtlasError {
    // A Studio that was given no runner presses Play.
    let mut play = Play::default();
    first_problem(play.request(PlayEvent::Play, &mut || Ok(PathBuf::from("copy").into())))
}

pub(super) fn run_0002() -> AtlasError {
    // The run process ends with exit code 3 before it says it started.
    let mut play = Play::default();
    play.set_launcher(Box::new(StubLauncher(Some(Exit::Code(3)))));
    play.request(PlayEvent::Play, &mut || Ok(PathBuf::from("copy").into()));
    first_problem(play.tick(Duration::from_millis(16)))
}

pub(super) fn run_0003() -> AtlasError {
    // The run ignores Stop: after the grace period it is killed.
    let mut play = Play::new(Duration::from_secs(2));
    play.set_launcher(Box::new(StubLauncher(None)));
    play.request(PlayEvent::Play, &mut || Ok(PathBuf::from("copy").into()));
    play.request(PlayEvent::Stop, &mut || Ok(PathBuf::from("copy").into()));
    play.tick(Duration::ZERO); // the frame that asks is no part of the grace
    first_problem(play.tick(Duration::from_secs(2)))
}

pub(super) fn run_0004() -> AtlasError {
    // A folder with no project.atl.
    atlas_cli::run::run_project(Path::new("no-such-project"), 60)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn run_0007() -> AtlasError {
    // `atlas run --window` from an `atlas` built without the feature `window`.
    atlas_cli::run::window_available(false)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn run_0008() -> AtlasError {
    // `atlas run --view` with a token the Studio's view did not give: the view closes the
    // connection before any frame (the address is the one `--view` names).
    atlas_cli::run::view_refused(
        std::net::SocketAddr::from(([127, 0, 0, 1], 50123)),
        "I/O error: the view refused the run: it closed the connection (a wrong token)",
    )
}

pub(super) fn studio_0001() -> AtlasError {
    // The person undoes while the project runs.
    let mut shared = atlas_studio::shared::Shared::new(atlas_studio::strings::Lang::En);
    shared.play.set_launcher(Box::new(StubLauncher(None)));
    shared
        .play
        .request(PlayEvent::Play, &mut || Ok(PathBuf::from("copy").into()));
    shared.run_refusal("studio.undo").unwrap_or_else(unexpected)
}

pub(super) fn studio_0002() -> AtlasError {
    // A journal record made on one text is replayed on another.
    let record = atlas_studio::history::record::EditRecord::between(
        "scenes/main.atl",
        3,
        Vec::new(),
        "{ entities: [] }",
        "{ entities: [ { id: \"ent_crate1\" } ] }",
    );
    record
        .apply("{ entities: [ { id: \"ent_other1\" } ] }")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn studio_0003() -> AtlasError {
    // Restore while the project has unsaved changes.
    atlas_studio::history::versions::check_restorable(true)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn studio_0004() -> AtlasError {
    // Restore a version id the project does not have.
    let dir = std::env::temp_dir().join("atlas-sample-studio-0004");
    let _ = std::fs::create_dir_all(&dir);
    let result = atlas_studio::history::versions::restore(&dir, "not-a-version", 0);
    let _ = std::fs::remove_dir_all(&dir);
    result.err().unwrap_or_else(unexpected)
}

pub(super) fn studio_0005() -> AtlasError {
    // The run stage computed a result hash other than the stored one.
    atlas_studio::gate::stage_error("run", "run hash 5524 differs from the stored 71be")
}

pub(super) fn studio_0006() -> AtlasError {
    // A Mesh component that names a model while no project folder is open.
    use atlas_studio::viewport::bridge::{ModelSource, NoModels};
    let mesh = Value::Struct(vec![(
        "path".to_owned(),
        Value::Str("models/tower.gltf".to_owned()),
    )]);
    let result = NoModels.items("ent_tower", &mesh, Mat4::IDENTITY);
    result.err().unwrap_or_else(unexpected)
}

pub(super) fn studio_0007() -> AtlasError {
    // The `path` of a Mesh names a picture.
    atlas_studio::viewport::loader::wrong_kind("assets/rock.png", "a picture", "a model")
}

pub(super) fn studio_0010() -> AtlasError {
    // The clipboard holds a scene document, not copied component values.
    atlas_studio::panels::inspector::read_clip("//! atlas scene 1\n{ Health: { hp: 3 } }\n")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn studio_0011() -> AtlasError {
    // Values copied from a `Tag` pasted onto a `Health`.
    atlas_studio::panels::inspector::read_clip("//! atlas component 1\n{ Tag: { label: \"a\" } }\n")
        .and_then(|clip| clip.onto("Health", None, &[]))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn studio_0012() -> AtlasError {
    // A scene file holds a bounce of -0.2 where the component declares 0 to 1.
    atlas_studio::panels::inspector::out_of_range("ent_crate", "Grip.bounce", -0.2, 0.0, 1.0)
}

pub(super) fn studio_0014() -> AtlasError {
    // A rename in a Studio with no project: the refusal says why, and names who holds the file
    // when something does.
    let shared = atlas_studio::shared::Shared::new(atlas_studio::strings::Lang::En);
    atlas_studio::panels::files::edit::rename(&shared, "models/box.glb", "crate.glb")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn studio_0017() -> AtlasError {
    // A Hub in the `hub` folder of an install (the sentinel is there) whose `installed.atl` is
    // gone: it cannot choose the Studio of a project.
    let root = std::env::temp_dir().join(format!("atlas-sample-hub-{}", std::process::id()));
    let made = std::fs::create_dir_all(root.join("hub"))
        .and_then(|()| std::fs::write(root.join(atlas_install::SENTINEL_FILE), ""));
    let options = match atlas_studio::cli::parse(&[]) {
        Ok(atlas_studio::cli::Command::Window(options)) if made.is_ok() => options,
        _ => return unexpected(),
    };
    let hub =
        atlas_studio::child::StudioProcess::for_exe(&root.join("hub/atlas-hub.exe"), &options);
    let result = hub.program(None);
    let _ = std::fs::remove_dir_all(&root);
    result.err().unwrap_or_else(unexpected)
}

pub(super) fn studio_0018() -> AtlasError {
    // A double-click on an Atlas file that is no longer there.
    let file = std::path::Path::new("scenes/gone.atl");
    let result = atlas_studio::open::find(file);
    result.err().unwrap_or_else(unexpected)
}

pub(super) fn studio_0019() -> AtlasError {
    // A drop between two rows while the Hierarchy is sorted by name.
    atlas_studio::panels::hierarchy_drop::sorted("name")
}

pub(super) fn studio_0020() -> AtlasError {
    // The editor of the preferences names a program that is not there.
    let place = atlas_studio::editor::Place {
        path: "scripts/mover.as".into(),
        line: 3,
        column: None,
    };
    let command = ["no-such-editor", "{file}:{line}"].map(str::to_owned);
    atlas_studio::editor::start(&command, &place).map_or_else(|e| e, |_| unexpected())
}

pub(super) fn draw_0001() -> AtlasError {
    // A loader with no project folder: the model of the Mesh cannot be read.
    use atlas_scene_render::{MeshLibrary, ModelLoader, ModelSource, Models};
    let mesh = Value::Struct(vec![(
        "path".to_owned(),
        Value::Str("models/tower.gltf".to_owned()),
    )]);
    let (mut loader, mut library) = (ModelLoader::default(), MeshLibrary::default());
    let result = Models::new(&mut loader, &mut library).items("ent_tower", &mesh, Mat4::IDENTITY);
    result.err().unwrap_or_else(unexpected)
}

pub(super) fn draw_0002() -> AtlasError {
    // The `path` of a Mesh names a picture.
    let codes = atlas_scene_render::LoadCodes::default();
    atlas_scene_render::loader::wrong_kind(&codes, "assets/rock.png", "a picture", "a model")
}

pub(super) fn draw_0003() -> AtlasError {
    // The tone curve of an Environment names no known curve.
    let environment = atlas_scene::Environment {
        tone_curve: "filmic".to_owned(),
        ..atlas_scene::Environment::default()
    };
    atlas_scene_render::shading("ent_sky", &environment)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn draw_0004() -> AtlasError {
    // A spot whose light would end before its full-strength cone does.
    let spot = atlas_scene::Light {
        kind: "spot".to_owned(),
        inner_angle: 40.0,
        outer_angle: 20.0,
        ..atlas_scene::Light::default()
    };
    atlas_scene_render::light("ent_lamp", &spot, &atlas_math::Mat4::IDENTITY)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn render_0013() -> AtlasError {
    // Ten lamps in a row in front of the camera: two more than the forward list holds.
    let lamps: Vec<atlas_render::LocalLight> = (0..10)
        .map(|i| atlas_render::LocalLight {
            kind: atlas_render::LightKind::Point,
            position: atlas_math::Vec3::new(f64::from(i) * 3.0, 2.0, -5.0),
            direction: atlas_math::Vec3::NEG_Y,
            color: [1.0, 1.0, 1.0],
            intensity: 800.0,
            range: 6.0,
        })
        .collect();
    atlas_render::select_lights(&lamps, atlas_math::Vec3::ZERO)
        .1
        .unwrap_or_else(unexpected)
}

/// The first bytes of a JPEG (start of image and a quantisation table marker) and nothing else.
const CUT_JPEG: [u8; 6] = [0xff, 0xd8, 0xff, 0xdb, 0x00, 0x43]; // fixed: a JPEG cut short in its first table

pub(super) fn image_0007() -> AtlasError {
    Image::from_jpeg(&CUT_JPEG, 64)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn import_0016() -> AtlasError {
    atlas_import::JpegImporter
        .import(&CUT_JPEG, &ImportSettings::default())
        .err()
        .unwrap_or_else(unexpected)
}

/// The error a glTF text gives.
fn gltf_error(text: &str) -> AtlasError {
    GltfImporter::default()
        .import(text.as_bytes(), &ImportSettings::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn import_0018() -> AtlasError {
    gltf_error(r#"{"asset":{"version":"2.0"},"nodes":[{"name":"Hip"}],"skins":[{"joints":[0,5]}]}"#)
}

pub(super) fn import_0019() -> AtlasError {
    gltf_error(
        r#"{"asset":{"version":"2.0"},"nodes":[{"mesh":0,"skin":0},{"name":"Hip"}],"skins":[{"joints":[1]}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}}]}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},{"componentType":5126,"count":3,"type":"VEC4"},{"componentType":5126,"count":3,"type":"VEC4"}],"bufferViews":[{"buffer":0,"byteLength":36}],"buffers":[{"byteLength":36,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}]}"#,
    )
}

pub(super) fn import_0020() -> AtlasError {
    gltf_error(
        r#"{"asset":{"version":"2.0"},"nodes":[{"name":"Hip"}],"accessors":[{"componentType":5126,"count":1,"type":"SCALAR"},{"componentType":5126,"count":1,"type":"VEC3"}],"animations":[{"samplers":[{"input":0,"output":1}],"channels":[{"sampler":0,"target":{"node":4,"path":"translation"}}]}]}"#,
    )
}

pub(super) fn import_0021() -> AtlasError {
    // `pivot` is not a key of a glTF node: the import report drops it as unknown.
    let imported = GltfImporter::default().import(
        br#"{"asset":{"version":"2.0"},"nodes":[{"name":"Hip","pivot":[0,1,0]}]}"#,
        &ImportSettings::default(),
    );
    match imported {
        Ok(atlas_import::Imported::Model(model)) => model
            .notes
            .into_iter()
            .find(|note| note.code.to_string() == "ATL-IMPORT-0021")
            .map_or_else(unexpected, AtlasError::coded),
        _ => unexpected(),
    }
}

pub(super) fn input_0003() -> AtlasError {
    // Remapping an action the context does not define.
    match InputMap::defaults().build() {
        Ok(mut input) => input
            .rebind("gameplay", "fly", vec![Binding::Key(Key::Char('F'))])
            .err()
            .unwrap_or_else(unexpected),
        Err(error) => error,
    }
}

pub(super) fn input_0004() -> AtlasError {
    // Key names are capitals: `key:W`, not `key:w`.
    Binding::parse("key:w").err().unwrap_or_else(unexpected)
}

pub(super) fn input_0005() -> AtlasError {
    let built = InputBuilder::new()
        .context(
            "gameplay",
            ActionMap::new().bind("move_x", Binding::Key(Key::Char('D'))),
            false,
        )
        .vector("move", "move_x", "move_y", 0.0)
        .build();
    built.err().unwrap_or_else(unexpected)
}

pub(super) fn project_0024() -> AtlasError {
    // An input map whose binding is not one.
    atlas_project::input_map_of(
        "input.atl",
        "//! atlas input 1
{ contexts: [ { name: \"gameplay\", actions: [ { name: \"jump\", bindings: [\"key:Spacebar\"] } ] } ] }
",
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn project_0025() -> AtlasError {
    // A settings document that asks for a physics backend this engine does not have.
    atlas_project::physics_settings_of(
        "settings.atl",
        "//! atlas settings 1
{ physics: { backend: \"jolt\", gravity: [0.0, -9.81, 0.0] } }
",
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn project_0026() -> AtlasError {
    // A settings document that lists a script outside the project folder.
    atlas_project::script_files_of(
        "settings.atl",
        "//! atlas settings 1
{ scripts: { files: [\"../shared/mover.as\"] } }
",
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn project_0027() -> AtlasError {
    // A settings document that keeps no crash reports at all.
    atlas_project::report_settings_of(
        "settings.atl",
        "//! atlas settings 1
{ reports: { keep: 0 }, watchdog: { seconds: 5 } }
",
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn camera_0001() -> AtlasError {
    let lens = Lens::Perspective {
        fov_y: 1.0,
        near: 0.0,
        far: 100.0,
    };
    lens.validate().err().unwrap_or_else(unexpected)
}

pub(super) fn camera_0002() -> AtlasError {
    let mut rig = FollowRig::new(Follow {
        offset: Vec3::new(0.0, 3.0, 6.0),
        half_life: 0.2,
    });
    rig.step(Vec3::new(f64::NAN, 0.0, 0.0), 1.0 / 60.0)
        .err()
        .unwrap_or_else(unexpected)
}
