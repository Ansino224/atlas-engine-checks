//! A run of a pack with its entry scene cooked (TG-13): the world, the pictures and the ticks of the
//! text, without reading it.

use std::sync::Arc;

use atlas_assets::{EntryKind, PackWriter};
use atlas_ecs::Entity;
use atlas_scene::{Bare, LocalTransform, Parent, WorldMatrix};

use super::cook_project_scene;
use crate::content::tests::{manifest, pack_with, Folder};
use crate::content::{ContentSource, FolderSource, PackSource, Writes};
use crate::project::{run_source, ProjectRun, SceneId};
use crate::Drawable;

/// The pack entry of the cooked scene.
const ENTRY: &str = "scenes/main.atl.cooked";

/// The behaviour script of the project, when a test gives it one.
const SCRIPT: &str = "scripts/Climb.as";

/// A lit camera scene with a folder, a drawn child before its parent, a light and an instance of a
/// prefab whose override moves it.
fn project() -> Folder {
    let folder = Folder::project("cooked", "");
    folder.write(
        "prefabs/lamp.atl",
        "//! atlas prefab 1\n{ entities: [\n\
         { id: \"ent_stand\", transform: { position: [0.0, 2.0, 0.0] }, Look: { r: 1.0, g: 0.5, b: 0.0, sx: 0.2, sy: 1.0, sz: 0.2 } },\n\
         { id: \"ent_globe\", transform: { position: [0.0, 1.0, 0.0] }, Light: { kind: \"point\", intensity: 50.0, range: 4.0 } },\n\
         ], relations: [ { kind: \"parent\", from: \"ent_globe\", to: \"ent_stand\" } ] }\n",
    );
    folder.write(
        "scenes/main.atl",
        "//! atlas scene 1\n{ entities: [\n\
         { id: \"ent_camera\", transform: { position: [0.0, 1.0, 6.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 0.0 } },\n\
         { id: \"ent_child\", transform: { position: [1.0, 0.0, 0.0] }, Look: { r: 0.1, g: 0.2, b: 0.3, sx: 1.0, sy: 1.0, sz: 1.0 } },\n\
         { id: \"ent_parent\", transform: { position: [0.0, 3.0, 0.0], rotation: [0.0, 0.6, 0.0, 0.8], scale: [2.0, 1.0, 1.0] } },\n\
         { id: \"ent_props\", Folder: {} },\n\
         { id: \"ent_plain\" },\n\
         ], relations: [ { kind: \"parent\", from: \"ent_child\", to: \"ent_parent\" } ],\n\
         instances: [ { id: \"ins_first\", prefab: \"lamp\", overrides: [ { target: \"ent_stand\", op: \"set\", path: \"transform\", value: { position: [4.0, 0.0, 0.0] } } ] } ] }\n",
    );
    folder
}

/// The pack of `folder` with the cooked form `cooked` of its scene.
fn pack(folder: &Folder, cooked: Option<Vec<u8>>) -> Arc<dyn ContentSource> {
    let plain =
        PackSource::open("game.atlaspack", pack_with(folder.path(), manifest(&[]))).unwrap();
    let mut writer = PackWriter::new(manifest(&[]));
    for file in [
        "project.atl",
        "settings.atl",
        "scenes/main.atl",
        "prefabs/lamp.atl",
    ] {
        let bytes = plain.read(file).unwrap();
        writer.add(file, EntryKind::Document, bytes).unwrap();
    }
    // Only a test of scripts has one.
    if let Ok(bytes) = plain.read(SCRIPT) {
        writer.add(SCRIPT, EntryKind::Document, bytes).unwrap();
    }
    if let Some(bytes) = cooked {
        writer.add(ENTRY, EntryKind::CookedScene, bytes).unwrap();
    }
    Arc::new(PackSource::open("game.atlaspack", writer.finish().unwrap()).unwrap())
}

fn run(source: Arc<dyn ContentSource>) -> ProjectRun {
    let writes = Writes::User(std::env::temp_dir());
    run_source(source, &writes, |_| {}).unwrap()
}

/// What a run starts with, by entity: its id, where it is, and how many parts it draws.
type Row = (
    Entity,
    String,
    Option<String>,
    Option<String>,
    Option<Parent>,
    Option<usize>,
);

fn rows(run: &mut ProjectRun) -> Vec<Row> {
    let world = &mut run.host.sim_mut().world;
    let mut entities = Vec::new();
    world
        .for_each::<(&SceneId,)>(|entity, (id,)| entities.push((entity, id.0.clone())))
        .unwrap();
    entities.sort();
    entities
        .into_iter()
        .map(|(entity, id)| {
            assert!(!world.contains::<Bare>(entity));
            (
                entity,
                id,
                world
                    .get::<LocalTransform>(entity)
                    .map(|l| format!("{l:?}")),
                world.get::<WorldMatrix>(entity).map(|m| format!("{m:?}")),
                world.get::<Parent>(entity).copied(),
                world.get::<Drawable>(entity).map(|d| d.0.len()),
            )
        })
        .collect()
}

/// The cooked scene knows no script: the entities get theirs from its document.
#[cfg(feature = "scripts")]
#[test]
fn a_cooked_scene_keeps_the_behaviours_of_its_entities() {
    let folder = project();
    folder.write(
        SCRIPT,
        "[export] double speed = 1.0;\n[behaviour]\nvoid tick(LocalTransform& t) { t.translation.y += speed; }\n",
    );
    folder.write(
        "scenes/main.atl",
        "//! atlas scene 1\n{ entities: [ { id: \"ent_first1\", transform: {}, Climb: { speed: 3.0 } }, { id: \"ent_plain1\", transform: {} } ] }\n",
    );
    let text = pack(&folder, None);
    let cooked = pack(
        &folder,
        Some(cook_project_scene(text.as_ref(), "scenes/main.atl").unwrap()),
    );
    for source in [text, cooked] {
        let mut run = run(source);
        run.step().unwrap();
        let heights: Vec<f64> = run.places().unwrap().iter().map(|(_, at)| at[1]).collect();
        assert_eq!(heights, [3.0, 0.0]);
    }
}

#[test]
fn a_run_of_a_cooked_scene_starts_and_ends_as_the_one_of_its_text() {
    let folder = project();
    let text = pack(&folder, None);
    let cooked = pack(
        &folder,
        Some(cook_project_scene(text.as_ref(), "scenes/main.atl").unwrap()),
    );
    let mut a = run(text);
    let mut b = run(cooked);
    assert_eq!(a.diagnostic_lines().unwrap(), [""; 0]);
    assert_eq!(b.diagnostic_lines().unwrap(), [""; 0]);
    let first = rows(&mut a);
    assert_eq!(first.len(), 7);
    assert_eq!(first.iter().filter(|row| row.5.is_some()).count(), 2);
    assert_eq!(first, rows(&mut b));
    assert_eq!(a.lights().len(), 1);
    assert_eq!(format!("{:?}", a.lights()), format!("{:?}", b.lights()));
    for _ in 0..3 {
        a.step().unwrap();
        b.step().unwrap();
    }
    assert_eq!(rows(&mut a), rows(&mut b));
    assert_eq!(a.report().unwrap().hash, b.report().unwrap().hash);
}

/// The cooked form is what is loaded, not the text: one made from a scene with another entity,
/// under the key of this one, gives that entity.
#[test]
fn a_cooked_scene_is_loaded_without_the_text() {
    let folder = project();
    let source = pack(&folder, None);
    let key = super::source_key(source.as_ref(), "scenes/main.atl")
        .unwrap()
        .unwrap();
    let prefab = atlas_scene::Prefab::from_text(
        "main.atl",
        "//! atlas prefab 1\n{ entities: [ { id: \"ent_other\" } ] }\n",
    )
    .unwrap();
    let flat = atlas_scene::flatten(
        &prefab,
        &atlas_scene::PrefabLibrary::new(),
        &atlas_scene::FlattenLimits::default(),
    )
    .unwrap();
    let bytes = atlas_scene::cook_scene(&flat, &[], &key).unwrap();
    let mut run = run(pack(&folder, Some(bytes)));
    let found: Vec<String> = rows(&mut run).into_iter().map(|row| row.1).collect();
    assert_eq!(found, ["ent_other"]);
}

/// A cooked form of another scene is left with a warning and the text is loaded; a damaged one is
/// refused.
#[test]
fn a_stale_cooked_scene_loads_the_text_and_a_damaged_one_is_refused() {
    let folder = project();
    let mut bytes = cook_project_scene(pack(&folder, None).as_ref(), "scenes/main.atl").unwrap();
    folder.write(
        "scenes/main.atl",
        "//! atlas scene 1\n{ entities: [ { id: \"ent_newer\" } ] }\n",
    );
    let mut stale = run(pack(&folder, Some(bytes.clone())));
    let lines = stale.diagnostic_lines().unwrap();
    assert!(
        lines.iter().any(|l| l.contains("ATL-SCENE-0029")),
        "{lines:?}"
    );
    assert_eq!(rows(&mut stale)[0].1, "ent_newer");
    bytes.pop();
    let folder = project();
    let writes = Writes::User(std::env::temp_dir());
    let error = run_source(pack(&folder, Some(bytes)), &writes, |_| {})
        .err()
        .unwrap();
    assert_eq!(error.code().to_string(), "ATL-SCENE-0028");
}

/// A folder has no hashes to key a cooked scene with, so it is always loaded from its text.
#[test]
fn a_folder_is_loaded_from_its_text() {
    let folder = project();
    let source = FolderSource::new(folder.path());
    assert!(cook_project_scene(&source, "scenes/main.atl").is_err());
    folder.write(ENTRY, "not a cooked scene");
    assert_eq!(rows(&mut run(Arc::new(source))).len(), 7);
}

/// A project that registers a drawn component for its own systems still draws it.
#[test]
fn a_drawn_component_the_project_registers_is_still_drawn() {
    let folder = project();
    let text = pack(&folder, None);
    let cooked = pack(
        &folder,
        Some(cook_project_scene(text.as_ref(), "scenes/main.atl").unwrap()),
    );
    let [a, b] = [text, cooked].map(|source| {
        let writes = Writes::User(std::env::temp_dir());
        let mut run = run_source(source, &writes, |p| {
            p.register::<atlas_scene::Look>();
        })
        .unwrap();
        rows(&mut run)
    });
    assert_eq!(a.iter().filter(|row| row.5.is_some()).count(), 2);
    assert_eq!(a, b);
}

/// A scene is made from its prefabs too: an edited one leaves the cooked form stale.
#[test]
fn a_cooked_scene_is_stale_when_a_prefab_changes() {
    let folder = project();
    let bytes = cook_project_scene(pack(&folder, None).as_ref(), "scenes/main.atl").unwrap();
    folder.write(
        "prefabs/lamp.atl",
        "//! atlas prefab 1\n{ entities: [ { id: \"ent_stand\", transform: {} } ] }\n",
    );
    let mut run = run(pack(&folder, Some(bytes)));
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines.iter().any(|l| l.contains("ATL-SCENE-0029")),
        "{lines:?}"
    );
    assert_eq!(rows(&mut run).len(), 6);
}
