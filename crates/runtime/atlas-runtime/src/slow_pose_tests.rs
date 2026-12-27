//! Tests of the picture of entities that have a turn once in several steps.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::sync::Arc;

use atlas_ecs::{Entity, JobSystem, LevelWriter, SimLod, World, CHUNK_CAPACITY};
use atlas_math::{Mat4, Quat, Real, Transform, Vec3};
use atlas_render::{Camera, Light};
use atlas_scene::{propagate_if_changed_on, HierarchyCache, LocalTransform, Parent, WorldMatrix};
use atlas_scene_render::Part;
use proptest::prelude::*;

use crate::{entity_key, Drawable, Extract, InterpolationCut, Renderable, Snapshot, WorldExtract};

const RED: Renderable = Renderable {
    mesh: 0,
    color: [1.0, 0.0, 0.0, 1.0],
};
/// Metres a step.
const PACE: Real = 0.125;
/// The frames drawn between two pictures.
const ALPHAS: [f64; 4] = [0.0, 0.25, 0.5, 0.75];

/// A walk along x: where it begins and the metres of a step.
#[derive(Clone, Copy, Debug)]
struct Walk {
    from: Real,
    by: Real,
}

fn at(x: Real) -> LocalTransform {
    LocalTransform(Transform {
        translation: Vec3::new(x, 0.5, 0.0),
        ..Transform::default()
    })
}

fn extractor() -> WorldExtract {
    WorldExtract::new(
        Camera::looking_at(Vec3::new(0.0, 0.0, 9.0), Vec3::ZERO, Vec3::Y),
        Light {
            direction: Vec3::new(0.0, -1.0, 0.0),
            ambient: 0.1,
        },
        [0.1, 0.2, 0.3, 1.0],
    )
}

/// A world that runs, and the extractor of its pictures.
struct Stage {
    world: World,
    cache: HierarchyCache,
    jobs: JobSystem,
    extract: WorldExtract,
}

impl Stage {
    fn new() -> Self {
        Self::on(1)
    }

    fn on(threads: usize) -> Self {
        Self {
            world: World::new(),
            cache: HierarchyCache::default(),
            jobs: JobSystem::new(threads).unwrap(),
            extract: extractor(),
        }
    }

    /// A drawn entity that walks from `from` with turns at `level`.
    fn walker(&mut self, from: Real, level: SimLod) -> Entity {
        let walk = Walk { from, by: PACE };
        let entity = self.world.spawn((at(from), walk, RED)).unwrap();
        self.level(entity, level);
        entity
    }

    fn level(&mut self, entity: Entity, level: SimLod) {
        self.world.set_lod(&LevelWriter::claim(), entity, level);
    }

    /// One step: who has its turn goes to where its walk is at the end of the step.
    fn step(&mut self) {
        let now = (self.world.tick() + 1) as Real;
        self.world
            .for_each_chunk_due::<(&mut LocalTransform, &Walk)>(|_, (places, walks)| {
                for (place, walk) in places.iter_mut().zip(walks) {
                    place.0.translation.x = walk.from + walk.by * now;
                }
            })
            .unwrap();
        self.propagate();
        self.world.advance_tick();
    }

    fn propagate(&mut self) {
        propagate_if_changed_on(&mut self.world, &mut self.cache, &self.jobs).unwrap();
    }

    fn picture(&self) -> Snapshot {
        self.extract
            .extract(self.world.tick(), &self.world, &self.jobs)
    }

    /// The picture of an extractor that never saw the world before.
    fn fresh(&self) -> Snapshot {
        extractor().extract(self.world.tick(), &self.world, &self.jobs)
    }

    /// `steps` steps, with a picture after each.
    fn run(&mut self, steps: usize) -> Vec<Snapshot> {
        let mut pictures = Vec::with_capacity(steps);
        for _ in 0..steps {
            self.step();
            pictures.push(self.picture());
        }
        pictures
    }
}

fn matrix(picture: &Snapshot, entity: Entity, part: u32) -> Mat4 {
    let mut items = picture.items().iter();
    let item = items.find(|i| i.key == entity_key(entity) && i.part == part);
    item.unwrap().item.matrix
}

fn x(picture: &Snapshot, entity: Entity) -> Real {
    matrix(picture, entity, 0).w_axis.x
}

/// Where the entity is in every frame drawn of the pictures.
fn frames(pictures: &[Snapshot], entity: Entity) -> Vec<Real> {
    let mut out = Vec::new();
    for pair in pictures.windows(2) {
        for alpha in ALPHAS {
            out.push(x(&Snapshot::interpolate(&pair[0], &pair[1], alpha), entity));
        }
    }
    out
}

/// The shortest and the longest way between two frames, over the mean.
fn gaps(places: &[Real]) -> (Real, Real) {
    let gaps: Vec<Real> = places.windows(2).map(|w| w[1] - w[0]).collect();
    let mean = gaps.iter().sum::<Real>() / gaps.len() as Real;
    assert!(mean > 0.0, "it does not walk");
    let least = gaps.iter().copied().fold(Real::INFINITY, Real::min);
    let most = gaps.iter().copied().fold(0.0, Real::max);
    (least / mean, most / mean)
}

#[test]
fn a_slow_walk_has_no_jump_between_frames() {
    for (level, period) in [
        (SimLod::Simplified, 4),
        (SimLod::Statistical, 16),
        (SimLod::Dormant, 64),
    ] {
        let mut stage = Stage::new();
        let walker = stage.walker(3.0, level);
        // It is still until its first turn, and slower on the way to it.
        stage.run(3 * period);
        let pictures = stage.run(4 * period);
        let (least, most) = gaps(&frames(&pictures, walker));
        assert!(
            most < 1.5 && least > 0.5,
            "{level:?}: {least} to {most} of the mean"
        );
        let late = x(&stage.fresh(), walker) - x(pictures.last().unwrap(), walker);
        assert!(
            (0.0..PACE * period as Real).contains(&late),
            "{level:?}: {late} m late"
        );
    }
}

#[test]
fn a_full_rate_entity_has_the_picture_of_today() {
    let mut stage = Stage::new();
    let slow = stage.walker(0.0, SimLod::Statistical);
    let full = stage.walker(5.0, SimLod::Active);
    let rests = stage.world.spawn((at(7.0), RED)).unwrap();
    // One that rests at a slow level, too.
    let sleepy = stage.world.spawn((at(8.0), RED)).unwrap();
    stage.level(sleepy, SimLod::Statistical);
    // One that something writes though it never has a turn.
    let frozen = stage.world.spawn((at(9.0), RED)).unwrap();
    stage.level(frozen, SimLod::Frozen);
    let mut before: Option<(Snapshot, Snapshot)> = None;
    let mut apart = 0;
    for step in 0..40 {
        if let Some(place) = stage.world.get_mut::<LocalTransform>(frozen) {
            place.0.rotation = Quat::from_rotation_y(Real::from(step) * 0.2);
        }
        stage.step();
        let (now, today) = (stage.picture(), stage.fresh());
        for entity in [full, rests, sleepy, frozen] {
            let bits = |s: &Snapshot| matrix(s, entity, 0).to_cols_array().map(Real::to_bits);
            assert_eq!(bits(&now), bits(&today), "step {step}");
            if let Some((old, old_today)) = &before {
                let between = Snapshot::interpolate(old, &now, 0.3);
                let expected = Snapshot::interpolate(old_today, &today, 0.3);
                assert_eq!(bits(&between), bits(&expected), "after step {step}");
            }
        }
        apart += usize::from(x(&now, slow) < x(&today, slow));
        before = Some((now, today));
    }
    assert!(apart > 20, "the slow one is on its way: {apart}");
}

#[test]
fn the_parts_follow_the_rate_of_their_root() {
    let mut stage = Stage::new();
    // The root draws nothing itself: only what it carries is seen.
    let walk = Walk {
        from: 0.0,
        by: PACE,
    };
    let root = stage.world.spawn((at(0.0), walk)).unwrap();
    stage.level(root, SimLod::Statistical);
    let arm = stage.world.spawn((at(1.0), Parent(root), RED)).unwrap();
    let part = |x| Part {
        mesh: 1,
        texture: None,
        matrix: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)),
        color: [0.5; 4],
        material: None,
    };
    let hand = stage
        .world
        .spawn((at(2.0), Parent(arm), Drawable(vec![part(0.0), part(0.5)])))
        .unwrap();
    // It has a rate of its own, faster than that of what carries it.
    let quick = stage.world.spawn((at(4.0), Parent(root), RED)).unwrap();
    stage.level(quick, SimLod::Simplified);
    stage.run(48);
    let pictures = stage.run(64);
    for entity in [arm, hand] {
        let (least, most) = gaps(&frames(&pictures, entity));
        assert!(most < 1.5 && least > 0.5, "{least} to {most} of the mean");
    }
    let (_, most) = gaps(&frames(&pictures, quick));
    assert!(
        most > 3.0,
        "its own rate counts, not that of its root: {most}"
    );
    for picture in &pictures {
        let hand_at = x(picture, hand);
        assert!((hand_at - x(picture, arm) - 2.0).abs() < 1.0e-9);
        let second = matrix(picture, hand, 1).w_axis.x;
        assert!((second - hand_at - 0.5).abs() < 1.0e-9);
    }
}

#[test]
fn a_teleport_is_not_blended_over_a_period() {
    // Pictures in every step, and one in three: the cut may be of a step between two.
    for apart in [1, 3] {
        let mut stage = Stage::new();
        let root = stage.walker(0.0, SimLod::Statistical);
        let child = stage.world.spawn((at(1.0), Parent(root), RED)).unwrap();
        stage.run(36);
        assert!(
            x(&stage.picture(), root) < x(&stage.fresh(), root),
            "in the middle of its way"
        );
        // As `Physics::teleport` does in a system of the step.
        stage
            .world
            .insert(root, InterpolationCut(stage.world.tick() + 1));
        stage.world.get_mut::<Walk>(root).unwrap().from = 500.0;
        stage
            .world
            .get_mut::<LocalTransform>(root)
            .unwrap()
            .0
            .translation
            .x = 500.0;
        for _ in 0..apart {
            stage.step();
        }
        let (now, there) = (stage.picture(), stage.fresh());
        assert!(x(&there, root) >= 500.0);
        assert_eq!(matrix(&now, root, 0), matrix(&there, root, 0));
        assert_eq!(matrix(&now, child, 0), matrix(&there, child, 0));
    }
}

#[cfg(feature = "project")]
#[test]
fn a_blend_changes_no_hash() {
    let mut types = atlas_reflect::TypeRegistry::new();
    types.register::<LocalTransform>().unwrap();
    let run = |pictures: bool| {
        let mut stage = Stage::new();
        stage.walker(0.0, SimLod::Statistical);
        stage.walker(9.0, SimLod::Simplified);
        let mut hashes = Vec::new();
        for _ in 0..40 {
            stage.step();
            if pictures {
                stage.picture();
            }
            hashes.push(atlas_replay::hash_world(&stage.world, &types));
        }
        hashes
    };
    assert_eq!(run(true), run(false));
}

/// Whether each chunk of the picture is the one `earlier` has.
fn kept_blocks(earlier: &Snapshot, later: &Snapshot) -> Vec<bool> {
    let before: Vec<_> = earlier.chunks().map(|(block, _)| block).collect();
    let later = later.chunks();
    later
        .map(|(block, _)| before.iter().any(|b| Arc::ptr_eq(b, block)))
        .collect()
}

#[test]
fn a_world_without_rates_keeps_its_blocks() {
    let mut stage = Stage::new();
    stage.world.spawn((at(1.0), RED)).unwrap();
    stage.walker(2.0, SimLod::Active);
    stage.run(3);
    let (before, after) = (stage.picture(), {
        stage.step();
        stage.picture()
    });
    let kept = kept_blocks(&before, &after);
    assert_eq!(kept.len(), 2);
    assert_eq!(kept.iter().filter(|k| **k).count(), 1, "{kept:?}");
}

#[test]
fn a_slow_chunk_is_rewritten_only_while_something_in_it_moves() {
    let mut stage = Stage::new();
    let walker = stage.walker(0.0, SimLod::Statistical);
    stage.run(48);
    // It goes on having turns, and each writes the place it has.
    stage.world.get_mut::<Walk>(walker).unwrap().by = 0.0;
    stage.run(48);
    let pictures = stage.run(48);
    for pair in pictures.windows(2) {
        assert_eq!(kept_blocks(&pair[0], &pair[1]), [true]);
    }
    let last = pictures.last().unwrap();
    assert_eq!(last, &stage.fresh(), "it arrived, exactly");
}

#[test]
fn a_change_of_level_makes_no_jump() {
    use SimLod::{Active, Simplified, Statistical};
    for (from, to) in [
        (Statistical, Active),
        (Statistical, Simplified),
        (Simplified, Active),
        (Active, Statistical),
    ] {
        // The change comes at every place of a period.
        for after in 0..16 {
            let mut stage = Stage::new();
            let walker = stage.walker(0.0, from);
            stage.run(48 + after);
            let mut pictures = vec![stage.picture()];
            stage.level(walker, to);
            pictures.extend(stage.run(64));
            let places = frames(&pictures, walker);
            let frame = PACE / ALPHAS.len() as Real;
            // It walks and makes up a whole period at once.
            let most = if to == Active { 2.01 } else { 3.0 };
            for pair in places.windows(2) {
                let gap = (pair[1] - pair[0]) / frame;
                assert!(
                    (-1.0e-9..most).contains(&gap),
                    "{from:?} to {to:?} after {after}: {gap} times its pace"
                );
            }
            if to == Active {
                assert_eq!(pictures.last().unwrap(), &stage.fresh(), "as today again");
            }
        }
    }
}

#[test]
fn a_slow_turn_and_growth_go_evenly_and_so_does_the_change_to_full_rate() {
    const EACH: Real = 0.02;
    let mut stage = Stage::new();
    let entity = stage.world.spawn((at(3.0), RED)).unwrap();
    stage.level(entity, SimLod::Statistical);
    let mut seen = Vec::new();
    for step in 0..160_u32 {
        let slow = step < 100;
        if step == 100 {
            stage.level(entity, SimLod::Active);
        }
        if !slow || step % 16 == 0 {
            let done = Real::from(step) * EACH;
            let place = stage.world.get_mut::<LocalTransform>(entity).unwrap();
            place.0.rotation = Quat::from_rotation_y(done);
            place.0.scale = Vec3::splat(1.0 + done);
        }
        stage.step();
        let shown = matrix(&stage.picture(), entity, 0);
        let (scale, turn, _) = shown.to_scale_rotation_translation();
        seen.push((scale.x, turn));
    }
    for (step, pair) in seen.windows(2).enumerate().skip(33) {
        let grown = (pair[1].0 - pair[0].0) / EACH;
        let turned = pair[0].1.angle_between(pair[1].1) / EACH;
        let most = if step < 96 { 1.01 } else { 2.01 };
        for pace in [grown, turned] {
            assert!((0.99..most).contains(&pace), "step {step}: {pace}");
        }
    }
    assert_eq!(stage.picture(), stage.fresh());
}

#[test]
fn a_load_starts_from_the_true_pose() {
    let mut stage = Stage::new();
    let walker = stage.walker(0.0, SimLod::Statistical);
    stage.run(37);
    assert!(x(&stage.picture(), walker) < x(&stage.fresh(), walker));
    // The same world put back to an earlier tick.
    stage.world.set_tick(20);
    assert_eq!(stage.picture(), stage.fresh());
    stage.run(37);
    let mut other = Stage::new();
    other.walker(90.0, SimLod::Statistical);
    other.run(20);
    drop(stage.world.replace(other.world));
    assert_eq!(stage.picture(), stage.fresh());
}

#[test]
fn a_count_of_steps_that_goes_back_starts_from_the_true_pose() {
    let mut stage = Stage::new();
    let walker = stage.walker(0.0, SimLod::Statistical);
    stage.run(37);
    assert!(x(&stage.picture(), walker) < x(&stage.fresh(), walker));
    // The steps are counted from here on, from 0, and the ticks go on.
    stage.world.count_steps();
    assert_eq!(stage.picture(), stage.fresh());
}

#[test]
fn a_paused_game_holds_the_picture_and_shows_a_change() {
    let mut stage = Stage::new();
    stage.world.count_steps();
    let walker = stage.walker(0.0, SimLod::Statistical);
    let mut steps = 0;
    let mut run = |stage: &mut Stage| {
        stage.world.set_step(steps);
        steps += 1;
        stage.step();
        stage.picture()
    };
    (0..40).for_each(|_| drop(run(&mut stage)));
    let held = run(&mut stage);
    assert!(x(&held, walker) < x(&stage.fresh(), walker));
    for _ in 0..20 {
        // A tick without a step.
        stage.world.advance_tick();
        assert_eq!(kept_blocks(&held, &stage.picture()), [true]);
    }
    let next = run(&mut stage);
    let gap = x(&next, walker) - x(&held, walker);
    assert!(gap > 0.0 && gap < 3.0 * PACE, "{gap} m");
    // Somebody moves it while the game waits: it is seen at once.
    let place = stage.world.get_mut::<LocalTransform>(walker).unwrap();
    place.0.translation.x = -50.0;
    stage.propagate();
    stage.world.advance_tick();
    assert_eq!(
        matrix(&stage.picture(), walker, 0),
        matrix(&stage.fresh(), walker, 0)
    );
    assert!(x(&stage.picture(), walker) < -49.0);
}

#[test]
fn the_picture_is_the_same_at_any_count_of_threads() {
    let run = |threads: usize| {
        let mut stage = Stage::on(threads);
        let mut roots = Vec::new();
        for i in 0..CHUNK_CAPACITY + 200 {
            let level = SimLod::ALL[i % 4];
            roots.push(stage.walker(i as Real, level));
        }
        for (i, root) in roots.iter().enumerate().step_by(3) {
            let turned = LocalTransform(Transform {
                rotation: Quat::from_rotation_z(i as Real),
                ..at(1.0).0
            });
            stage.world.spawn((turned, Parent(*root), RED)).unwrap();
        }
        let mut pictures = stage.run(20);
        for (i, root) in roots.iter().enumerate().step_by(7) {
            stage.level(*root, SimLod::ALL[(i + 1) % 4]);
        }
        pictures.extend(stage.run(20));
        pictures
    };
    let expected = run(1);
    for threads in [2, 4, 8] {
        for (got, wanted) in run(threads).iter().zip(&expected) {
            assert_eq!(got.items(), wanted.items(), "{threads} threads");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Whatever happens to a slow world, its picture has the things of the world, does not depend
    /// on the threads, and once nothing moves is the picture of today.
    #[test]
    fn any_picture_arrives_at_the_world(
        changes in prop::collection::vec((0_u8..8, any::<u8>(), -20_i8..20), 1..80),
    ) {
        let mut stages = [Stage::on(1), Stage::on(4)];
        for stage in &mut stages {
            let mut all: Vec<Entity> = Vec::new();
            for (what, who, value) in &changes {
                let world = &mut stage.world;
                let place = Real::from(*value);
                let some = all.get(usize::from(*who) % all.len().max(1)).copied();
                match (what, some) {
                    (0, _) | (_, None) => {
                        all.push(stage.walker(place, SimLod::ALL[usize::from(*who) % 5]));
                    }
                    (1, Some(e)) => stage.level(e, SimLod::ALL[value.unsigned_abs() as usize % 5]),
                    (2, Some(e)) => {
                        let child = (at(place), Parent(e), Drawable(vec![Part {
                            mesh: 1,
                            texture: None,
                            matrix: Mat4::from_scale(Vec3::new(1.0, 2.0, 1.0)),
                            color: [0.5; 4],
                            material: None,
                        }]));
                        all.push(world.spawn(child).unwrap());
                    }
                    (3, Some(e)) => { world.despawn(e); }
                    (4, Some(e)) => { world.insert(e, InterpolationCut(world.tick() + 1)); }
                    (5, Some(e)) => {
                        if let Some(local) = world.get_mut::<LocalTransform>(e) {
                            local.0.rotation = Quat::from_rotation_x(place);
                            local.0.scale.y = 1.0 + place.abs();
                        }
                    }
                    (6, Some(e)) => {
                        if let Some(matrix) = world.get_mut::<WorldMatrix>(e) {
                            matrix.0.x_axis.y = place;
                        }
                    }
                    _ => {}
                }
                stage.step();
                if value % 3 != 0 {
                    stage.picture();
                }
            }
        }
        let [one, four] = &mut stages;
        for _ in 0..4 {
            one.step();
            four.step();
            let (a, b) = (one.picture(), four.picture());
            prop_assert_eq!(a.items(), b.items());
            let keys = |s: &Snapshot| -> Vec<_> {
                s.items().iter().map(|i| (i.key, i.part, i.item.mesh)).collect()
            };
            prop_assert_eq!(keys(&a), keys(&one.fresh()));
        }
        // The walks end where the last turns left them.
        for _ in 0..70 {
            one.world.advance_tick();
        }
        let _ = one.picture();
        prop_assert_eq!(one.picture(), one.fresh());
    }
}
