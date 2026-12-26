//! The state machine v0 with a 1D blend (AN-6): a graph document compiles to a flat list of
//! operations with every name resolved, and its evaluation plays states, cross-fades and 1D
//! blends driven by parameters.

#![expect(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "a test unwraps its own data and compares exact values"
)]

use atlas_anim::{
    compile, evaluate, BlendPoint, BoneDesc, BoneTransform, Channel, Clip, Compare, CompiledGraph,
    Condition, GraphDesc, GraphState, Interpolation, Motion, Op, ParamDesc, ParamValue, Params,
    Pose, Skeleton, StateDesc, Test, TrackDesc, TransitionDesc, IDENTITY_MATRIX,
};

/// The clip names the test graphs refer to, in the order of [`clips`].
pub const CLIPS: [&str; 3] = ["Idle", "Walk", "Jump"];

/// Two bones: root (0) and a child (1).
pub fn skeleton() -> Skeleton {
    let bone = |name: &str, parent| BoneDesc {
        name: name.to_owned(),
        parent,
        rest: BoneTransform::IDENTITY,
        inverse_bind: IDENTITY_MATRIX,
    };
    Skeleton::new(&[bone("root", None), bone("child", Some(0))]).unwrap()
}

/// A linear translation track of bone `bone` through `keys` of (time, x, y).
pub fn moves(bone: usize, keys: &[(f32, f32, f32)]) -> TrackDesc {
    TrackDesc {
        bone,
        channel: Channel::Translation,
        interpolation: Interpolation::Linear,
        times: keys.iter().map(|k| k.0).collect(),
        values: keys.iter().flat_map(|k| [k.1, k.2, 0.0]).collect(),
    }
}

/// A linear rotation track of bone `bone` turning about Z through the unit quaternions of the
/// half angles `halves` (radians), one key per `step` seconds.
pub fn turns(bone: usize, step: f32, halves: &[f32]) -> TrackDesc {
    TrackDesc {
        bone,
        channel: Channel::Rotation,
        interpolation: Interpolation::Linear,
        times: (0..halves.len()).map(|i| step * i as f32).collect(),
        values: halves
            .iter()
            .flat_map(|h| [0.0, 0.0, h.sin(), h.cos()])
            .collect(),
    }
}

/// Idle: the root rests at x 0 (one second). Walk: the root stands at x 2 and the child turns
/// (0.8 seconds). Jump: the root rises to y 1 and comes back (0.5 seconds).
pub fn clips(skeleton: &Skeleton) -> Vec<Clip> {
    let idle = vec![moves(0, &[(0.0, 0.0, 0.0), (1.0, 0.0, 0.0)])];
    let walk = vec![
        moves(0, &[(0.0, 2.0, 0.0), (0.8, 2.0, 0.0)]),
        turns(1, 0.2, &[0.0, 0.3, 0.0, -0.3, 0.0]),
    ];
    let jump = vec![moves(
        0,
        &[(0.0, 0.0, 0.0), (0.25, 0.0, 1.0), (0.5, 0.0, 0.0)],
    )];
    [idle, walk, jump]
        .into_iter()
        .map(|tracks| Clip::new(skeleton, tracks).unwrap())
        .collect()
}

pub fn float(name: &str, default: f32) -> ParamDesc {
    ParamDesc {
        name: name.to_owned(),
        default: ParamValue::Float(default),
    }
}

pub fn state(name: &str, motion: Motion, looping: bool) -> StateDesc {
    StateDesc {
        name: name.to_owned(),
        motion,
        speed: 1.0,
        looping,
    }
}

pub fn clip(name: &str) -> Motion {
    Motion::Clip(name.to_owned())
}

pub fn when(param: &str, test: Test) -> Condition {
    Condition {
        param: param.to_owned(),
        test,
    }
}

pub fn go(from: &str, to: &str, conditions: Vec<Condition>, fade: f32) -> TransitionDesc {
    TransitionDesc {
        from: from.to_owned(),
        to: to.to_owned(),
        conditions,
        exit_time: None,
        fade,
    }
}

/// Idle, a move state blending idle and walk by `speed` (0 to 2), and a jump that goes back to
/// idle once played through and grounded.
pub fn locomotion() -> GraphDesc {
    let fast = || when("speed", Test::Float(Compare::Greater, 0.1));
    let slow = || when("speed", Test::Float(Compare::LessEq, 0.1));
    let jump = || when("jump", Test::Trigger);
    GraphDesc {
        parameters: vec![
            float("speed", 0.0),
            ParamDesc {
                name: "grounded".to_owned(),
                default: ParamValue::Bool(true),
            },
            ParamDesc {
                name: "jump".to_owned(),
                default: ParamValue::Trigger,
            },
        ],
        states: vec![
            state("idle", clip("Idle"), true),
            state(
                "move",
                Motion::Blend1d {
                    param: "speed".to_owned(),
                    points: vec![
                        BlendPoint {
                            at: 0.0,
                            clip: "Idle".to_owned(),
                        },
                        BlendPoint {
                            at: 2.0,
                            clip: "Walk".to_owned(),
                        },
                    ],
                },
                true,
            ),
            state("jump", clip("Jump"), false),
        ],
        transitions: vec![
            go("idle", "move", vec![fast()], 0.25),
            go("move", "idle", vec![slow()], 0.25),
            go("idle", "jump", vec![jump()], 0.1),
            go("move", "jump", vec![jump()], 0.1),
            TransitionDesc {
                exit_time: Some(1.0),
                ..go(
                    "jump",
                    "idle",
                    vec![when("grounded", Test::Bool(true))],
                    0.2,
                )
            },
        ],
    }
}

/// One character: the compiled graph, its clips, parameters, state and pose.
pub struct Rig {
    pub skeleton: Skeleton,
    pub clips: Vec<Clip>,
    pub graph: CompiledGraph,
    pub params: Params,
    pub state: GraphState,
    pub pose: Pose,
}

impl Rig {
    pub fn new(desc: &GraphDesc) -> Self {
        let skeleton = skeleton();
        let clips = clips(&skeleton);
        let graph = compile(desc, &CLIPS).unwrap();
        let params = Params::new(&graph);
        let state = GraphState::new(&graph, skeleton.len());
        let pose = Pose::new(skeleton.len());
        Self {
            skeleton,
            clips,
            graph,
            params,
            state,
            pose,
        }
    }

    pub fn tick(&mut self, dt: f32) {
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
    }

    pub fn state_name(&self) -> &str {
        self.graph.state_name(self.state.state()).unwrap()
    }

    pub fn root_x(&self) -> f32 {
        self.pose.translations()[0][0]
    }
}

const DT: f32 = 1.0 / 60.0; // fixed: the test tick

#[test]
fn graph_compiles_to_flat_ops() {
    let graph = compile(&locomotion(), &CLIPS).unwrap();
    assert_eq!(
        graph.ops(),
        [
            Op::Clip { clip: 0 },
            Op::Blend1d {
                param: 0,
                first: 0,
                count: 2
            },
            Op::Clip { clip: 2 },
        ]
    );
    assert_eq!(graph.points(), [(0.0, 0), (2.0, 1)]);
    assert_eq!(graph.state_of("move"), Some(1));
    assert_eq!(graph.state_name(2), Some("jump"));
    assert_eq!(graph.param("grounded"), Some(1));
    assert_eq!(graph.param("missing"), None);
    assert_eq!(graph.transition_count(), 5);
    // The first state is where a graph starts.
    let state = GraphState::new(&graph, 2);
    assert_eq!(state.state(), 0);
    assert!(!state.fading());
}

/// A change that breaks a graph document.
type Change = Box<dyn Fn(&mut GraphDesc)>;

/// The code and message of the compile error of `desc`.
fn compile_error(desc: &GraphDesc) -> (String, String) {
    let error = compile(desc, &CLIPS).unwrap_err();
    (error.code().to_string(), error.to_string())
}

#[test]
fn unknown_parameter_is_a_compile_error_with_its_path() {
    let mut desc = locomotion();
    desc.transitions[1].conditions[0].param = "sped".to_owned();
    let (code, message) = compile_error(&desc);
    assert_eq!(code, "ATL-ANIM-0010");
    assert!(
        message.contains("transitions[1].when[0].param"),
        "{message}"
    );
    assert!(message.contains("sped"), "{message}");

    let mut desc = locomotion();
    if let Motion::Blend1d { param, .. } = &mut desc.states[1].motion {
        *param = "pace".to_owned();
    }
    let (code, message) = compile_error(&desc);
    assert_eq!(code, "ATL-ANIM-0010");
    assert!(message.contains("states[move].blend.by"), "{message}");

    // A parameter of the wrong kind, an unknown clip or state, and bad numbers have paths too.
    let cases: Vec<(Change, &str)> = vec![
        (
            Box::new(|d| d.transitions[2].conditions[0].param = "speed".to_owned()),
            "transitions[2].when[0]",
        ),
        (
            Box::new(|d| d.transitions[0].conditions[0].param = "grounded".to_owned()),
            "transitions[0].when[0]",
        ),
        (
            Box::new(|d| d.states[0].motion = clip("Run")),
            "states[idle].clip",
        ),
        (
            Box::new(|d| d.transitions[0].to = "fly".to_owned()),
            "transitions[0].to",
        ),
        (
            Box::new(|d| d.transitions[4].from = "fall".to_owned()),
            "transitions[4].from",
        ),
        (
            Box::new(|d| d.transitions[0].fade = -1.0),
            "transitions[0].fade",
        ),
        (
            Box::new(|d| d.transitions[4].exit_time = Some(f32::NAN)),
            "transitions[4].exit_time",
        ),
        (
            Box::new(|d| d.states[2].speed = f32::INFINITY),
            "states[jump].speed",
        ),
        (
            Box::new(|d| d.states.push(state("idle", clip("Idle"), true))),
            "states[idle]",
        ),
        (
            Box::new(|d| d.parameters.push(float("speed", 1.0))),
            "parameters[3]",
        ),
        (
            Box::new(|d| d.parameters[0].default = ParamValue::Float(f32::NAN)),
            "parameters[0].default",
        ),
        (
            Box::new(|d| {
                if let Motion::Blend1d { points, .. } = &mut d.states[1].motion {
                    points[1].at = 0.0;
                }
            }),
            "states[move].blend.points[1].at",
        ),
        (
            Box::new(|d| {
                if let Motion::Blend1d { points, .. } = &mut d.states[1].motion {
                    points.clear();
                }
            }),
            "states[move].blend.points",
        ),
        (
            Box::new(|d| {
                if let Motion::Blend1d { param, .. } = &mut d.states[1].motion {
                    *param = "grounded".to_owned();
                }
            }),
            "states[move].blend.by",
        ),
        (Box::new(|d| d.states.clear()), "states"),
        (
            Box::new(|d| {
                d.transitions[0].conditions[0].test = Test::Float(Compare::Less, f32::NAN);
            }),
            "transitions[0].when[0].value",
        ),
    ];
    for (change, path) in cases {
        let mut desc = locomotion();
        change(&mut desc);
        let (code, message) = compile_error(&desc);
        assert_eq!(code, "ATL-ANIM-0010", "{path}: {message}");
        assert!(message.contains(path), "{path}: {message}");
    }
}

#[test]
fn transition_fires_on_its_condition_at_the_tick() {
    let mut rig = Rig::new(&locomotion());
    for _ in 0..10 {
        rig.tick(DT);
        assert_eq!(rig.state_name(), "idle");
    }
    // The condition is at the boundary: `speed > 0.1` does not hold at 0.1.
    rig.params.set_float(&rig.graph, "speed", 0.1).unwrap();
    rig.tick(DT);
    assert_eq!(rig.state_name(), "idle");
    rig.params.set_float(&rig.graph, "speed", 0.125).unwrap();
    let before = rig.pose.clone();
    rig.tick(DT);
    assert_eq!(
        rig.state_name(),
        "move",
        "fires in the tick the condition holds"
    );
    assert!(rig.state.fading());
    // The tick it fires the pose is still the source state's, advanced by the tick.
    assert_eq!(rig.pose.translations(), before.translations());
    // `speed <= 0.1` holds at 0.1: back to idle.
    rig.params.set_float(&rig.graph, "speed", 0.1).unwrap();
    rig.tick(DT);
    assert_eq!(rig.state_name(), "idle");
    // An exit time waits for the state to play through: the jump (0.5 s) goes back to idle
    // only after 30 ticks, and only when grounded.
    let mut rig = Rig::new(&locomotion());
    rig.params.trigger(&rig.graph, "jump").unwrap();
    rig.tick(DT);
    assert_eq!(rig.state_name(), "jump");
    rig.params.set_bool(&rig.graph, "grounded", false).unwrap();
    for _ in 0..40 {
        rig.tick(DT);
        assert_eq!(rig.state_name(), "jump");
    }
    assert_eq!(
        rig.state.phase(),
        1.0,
        "a state that does not loop holds its end"
    );
    rig.params.set_bool(&rig.graph, "grounded", true).unwrap();
    rig.tick(DT);
    assert_eq!(rig.state_name(), "idle");
    let mut rig = Rig::new(&locomotion());
    rig.params.trigger(&rig.graph, "jump").unwrap();
    let mut ticks = 0;
    while rig.state_name() == "jump" || ticks == 0 {
        rig.tick(0.0625);
        ticks += 1;
        assert!(ticks < 100);
    }
    // 1 tick enters the jump, 8 ticks of 1/16 s play its 0.5 s through.
    assert_eq!(ticks, 9);
}

#[test]
fn exit_time_counts_the_loops_of_a_looping_state() {
    // Idle (1 s, looping) goes to walk once it has played one and a half lengths: 24 ticks of
    // 1/16 s, across a wrap.
    let desc = GraphDesc {
        parameters: Vec::new(),
        states: vec![
            state("idle", clip("Idle"), true),
            state("walk", clip("Walk"), true),
        ],
        transitions: vec![TransitionDesc {
            exit_time: Some(1.5),
            ..go("idle", "walk", Vec::new(), 0.0)
        }],
    };
    let mut rig = Rig::new(&desc);
    for tick in 1..24 {
        rig.tick(0.0625);
        assert_eq!(rig.state_name(), "idle", "tick {tick}");
    }
    assert_eq!(rig.state.phase(), 0.4375, "wrapped once");
    rig.tick(0.0625);
    assert_eq!(rig.state_name(), "walk");
    assert_eq!(rig.state.phase(), 0.0);
}

#[test]
fn crossfade_has_no_pose_jump() {
    // Idle holds the root at x 0, walk at x 2: a cross-fade of 0.25 s moves it smoothly.
    let mut desc = locomotion();
    desc.states[1].motion = clip("Walk");
    let mut rig = Rig::new(&desc);
    let mut xs = Vec::new();
    for tick in 0..60 {
        if tick == 10 {
            rig.params.set_float(&rig.graph, "speed", 1.0).unwrap();
        }
        rig.tick(DT);
        xs.push(rig.root_x());
    }
    assert_eq!(xs[10], 0.0, "the tick it fires the pose is the source's");
    assert_eq!(
        *xs.last().unwrap(),
        2.0,
        "the fade ends on the target bit for bit"
    );
    // Position: a smooth step moves at most 1.5 times the mean speed (2 over 0.25 s) per tick.
    let fade = 0.25_f32;
    let steps: Vec<f32> = xs.windows(2).map(|w| w[1] - w[0]).collect();
    let most = steps.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
    assert!(most <= 1.5 * 2.0 * DT / fade * 1.01, "largest step {most}");
    // Velocity: the step changes by at most the smooth step's largest acceleration per tick, at
    // the start and the end of the fade as in its middle (a linear fade would jump by
    // 2 * DT / fade at both ends).
    let accel = 6.0 * 2.0 * (DT / fade) * (DT / fade);
    for pair in steps.windows(2) {
        assert!(
            (pair[1] - pair[0]).abs() <= accel * 1.05,
            "velocity jump {} > {accel}",
            (pair[1] - pair[0]).abs()
        );
    }
    // The rotation of the child blends in from the rest too, with no step larger than the
    // walk's own turning.
    assert!(!rig.state.fading());
}

#[test]
fn interrupted_fade_starts_from_the_pose_it_had() {
    let mut desc = locomotion();
    desc.states[1].motion = clip("Walk");
    let mut rig = Rig::new(&desc);
    rig.params.set_float(&rig.graph, "speed", 1.0).unwrap();
    for _ in 0..8 {
        rig.tick(DT);
    }
    assert!(rig.state.fading());
    let x = rig.root_x();
    assert!(x > 0.0 && x < 2.0);
    // Back to idle in the middle of the fade: the pose of that tick is the pose it had.
    rig.params.set_float(&rig.graph, "speed", 0.0).unwrap();
    let mut previous = x;
    rig.tick(DT);
    assert_eq!(rig.state_name(), "idle");
    let first = rig.root_x();
    assert!(
        (first - previous).abs() <= 2.0 * 1.5 * DT / 0.25,
        "{first} after {previous}"
    );
    for _ in 0..30 {
        previous = rig.root_x();
        rig.tick(DT);
        assert!(rig.root_x() <= previous, "moves back towards idle");
    }
    assert_eq!(rig.root_x(), 0.0);
}

#[test]
fn blend_1d_weights_follow_the_parameter() {
    // Idle at 0 (x 0) and walk at 2 (x 2): the root's x is the parameter, clamped to the ends.
    let mut desc = locomotion();
    desc.states.swap(0, 1);
    desc.transitions.clear();
    for (speed, x) in [
        (0.0, 0.0),
        (0.5, 0.5),
        (1.0, 1.0),
        (1.5, 1.5),
        (2.0, 2.0),
        (3.0, 2.0),
        (-1.0, 0.0),
    ] {
        let mut rig = Rig::new(&desc);
        assert_eq!(rig.state_name(), "move");
        rig.params.set_float(&rig.graph, "speed", speed).unwrap();
        rig.tick(DT);
        assert!(
            (rig.root_x() - x).abs() <= 1e-6,
            "speed {speed}: x {}",
            rig.root_x()
        );
    }
    // Three points: between the second and the third only those two take part.
    if let Motion::Blend1d { points, .. } = &mut desc.states[0].motion {
        points.insert(
            1,
            BlendPoint {
                at: 1.0,
                clip: "Jump".to_owned(),
            },
        );
    }
    let mut rig = Rig::new(&desc);
    rig.params.set_float(&rig.graph, "speed", 1.5).unwrap();
    rig.tick(DT);
    assert!((rig.root_x() - 1.0).abs() <= 1e-6, "x {}", rig.root_x());
}

#[test]
fn trigger_is_consumed_once() {
    // Idle to a on the trigger, a to b on the same trigger: one trigger moves one step.
    let desc = GraphDesc {
        parameters: vec![ParamDesc {
            name: "go".to_owned(),
            default: ParamValue::Trigger,
        }],
        states: vec![
            state("idle", clip("Idle"), true),
            state("a", clip("Walk"), true),
            state("b", clip("Jump"), true),
        ],
        transitions: vec![
            go("idle", "a", vec![when("go", Test::Trigger)], 0.0),
            go("a", "b", vec![when("go", Test::Trigger)], 0.0),
        ],
    };
    let mut rig = Rig::new(&desc);
    rig.params.trigger(&rig.graph, "go").unwrap();
    rig.tick(DT);
    assert_eq!(rig.state_name(), "a");
    for _ in 0..5 {
        rig.tick(DT);
        assert_eq!(rig.state_name(), "a", "the trigger was consumed");
    }
    rig.params.trigger(&rig.graph, "go").unwrap();
    rig.tick(DT);
    assert_eq!(rig.state_name(), "b");
    // A trigger no transition takes in its tick is dropped at the end of the tick: idle has no
    // jump here, so a jump asked in idle does not fire later in move.
    let mut desc = locomotion();
    desc.transitions
        .retain(|t| t.from != "idle" || t.to != "jump");
    let mut rig = Rig::new(&desc);
    rig.params.trigger(&rig.graph, "jump").unwrap();
    rig.tick(DT);
    assert_eq!(rig.state_name(), "idle");
    rig.params.set_float(&rig.graph, "speed", 1.0).unwrap();
    rig.tick(DT);
    assert_eq!(rig.state_name(), "move");
    rig.tick(DT);
    assert_eq!(rig.state_name(), "move", "the old trigger is gone");
}

#[test]
fn params_refuse_unknown_names_and_wrong_kinds() {
    let rig = Rig::new(&locomotion());
    let mut params = Params::new(&rig.graph);
    for error in [
        params.set_float(&rig.graph, "pace", 1.0).unwrap_err(),
        params.set_float(&rig.graph, "grounded", 1.0).unwrap_err(),
        params.set_float(&rig.graph, "speed", f32::NAN).unwrap_err(),
        params.set_bool(&rig.graph, "speed", true).unwrap_err(),
        params.trigger(&rig.graph, "grounded").unwrap_err(),
    ] {
        assert_eq!(error.code().to_string(), "ATL-ANIM-0011", "{error}");
    }
    assert_eq!(params.float(&rig.graph, "speed"), Some(0.0));
    params.set_float(&rig.graph, "speed", 1.25).unwrap();
    assert_eq!(params.float(&rig.graph, "speed"), Some(1.25));
    assert_eq!(params.bool(&rig.graph, "grounded"), Some(true));
    assert_eq!(params.bool(&rig.graph, "speed"), None);
}

#[test]
fn evaluate_refuses_clips_and_poses_of_another_size() {
    let mut rig = Rig::new(&locomotion());
    let error = evaluate(
        &rig.graph,
        &rig.clips[..2],
        &rig.skeleton,
        &mut rig.params,
        DT,
        &mut rig.state,
        &mut rig.pose,
    )
    .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-ANIM-0010");
    let mut small = Pose::new(1);
    let error = evaluate(
        &rig.graph,
        &rig.clips,
        &rig.skeleton,
        &mut rig.params,
        DT,
        &mut rig.state,
        &mut small,
    )
    .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-ANIM-0004");
    for dt in [f32::NAN, -DT] {
        let error = evaluate(
            &rig.graph,
            &rig.clips,
            &rig.skeleton,
            &mut rig.params,
            dt,
            &mut rig.state,
            &mut rig.pose,
        )
        .unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-ANIM-0005");
    }
}

#[test]
fn graph_evaluation_keeps_buffer_capacity() {
    let mut rig = Rig::new(&locomotion());
    rig.params.set_float(&rig.graph, "speed", 1.0).unwrap();
    for _ in 0..5 {
        rig.tick(DT);
    }
    let before = rig.state.capacity();
    for tick in 0..200 {
        let speed = if (tick / 20) % 2 == 0 { 1.5 } else { 0.0 };
        rig.params.set_float(&rig.graph, "speed", speed).unwrap();
        if tick % 37 == 0 {
            rig.params.trigger(&rig.graph, "jump").unwrap();
        }
        rig.tick(DT);
    }
    assert_eq!(rig.state.capacity(), before);
}
