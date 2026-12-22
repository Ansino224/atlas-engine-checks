//! The services under a run keep nothing of what went (`atlas_memtrack_alloc::flat`): a physics
//! world emptied and filled again, a navigation grid baked again, job systems and lanes of
//! threads that start and stop, the connections of a run shown in the Studio.

use std::time::Duration;

use atlas_jobs::{Background, JobSystem};
use atlas_math::Vec3;
use atlas_memtrack_alloc::flat;
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BodyDesc, BodyKind, JointDesc, JointKind, PhysicsBackend, PhysicsSettings, Shape,
};

use crate::live_tests::Folder;
use crate::project::run_project;
use crate::view_channel::{
    FrameChannel, FrameHeader, TcpFrameChannel, ViewListener, ViewTarget, ViewToken,
};

/// A heap of balls on a floor, half of them in a chain: it falls, is saved and loaded, and goes.
#[test]
fn a_physics_world_emptied_and_filled_again_leaves_nothing() {
    let ball = |kind, at| {
        let mut ball = BodyDesc::new(kind, Shape::Sphere { radius: 0.2 }, at);
        ball.impulse_events = Some(0.0);
        ball
    };
    let world = || RapierBackend::new(PhysicsSettings::default()).unwrap();
    let measured = flat(60, world, |world| {
        let mut bodies = Vec::new();
        for i in 0..24_i32 {
            let kind = if i < 4 {
                BodyKind::Static
            } else {
                BodyKind::Dynamic
            };
            let at = Vec3::new(f64::from(i % 4) * 0.3, f64::from(i / 4) * 0.35, 0.0);
            bodies.push(world.add_body(&ball(kind, at)).unwrap());
        }
        let mut joints = Vec::new();
        for pair in bodies[4..16].windows(2) {
            let rope = JointKind::Distance { length: 0.5 };
            let joint = JointDesc::new(pair[0], pair[1], rope);
            joints.push(world.add_joint(&joint).unwrap());
        }
        for _ in 0..10 {
            world.step().unwrap();
        }
        assert!(!world.contact_impulses().is_empty(), "the balls touch");
        let state = world.save_state().unwrap();
        world.step().unwrap();
        world.restore_state(&state).unwrap();
        // Half of the joints go by themselves, half with their bodies.
        for joint in joints.into_iter().step_by(2) {
            world.remove_joint(joint).unwrap();
        }
        for body in bodies {
            world.remove_body(body).unwrap();
        }
        world.step().unwrap();
    })
    .unwrap();
    println!("physics: {measured}");
}

/// A floor with an area, and one that walks to and fro while a wall comes and goes in its way.
const YARD: &str = "//! atlas scene 1
{ entities: [
  { id: \"ent_floor\", transform: { position: [0.0, -0.5, 0.0] },
    RigidBody: { kind: \"static\", ccd: false },
    Collider: { shape: \"box\", half_extents: { x: 20.0, y: 0.5, z: 20.0 } } },
  { id: \"ent_area1\", transform: { position: [0.0, 1.0, 0.0] },
    NavArea: { size: { x: 16.0, y: 6.0, z: 16.0 }, cell_size: 0.5 } },
  { id: \"ent_agent1\", transform: { position: [-5.0, 0.92, 0.0] },
    CharacterController: {}, PathFollower: { goal: { x: 5.0, y: 0.0, z: 0.0 } } },
] }
";

const WALL: &str = "//! atlas prefab 1
{ entities: [
  { id: \"ent_wall1\", transform: { position: [0.0, 1.0, -2.0] },
    RigidBody: { kind: \"static\", ccd: false },
    Collider: { shape: \"box\", half_extents: { x: 0.2, y: 1.0, z: 6.0 } } },
] }
";

const WALKER: &str = "int n = 0;
int64 wall = -1;
void tick(PathFollower& p) {
    n++;
    if (n % 80 == 1) { p.goal.x = 5.0; wall = spawn(\"wall\", 0.0, 0.0, 0.0); }
    if (n % 80 == 41) { p.goal.x = -5.0; despawn(wall); }
}
";

#[test]
fn a_navigation_grid_baked_again_and_again_leaves_nothing() {
    let yard = || {
        let files: &[(&str, &[u8])] = &[
            ("prefabs/wall.atl", WALL.as_bytes()),
            ("scripts/walk.as", WALKER.as_bytes()),
        ];
        let folder = Folder::new(YARD, files);
        let run = run_project(folder.path(), |_| {}).unwrap();
        (run, folder)
    };
    let measured = flat(10, yard, |(run, _)| {
        for _ in 0..80 {
            run.step().unwrap();
            let said = run.diagnostic_lines().unwrap();
            assert!(!said.iter().any(|l| l.contains("ATL-")), "{said:?}");
        }
        assert_eq!(run.host().sim().world.len(), 3, "the wall is gone");
    })
    .unwrap();
    println!("navigation: {measured}");
}

#[test]
fn threads_of_jobs_that_start_and_stop_leave_nothing() {
    let numbers: Vec<u64> = (0..1000).collect();
    let measured = flat(
        25,
        || (),
        |()| {
            let jobs = JobSystem::new(2).unwrap();
            let doubled = jobs.parallel_map(&numbers, 16, |_, n| n * 2);
            assert_eq!(doubled[999], 1998);
            let lane = Background::new(2).unwrap();
            let waited = lane.submit(|| vec![1_u8; 1000]);
            // Nobody asks for the answer of this one.
            drop(lane.submit(|| vec![2_u8; 1000]));
            assert_eq!(waited.wait().unwrap().len(), 1000);
        },
    )
    .unwrap();
    println!("jobs: {measured}");
}

/// A run shown in the Studio's Game panel, again and again: each opens its connection, sends a
/// picture and goes.
#[test]
fn views_that_connect_and_go_leave_nothing() {
    let token = || ViewToken::from_bytes(vec![7; 16]).unwrap();
    let measured = flat(
        40,
        || (),
        |()| {
            let listener = ViewListener::bind(token()).unwrap();
            let target = ViewTarget {
                addr: listener.addr().unwrap(),
                token: token(),
            };
            let run = std::thread::spawn(move || {
                let mut channel = TcpFrameChannel::connect(&target).unwrap();
                let header = FrameHeader {
                    width: 8,
                    height: 8,
                    tick: 1,
                    pointer: false,
                };
                channel.send(header, vec![9; 8 * 8 * 4]).unwrap();
            });
            let mut view = listener.accept(Duration::from_secs(60)).unwrap();
            let (header, pixels) = view.read_frame().unwrap().unwrap();
            assert_eq!((header.width, pixels.len()), (8, 256));
            drop(view);
            run.join().unwrap();
        },
    )
    .unwrap();
    println!("views: {measured}");
}
