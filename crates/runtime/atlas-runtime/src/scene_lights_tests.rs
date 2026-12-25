//! The scene's `Light` entities in a run: read at load through `atlas-scene-render` (the path
//! the Studio viewport uses) at the entity's world matrix, kept on the run, updated when a light
//! moves, carried by every snapshot and handed to the renderer with `apply_lights`.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(
    clippy::float_cmp,
    reason = "the colours and sizes are copied, not computed"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_math::{Mat4, Vec3};
use atlas_render::{LightKind, LocalLight};
use atlas_scene::{Light, LocalTransform, Parent, WorldMatrix};
use atlas_sim::System;

use crate::project::{run_project, SceneId};
use crate::scene_lights::SceneLights;

/// A temporary project folder with `scene`, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-lights-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"lamps\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A point light on a child of a moved and scaled parent, a spot turned a quarter turn about
/// `Y`, a light with a negative intensity, and an entity without a light.
const LAMPS: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_holder\", transform: { position: [1.0, 2.0, 3.0], scale: [2.0, 2.0, 2.0] } },
    { id: \"ent_bulbone\", transform: { position: [0.0, 1.0, 0.0] },
      Light: { kind: \"point\", color: [1.0, 0.5, 0.25], intensity: 200.0, range: 8.0 } },
    { id: \"ent_spotone\", transform: { position: [0.0, 4.0, 0.0], rotation: [0.0, 0.7071067811865476, 0.0, 0.7071067811865476] },
      Light: { kind: \"spot\", intensity: 500.0, range: 12.0, inner_angle: 20.0, outer_angle: 30.0 } },
    { id: \"ent_wrong\", transform: { position: [5.0, 0.0, 0.0] }, Light: { intensity: -1.0 } },
    { id: \"ent_crate\", transform: { position: [0.0, 0.0, -2.0] }, Look: { r: 1.0, g: 0.0, b: 0.0 } },
  ],
  relations: [ { kind: \"parent\", from: \"ent_bulbone\", to: \"ent_holder\" } ],
}
";

fn near(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-5
}

#[test]
fn runtime_hands_scene_lights_to_the_renderer() {
    let p = Folder::new(LAMPS);
    let mut run = run_project(p.path(), |_| {}).unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("ATL-DRAW-0004") && lines[0].contains("ent_wrong"),
        "a light that does not fit is a warning, not a failed load: {lines:?}"
    );
    // At load, before the first tick, in entity id order: the bulb, then the spot.
    let lights = run.lights().to_vec();
    assert_eq!(lights.len(), 2, "{lights:?}");
    let bulb = lights[0];
    assert_eq!(bulb.kind, LightKind::Point);
    assert!(
        near(bulb.position, Vec3::new(1.0, 4.0, 3.0)),
        "the parent places the child: {bulb:?}"
    );
    assert_eq!(bulb.color, [1.0, 0.5, 0.25]);
    assert_eq!((bulb.intensity, bulb.range), (200.0, 8.0));
    let spot = lights[1];
    assert!(matches!(spot.kind, LightKind::Spot { .. }), "{spot:?}");
    assert!(near(spot.position, Vec3::new(0.0, 4.0, 0.0)));
    assert!(
        near(spot.direction, Vec3::new(-1.0, 0.0, 0.0)),
        "a quarter turn about Y points -Z to -X: {spot:?}"
    );
    // Every snapshot carries them, and so does the first one of a window.
    assert_eq!(run.extract().lights, lights);
    run.step().unwrap();
    assert_eq!(run.lights(), lights.as_slice(), "nothing moved");
    assert_eq!(run.extract().lights, lights);

    // The renderer gets them through `apply_lights`, the call the window's presenter makes.
    if let Ok(gpu) = atlas_rhi::Gpu::shared_headless() {
        let format = atlas_rhi::TextureFormat::Rgba8Unorm;
        let mut renderer = atlas_render::Renderer::new(&gpu, format).unwrap();
        atlas_scene_render::apply_lights(&mut renderer, &run.extract().lights);
        assert_eq!(renderer.lights(), lights.as_slice());
    } else {
        eprintln!("skipping the GPU half: no adapter");
    }

    // A scene without lights hands an empty list: the engine default.
    let none = Folder::new(&LAMPS.replace("Light:", "Note:"));
    let mut run = run_project(none.path(), |_| {}).unwrap();
    assert!(run.lights().is_empty());
    run.step().unwrap();
    assert!(run.extract().lights.is_empty());
}

#[test]
fn a_moving_light_is_updated_in_the_run() {
    let p = Folder::new(LAMPS);
    let mut run = run_project(p.path(), |project| {
        project.add(System::new("carry", |ctx| {
            ctx.world
                .for_each::<(&SceneId, &mut LocalTransform)>(|_, (id, local)| {
                    if id.0 == "ent_holder" {
                        local.0.translation.x += 1.0;
                    }
                })
        }));
    })
    .unwrap();
    let at_load = run.lights()[0].position;
    run.step().unwrap();
    // The rig moved 1 along X; the bulb under it follows, the spot stays.
    let moved = run.lights().to_vec();
    assert!(
        near(moved[0].position, at_load + Vec3::new(1.0, 0.0, 0.0)),
        "{moved:?}"
    );
    assert!(near(moved[1].position, Vec3::new(0.0, 4.0, 0.0)));
    assert_eq!(
        run.extract().lights,
        moved,
        "the snapshot has the moved light"
    );
    run.step().unwrap();
    assert!(near(
        run.lights()[0].position,
        at_load + Vec3::new(2.0, 0.0, 0.0)
    ));

    // A light whose entity is despawned is no longer handed on.
    let p = Folder::new(LAMPS);
    let mut run = run_project(p.path(), |project| {
        project.add(System::new("unplug", |ctx| {
            let mut gone = Vec::new();
            ctx.world.for_each::<(&SceneId,)>(|e, (id,)| {
                if id.0 == "ent_spotone" {
                    gone.push(e);
                }
            })?;
            for e in gone {
                ctx.commands.despawn(e);
            }
            Ok(())
        }));
    })
    .unwrap();
    assert_eq!(run.lights().len(), 2);
    run.step().unwrap();
    assert_eq!(run.lights().len(), 1);
    assert_eq!(run.lights()[0].kind, LightKind::Point);
}

/// What the Studio viewport computes for the scene: `entity_light` over each entity's fields
/// of the document at the entity's world matrix.
fn studio_lights(scene: &str, matrices: &[(String, Mat4)]) -> Vec<LocalLight> {
    let doc = atlas_format::parse("main.atl", scene, &atlas_format::Limits::default()).unwrap();
    let Some(atlas_reflect::Value::List(entities)) = doc.value.field("entities") else {
        return Vec::new();
    };
    let mut rows: Vec<(String, Vec<(String, atlas_reflect::Value)>)> = entities
        .iter()
        .filter_map(|e| match (e, e.field("id")) {
            (atlas_reflect::Value::Struct(f), Some(atlas_reflect::Value::Str(id))) => {
                Some((id.clone(), f.clone()))
            }
            _ => None,
        })
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows.iter()
        .filter_map(|(id, fields)| {
            let world = matrices.iter().find(|(m, _)| m == id).map(|(_, m)| *m)?;
            atlas_scene_render::entity_light(id, fields, &world)?.ok()
        })
        .collect()
}

#[test]
fn studio_and_runtime_apply_the_same_lights() {
    let p = Folder::new(LAMPS);
    let mut run = run_project(p.path(), |_| {}).unwrap();
    let at_load = run.lights().to_vec();
    run.step().unwrap();
    // The world matrices transform propagation computed, by scene id.
    let world = &run.host().sim().world;
    let matrices: Vec<(String, Mat4)> = world
        .iter_entities()
        .filter_map(|e| {
            Some((
                world.get::<SceneId>(e)?.0.clone(),
                world.get::<WorldMatrix>(e)?.0,
            ))
        })
        .collect();
    let studio = studio_lights(LAMPS, &matrices);
    assert_eq!(studio.len(), 2);
    assert_eq!(
        at_load, studio,
        "the load reads the lights the Studio draws"
    );
    assert_eq!(run.lights(), studio.as_slice());

    if let Ok(gpu) = atlas_rhi::Gpu::shared_headless() {
        let format = atlas_rhi::TextureFormat::Rgba8Unorm;
        let mut in_studio = atlas_render::Renderer::new(&gpu, format).unwrap();
        let mut in_run = atlas_render::Renderer::new(&gpu, format).unwrap();
        atlas_scene_render::apply_lights(&mut in_studio, &studio);
        atlas_scene_render::apply_lights(&mut in_run, &run.extract().lights);
        assert_eq!(in_studio.lights(), in_run.lights());
    } else {
        eprintln!("skipping the GPU half: no adapter");
    }
}

/// Before the first pass has placed anything, a light is placed by its parents, as the pass will:
/// one that is off, or whose transform is, does not count.
#[test]
fn a_light_not_placed_yet_stands_apart_from_a_parent_that_is_off() {
    let at = |x: f64| {
        let mut place = LocalTransform::default();
        place.0.translation.x = x;
        place
    };
    let mut world = atlas_ecs::World::new();
    let holder = world.spawn((at(10.0),)).unwrap();
    let lamp = world
        .spawn((at(2.0), Light::default(), Parent(holder)))
        .unwrap();
    let read = |world: &atlas_ecs::World| {
        let mut lights = SceneLights::default();
        assert_eq!(lights.refresh(world).unwrap(), Vec::<String>::new());
        lights.lights()[0].position
    };
    assert_eq!(read(&world), Vec3::new(12.0, 0.0, 0.0));
    assert!(world.set_enabled::<Parent>(lamp, false));
    assert_eq!(read(&world), Vec3::new(2.0, 0.0, 0.0));
    assert!(world.set_enabled::<Parent>(lamp, true));
    assert!(world.set_enabled::<LocalTransform>(holder, false));
    assert_eq!(read(&world), Vec3::new(2.0, 0.0, 0.0));
}
