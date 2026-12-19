//! The camera system looks up only what it needs: the follow targets through an id-to-entity
//! map built at load (scanning the scene ids again only when a target is not in it), and each
//! camera's own matrix through its entity.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_ecs::World;
use atlas_math::{Mat4, Vec3};
use atlas_scene::WorldMatrix;

use crate::camera::{Camera, CameraFollow, Cameras};
use crate::project::SceneId;

const DT: f64 = 1.0 / 60.0;

fn at(x: f64) -> WorldMatrix {
    WorldMatrix(Mat4::from_translation(Vec3::new(x, 0.0, 0.0)))
}

fn follower(world: &mut World, target: &str) {
    world
        .spawn((
            SceneId("ent_camera1".to_owned()),
            Camera::default(),
            CameraFollow {
                target: target.to_owned(),
                offset: Vec3::new(0.0, 3.0, 6.0),
                half_life: 0.0,
                look_offset: Vec3::ZERO,
            },
            at(0.0),
        ))
        .unwrap();
}

#[test]
fn camera_follow_ignores_unrelated_entities() {
    let mut world = World::new();
    world
        .spawn_batch((0..1000).map(|i| (SceneId(format!("ent_other{i}")), at(f64::from(i)))))
        .unwrap();
    world
        .spawn((SceneId("ent_target1".to_owned()), at(5.0)))
        .unwrap();
    follower(&mut world, "ent_target1");
    let mut cameras = Cameras::new(&mut world).unwrap();
    for tick in 0..10 {
        let state = cameras.update(&mut world, tick, DT).unwrap().unwrap();
        assert!(
            (state.position - Vec3::new(5.0, 3.0, 6.0)).length() < 1e-9,
            "{state:?}"
        );
    }
    assert_eq!(
        cameras.scans, 0,
        "the target came from the map built at load"
    );

    // A target spawned after the load is found with one scan, then from the map.
    let mut world = World::new();
    follower(&mut world, "ent_late1");
    let mut cameras = Cameras::new(&mut world).unwrap();
    assert!(cameras.update(&mut world, 0, DT).is_err(), "no target yet");
    let scans = cameras.scans;
    world
        .spawn((SceneId("ent_late1".to_owned()), at(2.0)))
        .unwrap();
    for tick in 1..5 {
        let state = cameras.update(&mut world, tick, DT).unwrap().unwrap();
        assert!((state.position.x - 2.0).abs() < 1e-9, "{state:?}");
    }
    assert_eq!(cameras.scans, scans + 1, "one scan found the late target");
}

#[test]
fn a_follow_camera_looks_at_its_look_offset() {
    // Over the right shoulder: the camera stands 1.5 m right of the line behind the target and
    // looks at a point 1.5 m right of it, so it looks straight along -z, not across.
    let mut world = World::new();
    world
        .spawn((SceneId("ent_target1".to_owned()), at(5.0)))
        .unwrap();
    world
        .spawn((
            SceneId("ent_camera1".to_owned()),
            Camera::default(),
            CameraFollow {
                target: "ent_target1".to_owned(),
                offset: Vec3::new(1.5, 0.0, 6.0),
                half_life: 0.0,
                look_offset: Vec3::new(1.5, 0.0, 0.0),
            },
            at(0.0),
        ))
        .unwrap();
    let mut cameras = Cameras::new(&mut world).unwrap();
    let state = cameras.update(&mut world, 0, DT).unwrap().unwrap();
    assert!(
        (state.position - Vec3::new(6.5, 0.0, 6.0)).length() < 1e-9,
        "{state:?}"
    );
    let ahead = state.rotation * Vec3::NEG_Z;
    assert!(ahead.dot(Vec3::NEG_Z) > 1.0 - 1e-12, "{ahead:?}");
}
