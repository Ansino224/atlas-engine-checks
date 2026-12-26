//! The character pushes dynamic bodies (PH-8): a sweep of the controller that meets a dynamic
//! body gives a push from the character's mass and speed, capped by its strength, which the
//! caller applies between steps; static and kinematic bodies are never pushed, the push sees
//! only the layers of the query filter, and it is the same at every thread count and after a
//! restore.

use crate::common::tol;
use atlas_math::{Real, Vec3};
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, CharacterController, CharacterMove, CharacterPush,
    CharacterSettings, CharacterState, PhysicsBackend, QueryFilter, Shape,
};

use crate::common::{bits, ground, per_precision, world};
use crate::controller::{controller, standing, walk, DT};

/// [`walk`] with the controller's queries seeing only what `filter` lets through; gives every
/// push of the walk, in order.
pub(crate) fn walk_filtered(
    world: &mut dyn PhysicsBackend,
    controller: &CharacterController,
    state: &mut CharacterState,
    velocity: Vec3,
    ticks: u32,
    filter: QueryFilter,
) -> Vec<CharacterPush> {
    let mut all = Vec::new();
    for _ in 0..ticks {
        world.step().unwrap();
        let pushes = controller
            .step(
                world,
                state,
                CharacterMove {
                    velocity,
                    jump_speed: 0.0,
                    ..CharacterMove::default()
                },
                DT,
                filter,
            )
            .unwrap();
        for push in &pushes {
            push.apply(world).unwrap();
        }
        all.extend(pushes);
    }
    all
}

/// A box of `kind` resting on the floor at `x`, `z`, half `half` metres wide, of `density`
/// (a 0.5 m box of density 8 weighs 1 kg).
fn crate_box(
    world: &mut dyn PhysicsBackend,
    kind: BodyKind,
    x: Real,
    z: Real,
    half: Real,
    density: Real,
) -> BodyId {
    let mut desc = BodyDesc::new(
        kind,
        Shape::Box {
            half_extents: Vec3::splat(half),
        },
        Vec3::new(x, half, z),
    );
    desc.colliders[0].material.density = density;
    world.add_body(&desc).unwrap()
}

/// The 1 kg and the 1 000 kg box of the push tests (0.5 m wide).
const LIGHT: Real = 8.0; // density of a 1 kg box of 0.5 m
const HEAVY: Real = 8000.0; // density of a 1 000 kg box of 0.5 m

#[test]
fn the_character_pushes_a_light_box() {
    let mut world = world();
    ground(&mut world);
    let light = crate_box(&mut world, BodyKind::Dynamic, 0.0, -1.0, 0.25, LIGHT);
    let c = controller();
    let settings = c.settings();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    walk(&mut world, &c, &mut state, Vec3::ZERO, 10);
    assert_eq!(world.body(light).unwrap().kind, BodyKind::Dynamic);
    assert!((world.body(light).unwrap().mass - 1.0).abs() < tol(1e-6));
    // Walk into it until the first push: it is the box's, against the walk, and the box moves
    // in the same tick (its velocity changes before the next step).
    let mut first = Vec::new();
    for _ in 0..60 {
        first = walk_filtered(
            &mut world,
            &c,
            &mut state,
            Vec3::new(0.0, 0.0, -2.0),
            1,
            QueryFilter::default(),
        );
        if !first.is_empty() {
            break;
        }
    }
    assert_eq!(first.len(), 1, "one push per body: {first:?}");
    let push = first[0];
    assert_eq!(push.body, light);
    assert!(push.impulse.z < 0.0, "{push:?}");
    assert!(
        push.impulse.y.abs() < tol(1e-9),
        "a walk pushes across up: {push:?}"
    );
    // 2 m/s against 1 kg asks 70 * 1 / 71 * 2 = 1.97 N s, above the strength's 100 N for a tick.
    let cap = settings.push_strength * DT;
    assert!((push.impulse.length() - cap).abs() < tol(1e-9), "{push:?}");
    assert!(world.body(light).unwrap().linear_velocity.z < -1.0);
    let pushes = walk_filtered(
        &mut world,
        &c,
        &mut state,
        Vec3::new(0.0, 0.0, -2.0),
        90,
        QueryFilter::default(),
    );
    assert!(!pushes.is_empty());
    let moved = world.body(light).unwrap().position;
    assert!(moved.z < -2.5, "pushed ahead of the walk: {moved:?}");
    assert!(state.position.z < -2.0, "the character follows: {state:?}");
}

#[test]
fn a_light_push_is_the_reduced_mass_times_the_speed() {
    let mut world = world();
    ground(&mut world);
    let light = crate_box(&mut world, BodyKind::Dynamic, 0.0, -0.6, 0.25, LIGHT);
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    walk(&mut world, &c, &mut state, Vec3::ZERO, 10);
    // Slowly (0.5 m/s): 70 * 1 / 71 * 0.5 = 0.493 N s, below the cap of 1.67.
    let pushes = walk_filtered(
        &mut world,
        &c,
        &mut state,
        Vec3::new(0.0, 0.0, -0.5),
        60,
        QueryFilter::default(),
    );
    let first = pushes.first().copied().unwrap();
    assert_eq!(first.body, light);
    let mass = c.settings().mass;
    let expected = mass / (mass + 1.0) * 0.5;
    assert!(
        (first.impulse.length() - expected).abs() < tol(1e-6),
        "{first:?} against {expected}"
    );
}

#[test]
fn a_heavy_box_barely_moves() {
    let mut world = world();
    ground(&mut world);
    let heavy = crate_box(&mut world, BodyKind::Dynamic, 0.0, -1.0, 0.25, HEAVY);
    let wall = crate_box(&mut world, BodyKind::Static, 3.0, -1.0, 0.25, LIGHT);
    let door = crate_box(&mut world, BodyKind::Kinematic, 6.0, -1.0, 0.25, LIGHT);
    let c = controller();
    let mut states = [0.0, 3.0, 6.0].map(|x| CharacterState::new(Vec3::new(x, standing(0.0), 0.0)));
    for state in &mut states {
        walk(&mut world, &c, state, Vec3::ZERO, 10);
    }
    let start = world.body(heavy).unwrap().position;
    let pushes = walk_filtered(
        &mut world,
        &c,
        &mut states[0],
        Vec3::new(0.0, 0.0, -2.0),
        120,
        QueryFilter::default(),
    );
    assert!(!pushes.is_empty(), "it leans on the box");
    let cap = c.settings().push_strength * DT;
    assert!(pushes
        .iter()
        .all(|p| p.body == heavy && (p.impulse.length() - cap).abs() < tol(1e-9)));
    let moved = world.body(heavy).unwrap().position - start;
    assert!(moved.length() < 0.01, "1 000 kg barely moves: {moved:?}");
    assert!(states[0].position.z > -1.0 + 0.25, "{:?}", states[0]);
    // A static or kinematic body is never pushed.
    for (state, body) in states[1..].iter_mut().zip([wall, door]) {
        let before = world.body(body).unwrap();
        let pushes = walk_filtered(
            &mut world,
            &c,
            state,
            Vec3::new(0.0, 0.0, -2.0),
            60,
            QueryFilter::default(),
        );
        assert!(pushes.is_empty(), "{pushes:?}");
        assert_eq!(world.body(body).unwrap().position, before.position);
    }
}

#[test]
fn the_push_respects_layers() {
    let mut world = world();
    ground(&mut world);
    let mut desc = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Box {
            half_extents: Vec3::splat(0.25),
        },
        Vec3::new(0.0, 0.25, -1.0),
    );
    desc.colliders[0].material.density = LIGHT;
    desc.colliders[0].layers = 0b10;
    let ghost = world.add_body(&desc).unwrap();
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    let sees_layer_0 = QueryFilter {
        mask: 0b1,
        ..QueryFilter::default()
    };
    walk_filtered(&mut world, &c, &mut state, Vec3::ZERO, 10, sees_layer_0);
    let start = world.body(ghost).unwrap().position;
    let pushes = walk_filtered(
        &mut world,
        &c,
        &mut state,
        Vec3::new(0.0, 0.0, -2.0),
        60,
        sees_layer_0,
    );
    assert!(pushes.is_empty(), "{pushes:?}");
    assert!(state.position.z < -1.5, "it walks through: {state:?}");
    let moved = world.body(ghost).unwrap().position - start;
    assert!(moved.z.abs() < 0.01, "{moved:?}");
}

#[test]
fn a_character_without_strength_never_pushes() {
    let mut world = world();
    ground(&mut world);
    let light = crate_box(&mut world, BodyKind::Dynamic, 0.0, -1.0, 0.25, LIGHT);
    let c = CharacterController::new(CharacterSettings {
        push_strength: 0.0,
        ..CharacterSettings::default()
    })
    .unwrap();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    walk(&mut world, &c, &mut state, Vec3::ZERO, 10);
    let pushes = walk_filtered(
        &mut world,
        &c,
        &mut state,
        Vec3::new(0.0, 0.0, -2.0),
        60,
        QueryFilter::default(),
    );
    assert!(pushes.is_empty(), "{pushes:?}");
    assert!(world.body(light).unwrap().position.z > -1.01);
}

/// A character walking into a row of light boxes for `ticks` ticks: the world's hash and the
/// character's place, bit for bit.
fn pushing_run(ticks: u32) -> (u64, [u64; 3]) {
    let mut world = world();
    ground(&mut world);
    for i in 0..4_u8 {
        let x = Real::from(i) * 0.3 - 0.45;
        crate_box(
            &mut world,
            BodyKind::Dynamic,
            x,
            -1.0 - Real::from(i) * 0.2,
            0.25,
            LIGHT,
        );
    }
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    walk(&mut world, &c, &mut state, Vec3::new(0.3, 0.0, -2.0), ticks);
    (world.state_hash(), state.position.to_array().map(bits))
}

#[test]
fn pushing_is_the_same_hash_at_1_and_8_threads() {
    let reference = pushing_run(120);
    for threads in [1, 8] {
        let jobs = atlas_jobs::JobSystem::new(threads).unwrap();
        let mut runs = vec![(0_u64, [0_u64; 3]); 8];
        jobs.parallel_for_each_mut(&mut runs, |run| *run = pushing_run(120));
        assert!(
            runs.iter().all(|run| *run == reference),
            "{threads} threads: {runs:?} vs {reference:?}"
        );
    }
}

#[test]
fn pushing_replays_the_same_after_a_restore() {
    let mut world = world();
    ground(&mut world);
    let light = crate_box(&mut world, BodyKind::Dynamic, 0.0, -1.0, 0.25, LIGHT);
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    let walking = Vec3::new(0.0, 0.0, -2.0);
    walk(&mut world, &c, &mut state, walking, 30);
    let saved = (world.save_state().unwrap(), state);
    let first = walk_filtered(
        &mut world,
        &c,
        &mut state,
        walking,
        60,
        QueryFilter::default(),
    );
    let end = (
        world.state_hash(),
        world.body(light).unwrap().position,
        state,
    );
    world.restore_state(&saved.0).unwrap();
    let mut again = saved.1;
    let second = walk_filtered(
        &mut world,
        &c,
        &mut again,
        walking,
        60,
        QueryFilter::default(),
    );
    assert!(!first.is_empty());
    assert_eq!(first, second);
    assert_eq!(
        (
            world.state_hash(),
            world.body(light).unwrap().position,
            again
        ),
        end
    );
}

#[test]
fn a_box_moving_away_is_pushed_only_by_the_closing_speed() {
    let mut world = world();
    ground(&mut world);
    let light = crate_box(&mut world, BodyKind::Dynamic, 0.0, -0.6, 0.25, LIGHT);
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    walk(&mut world, &c, &mut state, Vec3::ZERO, 10);
    let walking = Vec3::new(0.0, 0.0, -2.0);
    let met = walk_filtered(
        &mut world,
        &c,
        &mut state,
        walking,
        60,
        QueryFilter::default(),
    );
    assert!(!met.is_empty(), "it reached the box");
    // The box now leaves faster than the walk: no push. Slower: only the speed that closes.
    let once = |world: &mut dyn PhysicsBackend, state: &mut CharacterState, away: Real| {
        world
            .set_velocity(light, Vec3::new(0.0, 0.0, -away), Vec3::ZERO)
            .unwrap();
        let wanted = CharacterMove {
            velocity: walking,
            jump_speed: 0.0,
            ..CharacterMove::default()
        };
        c.step(world, state, wanted, DT, QueryFilter::default())
            .unwrap()
    };
    let mut probe = state;
    assert_eq!(once(&mut world, &mut probe, 3.0), Vec::new());
    let mut probe = state;
    let slower = once(&mut world, &mut probe, 1.0);
    let mass = c.settings().mass;
    let expected = mass / (mass + 1.0) * 1.0;
    assert_eq!(slower.len(), 1, "{slower:?}");
    assert!(
        (slower[0].impulse.length() - expected).abs() < per_precision(1e-6, 1e-3),
        "{slower:?} against {expected}"
    );
}

#[test]
fn a_body_met_twice_in_one_slide_is_pushed_once() {
    // One heavy body with two walls forming an inside corner around the character: a walk
    // into the corner meets one wall, slides along it and meets the other in the same tick.
    let mut world = world();
    ground(&mut world);
    let wall = |center: Vec3, half: Vec3| {
        let mut collider = atlas_physics::ColliderDesc::new(Shape::Box { half_extents: half });
        collider.position = center;
        collider.material.density = HEAVY;
        collider
    };
    let corner = world
        .add_body(&BodyDesc::with_colliders(
            BodyKind::Dynamic,
            vec![
                wall(Vec3::new(0.0, 0.0, -1.0), Vec3::new(1.1, 0.5, 0.1)),
                wall(Vec3::new(-1.0, 0.0, 0.0), Vec3::new(0.1, 0.5, 1.1)),
            ],
            Vec3::new(0.0, 0.5, 0.0),
        ))
        .unwrap();
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(-0.3, standing(0.0), -0.3));
    walk(&mut world, &c, &mut state, Vec3::ZERO, 10);
    let mut twice_met = 0;
    for _ in 0..90 {
        let pushes = walk_filtered(
            &mut world,
            &c,
            &mut state,
            Vec3::new(-2.0, 0.0, -2.0),
            1,
            QueryFilter::default(),
        );
        assert!(pushes.len() <= 1, "once per body and tick: {pushes:?}");
        assert!(pushes.iter().all(|p| p.body == corner));
        twice_met += pushes.len();
    }
    assert!(twice_met > 0, "it leaned into the corner");
}

#[test]
fn a_box_low_enough_to_step_on_is_climbed_not_pushed() {
    let mut world = world();
    ground(&mut world);
    // 0.2 m high, below the 0.35 m step: the walk steps onto it.
    let mut desc = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Box {
            half_extents: Vec3::new(0.5, 0.1, 0.5),
        },
        Vec3::new(0.0, 0.1, -1.0),
    );
    desc.colliders[0].material.density = LIGHT;
    let low = world.add_body(&desc).unwrap();
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    walk(&mut world, &c, &mut state, Vec3::ZERO, 10);
    let mut climbed = false;
    for _ in 0..30 {
        let pushes = walk_filtered(
            &mut world,
            &c,
            &mut state,
            Vec3::new(0.0, 0.0, -2.0),
            1,
            QueryFilter::default(),
        );
        assert!(pushes.is_empty(), "{pushes:?} at {state:?}");
        climbed |= state.ground.is_some_and(|g| g.body == low);
    }
    assert!(climbed, "it stood on the box: {state:?}");
}
