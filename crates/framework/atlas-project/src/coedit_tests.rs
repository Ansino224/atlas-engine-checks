//! Co-editing at the command level: an agent and a Studio user as two grant sets on one session,
//! interleaved and conflicting commands, and a seeded property over random sequences.

use std::collections::BTreeSet;

use atlas_command::Actor;
use atlas_reflect::Value;

use crate::scene::Index;
use crate::scene_rig::{code, text, Rig, SCENE_PATH};
use crate::Change;

/// A small own generator (xorshift64*): no dependency, same sequence for the same seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n.max(1) as u64)).unwrap_or(0)
    }
}

#[test]
fn an_agent_and_a_studio_user_interleave_conflict_and_undo_across_actors() {
    let mut rig = Rig::new();
    let (agent, user) = (rig.ana.clone(), rig.studio.clone());
    let start = rig.scene_text();
    let a = rig
        .run_as(&agent, "scene.entity.create", &[("name", text("Rock"))])
        .unwrap();
    let rock = match a.value.field("id") {
        Some(Value::Str(s)) => s.clone(),
        other => panic!("{other:?}"),
    };
    // The user claims the floor; the agent is told, works elsewhere and succeeds.
    rig.run_as(
        &user,
        "scene.claim",
        &[("id", text("ent_floor1")), ("ms", Value::Int(1000))],
    )
    .unwrap();
    let blocked = rig.run_as(
        &agent,
        "scene.entity.rename",
        &[("id", text("ent_light")), ("name", text("Sun"))],
    );
    assert_eq!(code(&blocked), "ATL-COLLAB-0001", "the person wins");
    let moved = rig.run_as(
        &agent,
        "scene.entity.reparent",
        &[("id", text(&rock)), ("parent", text("ent_floor1"))],
    );
    assert_eq!(code(&moved), "ATL-COLLAB-0001", "into the user's claim");
    let own = rig
        .run_as(
            &user,
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text("Ground"))],
        )
        .unwrap();
    // The user's undo never touches the agent's step, and the agent cannot undo the user's.
    assert_eq!(
        code(&rig.undo(&agent, "u9")),
        "ATL-CMD-0011",
        "ids are per actor"
    );
    rig.undo(&user, own.undo.as_deref().unwrap()).unwrap();
    assert!(rig.scene_text().contains("Rock") && !rig.scene_text().contains("Ground"));
    rig.run_as(&user, "scene.release", &[("id", text("ent_floor1"))])
        .unwrap();
    rig.run_as(
        &agent,
        "scene.entity.reparent",
        &[("id", text(&rock)), ("parent", text("ent_floor1"))],
    )
    .unwrap();
    rig.undo(&agent, a.undo.as_deref().unwrap()).unwrap_err();
    assert_ne!(rig.scene_text(), start);
}

fn actors() -> [Actor; 2] {
    [
        Actor::agent("ana").unwrap(),
        Actor::person("studio").unwrap(),
    ]
}

fn entity_ids(rig: &Rig) -> BTreeSet<String> {
    rig.session()
        .scene(SCENE_PATH)
        .unwrap()
        .entities()
        .iter()
        .map(|e| e.id.clone())
        .collect()
}

/// The entity ids a live claim of another actor covers, before a command.
fn foreign_region(rig: &Rig, actor: &Actor) -> BTreeSet<String> {
    let doc = rig.session().scene(SCENE_PATH).unwrap();
    let mut out = BTreeSet::new();
    for c in rig.host.claims() {
        if c.holder != *actor {
            if c.subtree {
                out.extend(doc.subtree(&c.id).into_iter().map(str::to_owned));
            } else {
                out.insert(c.id.clone());
            }
        }
    }
    out
}

struct Outcome {
    texts: Vec<String>,
    log: Vec<Change>,
    codes: Vec<String>,
}

#[expect(
    clippy::too_many_lines,
    reason = "one flat table of the random commands reads better than helpers"
)]
fn play(seed: u64, steps: usize) -> Outcome {
    let mut rig = Rig::new();
    let who = actors();
    let mut rng = Rng(seed | 1);
    let initial = entity_ids(&rig);
    let mut undo_ids: [Vec<(String, String, u64)>; 2] = [Vec::new(), Vec::new()];
    let (mut texts, mut codes) = (Vec::new(), Vec::new());
    for step in 0..steps {
        let at = rng.below(2);
        let actor = who[at].clone();
        let ids: Vec<String> = entity_ids(&rig).into_iter().collect();
        let pick = |rng: &mut Rng| {
            ids.get(rng.below(ids.len()))
                .map_or_else(|| text("ent_none"), |id| text(id))
        };
        let before = rig.scene_text();
        let rev = rig.revision();
        let foreign = foreign_region(&rig, &actor);
        let kind = rng.below(12);
        let result = match kind {
            0 => rig.run_as(
                &actor,
                "scene.entity.create",
                &[
                    ("name", text(&format!("N{step}"))),
                    ("parent", pick(&mut rng)),
                ],
            ),
            1 => rig.run_as(
                &actor,
                "scene.entity.rename",
                &[("id", pick(&mut rng)), ("name", text(&format!("R{step}")))],
            ),
            2 => rig.run_as(&actor, "scene.entity.delete", &[("id", pick(&mut rng))]),
            3 => rig.run_as(
                &actor,
                "scene.entity.reparent",
                &[("id", pick(&mut rng)), ("parent", pick(&mut rng))],
            ),
            4 => rig.run_as(&actor, "scene.entity.duplicate", &[("id", pick(&mut rng))]),
            5 => rig.run_as(
                &actor,
                "scene.entity.move",
                &[("id", pick(&mut rng)), ("index", Value::Int(0))],
            ),
            6 => rig.run_as(
                &actor,
                "scene.component.add",
                &[("id", pick(&mut rng)), ("component", text("Tag"))],
            ),
            7 => rig.run_as(
                &actor,
                "scene.claim",
                &[
                    ("id", pick(&mut rng)),
                    ("subtree", Value::Bool(rng.below(2) == 0)),
                    (
                        "ms",
                        Value::Int(i64::try_from(1 + rng.below(300)).unwrap_or(1)),
                    ),
                ],
            ),
            8 => rig.run_as(&actor, "scene.release", &[("id", pick(&mut rng))]),
            9 => {
                let now = rig.host.now() + u64::try_from(rng.below(200)).unwrap_or(0);
                rig.host.set_time(now);
                continue;
            }
            10 => match undo_ids[at].pop() {
                Some((id, text_before, rev_after)) => {
                    let r = rig.undo(&actor, &id);
                    if r.is_ok() && rev_after == rev {
                        assert_eq!(
                            rig.scene_text(),
                            text_before,
                            "an undo of the latest step restores the exact text"
                        );
                    }
                    codes.push(code(&r));
                    texts.push(rig.scene_text());
                    check(&mut rig, &initial, &foreign, &actor, rev, true);
                    continue;
                }
                None => continue,
            },
            _ => rig.run_as(&actor, "scene.redo", &[]),
        };
        codes.push(code(&result));
        if let Ok(done) = &result {
            if let Some(id) = &done.undo {
                undo_ids[at].push((id.clone(), before.clone(), rig.revision()));
            }
            check(&mut rig, &initial, &foreign, &actor, rev, false);
        } else {
            assert_eq!(
                rig.scene_text(),
                before,
                "a refused command changes nothing"
            );
        }
        texts.push(rig.scene_text());
    }
    let doc = rig.session().scene(SCENE_PATH).unwrap();
    let log: Vec<Change> = doc.changes_since(0).unwrap().into_iter().cloned().collect();
    Outcome { texts, log, codes }
}

fn check(
    rig: &mut Rig,
    initial: &BTreeSet<String>,
    foreign: &BTreeSet<String>,
    actor: &Actor,
    rev: u64,
    _undo: bool,
) {
    let doc = rig.session().scene(SCENE_PATH).unwrap();
    Index::parse(SCENE_PATH, doc.text(), &atlas_format::Limits::project())
        .expect("the text always parses");
    let new: Vec<&Change> = doc.changes_since(rev).unwrap();
    for change in new {
        if change.actor == actor.to_string() {
            let touched: BTreeSet<&String> = change.ids.iter().collect();
            let created: BTreeSet<&String> = change.added.iter().collect();
            assert!(
                touched
                    .iter()
                    .filter(|id| !created.contains(**id))
                    .all(|id| !foreign.contains(*id)),
                "{actor} changed {touched:?} inside a live claim {foreign:?}"
            );
        }
    }
    let all = doc.changes_since(0).unwrap();
    let mut replay = initial.clone();
    for (n, change) in all.iter().enumerate() {
        assert_eq!(change.revision, n as u64 + 1, "revisions are gapless");
        // The `expect_rev` check reads only `ids`: every added or removed entity is named there.
        assert!(
            change
                .added
                .iter()
                .chain(&change.removed)
                .all(|id| change.ids.contains(id)),
            "{change:?}"
        );
        for id in &change.removed {
            assert!(replay.remove(id), "{id} removed but not there");
        }
        replay.extend(change.added.iter().cloned());
    }
    assert_eq!(
        &replay,
        &entity_ids(rig),
        "the log replays to the same entity set"
    );
}

#[test]
fn random_two_actor_sequences_keep_every_law_and_are_deterministic() {
    let mut all = Vec::new();
    for seed in 1..=24_u64 {
        let one = play(seed * 7919, 160);
        let two = play(seed * 7919, 160);
        assert_eq!(one.texts, two.texts, "seed {seed}");
        assert_eq!(one.log, two.log, "seed {seed}");
        assert_eq!(one.codes, two.codes, "seed {seed}");
        all.extend(one.codes.clone());
        assert!(
            one.log.len() > 5,
            "seed {seed} did too little: {}",
            one.log.len()
        );
    }
    let count = |c: &str| all.iter().filter(|x| *x == c).count();
    let claimed = count("ATL-PROJECT-0018") + count("ATL-COLLAB-0001");
    assert!(claimed > 10, "claims were hit: {claimed}");
    assert!(count("ok") > 500, "most commands ran");
}
