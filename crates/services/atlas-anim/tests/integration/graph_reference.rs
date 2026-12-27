//! The compiled graph against a slow reference interpreter that reads the document by names,
//! and the pose hash of graph evaluation at one and several threads.

#![expect(clippy::unwrap_used, reason = "a test unwraps its own data")]

use std::collections::BTreeSet;

use atlas_anim::{
    blend, pose_hash, sample, Clip, Compare, GraphDesc, Layer, Motion, ParamValue, Pose, Skeleton,
    Test,
};

use super::graph::{clips, locomotion, skeleton, Rig, CLIPS};

/// Where a reference fade comes from.
#[derive(Clone)]
enum From {
    State(String, f32, u32),
    Frozen,
}

/// The reference: the same rules as the design states them, by names and with fresh searches.
struct Reference {
    desc: GraphDesc,
    clips: Vec<Clip>,
    skeleton: Skeleton,
    floats: Vec<(String, f32)>,
    bools: Vec<(String, bool)>,
    triggers: BTreeSet<String>,
    state: String,
    phase: f32,
    cycles: u32,
    fade: Option<(From, f32, f32)>,
    frozen: Pose,
}

impl Reference {
    fn new(desc: GraphDesc) -> Self {
        let skeleton = skeleton();
        let clips = clips(&skeleton);
        let mut floats = Vec::new();
        let mut bools = Vec::new();
        for p in &desc.parameters {
            match p.default {
                ParamValue::Float(v) => floats.push((p.name.clone(), v)),
                ParamValue::Bool(v) => bools.push((p.name.clone(), v)),
                ParamValue::Trigger => {}
            }
        }
        let state = desc.states[0].name.clone();
        Self {
            frozen: Pose::new(skeleton.len()),
            desc,
            clips,
            skeleton,
            floats,
            bools,
            triggers: BTreeSet::new(),
            state,
            phase: 0.0,
            cycles: 0,
            fade: None,
        }
    }

    fn float(&self, name: &str) -> f32 {
        self.floats.iter().find(|f| f.0 == name).unwrap().1
    }

    fn clip(&self, name: &str) -> &Clip {
        &self.clips[CLIPS.iter().position(|c| *c == name).unwrap()]
    }

    /// The two clips of a motion and the weight of the second.
    fn parts(&self, motion: &Motion) -> (String, String, f32) {
        match motion {
            Motion::Clip(c) => (c.clone(), c.clone(), 0.0),
            Motion::Blend1d { param, points } => {
                let v = self.float(param);
                let first = &points[0];
                let last = &points[points.len() - 1];
                if v <= first.at {
                    return (first.clip.clone(), first.clip.clone(), 0.0);
                }
                if v >= last.at {
                    return (last.clip.clone(), last.clip.clone(), 0.0);
                }
                let k = points.iter().position(|p| p.at > v).unwrap();
                let (a, b) = (&points[k - 1], &points[k]);
                (a.clip.clone(), b.clip.clone(), (v - a.at) / (b.at - a.at))
            }
        }
    }

    fn motion(&self, state: &str) -> (&Motion, f32, bool) {
        let s = self.desc.states.iter().find(|s| s.name == state).unwrap();
        (&s.motion, s.speed, s.looping)
    }

    fn duration(&self, state: &str) -> f32 {
        let (a, b, w) = self.parts(self.motion(state).0);
        let (da, db) = (self.clip(&a).duration(), self.clip(&b).duration());
        da + (db - da) * w
    }

    fn advance(&self, state: &str, phase: f32, cycles: u32, dt: f32) -> (f32, u32) {
        let (_, speed, looping) = self.motion(state);
        let duration = self.duration(state);
        if duration <= 0.0 {
            return (phase, cycles);
        }
        let next = phase + dt * speed / duration;
        if !looping {
            return (next.min(1.0), cycles);
        }
        let rest = next % 1.0;
        let whole = (next - rest) as u32;
        (rest, cycles.saturating_add(whole))
    }

    fn pose_of(&self, state: &str, phase: f32, out: &mut Pose) {
        let (a, b, w) = self.parts(self.motion(state).0);
        let (ca, cb) = (self.clip(&a), self.clip(&b));
        let mut pa = Pose::new(self.skeleton.len());
        let mut pb = Pose::new(self.skeleton.len());
        sample(ca, phase * ca.duration(), &mut pa).unwrap();
        if w == 0.0 {
            *out = pa;
            return;
        }
        sample(cb, phase * cb.duration(), &mut pb).unwrap();
        let layers = [
            Layer {
                pose: &pa,
                weight: 1.0 - w,
                mask: None,
            },
            Layer {
                pose: &pb,
                weight: w,
                mask: None,
            },
        ];
        blend(&self.skeleton, &layers, out).unwrap();
    }

    fn output(&self, out: &mut Pose) {
        let mut target = Pose::new(self.skeleton.len());
        self.pose_of(&self.state, self.phase, &mut target);
        let Some((from, elapsed, duration)) = &self.fade else {
            *out = target;
            return;
        };
        let mut source = Pose::new(self.skeleton.len());
        match from {
            From::State(s, p, _) => self.pose_of(s, *p, &mut source),
            From::Frozen => source = self.frozen.clone(),
        }
        let t = (elapsed / duration).min(1.0);
        let w = t * t * (3.0 - 2.0 * t);
        let layers = [
            Layer {
                pose: &source,
                weight: 1.0 - w,
                mask: None,
            },
            Layer {
                pose: &target,
                weight: w,
                mask: None,
            },
        ];
        blend(&self.skeleton, &layers, out).unwrap();
    }

    fn holds(&self, param: &str, test: Test) -> bool {
        match test {
            Test::Trigger => self.triggers.contains(param),
            Test::Bool(v) => self.bools.iter().find(|b| b.0 == param).unwrap().1 == v,
            Test::Float(op, v) => {
                let x = self.float(param);
                match op {
                    Compare::Less => x < v,
                    Compare::LessEq => x <= v,
                    Compare::Greater => x > v,
                    Compare::GreaterEq => x >= v,
                }
            }
        }
    }

    fn tick(&mut self, dt: f32, out: &mut Pose) {
        let state = self.state.clone();
        (self.phase, self.cycles) = self.advance(&state, self.phase, self.cycles, dt);
        if let Some((from, elapsed, duration)) = self.fade.clone() {
            let elapsed = elapsed + dt;
            if elapsed >= duration {
                self.fade = None;
            } else {
                let from = match from {
                    From::State(s, p, c) => {
                        let (p, c) = self.advance(&s, p, c, dt);
                        From::State(s, p, c)
                    }
                    From::Frozen => From::Frozen,
                };
                self.fade = Some((from, elapsed, duration));
            }
        }
        let fired = self.desc.transitions.iter().find(|t| {
            t.from == self.state
                && t.exit_time
                    .is_none_or(|e| self.cycles as f32 + self.phase >= e)
                && t.conditions.iter().all(|c| self.holds(&c.param, c.test))
        });
        if let Some(t) = fired.cloned() {
            for c in &t.conditions {
                if c.test == Test::Trigger {
                    self.triggers.remove(&c.param);
                }
            }
            if t.fade > 0.0 {
                let from = if self.fade.is_some() {
                    let mut frozen = Pose::new(self.skeleton.len());
                    self.output(&mut frozen);
                    self.frozen = frozen;
                    From::Frozen
                } else {
                    From::State(self.state.clone(), self.phase, self.cycles)
                };
                self.fade = Some((from, 0.0, t.fade));
            } else {
                self.fade = None;
            }
            self.state.clone_from(&t.to);
            self.phase = 0.0;
            self.cycles = 0;
        }
        self.output(out);
        self.triggers.clear();
    }
}

/// The parameters of tick `tick` for character `who`: speed waves between 0 and 2.5, jumps now
/// and then, grounded off for a while after each jump.
fn script(who: usize, tick: usize) -> (f32, bool, bool) {
    let phase = (tick + 17 * who) % 150;
    let speed = if phase < 75 {
        phase as f32 / 30.0
    } else {
        (150 - phase) as f32 / 30.0
    };
    let jump = (tick + 5 * who) % 97 == 40;
    let grounded = (tick + 5 * who) % 97 > 55;
    (speed, jump, grounded)
}

#[test]
fn compiled_eval_equals_reference_interpreter() {
    let dt = 1.0 / 60.0;
    for who in 0..3 {
        let mut rig = Rig::new(&locomotion());
        let mut reference = Reference::new(locomotion());
        let mut expected = Pose::new(2);
        let mut states = BTreeSet::new();
        for tick in 0..600 {
            let (speed, jump, grounded) = script(who, tick);
            rig.params.set_float(&rig.graph, "speed", speed).unwrap();
            rig.params
                .set_bool(&rig.graph, "grounded", grounded)
                .unwrap();
            reference.floats[0].1 = speed;
            reference.bools[0].1 = grounded;
            if jump {
                rig.params.trigger(&rig.graph, "jump").unwrap();
                reference.triggers.insert("jump".to_owned());
            }
            rig.tick(dt);
            reference.tick(dt, &mut expected);
            assert_eq!(rig.state_name(), reference.state, "tick {tick}");
            states.insert(reference.state.clone());
            let got = rig.pose.translations().iter().flatten();
            let want = expected.translations().iter().flatten();
            for (g, w) in got.zip(want) {
                assert!((g - w).abs() <= 1e-5, "tick {tick}: {g} against {w}");
            }
            let got = rig.pose.rotations().iter().flatten();
            let want = expected.rotations().iter().flatten();
            for (g, w) in got.zip(want) {
                assert!((g - w).abs() <= 1e-5, "tick {tick}: {g} against {w}");
            }
        }
        assert_eq!(states.len(), 3, "every state was visited");
    }
}

/// The pose hash of every tick of `who`.
fn hashes(who: usize) -> Vec<u64> {
    let mut rig = Rig::new(&locomotion());
    (0..300)
        .map(|tick| {
            let (speed, jump, grounded) = script(who, tick);
            rig.params.set_float(&rig.graph, "speed", speed).unwrap();
            rig.params
                .set_bool(&rig.graph, "grounded", grounded)
                .unwrap();
            if jump {
                rig.params.trigger(&rig.graph, "jump").unwrap();
            }
            rig.tick(1.0 / 60.0);
            pose_hash(&rig.pose)
        })
        .collect()
}

#[test]
fn graph_pose_hash_same_at_1_and_n_threads() {
    let characters = 8;
    let one: Vec<Vec<u64>> = (0..characters).map(hashes).collect();
    for threads in [2, 4, 8] {
        let mut many: Vec<Vec<u64>> = vec![Vec::new(); characters];
        std::thread::scope(|scope| {
            for (chunk, slots) in many.chunks_mut(characters.div_ceil(threads)).enumerate() {
                let first = chunk * characters.div_ceil(threads);
                scope.spawn(move || {
                    for (k, slot) in slots.iter_mut().enumerate() {
                        *slot = hashes(first + k);
                    }
                });
            }
        });
        assert_eq!(one, many, "{threads} threads");
    }
    // The characters differ, so the hash follows the parameters.
    assert_ne!(one[0], one[1]);
}
