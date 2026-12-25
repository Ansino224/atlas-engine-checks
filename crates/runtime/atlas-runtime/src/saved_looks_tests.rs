//! What a load draws, lights and plays (SV-6): a load is a fresh start plus the save, so a load inside a
//! running game gives the picture of the same load in a new process. What the entry scene draws
//! is resolved once, at the start; here its entities are destroyed or changed after the save.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use atlas_ecs::Entity;
use atlas_math::Vec3;
use atlas_scene::{LocalTransform, Look};
use atlas_scene_render::Shape;

use crate::project::{run_project, ProjectRun, SceneId};
use crate::saves::SaveRequests;
use crate::scene_draw::made_name;
use crate::scene_load_tests::{write_model, Folder};
use crate::spawns::{Place, Spawns};
use crate::Drawable;

/// Waiting for something that must happen (a load to end): only a guard against a hang.
const HANG: Duration = Duration::from_mins(5);

/// A camera, a red box, a model with pictures and a lamp.
const SCENE: &str = "//! atlas scene 1
{ entities: [
    { id: \"ent_camera\", transform: { position: [0.0, 1.0, 4.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 0.0 } },
    { id: \"ent_crate1\", transform: { position: [1.0, 0.0, 0.0] }, Look: { r: 1.0, g: 0.0, b: 0.0 } },
    { id: \"ent_model1\", transform: { position: [0.0, 0.0, 0.0] }, Mesh: { path: \"assets/body.gltf\", texture: \"\", color: [] } },
    { id: \"ent_lamp1\", transform: { position: [0.0, 3.0, 0.0] }, Light: { kind: \"point\", color: [1.0, 0.5, 0.25], intensity: 200.0, range: 8.0 } },
] }
";

/// One part an entity draws, by names: ids may differ between two runs.
#[derive(Debug, PartialEq)]
struct Item {
    /// `None` for a mesh id that names nothing any more.
    shape: Option<Shape>,
    texture: Option<String>,
    material: Option<String>,
    color: [f32; 4],
}

fn folder() -> Folder {
    let folder = Folder::new();
    std::fs::write(folder.path().join("scenes/main.atl"), SCENE).unwrap();
    write_model(folder.path(), "body", 8, 1, false);
    folder
}

/// A run of `folder`, as a new process would start it.
fn start(folder: &Folder) -> ProjectRun {
    run_project(folder.path(), |_| {}).unwrap()
}

/// What every entity of `run` draws, by its name.
fn picture(run: &ProjectRun) -> BTreeMap<String, Vec<Item>> {
    let world = &run.host().sim().world;
    let table = run.draw_table();
    let mut all = BTreeMap::new();
    for entity in world.iter_entities() {
        let Some(drawable) = world.get::<Drawable>(entity) else {
            continue;
        };
        let items = drawable.0.iter().map(|part| {
            let texture = part.texture.and_then(|t| table.texture(t));
            let material = part.material.and_then(|m| table.material(m));
            Item {
                shape: table.shape(part.mesh).cloned(),
                texture: texture.map(str::to_owned),
                material: material.map(str::to_owned),
                color: part.color,
            }
        });
        all.insert(made_name(world, entity), items.collect());
    }
    all
}

fn entity(run: &ProjectRun, id: &str) -> Entity {
    let world = &run.host().sim().world;
    let named = |e: &Entity| world.get::<SceneId>(*e).is_some_and(|own| own.0 == id);
    world.iter_entities().find(named).unwrap()
}

/// Destroys the entities `ids`, as a game does, and runs a tick.
fn destroy(run: &mut ProjectRun, ids: &[&str]) {
    for id in ids {
        let entity = entity(run, id);
        assert!(run.host.sim_mut().world.despawn(entity));
    }
    run.step().unwrap();
}

fn green_ball() -> Look {
    Look {
        r: 0.0,
        g: 1.0,
        b: 0.0,
        shape: "sphere".to_owned(),
        ..Look::default()
    }
}

/// Checks that `run`, which just loaded `slot`, shows what a new process shows after the same
/// load, now and after a tick.
fn like_a_new_process(folder: &Folder, run: &mut ProjectRun, slot: &str) {
    let mut fresh = start(folder);
    fresh.load_slot(slot).unwrap();
    for when in ["right after the load", "after a tick"] {
        assert_eq!(picture(run), picture(&fresh), "{when}");
        assert_eq!(run.lights(), fresh.lights(), "{when}");
        let (own, other) = (run.world_hash().unwrap(), fresh.world_hash().unwrap());
        assert_eq!(own, other, "{when}");
        run.step().unwrap();
        fresh.step().unwrap();
    }
}

#[test]
fn an_entity_destroyed_and_loaded_back_is_drawn() {
    let folder = folder();
    let mut run = start(&folder);
    let first = picture(&run);
    assert_eq!(first.len(), 2, "the box and the model: {first:?}");
    run.step().unwrap();
    run.save_slot("one").unwrap();
    destroy(&mut run, &["ent_crate1", "ent_model1"]);
    assert!(picture(&run).is_empty());
    run.load_slot("one").unwrap();
    assert_eq!(picture(&run), first, "drawn as at the start");
    like_a_new_process(&folder, &mut run, "one");
}

#[test]
fn its_light_comes_back_too() {
    let folder = folder();
    let mut run = start(&folder);
    let first = run.lights().to_vec();
    assert_eq!(first.len(), 1);
    run.save_slot("one").unwrap();
    destroy(&mut run, &["ent_lamp1"]);
    assert!(run.lights().is_empty());
    run.load_slot("one").unwrap();
    assert_eq!(run.lights(), first, "lit as at the start");
    like_a_new_process(&folder, &mut run, "one");
    // It is the light of the entity that came back: it follows it.
    let lamp = entity(&run, "ent_lamp1");
    let world = &mut run.host.sim_mut().world;
    let local = world.get_mut::<LocalTransform>(lamp).unwrap();
    local.0.translation.x += 2.0;
    run.step().unwrap();
    let moved = run.lights()[0].position - first[0].position;
    let wanted = Vec3::new(2.0, 0.0, 0.0);
    assert!((moved - wanted).length() < 1e-5, "{moved:?}");
}

/// What nothing draws leaves the run when an entity made in it goes; the scene's own stays for a
/// load.
#[test]
fn its_model_still_has_its_pictures_after_an_unused_sweep() {
    let folder = folder();
    let mut run = start(&folder);
    run.meshes.keep_unused(0);
    let first = picture(&run);
    run.save_slot("one").unwrap();
    destroy(&mut run, &["ent_crate1", "ent_model1"]);
    let place = LocalTransform::default();
    let ball = run.host.sim_mut().world.spawn((place, green_ball()));
    run.step().unwrap();
    assert!(run.host.sim_mut().world.despawn(ball.unwrap()));
    run.step().unwrap();
    run.load_slot("one").unwrap();
    let loaded = picture(&run);
    assert_eq!(loaded, first);
    let items = loaded.values().flatten();
    assert!(items.clone().all(|i| i.shape.is_some()), "{loaded:?}");
    assert!(items.clone().any(|i| i.material.is_some()), "{loaded:?}");
    like_a_new_process(&folder, &mut run, "one");
}

#[test]
fn a_look_changed_after_the_save_is_the_one_of_the_save() {
    let folder = folder();
    let mut run = start(&folder);
    let first = picture(&run);
    run.save_slot("red").unwrap();
    let crate1 = entity(&run, "ent_crate1");
    assert!(run.host.sim_mut().world.insert(crate1, green_ball()));
    run.step().unwrap();
    let green = picture(&run);
    assert_eq!(green["ent_crate1"][0].shape, Some(Shape::Sphere));
    run.save_slot("green").unwrap();
    run.load_slot("red").unwrap();
    assert_eq!(picture(&run), first, "not the look of the run in progress");
    like_a_new_process(&folder, &mut run, "red");
    run.load_slot("green").unwrap();
    assert_eq!(picture(&run), green);
    like_a_new_process(&folder, &mut run, "green");
}

/// A save does not say that a look was there and went, so an entity of the scene without a look
/// of its own draws what the scene says, before the save as after the load.
#[test]
fn an_entity_of_the_scene_without_a_look_of_its_own_draws_the_scenes() {
    let folder = folder();
    let mut run = start(&folder);
    let first = picture(&run);
    let crate1 = entity(&run, "ent_crate1");
    assert!(run.host.sim_mut().world.insert(crate1, green_ball()));
    run.step().unwrap();
    assert!(run.host.sim_mut().world.remove::<Look>(crate1));
    run.step().unwrap();
    assert_eq!(picture(&run), first);
    run.save_slot("one").unwrap();
    run.load_slot("one").unwrap();
    assert_eq!(picture(&run), first);
    like_a_new_process(&folder, &mut run, "one");
}

#[test]
fn a_state_restored_from_memory_is_drawn_and_lit_at_once() {
    let folder = folder();
    let mut run = start(&folder);
    let place = LocalTransform::default();
    let made = run.host.sim_mut().world.spawn((place, green_ball()));
    run.step().unwrap();
    let (first, lights) = (picture(&run), run.lights().to_vec());
    assert_eq!(first.len(), 3, "the made one too: {first:?}");
    let state = run.capture_state().unwrap();
    assert!(run.host.sim_mut().world.despawn(made.unwrap()));
    destroy(&mut run, &["ent_crate1", "ent_model1", "ent_lamp1"]);
    run.restore_state(&state).unwrap();
    assert_eq!(picture(&run), first);
    assert_eq!(run.lights(), lights);
}

#[test]
fn a_load_asked_for_in_a_tick_is_drawn_at_the_end_of_it() {
    let folder = folder();
    let mut run = start(&folder);
    let (first, lights) = (picture(&run), run.lights().to_vec());
    run.save_slot("one").unwrap();
    destroy(&mut run, &["ent_crate1", "ent_model1", "ent_lamp1"]);
    let requests = run.host.sim_mut().resources.get_mut::<SaveRequests>();
    requests.unwrap().load("one");
    run.step().unwrap();
    assert_eq!(picture(&run), first);
    assert_eq!(run.lights(), lights);
}

/// A run that loads in the background: the entity went before its model came, and the save
/// brings it back.
#[test]
fn an_entity_destroyed_while_its_model_loads_is_drawn_after_a_load() {
    let folder = folder();
    let mut run = run_project(folder.path(), |project| {
        project.load_in_background();
    })
    .unwrap();
    run.save_slot("one").unwrap();
    let model = entity(&run, "ent_model1");
    assert!(run.host.sim_mut().world.despawn(model));
    run.resolve_looks().unwrap();
    run.load_slot("one").unwrap();
    let begun = Instant::now();
    while run.scene_loading() {
        assert!(begun.elapsed() < HANG, "the scene never came");
        run.resolve_looks().unwrap();
        std::thread::yield_now();
    }
    assert_eq!(picture(&run), picture(&start(&folder)));
}

/// An entity made from a prefab carries its look, so the save has it.
#[test]
fn a_spawned_prefab_destroyed_and_loaded_back_is_drawn() {
    let folder = folder();
    std::fs::create_dir_all(folder.path().join("prefabs")).unwrap();
    std::fs::write(
        folder.path().join("prefabs/barrel.atl"),
        "//! atlas prefab 1\n{ entities: [ { id: \"ent_barrel\", transform: { position: [0.0, 0.0, 0.0] }, \
         Mesh: { path: \"assets/body.gltf\", texture: \"\", color: [] }, \
         Light: { kind: \"point\", color: [1.0, 0.5, 0.25], intensity: 50.0, range: 4.0 } } ] }\n",
    )
    .unwrap();
    let mut run = start(&folder);
    let before: Vec<Entity> = run.host().sim().world.iter_entities().collect();
    let spawns = run.host.sim_mut().resources.get_mut::<Spawns>();
    let place = Place::at(Vec3::new(2.0, 0.0, 0.0));
    spawns.unwrap().spawn("barrel", place).unwrap();
    run.step().unwrap();
    let (first, lights) = (picture(&run), run.lights().to_vec());
    assert_eq!((first.len(), lights.len()), (3, 2), "{first:?}");
    run.save_slot("one").unwrap();
    let now: Vec<Entity> = run.host().sim().world.iter_entities().collect();
    let barrel = *now.iter().find(|e| !before.contains(e)).unwrap();
    assert!(run.host.sim_mut().world.despawn(barrel));
    run.step().unwrap();
    assert_eq!((picture(&run).len(), run.lights().len()), (2, 1));
    run.load_slot("one").unwrap();
    assert_eq!(picture(&run), first);
    assert_eq!(run.lights(), lights);
    like_a_new_process(&folder, &mut run, "one");
}

/// A model edited while its entity is gone: the load draws the new version, whose ids are there.
#[cfg(feature = "live-reload")]
#[test]
fn a_model_reloaded_while_its_entity_is_gone_is_drawn_after_a_load() {
    let folder = folder();
    let mut run = start(&folder);
    let first = picture(&run);
    run.save_slot("one").unwrap();
    destroy(&mut run, &["ent_model1"]);
    write_model(folder.path(), "body", 8, 3, false);
    let world = &mut run.host.sim_mut().world;
    run.meshes.reload("assets/body.gltf", world).unwrap();
    run.load_slot("one").unwrap();
    let now = picture(&run);
    let (old, loaded) = (&first["ent_model1"], &now["ent_model1"]);
    assert_eq!(loaded.len(), old.len());
    assert_ne!(loaded, old, "the new version");
    assert!(loaded.iter().all(|i| i.shape.is_some()), "{loaded:?}");
}

/// The same in a run that loads in the background: the file is read again on the worker, no tick
/// waits for it, and the scene keeps the new version for the load (SV-6 with load-3).
#[cfg(feature = "live-reload")]
#[test]
fn a_model_read_again_on_the_worker_while_its_entity_is_gone_is_drawn_after_a_load() {
    let folder = folder();
    let mut run = crate::project::run_project(folder.path(), |p| {
        p.load_in_background();
    })
    .unwrap();
    let settle = |run: &mut ProjectRun| {
        let start = std::time::Instant::now();
        while run.scene_loading() || run.loading().0 != 0 {
            assert!(start.elapsed() < HANG, "the load does not end");
            run.step().unwrap();
        }
        run.step().unwrap();
    };
    settle(&mut run);
    let first = picture(&run);
    run.save_slot("one").unwrap();
    destroy(&mut run, &["ent_model1"]);
    write_model(folder.path(), "body", 8, 3, false);
    let world = &mut run.host.sim_mut().world;
    run.meshes.reload("assets/body.gltf", world).unwrap();
    assert!(!run.scene_loading(), "no tick waits for a reload");
    settle(&mut run);
    assert!(!picture(&run).contains_key("ent_model1"), "still gone");
    run.load_slot("one").unwrap();
    let now = picture(&run);
    let (old, loaded) = (&first["ent_model1"], &now["ent_model1"]);
    assert_eq!(loaded.len(), old.len());
    assert_ne!(loaded, old, "the new version");
    assert!(loaded.iter().all(|i| i.shape.is_some()), "{loaded:?}");
}

/// A folder whose scene has a listener and the source `ent_radio1`, on from the start if `on`.
#[cfg(feature = "audio")]
fn with_radio(on: bool) -> crate::audio_tests::Folder {
    use crate::audio_tests::{scene, Folder, LISTENER};
    let radio = format!(
        "    {{ id: \"ent_radio1\", transform: {{ position: [0.0, 0.0, 0.0] }}, AudioSource: {{ \
         sound: \"sounds/beep.wav\", looping: true, play_on_start: {on} }} }},\n"
    );
    Folder::new(&scene(&format!("{radio}{LISTENER}")))
}

/// A load gives out again the identifiers used since the save. A source made after it is a new
/// one, not the one of the run in progress that had its identifier.
#[cfg(feature = "audio")]
#[test]
fn a_source_made_after_a_load_is_not_the_one_that_had_its_identifier() {
    let folder = with_radio(false);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    let playing = |run: &ProjectRun| run.audio_stats().unwrap().mix.playing;
    let beep = |looping, play_on_start| atlas_scene::AudioSource {
        sound: "sounds/beep.wav".to_owned(),
        looping,
        play_on_start,
        ..atlas_scene::AudioSource::default()
    };
    let place = LocalTransform::default();
    run.step().unwrap();
    run.save_slot("one").unwrap();

    // Its sound (six ticks) ended before the load: the new one is heard.
    let gone = run.host.sim_mut().world.spawn((place, beep(false, true)));
    run.step().unwrap();
    assert_eq!(playing(&run), 1);
    for _ in 0..20 {
        run.step().unwrap();
    }
    assert_eq!(playing(&run), 0);
    run.load_slot("one").unwrap();
    let made = run.host.sim_mut().world.spawn((place, beep(true, true)));
    assert_eq!(made.unwrap(), gone.unwrap(), "the identifier is used again");
    run.step().unwrap();
    assert_eq!(playing(&run), 1, "the new source starts");

    // Its sound goes on when the load takes it away: the new one, silent, does not get it.
    run.load_slot("one").unwrap();
    let silent = run.host.sim_mut().world.spawn((place, beep(true, false)));
    silent.unwrap();
    for _ in 0..3 {
        run.step().unwrap();
    }
    assert_eq!(
        playing(&run),
        0,
        "the sound of the source that is gone stops"
    );
}

/// The sound of a source the save has goes on over a load and does not start again (L-audio-15).
#[cfg(feature = "audio")]
#[test]
fn a_source_of_the_save_goes_on_over_a_load() {
    let folder = with_radio(true);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    run.step().unwrap();
    run.save_slot("one").unwrap();
    run.step().unwrap();
    run.load_slot("one").unwrap();
    run.step().unwrap();
    assert_eq!(run.audio_stats().unwrap().mix.playing, 1);
    assert_eq!(run.audio.as_ref().unwrap().prepared(), 1, "seen once");
}
