//! The camera system looks up only what it needs: the follow targets through an id-to-entity
//! map built at load (scanning the scene ids again only when a target is not in it), and each
//! camera's own matrix through its entity.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_ecs::World;
use atlas_math::{Mat4, Quat, Transform, Vec3};
use atlas_scene::{LocalTransform, Parent, WorldMatrix};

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

/// What a camera on an entity under `parent` sees: its place, its turn and where it looks.
fn under(parent: Transform, own: Transform) -> (atlas_camera::CameraState, Mat4) {
    let mut world = World::new();
    let holder = world.spawn((LocalTransform(parent),)).unwrap();
    let camera = world
        .spawn((
            SceneId("ent_camera1".to_owned()),
            Camera::default(),
            LocalTransform(own),
            Parent(holder),
        ))
        .unwrap();
    atlas_scene::propagate(&mut world).unwrap();
    let mut cameras = Cameras::new(&mut world).unwrap();
    let state = cameras.update(&mut world, 0, DT).unwrap().unwrap();
    (state, world.get::<WorldMatrix>(camera).unwrap().0)
}

/// Under a parent stretched on one axis a turned camera still sees a world with right angles:
/// its turn is a turn, along the way its entity points.
#[test]
fn a_camera_under_a_stretched_parent_does_not_bend_the_picture() {
    let own = Transform {
        translation: Vec3::new(0.0, 1.0, 0.0),
        rotation: Quat::from_rotation_y(0.7) * Quat::from_rotation_x(-0.4),
        scale: Vec3::ONE,
    };
    for scale in [
        Vec3::new(4.0, 1.0, 1.0),
        Vec3::new(1.0, 0.2, 3.0),
        Vec3::new(-2.0, 1.0, 1.0),
    ] {
        let parent = Transform {
            scale,
            ..Transform::default()
        };
        let (state, matrix) = under(parent, own);
        let length = state.rotation.length();
        assert!((length - 1.0).abs() < 1e-6, "{scale:?}: length {length}");
        let ahead = matrix.transform_vector3(Vec3::NEG_Z).normalize();
        let sees = state.rotation * Vec3::NEG_Z;
        assert!((sees - ahead).length() < 1e-6, "{scale:?}: {sees:?}");
        // Upright as far as a right angle to the way it looks allows.
        let up = matrix.transform_vector3(Vec3::Y);
        assert!((state.rotation * Vec3::X).dot(up).abs() < 1e-6 * up.length());
        assert!((state.rotation * Vec3::Y).dot(up) > 0.0, "{scale:?}");
    }
}

/// An entity shrunk to nothing, or to a plane, takes the camera it carries with it: the camera
/// keeps its place and its turn, never a picture of nothing.
#[test]
fn a_camera_of_an_entity_with_no_size_keeps_its_turn() {
    let turn = Quat::from_rotation_y(0.7);
    let own = Transform {
        translation: Vec3::new(0.0, 0.0, 2.0),
        rotation: turn,
        scale: Vec3::ONE,
    };
    let nothing = Transform {
        translation: Vec3::new(3.0, 1.0, 0.0),
        rotation: Quat::from_rotation_y(0.3),
        scale: Vec3::ZERO,
    };
    let (state, _) = under(nothing, own);
    assert_eq!(state.position, nothing.translation);
    let expected = nothing.rotation * turn;
    assert!(
        state.rotation.dot(expected).abs() > 1.0 - 1e-6,
        "{:?} against {expected:?}",
        state.rotation
    );
    for scale in [
        Vec3::ZERO,
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
    ] {
        let (state, _) = under(Transform::default(), Transform { scale, ..own });
        assert!(
            state.rotation.dot(turn).abs() > 1.0 - 1e-6,
            "{scale:?}: {:?}",
            state.rotation
        );
    }
}

/// A camera with no size takes its turn from its parents; one that is turned off, or whose
/// transform is, gives none, as it gives no place.
#[test]
fn a_parent_turned_off_turns_no_camera() {
    let turned = |angle: f64, scale: Vec3| {
        LocalTransform(Transform {
            rotation: Quat::from_rotation_y(angle),
            scale,
            ..Transform::default()
        })
    };
    let changes: [fn(&mut World, atlas_ecs::Entity, atlas_ecs::Entity); 2] = [
        |world, _, camera| assert!(world.set_enabled::<Parent>(camera, false)),
        |world, holder, _| assert!(world.set_enabled::<LocalTransform>(holder, false)),
    ];
    for change in changes {
        let mut world = World::new();
        let holder = world.spawn((turned(1.0, Vec3::ONE),)).unwrap();
        let id = SceneId("ent_camera1".to_owned());
        let own = turned(0.5, Vec3::ZERO);
        let camera = world
            .spawn((id, Camera::default(), own, Parent(holder)))
            .unwrap();
        change(&mut world, holder, camera);
        atlas_scene::propagate(&mut world).unwrap();
        let mut cameras = Cameras::new(&mut world).unwrap();
        let state = cameras.update(&mut world, 0, DT).unwrap().unwrap();
        let expected = Quat::from_rotation_y(0.5);
        let same = state.rotation.dot(expected).abs();
        assert!(same > 1.0 - 1e-6, "{:?}", state.rotation);
    }
}
