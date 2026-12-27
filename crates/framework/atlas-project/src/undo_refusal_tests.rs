//! A refused undo or redo loses nothing (finding D2): the stacks, the text and the revision stay
//! exactly as they were, and the same undo works once the cause is gone.

use atlas_command::{Actor, BatchMode, Step};
use atlas_core::Result;
use atlas_reflect::Value;

use crate::scene_rig::{code, obj, text, Rig, SCENE, SCENE_PATH};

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

/// Everything a refused undo or redo must leave alone.
#[derive(Debug, PartialEq)]
struct Snapshot {
    text: String,
    revision: u64,
    log: usize,
    undo: [Option<String>; 2],
    redo: [usize; 2],
    published: u64,
}

fn snapshot(rig: &Rig, who: &[Actor; 2]) -> Snapshot {
    let doc = rig.session().scene(SCENE_PATH).unwrap();
    let redo = |a: &Actor| rig.host.co.redo.get(a).map_or(0, Vec::len);
    Snapshot {
        text: doc.text().to_owned(),
        revision: doc.revision(),
        log: doc.changes_since(0).unwrap().len(),
        undo: [rig.d.latest_undo(&who[0]), rig.d.latest_undo(&who[1])],
        redo: [redo(&who[0]), redo(&who[1])],
        published: rig.host.last_change().0,
    }
}

fn ids(rig: &Rig) -> Vec<String> {
    let doc = rig.session().scene(SCENE_PATH).unwrap();
    doc.entities().iter().map(|e| e.id.clone()).collect()
}

/// Makes the other actor claim an entity and/or changes the file outside the session.
fn inject(rig: &mut Rig, other: &Actor, rng: &mut Rng) {
    let how = rng.below(4);
    if how & 1 == 1 {
        let all = ids(rig);
        if let Some(id) = all.get(rng.below(all.len())) {
            let args = [("id", text(id)), ("ms", Value::Int(1000))];
            let _ = rig.run_as(other, "scene.claim", &args);
        }
    }
    if how & 2 == 2 {
        std::fs::write(
            rig.dir.path().join(SCENE_PATH),
            format!("{SCENE}// edited\n"),
        )
        .unwrap();
    }
}

/// Takes the injected causes away: the other actor's claims and the outside edit.
fn heal(rig: &mut Rig, other: &Actor) {
    std::fs::write(rig.dir.path().join(SCENE_PATH), SCENE).unwrap();
    for claim in rig.host.claims() {
        if claim.holder == *other {
            rig.run_as(other, "scene.release", &[("id", text(&claim.id))])
                .unwrap();
        }
    }
}

const REFUSALS: [&str; 4] = [
    "ATL-PROJECT-0009",
    "ATL-PROJECT-0015",
    "ATL-PROJECT-0018",
    "ATL-COLLAB-0001",
];

/// Runs `attempt` with a cause injected; a refusal must change nothing, and the same attempt must
/// work once the cause is gone (or be refused again only because another edit is in the way).
fn attempt_with_causes<T>(
    rig: &mut Rig,
    who: &[Actor; 2],
    at: usize,
    rng: &mut Rng,
    codes: &mut Vec<String>,
    attempt: impl Fn(&mut Rig) -> Result<T>,
) -> Option<T> {
    let other = who[1 - at].clone();
    let before = snapshot(rig, who);
    inject(rig, &other, rng);
    let first = attempt(rig);
    let first_code = code(&first);
    codes.push(first_code.clone());
    if let Ok(done) = first {
        heal(rig, &other);
        return Some(done);
    }
    if first_code == "ATL-PROJECT-0020" {
        heal(rig, &other);
        return None;
    }
    assert!(REFUSALS.contains(&first_code.as_str()), "{first_code}");
    assert_eq!(snapshot(rig, who), before, "a refusal changes nothing");
    heal(rig, &other);
    let again = attempt(rig);
    let again_code = code(&again);
    codes.push(format!("retry {again_code}"));
    if let Ok(done) = again {
        return Some(done);
    }
    assert_eq!(again_code, "ATL-PROJECT-0015", "only a later edit is left");
    assert_eq!(snapshot(rig, who), before, "a refusal changes nothing");
    None
}

fn play(seed: u64, steps: usize) -> Vec<String> {
    let mut rig = Rig::new();
    let who = [rig.ana.clone(), rig.studio.clone()];
    let mut rng = Rng(seed | 1);
    let mut undo_ids: [Vec<String>; 2] = [Vec::new(), Vec::new()];
    let mut codes = Vec::new();
    for step in 0..steps {
        let at = rng.below(2);
        let actor = who[at].clone();
        let all = ids(&rig);
        let pick = |rng: &mut Rng| {
            text(
                all.get(rng.below(all.len()))
                    .map_or("ent_none0", String::as_str),
            )
        };
        let result = match rng.below(9) {
            0 => rig.run_as(
                &actor,
                "scene.entity.create",
                &[("name", text(&format!("N{step}")))],
            ),
            1 => rig.run_as(
                &actor,
                "scene.entity.rename",
                &[("id", pick(&mut rng)), ("name", text(&format!("R{step}")))],
            ),
            2 => rig.run_as(&actor, "scene.entity.duplicate", &[("id", pick(&mut rng))]),
            3 => rig.run_as(&actor, "scene.entity.delete", &[("id", pick(&mut rng))]),
            4 => {
                // A batch whose second step edits what the first one made: one undo step.
                let id = format!("ent_batch{step}");
                let batch = [
                    Step::new(
                        "scene.entity.create",
                        obj(&[("name", text("B")), ("id", text(&id))]),
                    ),
                    Step::new(
                        "scene.entity.rename",
                        obj(&[("id", text(&id)), ("name", text(&format!("B{step}")))]),
                    ),
                ];
                let report = rig
                    .d
                    .batch(&mut rig.host, &actor, &batch, BatchMode::Atomic, false);
                if let Ok(report) = report {
                    undo_ids[at].extend(report.undo);
                }
                continue;
            }
            5 | 6 => {
                let Some(id) = undo_ids[at].last().cloned() else {
                    continue;
                };
                let done = attempt_with_causes(
                    &mut rig,
                    &who,
                    at,
                    &mut rng,
                    &mut codes,
                    |rig: &mut Rig| rig.undo(&actor, &id),
                );
                if done.is_some() {
                    undo_ids[at].pop();
                }
                continue;
            }
            _ => {
                let done = attempt_with_causes(
                    &mut rig,
                    &who,
                    at,
                    &mut rng,
                    &mut codes,
                    |rig: &mut Rig| rig.run_as(&actor, "scene.redo", &[]),
                );
                undo_ids[at].extend(done.and_then(|d| d.undo));
                continue;
            }
        };
        if let Ok(done) = result {
            undo_ids[at].extend(done.undo);
        }
    }
    codes
}

#[test]
fn a_refused_undo_or_redo_changes_nothing_and_works_once_the_cause_is_gone() {
    let mut all = Vec::new();
    for seed in 1..=40_u64 {
        let one = play(seed * 104_729, 120);
        assert_eq!(
            one,
            play(seed * 104_729, 120),
            "seed {seed} is deterministic"
        );
        all.extend(one);
    }
    let count = |c: &str| all.iter().filter(|x| *x == c).count();
    assert!(
        count("ATL-PROJECT-0018") > 20,
        "{}",
        count("ATL-PROJECT-0018")
    );
    assert!(
        count("ATL-PROJECT-0009") > 20,
        "{}",
        count("ATL-PROJECT-0009")
    );
    assert!(count("retry ok") > 40, "{}", count("retry ok"));
    assert!(count("ok") > 100, "{}", count("ok"));
}

#[test]
fn a_batch_that_builds_on_itself_is_undone_whole_after_a_refusal() {
    let mut rig = Rig::new();
    let (ana, bob) = (rig.ana.clone(), rig.bob.clone());
    let who = [ana.clone(), bob.clone()];
    let start = rig.scene_text();
    let batch = [
        Step::new(
            "scene.entity.create",
            obj(&[("name", text("B")), ("id", text("ent_batch1"))]),
        ),
        Step::new(
            "scene.entity.rename",
            obj(&[("id", text("ent_batch1")), ("name", text("Renamed"))]),
        ),
        Step::new(
            "scene.entity.rename",
            obj(&[("id", text("ent_floor1")), ("name", text("Ground"))]),
        ),
    ];
    let report = rig
        .d
        .batch(&mut rig.host, &ana, &batch, BatchMode::Atomic, false)
        .unwrap();
    let id = report.undo.unwrap();
    // Bob holds the new entity: the undo of the rename of the floor would pass alone, the next
    // part would not, so nothing may be undone.
    rig.run_as(
        &bob,
        "scene.claim",
        &[("id", text("ent_batch1")), ("ms", Value::Int(50))],
    )
    .unwrap();
    let before = snapshot(&rig, &who);
    assert_eq!(code(&rig.undo(&ana, &id)), "ATL-PROJECT-0018");
    assert_eq!(snapshot(&rig, &who), before);
    rig.host.set_time(50);
    rig.undo(&ana, &id).unwrap();
    assert_eq!(rig.scene_text(), start);
    assert_eq!(rig.revision(), before.revision + 3, "one revision per part");
}

#[test]
fn a_refused_redo_keeps_what_can_be_redone() {
    let mut rig = Rig::new();
    let (ana, bob) = (rig.ana.clone(), rig.bob.clone());
    let who = [ana.clone(), bob.clone()];
    let done = rig
        .run(
            "scene.entity.rename",
            &[("id", text("ent_light")), ("name", text("Sun"))],
        )
        .unwrap();
    let renamed = rig.scene_text();
    rig.undo(&ana, done.undo.as_deref().unwrap()).unwrap();
    rig.run_as(
        &bob,
        "scene.claim",
        &[("id", text("ent_light")), ("ms", Value::Int(10))],
    )
    .unwrap();
    let before = snapshot(&rig, &who);
    assert_eq!(before.redo, [1, 0]);
    assert_eq!(code(&rig.run("scene.redo", &[])), "ATL-PROJECT-0018");
    assert_eq!(snapshot(&rig, &who), before);
    std::fs::write(rig.dir.path().join(SCENE_PATH), "gone").unwrap();
    rig.host.set_time(10);
    assert_eq!(code(&rig.run("scene.redo", &[])), "ATL-PROJECT-0009");
    assert_eq!(snapshot(&rig, &who), before);
    std::fs::write(rig.dir.path().join(SCENE_PATH), SCENE).unwrap();
    let redone = rig.run("scene.redo", &[]).unwrap();
    assert_eq!(rig.scene_text(), renamed);
    assert_eq!(snapshot(&rig, &who).redo, [0, 0]);
    // The undo of the redo is refused and kept the same way.
    rig.run_as(
        &bob,
        "scene.claim",
        &[("id", text("ent_light")), ("ms", Value::Int(10))],
    )
    .unwrap();
    let id = redone.undo.unwrap();
    let held = snapshot(&rig, &who);
    assert_eq!(code(&rig.undo(&ana, &id)), "ATL-PROJECT-0018");
    assert_eq!(snapshot(&rig, &who), held);
    rig.host.set_time(20);
    rig.undo(&ana, &id).unwrap();
    assert_eq!(rig.scene_text(), SCENE);
}

#[test]
fn an_undo_refused_by_a_later_edit_keeps_its_step() {
    let mut rig = Rig::new();
    let (ana, bob) = (rig.ana.clone(), rig.bob.clone());
    let who = [ana.clone(), bob.clone()];
    let mine = rig
        .run(
            "scene.entity.rename",
            &[("id", text("ent_light")), ("name", text("Sun"))],
        )
        .unwrap();
    let theirs = rig
        .run_as(
            &bob,
            "scene.entity.rename",
            &[("id", text("ent_light")), ("name", text("Moon"))],
        )
        .unwrap();
    let before = snapshot(&rig, &who);
    let id = mine.undo.unwrap();
    assert_eq!(code(&rig.undo(&ana, &id)), "ATL-PROJECT-0015");
    assert_eq!(snapshot(&rig, &who), before);
    rig.undo(&bob, theirs.undo.as_deref().unwrap()).unwrap();
    rig.undo(&ana, &id).unwrap();
    assert_eq!(rig.scene_text(), SCENE);
}

#[test]
fn a_move_keeps_the_comments_in_and_around_the_entity() {
    let scene = "//! atlas scene 1
{
  entities: [
    // the floor
    {
      id: \"ent_floor1\", // never changes
      name: \"Floor\",
    }, // ground level
    { id: \"ent_light\", name: \"Light\" },
  ],
}
";
    let mut rig = Rig::with_scene(scene);
    let done = rig
        .run(
            "scene.entity.move",
            &[("id", text("ent_floor1")), ("index", Value::Int(1))],
        )
        .unwrap();
    assert_eq!(
        rig.scene_text(),
        "//! atlas scene 1
{
  entities: [
    { id: \"ent_light\", name: \"Light\" },
    // the floor
    {
      id: \"ent_floor1\", // never changes
      name: \"Floor\",
    }, // ground level
  ],
}
"
    );
    let ana = rig.ana.clone();
    rig.undo(&ana, done.undo.as_deref().unwrap()).unwrap();
    assert_eq!(rig.scene_text(), scene);
}

#[test]
fn closing_a_scene_forgets_what_was_undone_in_it_and_in_no_other() {
    const OTHER: &str = "scenes/other.atl";
    let mut rig = Rig::new();
    let who = [rig.ana.clone(), rig.bob.clone()];
    std::fs::write(rig.dir.path().join(OTHER), SCENE).unwrap();
    rig.run("scene.open", &[("path", text(OTHER))]).unwrap();
    let mut steps = Vec::new();
    for scene in [OTHER, SCENE_PATH] {
        let args = [
            ("scene", text(scene)),
            ("id", text("ent_light")),
            ("name", text("Sun")),
        ];
        let done = rig.run("scene.entity.rename", &args).unwrap();
        steps.push(done.undo.unwrap());
    }
    for step in steps.iter().rev() {
        rig.undo(&who[0], step).unwrap();
    }
    assert_eq!(snapshot(&rig, &who).redo, [2, 0]);
    let discard = ("discard", Value::Bool(true));
    rig.run("scene.close", &[("scene", text(OTHER)), discard])
        .unwrap();
    assert_eq!(snapshot(&rig, &who).redo, [1, 0]);
    rig.run("scene.redo", &[]).unwrap();
    assert!(rig.scene_text().contains("Sun"), "the other scene's stays");
    rig.run("scene.open", &[("path", text(OTHER))]).unwrap();
    assert_eq!(code(&rig.run("scene.redo", &[])), "ATL-PROJECT-0020");
}
