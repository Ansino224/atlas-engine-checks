//! Root motion (AN-7): the deltas of a clip's root add up to its displacement at any step, a
//! loop wraps with no jump, and the pose left behind plus the motion is the clip's own pose.

#![expect(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "a test unwraps its own data and compares exact values"
)]

use atlas_anim::{
    compile, evaluate, root_in_place, root_motion, sample, BlendPoint, BoneDesc, BoneTransform,
    Channel, Clip, CompiledGraph, GraphDesc, GraphState, Interpolation, Motion, Params, Pose,
    RootMotion, Skeleton, TrackDesc, IDENTITY_MATRIX,
};
use atlas_math::{Quat, Real, Vec3};
use proptest::prelude::*;

use super::graph::{clip, float, go, state};

/// A key as the engine's scalar, whichever of the two it is.
fn real<T: From<f32>>(v: f32) -> T {
    T::from(v)
}

fn skeleton() -> Skeleton {
    Skeleton::new(&[BoneDesc {
        name: "root".to_owned(),
        parent: None,
        rest: BoneTransform::IDENTITY,
        inverse_bind: IDENTITY_MATRIX,
    }])
    .unwrap()
}

/// A clip of one second whose root goes through `keys` of (x, y, z, yaw), evenly spaced.
fn path(keys: &[[f32; 4]]) -> Clip {
    let last = (keys.len() - 1) as f32;
    let times: Vec<f32> = (0..keys.len()).map(|i| i as f32 / last).collect();
    let track = |channel, values| TrackDesc {
        bone: 0,
        channel,
        interpolation: Interpolation::Linear,
        times: times.clone(),
        values,
    };
    let places = keys.iter().flat_map(|k| [k[0], k[1], k[2]]).collect();
    let turns = keys
        .iter()
        .flat_map(|k| [0.0, (k[3] / 2.0).sin(), 0.0, (k[3] / 2.0).cos()])
        .collect();
    let tracks = vec![
        track(Channel::Translation, places),
        track(Channel::Rotation, turns),
    ];
    Clip::new(&skeleton(), tracks).unwrap()
}

/// Straight along -z at 1.5 m/s, bobbing, from a root that does not start at the origin.
fn stride() -> Clip {
    path(&[
        [0.1, 1.0, 0.0, 0.0],
        [0.1, 1.1, -0.75, 0.0],
        [0.1, 1.0, -1.5, 0.0],
    ])
}

/// A quarter turn to the left on an arc, starting turned and away from the origin.
fn arc() -> Clip {
    path(&[
        [0.2, 1.0, 0.3, 0.4],
        [0.1, 1.2, -0.5, 1.1],
        [-0.6, 1.0, -1.0, 1.97],
    ])
}

/// The place after `motion` from `place`.
fn add(place: (Vec3, Quat), motion: RootMotion) -> (Vec3, Quat) {
    (
        place.0 + place.1 * motion.dt_pos,
        (place.1 * motion.dt_rot).normalize(),
    )
}

const START: (Vec3, Quat) = (Vec3::ZERO, Quat::IDENTITY);

/// The sine of half the turn between `a` and `b`. The cosine of so small a turn is one in `f32`
/// and says nothing.
fn apart(a: Quat, b: Quat) -> Real {
    let q = a.conjugate() * b;
    Vec3::new(q.x, q.y, q.z).length()
}

fn near(a: (Vec3, Quat), b: (Vec3, Quat)) {
    assert!((a.0 - b.0).length() < 1e-5, "{a:?} against {b:?}");
    assert!(apart(a.1, b.1) < 1e-5, "{a:?} against {b:?}");
}

/// The place after playing `clip` from its start in `ticks` steps of `dt`, looping.
fn played(clip: &Clip, ticks: usize, dt: f32) -> (Vec3, Quat) {
    let (mut place, mut time) = (START, 0.0_f32);
    for _ in 0..ticks {
        let next = time + dt;
        let (to, cycles) = (next % 1.0, (next - next % 1.0) as i64);
        place = add(place, root_motion(clip, time, to, cycles).unwrap());
        time = to;
    }
    place
}

/// Where the root of `clip` is at `time`: its horizontal place and its yaw.
fn root_at(clip: &Clip, time: f32) -> (Vec3, Quat) {
    let mut pose = Pose::new(1);
    sample(clip, time, &mut pose).unwrap();
    let [x, _, z] = pose.translations()[0].map(real);
    let [qx, qy, qz, qw] = pose.rotations()[0].map(real);
    (
        Vec3::new(x, 0.0, z),
        Quat::from_xyzw(qx, qy, qz, qw).normalize(),
    )
}

/// The place an entity takes so that a root that was at `from` is at `to`.
fn carried(from: (Vec3, Quat), to: (Vec3, Quat)) -> (Vec3, Quat) {
    let turn = to.1 * from.1.conjugate();
    (to.0 - turn * from.0, turn)
}

#[test]
fn root_motion_integral_equals_clip_displacement_at_the_wrap() {
    let place = played(&stride(), 64, 1.0 / 64.0);
    near(place, (Vec3::new(0.0, 0.0, -1.5), Quat::IDENTITY));
    let clip = arc();
    let once = carried(root_at(&clip, 0.0), root_at(&clip, 1.0));
    near(played(&clip, 64, 1.0 / 64.0), once);
    // Three times round: the displacement composed with itself.
    let twice = (once.0 + once.1 * once.0, once.1 * once.1);
    let thrice = (twice.0 + twice.1 * once.0, twice.1 * once.1);
    near(played(&clip, 192, 1.0 / 64.0), thrice);
}

#[test]
fn root_motion_loop_wrap_has_no_jump() {
    let clip = stride();
    let mut pose = Pose::new(1);
    let mut time = 0.0_f32;
    // 0.07 s does not divide the second: the wrap falls inside a tick.
    for _ in 0..40 {
        let next = time + 0.07;
        let to = next % 1.0;
        let cycles = i64::from(next >= 1.0);
        let motion = root_motion(&clip, time, to, cycles).unwrap();
        let want = Vec3::new(0.0, 0.0, -1.5 * 0.07);
        assert!((motion.dt_pos - want).length() < 1e-5, "{time}: {motion:?}");
        assert_eq!(motion.weight, 1.0);
        sample(&clip, to, &mut pose).unwrap();
        let height = pose.translations()[0][1];
        root_in_place(&clip, to, &mut pose).unwrap();
        // The body stays where the clip starts and keeps its bob.
        let [x, y, z] = pose.translations()[0];
        assert!((x - 0.1).abs() < 1e-6 && z.abs() < 1e-6, "{x} {z}");
        assert_eq!(y, height);
        time = to;
    }
}

#[test]
fn root_motion_is_the_same_at_any_step() {
    let clip = arc();
    let want = played(&clip, 5, 0.5);
    assert!(want.0.length() > 0.5, "{want:?}");
    for rate in [10_u8, 30, 60, 144, 250] {
        let ticks = usize::from(rate) * 5 / 2;
        near(played(&clip, ticks, 1.0 / f32::from(rate)), want);
    }
    // One step over every loop at once.
    near(add(START, root_motion(&clip, 0.0, 0.5, 2).unwrap()), want);
}

#[test]
fn root_motion_backwards_undoes_it() {
    let clip = arc();
    let there = add(START, root_motion(&clip, 0.8, 0.3, 2).unwrap());
    assert!(there.0.length() > 0.5, "{there:?}");
    near(add(there, root_motion(&clip, 0.3, 0.8, -2).unwrap()), START);
}

#[test]
fn a_root_that_stays_moves_nothing_and_keeps_its_pose_bitwise() {
    let keys = [[0.3, 1.0, 0.7, 0.9], [0.3, 1.0, 0.7, 0.9]];
    let clip = path(&keys);
    let mut pose = Pose::new(1);
    sample(&clip, 0.4, &mut pose).unwrap();
    let before = pose.clone();
    root_in_place(&clip, 0.4, &mut pose).unwrap();
    assert_eq!(pose, before);
    let motion = root_motion(&clip, 0.2, 0.4, 0).unwrap();
    near(add(START, motion), START);
}

#[test]
fn root_motion_refuses_bad_input_with_coded_errors() {
    let clip = stride();
    for (from, to) in [(f32::NAN, 0.0), (0.0, f32::INFINITY)] {
        let error = root_motion(&clip, from, to, 0).unwrap_err().to_string();
        assert!(error.contains("ATL-ANIM-0005"), "{error}");
    }
    let error = root_in_place(&clip, f32::NAN, &mut Pose::new(1)).unwrap_err();
    assert!(error.to_string().contains("ATL-ANIM-0005"), "{error}");
    let error = root_in_place(&clip, 0.0, &mut Pose::new(2)).unwrap_err();
    assert!(error.to_string().contains("ATL-ANIM-0004"), "{error}");
}

proptest! {
    /// The entity moved by the root motion, with the pose left in place, shows the clip's pose.
    #[test]
    fn motion_and_pose_in_place_compose_to_the_clip(
        keys in prop::collection::vec(prop::array::uniform4(-1.5_f32..1.5), 2..5),
        time in 0.0_f32..1.0,
    ) {
        let clip = path(&keys);
        let place = add(START, root_motion(&clip, 0.0, time, 0).unwrap());
        let mut pose = Pose::new(1);
        sample(&clip, time, &mut pose).unwrap();
        let want = pose.bone(0).unwrap();
        root_in_place(&clip, time, &mut pose).unwrap();
        let got = pose.bone(0).unwrap();
        let wide = |v: [f32; 3]| Vec3::from_array(v.map(real));
        let turn = |q: [f32; 4]| Quat::from_array(q.map(real));
        let shown = place.0 + place.1 * wide(got.translation);
        prop_assert!((shown - wide(want.translation)).length() < 1e-5);
        let shown = place.1 * turn(got.rotation);
        prop_assert!(shown.dot(turn(want.rotation)).abs() > 1.0 - 1e-5);
    }
}

/// A graph over the clips `Stride` (0) and `Arc` (1), and its playback.
struct Playback {
    graph: CompiledGraph,
    clips: Vec<Clip>,
    skeleton: Skeleton,
    params: Params,
    state: GraphState,
    pose: Pose,
}

impl Playback {
    /// `go`, a looping stride, then (after one length, over a fade of `fade`) `turn`, an arc,
    /// then at once a fast stride `rush` after half a length of it.
    fn new(fade: f32) -> Self {
        let mut rush = go("turn", "rush", vec![], fade);
        rush.exit_time = Some(0.125);
        let mut turn = go("go", "turn", vec![], fade);
        turn.exit_time = Some(1.0);
        Self::of(&GraphDesc {
            parameters: vec![],
            states: vec![
                state("go", clip("Stride"), true),
                state("turn", clip("Arc"), true),
                state("rush", clip("Stride"), false),
            ],
            transitions: vec![turn, rush],
        })
    }

    fn of(desc: &GraphDesc) -> Self {
        let graph = compile(desc, &["Stride", "Arc"]).unwrap();
        Self {
            params: Params::new(&graph),
            state: GraphState::new(&graph, 1),
            graph,
            clips: vec![stride(), arc()],
            skeleton: skeleton(),
            pose: Pose::new(1),
        }
    }

    fn drive(&mut self, states: &[&str]) {
        for name in states {
            let index = self.graph.state_of(name).unwrap();
            assert!(self.state.drive_root(index, true));
        }
    }

    fn tick(&mut self, dt: f32) -> RootMotion {
        evaluate(
            &self.graph,
            &self.clips,
            &self.skeleton,
            &mut self.params,
            dt,
            &mut self.state,
            &mut self.pose,
        )
        .unwrap();
        self.state.root_motion()
    }
}

const DT: f32 = 1.0 / 64.0;

#[test]
fn graph_root_motion_equals_the_clips_across_the_wrap() {
    let desc = GraphDesc {
        parameters: vec![],
        states: vec![state("turn", clip("Arc"), true)],
        transitions: vec![],
    };
    let mut playback = Playback::of(&desc);
    playback.drive(&["turn"]);
    let mut place = START;
    for _ in 0..96 {
        let motion = playback.tick(DT);
        assert_eq!(motion.weight, 1.0);
        place = add(place, motion);
    }
    near(place, played(&arc(), 96, DT));
    // The pose is left in place.
    let mut want = Pose::new(1);
    sample(&arc(), 0.5, &mut want).unwrap();
    root_in_place(&arc(), 0.5, &mut want).unwrap();
    assert_eq!(playback.pose, want);
}

#[test]
fn a_state_ignores_its_root_motion_unless_asked() {
    let (mut plain, mut driven) = (Playback::new(0.25), Playback::new(0.25));
    driven.drive(&["turn"]);
    for tick in 1..=63 {
        assert_eq!(plain.tick(DT), RootMotion::default());
        assert_eq!(driven.tick(DT), RootMotion::default(), "tick {tick}");
        assert_eq!(plain.pose, driven.pose, "tick {tick}");
    }
    // The fade into `turn` starts on tick 64 and its share of the motion grows from nothing.
    let mut share = 0.0;
    for _ in 0..8 {
        plain.tick(DT);
        let weight = driven.tick(DT).weight;
        assert!((share..0.6).contains(&weight), "{share} {weight}");
        share = weight;
    }
    assert!(share > 0.3, "{share}");
    assert_ne!(plain.pose, driven.pose);
    assert!(!driven.state.drive_root(3, true), "the graph has 3 states");
}

#[test]
fn a_transition_loses_no_motion_and_a_fade_mixes_it() {
    // No fade: the tick that leaves `go` still moves by the stride's last step.
    let mut cut = Playback::new(0.0);
    cut.drive(&["go", "turn", "rush"]);
    let mut place = START;
    for _ in 0..64 {
        place = add(place, cut.tick(DT));
    }
    assert_eq!(cut.state.state(), 1);
    near(place, (Vec3::new(0.0, 0.0, -1.5), Quat::IDENTITY));
    // A fade between two states that both move: the whole weight, and no jump from tick to
    // tick. (`rush` interrupts the fade: what it leaves is frozen, so it adds no motion.)
    let mut fade = Playback::new(0.25);
    fade.drive(&["go", "turn", "rush"]);
    let mut last: Option<RootMotion> = None;
    for tick in 1..=71 {
        let motion = fade.tick(DT);
        assert!((motion.weight - 1.0).abs() < 1e-6, "tick {tick}");
        if let Some(last) = last {
            let change = (motion.dt_pos - last.dt_pos).length();
            assert!(change < 0.1 * 1.5 / 64.0, "tick {tick}: {change}");
        }
        last = Some(motion);
    }
    fade.tick(DT);
    assert_eq!(fade.state.state(), 2, "interrupted");
    let frozen = fade.tick(DT);
    assert!((frozen.weight - 1.0).abs() < 1e-6);
    assert!(frozen.dt_pos.length() < 0.1 * 1.5 / 64.0, "{frozen:?}");
}

/// One state that mixes `Stride` (at 0) and `Arc` (at 1) by `by`.
fn mix(by: f32) -> GraphDesc {
    GraphDesc {
        parameters: vec![float("by", by)],
        states: vec![state(
            "mix",
            Motion::Blend1d {
                param: "by".to_owned(),
                points: ["Stride", "Arc"]
                    .iter()
                    .zip([0.0, 1.0])
                    .map(|(name, at)| BlendPoint {
                        at,
                        clip: (*name).to_owned(),
                    })
                    .collect(),
            },
            true,
        )],
        transitions: vec![],
    }
}

#[test]
fn a_turn_key_of_the_other_sign_mixes_along_the_short_way() {
    // A whole turn more is the same rotation with the other sign: the sign flips at 0.5 s.
    let whole = std::f32::consts::TAU;
    let mut playback = Playback::of(&mix(0.5));
    playback.clips[1] = path(&[
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, whole + 0.2],
        [0.0, 1.0, 0.0, whole + 0.4],
    ]);
    playback.drive(&["mix"]);
    let mut place = START;
    for tick in 0..48 {
        let motion = playback.tick(DT);
        assert!(motion.dt_rot.w > 0.999, "tick {tick}: {motion:?}");
        place = add(place, motion);
    }
    let want = Quat::from_rotation_y(0.15);
    assert!(place.1.dot(want).abs() > 1.0 - 1e-6, "{place:?}");
}

#[test]
fn a_blend_mixes_the_motion_of_its_clips() {
    let mut playback = Playback::of(&mix(0.25));
    playback.drive(&["mix"]);
    let motion = playback.tick(DT);
    let a = root_motion(&stride(), 0.0, DT, 0).unwrap();
    let b = root_motion(&arc(), 0.0, DT, 0).unwrap();
    let want = a.dt_pos * 0.75 + b.dt_pos * 0.25;
    assert!((motion.dt_pos - want).length() < 1e-9, "{motion:?}");
    let want = (a.dt_rot * 0.75 + b.dt_rot * 0.25).normalize();
    assert!(apart(motion.dt_rot, want) < 1e-6, "{motion:?}");
    assert_eq!(motion.weight, 1.0);
}
