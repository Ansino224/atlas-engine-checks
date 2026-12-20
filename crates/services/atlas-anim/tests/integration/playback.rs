//! The playback of a graph as a save keeps it (SV-3, save-games design 19.3): a playback taken
//! at any tick and put in place in a new state goes on bit for bit, through a cross-fade from a
//! state and from a frozen pose; a playback of another graph is refused and changes nothing.

#![expect(clippy::unwrap_used, reason = "a test unwraps its own data")]

use atlas_anim::{pose_of, FadeSource, Fading, ParamValue, Playback, Pose, StateTime};

use super::graph::{locomotion, Rig};

const DT: f32 = 1.0 / 60.0; // fixed: the test tick

/// A rig whose root moves the entity in the states `move` and `jump`.
fn rig() -> Rig {
    let mut rig = Rig::new(&locomotion());
    for state in ["move", "jump"] {
        let index = rig.graph.state_of(state).unwrap();
        assert!(rig.state.drive_root(index, true));
    }
    rig
}

/// A new rig with the parameters and the playback of `from`, as a load makes it.
fn loaded(from: &Rig) -> Rig {
    let mut new = rig();
    for (name, value) in from.params.values(&from.graph) {
        match value {
            ParamValue::Float(v) => new.params.set_float(&new.graph, name, v).unwrap(),
            ParamValue::Bool(v) => new.params.set_bool(&new.graph, name, v).unwrap(),
            ParamValue::Trigger => new.params.trigger(&new.graph, name).unwrap(),
        }
    }
    let graph = new.graph.clone();
    new.state
        .set_playback(&graph, &from.state.playback())
        .unwrap();
    new
}

/// What a tick of `rig` shows: the pose, the root motion and where it plays.
fn shown(rig: &Rig) -> (Pose, String, u32, bool, String) {
    let root = format!("{:?}", rig.state.root_motion());
    let phase = rig.state.phase().to_bits();
    (
        rig.pose.clone(),
        rig.state_name().to_owned(),
        phase,
        rig.state.fading(),
        root,
    )
}

/// Ticks `a` and `b` alike `ticks` times; every tick shows the same.
fn same_from_here(a: &mut Rig, b: &mut Rig, ticks: usize, jump_at: Option<usize>) {
    for tick in 0..ticks {
        for rig in [&mut *a, &mut *b] {
            rig.params.set_float(&rig.graph, "speed", 1.5).unwrap();
            if jump_at == Some(tick) {
                rig.params.trigger(&rig.graph, "jump").unwrap();
            }
            rig.tick(DT);
        }
        assert_eq!(shown(a), shown(b), "tick {tick}");
    }
}

#[test]
fn a_fade_from_a_state_goes_on_bit_for_bit() {
    let mut whole = rig();
    let graph = whole.graph.clone();
    whole.params.set_float(&graph, "speed", 1.5).unwrap();
    whole.params.set_bool(&graph, "grounded", false).unwrap();
    for _ in 0..5 {
        whole.tick(DT);
    }
    let playback = whole.state.playback();
    let Some(Fading {
        from: FadeSource::State(from),
        ..
    }) = playback.fade
    else {
        panic!("a fade from idle: {playback:?}");
    };
    assert_eq!(graph.state_name(from.state), Some("idle"));
    let mut back = loaded(&whole);
    assert_eq!(back.state.playback(), playback);
    same_from_here(&mut whole, &mut back, 40, Some(20));
}

#[test]
fn a_fade_from_a_frozen_pose_is_restored() {
    let mut whole = rig();
    let graph = whole.graph.clone();
    whole.params.set_float(&graph, "speed", 1.5).unwrap();
    for _ in 0..4 {
        whole.tick(DT);
    }
    // A jump while the fade into `move` runs: the new fade starts from the frozen pose.
    whole.params.trigger(&graph, "jump").unwrap();
    whole.tick(DT);
    whole.tick(DT);
    let playback = whole.state.playback();
    let Some(Fading {
        from: FadeSource::Frozen { pose, root_weight },
        elapsed,
        duration,
    }) = &playback.fade
    else {
        panic!("a fade from a frozen pose: {playback:?}");
    };
    assert_eq!(pose.len(), whole.skeleton.len());
    assert!(
        *root_weight > 0.0,
        "the share of the frozen pose that moved"
    );
    assert_eq!((*elapsed, *duration), (DT, 0.1));
    let mut back = loaded(&whole);
    assert_eq!(back.state.playback(), playback);
    same_from_here(&mut whole, &mut back, 30, None);
}

#[test]
fn the_pose_of_a_playback_is_the_pose_of_its_last_tick() {
    let mut whole = rig();
    let graph = whole.graph.clone();
    whole.params.set_float(&graph, "speed", 0.7).unwrap();
    for _ in 0..9 {
        whole.tick(DT);
    }
    let mut back = loaded(&whole);
    let mut pose = Pose::new(back.skeleton.len());
    pose_of(
        &back.graph,
        &back.clips,
        &back.skeleton,
        &back.params,
        &mut back.state,
        &mut pose,
    )
    .unwrap();
    assert_eq!(pose, whole.pose);
    assert_eq!(back.state.playback(), whole.state.playback(), "no tick");
    // Without a fade too.
    for _ in 0..30 {
        whole.tick(DT);
    }
    assert!(!whole.state.fading());
    let mut back = loaded(&whole);
    pose_of(
        &back.graph,
        &back.clips,
        &back.skeleton,
        &back.params,
        &mut back.state,
        &mut pose,
    )
    .unwrap();
    assert_eq!(pose, whole.pose);
}

#[test]
fn the_values_of_the_parameters_are_named_in_graph_order() {
    let mut rig = rig();
    let graph = rig.graph.clone();
    rig.params.set_float(&graph, "speed", 0.25).unwrap();
    rig.params.set_bool(&graph, "grounded", false).unwrap();
    rig.params.trigger(&graph, "jump").unwrap();
    assert_eq!(
        rig.params.values(&graph),
        [
            ("speed", ParamValue::Float(0.25)),
            ("grounded", ParamValue::Bool(false)),
        ]
    );
}

#[test]
fn a_playback_of_another_graph_is_refused_and_changes_nothing() {
    let mut rig = rig();
    let graph = rig.graph.clone();
    rig.params.set_float(&graph, "speed", 1.5).unwrap();
    for _ in 0..3 {
        rig.tick(DT);
    }
    let good = rig.state.playback();
    let playing = |state, phase| StateTime {
        state,
        phase,
        cycles: 0,
    };
    let fade = |from, elapsed, duration| {
        Some(Fading {
            from,
            elapsed,
            duration,
        })
    };
    let frozen = |bones| FadeSource::Frozen {
        pose: Pose::new(bones),
        root_weight: 0.5,
    };
    let bones = rig.skeleton.len();
    let idle = FadeSource::State(playing(0, 0.5));
    let bad = [
        Playback {
            current: playing(3, 0.0),
            fade: None,
        },
        Playback {
            current: playing(0, f32::NAN),
            fade: None,
        },
        Playback {
            current: playing(0, f32::INFINITY),
            fade: None,
        },
        Playback {
            current: playing(1, 0.0),
            fade: fade(FadeSource::State(playing(3, 0.0)), 0.0, 0.25),
        },
        Playback {
            current: playing(1, 0.0),
            fade: fade(FadeSource::State(playing(0, f32::NAN)), 0.0, 0.25),
        },
        Playback {
            current: playing(1, 0.0),
            fade: fade(idle.clone(), 0.25, 0.25),
        },
        Playback {
            current: playing(1, 0.0),
            fade: fade(idle.clone(), -0.01, 0.25),
        },
        Playback {
            current: playing(1, 0.0),
            fade: fade(idle.clone(), f32::NAN, 0.25),
        },
        Playback {
            current: playing(1, 0.0),
            fade: fade(idle.clone(), 0.0, 0.0),
        },
        Playback {
            current: playing(1, 0.0),
            fade: fade(idle.clone(), 0.0, f32::INFINITY),
        },
        Playback {
            current: playing(1, 0.0),
            fade: fade(frozen(bones + 1), 0.0, 0.25),
        },
        Playback {
            current: playing(1, 0.0),
            fade: fade(
                FadeSource::Frozen {
                    pose: Pose::new(bones),
                    root_weight: 1.5,
                },
                0.0,
                0.25,
            ),
        },
    ];
    for playback in &bad {
        assert!(
            rig.state.set_playback(&graph, playback).is_err(),
            "{playback:?}"
        );
        assert_eq!(rig.state.playback(), good, "nothing changed");
    }
    good_bounds(&mut rig);
}

/// The bounds that are good: an elapsed time of zero, a frozen pose that moved all or none.
fn good_bounds(rig: &mut Rig) {
    let (graph, bones) = (rig.graph.clone(), rig.skeleton.len());
    for (elapsed, weight) in [(0.0, 0.0), (0.24, 1.0)] {
        let edge = Playback {
            current: StateTime {
                state: 2,
                phase: 1.0,
                cycles: 0,
            },
            fade: Some(Fading {
                from: FadeSource::Frozen {
                    pose: Pose::new(bones),
                    root_weight: weight,
                },
                elapsed,
                duration: 0.25,
            }),
        };
        rig.state.set_playback(&graph, &edge).unwrap();
        assert_eq!(rig.state.playback(), edge);
    }
}
