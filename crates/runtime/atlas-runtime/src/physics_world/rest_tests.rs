//! Bodies at rest (MV-5): a tick looks only at the bodies that may have moved, and gives, bit for
//! bit, what a tick that walks every body gives. That walk is kept here, as it was before, and
//! only here ([`walk_step`]).

#![expect(clippy::float_cmp, reason = "the places are exact")]

use atlas_ecs::{Entity, World};
use atlas_math::{Quat, Real, Transform, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{BodyId, BodyKind, PhysicsSettings, TeleportVelocity};
use atlas_scene::{
    CharacterController, Collider, CollisionLayers, Joint, LocalTransform, Parent, RigidBody,
};

use super::{non_finite_state, repair, Physics, PhysicsSave};
use crate::physics_desc::{asks_for_body, wanted};
use crate::physics_frame::{depth, local_pose, world_pose};
use crate::project::SceneId;

type Named = Vec<(Entity, &'static str)>;

fn physics() -> Physics {
    let backend = RapierBackend::new(PhysicsSettings::default()).unwrap();
    Physics::new(Box::new(backend))
}

fn at(x: Real, y: Real, z: Real) -> LocalTransform {
    LocalTransform(Transform {
        translation: Vec3::new(x, y, z),
        ..Transform::default()
    })
}

fn rigid(kind: &str) -> RigidBody {
    RigidBody {
        kind: kind.to_owned(),
        ..RigidBody::default()
    }
}

fn slab(half: Real) -> Collider {
    Collider {
        half_extents: Vec3::new(half, 0.5, half),
        ..Collider::default()
    }
}

/// The physics of a tick as the run does it (`physics::step_bodies`).
fn step(world: &mut World, physics: &mut Physics) -> (Named, Named) {
    let (mut refused, mut lost) = (Vec::new(), Vec::new());
    physics.follow_entities(world).unwrap();
    let new = wanted(world, physics).unwrap();
    let jointed = physics.joint_scan(world).unwrap();
    let _ = physics.sync(world, new).unwrap();
    physics.sync_joints(world, jointed).unwrap();
    physics.apply_queued(world).unwrap();
    physics.push_targets(world, &mut refused).unwrap();
    physics.backend_mut().step().unwrap();
    physics.forward_events();
    physics.break_joints(world).unwrap();
    physics.write_back(world, &mut refused, &mut lost).unwrap();
    world.advance_tick();
    (refused, lost)
}

/// The same tick with every chunk read and every body walked, as it was before MV-5.
fn walk_step(world: &mut World, physics: &mut Physics) -> (Named, Named) {
    let (mut refused, mut lost) = (Vec::new(), Vec::new());
    physics.synced = None;
    physics.follow_entities(world).unwrap();
    let new = wanted(world, physics).unwrap();
    let jointed = physics.joint_scan(world).unwrap();
    let bodies = physics.bodies.keys();
    let gone: Vec<Entity> = bodies
        .filter(|e| !asks_for_body(world, **e))
        .copied()
        .collect();
    for entity in gone {
        physics.leave(entity).unwrap();
    }
    let _ = physics.sync(world, new).unwrap();
    physics.sync_joints(world, jointed).unwrap();
    physics.apply_queued(world).unwrap();
    walk_targets(world, physics, &mut refused);
    physics.backend.step().unwrap();
    physics.forward_events();
    physics.break_joints(world).unwrap();
    walk_back(world, physics, &mut refused, &mut lost);
    world.advance_tick();
    (refused, lost)
}

/// `push_targets` over every body.
fn walk_targets(world: &mut World, physics: &mut Physics, refused: &mut Named) {
    for (entity, tracked) in &physics.bodies {
        if tracked.kind != BodyKind::Kinematic || physics.characters.contains_key(entity) {
            continue;
        }
        let Some(local) = world.get::<LocalTransform>(*entity).copied() else {
            continue;
        };
        if let Some(what) = local.non_finite_part() {
            let pose = physics.backend.body(tracked.body).unwrap();
            let (at, turn) = local_pose(world, *entity, pose.position, pose.rotation);
            if let Some(local) = world.get_mut::<LocalTransform>(*entity) {
                repair(local, at, turn);
            }
            refused.push((*entity, what));
            continue;
        }
        let (position, rotation) = world_pose(world, *entity, &local.0);
        if position.is_finite() && rotation.is_finite() {
            let backend = &mut physics.backend;
            backend
                .set_kinematic_target(tracked.body, position, rotation)
                .unwrap();
        }
    }
}

/// `write_back` over every body.
fn walk_back(world: &mut World, physics: &mut Physics, refused: &mut Named, lost: &mut Named) {
    let mut order: Vec<_> = physics
        .bodies
        .iter()
        .filter(|(_, tracked)| tracked.kind == BodyKind::Dynamic)
        .map(|(entity, tracked)| (depth(world, *entity), *entity, tracked.body))
        .collect();
    order.sort_unstable();
    for (_, entity, body) in order {
        let pose = physics.backend.body(body).unwrap();
        if let Some(what) = non_finite_state(&pose) {
            lost.push((entity, what));
            continue;
        }
        let Some(local) = world.get::<LocalTransform>(entity) else {
            continue;
        };
        let what = local.non_finite_part();
        let (at, turn) = local_pose(world, entity, pose.position, pose.rotation);
        if !at.is_finite() || !turn.is_finite() {
            continue;
        }
        if (local.0.translation, local.0.rotation) == (at, turn) && what.is_none() {
            continue;
        }
        if let Some(local) = world.get_mut::<LocalTransform>(entity) {
            repair(local, at, turn);
        }
        if let Some(what) = what {
            refused.push((entity, what));
        }
    }
    physics.take_out(lost).unwrap();
}

fn wide<T: Into<f64>>(value: T) -> u64 {
    value.into().to_bits()
}

/// Everything of a run the two ways must agree on, as bits.
fn state_of(world: &World, physics: &Physics) -> Vec<(Entity, Vec<u64>)> {
    let mut out: Vec<(Entity, Vec<u64>)> = world
        .iter_entities()
        .map(|entity| {
            let mut bits = Vec::new();
            if let Some(local) = world.get::<LocalTransform>(entity) {
                bits.extend(local.0.translation.to_array().map(wide));
                bits.extend(local.0.rotation.to_array().map(wide));
                bits.extend(local.0.scale.to_array().map(wide));
            }
            bits.push(physics.body_of(entity).map_or(u64::MAX, BodyId::raw));
            bits.push(u64::from(physics.refused.contains_key(&entity)));
            for contact in physics.script_contacts(entity) {
                bits.push(u64::from(contact.other.index()));
                bits.push(contact.phase as u64);
                bits.extend(contact.point.to_array().map(wide));
                bits.push(wide(contact.impulse));
            }
            (entity, bits)
        })
        .collect();
    out.sort_unstable();
    out
}

/// A run and its twin, which walks every body.
struct Twins {
    runs: [(World, Physics); 2],
    saved: Option<[(PhysicsSave, u64); 2]>,
    /// The bodies looked at since the start, and the ticks that looked at none.
    visited: usize,
    quiet: usize,
}

impl Twins {
    fn new() -> Self {
        Self {
            runs: [(World::new(), physics()), (World::new(), physics())],
            saved: None,
            visited: 0,
            quiet: 0,
        }
    }

    /// Does the same to both.
    fn both<T: PartialEq + std::fmt::Debug>(
        &mut self,
        mut act: impl FnMut(&mut World, &mut Physics) -> T,
    ) -> T {
        let [(world, physics), (other, walked)] = &mut self.runs;
        let (done, twin) = (act(world, physics), act(other, walked));
        assert_eq!(done, twin);
        done
    }

    fn step(&mut self, what: &str) {
        let [(world, physics), (other, walked)] = &mut self.runs;
        physics.rest.visited = 0;
        let (done, twin) = (step(world, physics), walk_step(other, walked));
        assert_eq!(done, twin, "{what}: the entities named");
        self.visited += physics.rest.visited;
        self.quiet += usize::from(physics.rest.visited == 0);
        assert_eq!(physics.state_hash(), walked.state_hash(), "{what}");
        assert_eq!(physics.contact_events(), walked.contact_events(), "{what}");
        assert_eq!(state_of(world, physics), state_of(other, walked), "{what}");
        assert_eq!(physics.owners.len(), physics.bodies.len(), "{what}");
    }

    fn save(&mut self) {
        let save =
            |(world, physics): &(World, Physics)| (physics.save(world).unwrap(), world.tick());
        let [one, two] = &self.runs;
        self.saved = Some([save(one), save(two)]);
    }

    /// Puts the last save back, with the tick of the world too when `rewind`.
    fn restore(&mut self, rewind: bool) {
        let Some(saved) = &self.saved else {
            return;
        };
        for ((world, physics), (save, tick)) in self.runs.iter_mut().zip(saved) {
            physics.restore(save, world).unwrap();
            if rewind {
                world.set_tick(*tick);
            }
        }
    }
}

/// Numbers that look random (xorshift64*), the same on every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let high = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33;
        usize::try_from(high).unwrap() % n
    }

    /// A number from `low` to `high`.
    fn between(&mut self, low: Real, high: Real) -> Real {
        let part = self.below(1_001) as Real / 1_000.0;
        low + (high - low) * part
    }

    fn place(&mut self) -> Vec3 {
        let (x, z) = (self.between(-9.0, 9.0), self.between(-9.0, 9.0));
        Vec3::new(x, self.between(0.5, 5.0), z)
    }

    fn turn(&mut self) -> Quat {
        Quat::from_rotation_y(self.between(-3.0, 3.0))
    }

    fn kind(&mut self) -> &'static str {
        ["dynamic", "dynamic", "dynamic", "kinematic", "static"][self.below(5)]
    }
}

/// Spawns an entity in both worlds: a body, a character or an entity without either, under one
/// of `all` at times.
fn spawn(twins: &mut Twins, dice: &mut Dice, all: &mut Vec<Entity>) {
    let local = LocalTransform(Transform {
        translation: dice.place(),
        rotation: dice.turn(),
        scale: if dice.below(6) == 0 {
            Vec3::splat(1.5)
        } else {
            Vec3::ONE
        },
    });
    let id = SceneId(format!("ent_r{:05}", all.len()));
    let (what, kind) = (dice.below(8), dice.kind());
    let parent = (!all.is_empty() && dice.below(3) == 0).then(|| all[dice.below(all.len())]);
    let layers = (dice.below(2) == 0).then(|| CollisionLayers {
        contact_events: true,
        ..CollisionLayers::default()
    });
    let entity = twins.both(|world, _| {
        let entity = world.spawn((id.clone(), local)).unwrap();
        match what {
            0 => {}
            1 => {
                world.insert(entity, CharacterController::default());
            }
            _ => {
                world.insert(entity, rigid(kind));
                world.insert(entity, Collider::default());
            }
        }
        if let Some(parent) = parent {
            world.insert(entity, Parent(parent));
        }
        if let Some(layers) = &layers {
            world.insert(entity, layers.clone());
        }
        entity
    });
    all.push(entity);
}

/// One thing a game may do between two ticks, to both worlds. Returns its name.
#[expect(clippy::too_many_lines, reason = "one arm for each act")]
fn act(twins: &mut Twins, dice: &mut Dice, all: &mut Vec<Entity>) -> &'static str {
    let one = all[dice.below(all.len())];
    let other = all[dice.below(all.len())];
    let (place, turn, kind) = (dice.place(), dice.turn(), dice.kind());
    let on = dice.below(2) == 0;
    match dice.below(20) {
        0 | 1 => {
            spawn(twins, dice, all);
            "spawn"
        }
        2 => {
            // The floor stays, and enough of the others.
            if one != all[0] && all.len() > 20 {
                twins.both(|world, _| world.despawn(one));
                all.retain(|e| *e != one);
            }
            "despawn"
        }
        3 => {
            let keep = if on {
                TeleportVelocity::Keep
            } else {
                TeleportVelocity::Clear
            };
            twins.both(|world, physics| {
                let done = physics.teleport(world, one, place, turn, keep);
                done.is_ok()
            });
            "teleport"
        }
        4 | 5 => {
            twins.both(|world, _| {
                if let Some(local) = world.get_mut::<LocalTransform>(one) {
                    local.0.translation = place;
                    local.0.rotation = turn;
                }
            });
            "a transform written"
        }
        6 => {
            twins.both(|world, _| {
                if let Some(local) = world.get_mut::<LocalTransform>(one) {
                    local.0.scale = Vec3::splat(if on { 1.0 } else { 0.75 });
                }
            });
            "a scale written"
        }
        7 => {
            twins.both(|world, _| {
                if let Some(body) = world.get_mut::<RigidBody>(one) {
                    kind.clone_into(&mut body.kind);
                }
            });
            "another kind"
        }
        8 => {
            twins.both(|world, _| {
                if let Some(collider) = world.get_mut::<Collider>(one) {
                    collider.half_extents.y = if on { 0.5 } else { 0.8 };
                }
            });
            "another collider"
        }
        9 => {
            twins.both(|world, _| {
                if let Some(body) = world.get_mut::<RigidBody>(one) {
                    body.gravity_scale = if on { 1.0 } else { -0.2 };
                }
            });
            "another gravity"
        }
        10 => {
            twins.both(|world, _| world.set_enabled::<RigidBody>(one, on));
            "a body switched"
        }
        11 => {
            twins.both(|world, _| {
                world.set_enabled::<LocalTransform>(one, on)
                    | world.set_enabled::<Parent>(other, on)
            });
            "a transform and a parent switched"
        }
        12 | 13 => {
            twins.both(|_, physics| {
                let Some(body) = physics.body_of(one) else {
                    return;
                };
                let push = Vec3::new(place.x, 4.0, place.z);
                let backend = physics.backend_mut();
                backend.set_velocity(body, push, Vec3::ZERO).unwrap();
                backend.apply_impulse(body, push * 100.0).unwrap();
            });
            "a push"
        }
        14 => {
            // A loop of parents is refused elsewhere: a parent is always older.
            let (old, new) = (one.min(other), one.max(other));
            twins.both(|world, _| {
                if on || old == new {
                    world.remove::<Parent>(one);
                } else {
                    world.insert(new, Parent(old));
                }
            });
            "another parent"
        }
        15 => {
            twins.both(|world, _| {
                if let Some(local) = world.get_mut::<LocalTransform>(one) {
                    local.0.translation.x = Real::NAN;
                }
            });
            "a transform that is not finite"
        }
        16 => {
            let name = twins.runs[0].0.get::<SceneId>(other).cloned();
            twins.both(|world, _| {
                let joint = Joint {
                    kind: "distance".to_owned(),
                    other: name.clone().unwrap_or_default().0,
                    length: 2.0,
                    ..Joint::default()
                };
                if on {
                    world.insert(one, joint);
                } else {
                    world.remove::<Joint>(one);
                }
            });
            "a joint"
        }
        17 => {
            twins.both(|world, _| {
                if on {
                    world.insert(one, Collider::default());
                } else if one != other {
                    world.remove::<Collider>(one);
                }
            });
            "a collider that comes or goes"
        }
        18 => {
            twins.save();
            "save"
        }
        _ => {
            twins.restore(on);
            "restore"
        }
    }
}

/// A floor and `n` boxes over it, stepped until nothing is looked at.
fn at_rest(n: usize) -> (World, Physics, Vec<Entity>) {
    let (mut world, mut physics) = (World::new(), physics());
    let floor = (at(0.0, -0.5, 0.0), rigid("static"), slab(100.0));
    let mut all = vec![world.spawn(floor).unwrap()];
    for i in 0..n {
        let (x, z) = ((i % 40) as Real * 2.0, (i / 40) as Real * 2.0);
        let row = (at(x, 0.5, z), rigid("dynamic"), Collider::default());
        all.push(world.spawn(row).unwrap());
    }
    settle(&mut world, &mut physics);
    (world, physics, all)
}

/// Steps until a tick looks at no body.
fn settle(world: &mut World, physics: &mut Physics) {
    for _ in 0..1_000 {
        physics.rest.visited = 0;
        step(world, physics);
        if physics.rest.visited == 0 {
            return;
        }
    }
    panic!("the bodies do not come to rest");
}

/// The bodies looked at in one tick.
fn visits(world: &mut World, physics: &mut Physics) -> usize {
    physics.rest.visited = 0;
    step(world, physics);
    physics.rest.visited
}

fn height(world: &World, entity: Entity) -> Real {
    world.get::<LocalTransform>(entity).unwrap().0.translation.y
}

/// Every dynamic body is where its entity (a root) is.
fn assert_in_place(world: &World, physics: &Physics) {
    for (entity, tracked) in &physics.bodies {
        let body = physics.backend.body(tracked.body).unwrap();
        let local = world.get::<LocalTransform>(*entity).unwrap().0;
        assert_eq!(
            (local.translation, local.rotation),
            (body.position, body.rotation)
        );
    }
}

#[test]
fn a_resting_world_visits_no_body() {
    let (mut world, mut physics, all) = at_rest(1_200);
    let kinematic = (at(-9.0, 3.0, 0.0), rigid("kinematic"), Collider::default());
    let holder = world.spawn((at(-20.0, 0.0, 0.0),)).unwrap();
    let child = (
        at(0.0, 0.5, 0.0),
        rigid("dynamic"),
        Collider::default(),
        Parent(holder),
    );
    world.spawn(kinematic).unwrap();
    world.spawn(child).unwrap();
    settle(&mut world, &mut physics);
    let marks = |world: &World| -> Vec<u64> {
        let chunks = world.chunk_views();
        chunks.flat_map(|c| c.change_ticks().to_vec()).collect()
    };
    let before = marks(&world);
    for _ in 0..20 {
        assert_eq!(visits(&mut world, &mut physics), 0);
    }
    assert_eq!(marks(&world), before, "nothing was written");
    // What comes and goes beside them is looked at alone.
    let new = (at(-30.0, 9.0, 0.0), rigid("dynamic"), Collider::default());
    let new = world.spawn(new).unwrap();
    assert!(visits(&mut world, &mut physics) <= 4, "one came");
    assert!(world.despawn(new));
    assert!(visits(&mut world, &mut physics) <= 4, "it went");
    assert_eq!(physics.body_of(new), None);
    assert_eq!(physics.bodies(), all.len() + 2);
}

#[test]
fn a_woken_body_is_back_in_the_list() {
    // By a push.
    let (mut world, mut physics, all) = at_rest(200);
    let body = physics.body_of(all[7]).unwrap();
    let up = Vec3::new(0.0, 3.0, 0.0);
    physics
        .backend_mut()
        .set_velocity(body, up, Vec3::ZERO)
        .unwrap();
    assert!(visits(&mut world, &mut physics) < 10);
    assert!(height(&world, all[7]) > 0.51);
    // And when it falls asleep, its last place has reached its entity.
    settle(&mut world, &mut physics);
    assert_in_place(&world, &physics);

    // By a contact: one dropped on it moves it.
    let drop = (at(6.7, 2.2, 0.0), rigid("dynamic"), Collider::default());
    world.spawn(drop).unwrap();
    let before = *world.get::<LocalTransform>(all[4]).unwrap();
    for _ in 0..60 {
        step(&mut world, &mut physics);
        assert_in_place(&world, &physics);
    }
    assert_ne!(*world.get::<LocalTransform>(all[4]).unwrap(), before);
    settle(&mut world, &mut physics);
    assert_in_place(&world, &physics);

    // By another component, and by the floor that goes.
    world.get_mut::<RigidBody>(all[9]).unwrap().gravity_scale = -1.0;
    step(&mut world, &mut physics);
    step(&mut world, &mut physics);
    assert!(height(&world, all[9]) > 0.5);
    assert!(world.despawn(all[0]));
    for _ in 0..10 {
        step(&mut world, &mut physics);
        assert_in_place(&world, &physics);
    }
    assert!(height(&world, all[20]) < 0.4);
}

#[test]
fn a_moved_transform_wakes_its_body() {
    let (mut world, mut physics, all) = at_rest(100);
    // A kinematic body goes where its entity is put.
    let lift = (at(-9.0, 3.0, 0.0), rigid("kinematic"), Collider::default());
    let lift = world.spawn(lift).unwrap();
    settle(&mut world, &mut physics);
    world
        .get_mut::<LocalTransform>(lift)
        .unwrap()
        .0
        .translation
        .y = 4.0;
    assert!(visits(&mut world, &mut physics) > 0);
    let place = |physics: &Physics, entity| {
        let body = physics.body_of(entity).unwrap();
        physics.backend().body(body).unwrap().position
    };
    assert_eq!(place(&physics, lift).y, 4.0);
    // One moved behind its entity's back is put back on it.
    settle(&mut world, &mut physics);
    let body = physics.body_of(lift).unwrap();
    physics
        .backend_mut()
        .set_pose(body, Vec3::Y, Quat::IDENTITY, TeleportVelocity::Clear)
        .unwrap();
    step(&mut world, &mut physics);
    assert_eq!(place(&physics, lift).y, 4.0);
    // A dynamic one keeps its place: its entity is put back, whatever a game writes every tick.
    settle(&mut world, &mut physics);
    let before = *world.get::<LocalTransform>(all[3]).unwrap();
    for _ in 0..4 {
        world
            .get_mut::<LocalTransform>(all[3])
            .unwrap()
            .0
            .translation
            .x = 70.0;
        step(&mut world, &mut physics);
        assert_eq!(*world.get::<LocalTransform>(all[3]).unwrap(), before);
    }
    // The floor lowered: what rests on it falls after it.
    world
        .get_mut::<LocalTransform>(all[0])
        .unwrap()
        .0
        .translation
        .y = -3.0;
    for _ in 0..30 {
        step(&mut world, &mut physics);
    }
    assert!(height(&world, all[50]) < 0.0);
}

#[test]
fn a_moved_parent_moves_what_its_resting_child_says() {
    let (mut world, mut physics, _) = at_rest(10);
    let top = world.spawn((at(-20.0, 0.0, 0.0),)).unwrap();
    let holder = world.spawn((at(0.0, 0.0, 5.0), Parent(top))).unwrap();
    let dynamic = (
        at(0.0, 0.5, 0.0),
        rigid("dynamic"),
        Collider::default(),
        Parent(holder),
    );
    let fixed = (
        at(0.0, 9.0, 0.0),
        rigid("static"),
        Collider::default(),
        Parent(holder),
    );
    let (dynamic, fixed) = (world.spawn(dynamic).unwrap(), world.spawn(fixed).unwrap());
    let place = |physics: &Physics, entity| {
        let body = physics.body_of(entity).unwrap();
        physics.backend().body(body).unwrap().position
    };
    settle(&mut world, &mut physics);
    let rests = place(&physics, dynamic);
    // How far the entity says it is from where its body rests (the box slid a little).
    let x = |world: &World| {
        let local = world.get::<LocalTransform>(dynamic).unwrap().0;
        let from = local.translation.x - rests.x;
        assert!((from - from.round()).abs() < 1e-9, "{from}");
        from.round()
    };
    world
        .get_mut::<LocalTransform>(top)
        .unwrap()
        .0
        .translation
        .x = -22.0;
    step(&mut world, &mut physics);
    assert_eq!(place(&physics, dynamic), rests, "a dynamic body stays");
    assert_eq!(x(&world), 22.0);
    assert_eq!(place(&physics, fixed).x, -22.0, "a static one follows");
    // The parent of the parent leaves, by its component, and one moved after that is no parent.
    settle(&mut world, &mut physics);
    assert!(world.remove::<Parent>(holder));
    step(&mut world, &mut physics);
    assert_eq!(x(&world), 0.0);
    assert_eq!(place(&physics, fixed).x, 0.0);
    // It gets another one, which moves later.
    let next = world.spawn((at(3.0, 0.0, 0.0),)).unwrap();
    settle(&mut world, &mut physics);
    world.insert(holder, Parent(next));
    step(&mut world, &mut physics);
    assert_eq!((x(&world), place(&physics, fixed).x), (-3.0, 3.0));
    settle(&mut world, &mut physics);
    world
        .get_mut::<LocalTransform>(next)
        .unwrap()
        .0
        .translation
        .x = 4.0;
    step(&mut world, &mut physics);
    assert_eq!((x(&world), place(&physics, fixed).x), (-4.0, 4.0));
    // And one that dies.
    settle(&mut world, &mut physics);
    assert!(world.despawn(next));
    step(&mut world, &mut physics);
    assert_eq!((x(&world), place(&physics, fixed).x), (0.0, 0.0));
}

#[test]
fn a_resting_body_keeps_its_place_under_a_moving_one_and_under_another_parent() {
    let (mut world, mut physics, all) = at_rest(10);
    let (flies, stays) = (all[2], all[7]);
    let child = (rigid("dynamic"), Collider::default(), Parent(flies));
    let child = world
        .spawn((at(-9.0, 0.0, 4.0), child.0, child.1, child.2))
        .unwrap();
    settle(&mut world, &mut physics);
    let place = |world: &World| {
        let local = world.get::<LocalTransform>(child).unwrap().0;
        world_pose(world, child, &local).0
    };
    let rests = place(&world);
    let near = |world: &World| (place(world) - rests).abs().max_element() < 1e-9;
    let body = physics.body_of(flies).unwrap();
    let up = Vec3::new(0.0, 5.0, 0.0);
    let backend = physics.backend_mut();
    backend.set_velocity(body, up, Vec3::ZERO).unwrap();
    for _ in 0..20 {
        step(&mut world, &mut physics);
        assert!(near(&world), "in the tick its parent moved");
    }
    assert!(height(&world, flies) > 1.0);
    settle(&mut world, &mut physics);
    // Another parent in the place of the old one, which moves nothing in memory.
    world.get_mut::<Parent>(child).unwrap().0 = stays;
    assert!(!near(&world));
    step(&mut world, &mut physics);
    assert!(near(&world));
}

#[test]
fn a_step_that_fails_half_way_looks_at_every_body_again() {
    let (mut world, mut physics, _) = at_rest(30);
    assert_eq!(visits(&mut world, &mut physics), 0);
    // Taken and never written, as when an error stops the write-back.
    let _ = physics.take_moving();
    assert_eq!(visits(&mut world, &mut physics), 30);
    assert_eq!(visits(&mut world, &mut physics), 0);
}

/// A floor, stacks and single boxes, a lift that moves for a while, and parents.
fn fixed_scene(twins: &mut Twins) -> Vec<Entity> {
    twins.both(|world, _| {
        let floor = (at(0.0, -0.5, 0.0), rigid("static"), slab(12.0));
        let mut all = vec![world.spawn(floor).unwrap()];
        for i in 0..24_u8 {
            let (x, y) = (Real::from(i % 6) * 2.5 - 6.0, Real::from(i / 12) + 0.5);
            let place = at(x, y, Real::from(i / 6 % 2) * 4.0);
            let row = (place, rigid("dynamic"), Collider::default());
            all.push(world.spawn(row).unwrap());
        }
        let lift = (at(0.0, 3.0, 8.0), rigid("kinematic"), Collider::default());
        all.push(world.spawn(lift).unwrap());
        all
    })
}

#[test]
fn the_hash_is_unchanged() {
    let mut twins = Twins::new();
    let all = fixed_scene(&mut twins);
    let lift = *all.last().unwrap();
    for tick in 0..700_u32 {
        if tick < 60 || (300..330).contains(&tick) {
            twins.both(|world, _| {
                world
                    .get_mut::<LocalTransform>(lift)
                    .unwrap()
                    .0
                    .translation
                    .y += 0.02;
            });
        }
        if tick == 320 {
            twins.both(|_, physics| {
                let body = physics.body_of(all[3]).unwrap();
                let push = Vec3::new(3_000.0, 3_000.0, 500.0);
                physics.backend_mut().apply_impulse(body, push).unwrap();
            });
        }
        twins.step(&format!("tick {tick}"));
    }
    assert!(twins.quiet > 200, "{} quiet ticks", twins.quiet);
}

#[test]
fn a_random_run_is_the_one_that_walks_every_body() {
    let mut quiet = 0;
    for seed in 1..=12_u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut twins = Twins::new();
        let mut all = fixed_scene(&mut twins);
        for _ in 0..12 {
            spawn(&mut twins, &mut dice, &mut all);
        }
        for tick in 0..900_u32 {
            let mut what = "nothing";
            // Busy for a while, then left alone until the bodies rest, with a rare act.
            let busy = tick % 300 < 60;
            if dice.below(if busy { 2 } else { 120 }) == 0 {
                what = act(&mut twins, &mut dice, &mut all);
            }
            // A game that writes one place every tick for a while.
            if (60..80).contains(&(tick % 300)) {
                let stubborn = all[(tick / 300 + 3) as usize];
                twins.both(|world, _| {
                    if let Some(local) = world.get_mut::<LocalTransform>(stubborn) {
                        local.0.translation = Vec3::new(1.0, 2.0, 3.0);
                    }
                });
            }
            twins.step(&format!("seed {seed}, tick {tick}, after {what}"));
        }
        quiet += twins.quiet;
    }
    assert!(quiet > 100, "{quiet} quiet ticks: the bodies never rest");
}
