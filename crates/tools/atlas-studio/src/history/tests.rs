//! The journal records, the autosave schedule at its exact boundaries, recovery after a crash at
//! any point, a journal cut at every byte, versions and the settings.

use std::time::Duration;

use atlas_history::Recoverable;

use super::record::{splice, EditRecord, Entry};
use super::recovery::rebuild;
use super::schedule::{Due, Schedule};
use super::settings::{self, AutosaveSettings};
use super::{versions, History};
use crate::project::{obj, text, Project};
use crate::studio_support::{components, Folder, SCENE};

/// Own xorshift generator (no dependency).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn entry() -> Vec<Entry> {
    vec![Entry {
        actor: "person:studio".into(),
        command: "scene.entity.rename".into(),
    }]
}

#[test]
fn a_record_round_trips_and_replays_only_on_its_own_text() {
    let old = "alpha beta gamma";
    let new = "alpha BETA! gamma ñ"; // lang-ignore
    let r = EditRecord::between("scenes/main.atl", 7, entry(), old, new);
    assert_eq!(EditRecord::decode(&r.encode()).unwrap(), r);
    assert_eq!(r.apply(old).unwrap(), new);
    let e = r.apply("alpha beta gamma!").unwrap_err();
    assert_eq!(e.code().to_string(), "ATL-STUDIO-0002");
    assert!(r.apply("al").is_err(), "a splice past the end is refused");
    for cut in 0..r.encode().len() {
        let _ = EditRecord::decode(&r.encode()[..cut]); // never panics
    }
}

#[test]
fn random_splices_turn_the_old_text_into_the_new_one() {
    let alphabet = ['a', 'b', ' ', '\n', 'é', '{', '}']; // lang-ignore
    let mut rng = Rng(0x5EED_0001);
    for _ in 0..2_000 {
        let make = |rng: &mut Rng| -> String {
            (0..rng.below(24))
                .map(|_| alphabet[usize::try_from(rng.below(7)).unwrap()])
                .collect()
        };
        let (old, new) = (make(&mut rng), make(&mut rng));
        let (at, removed, inserted) = splice(&old, &new);
        let mut out = old[..at].to_owned();
        out.push_str(&inserted);
        out.push_str(&old[at + removed..]);
        assert_eq!(out, new, "{old:?} -> {new:?}");
        let r = EditRecord::between("s.atl", 1, Vec::new(), &old, &new);
        assert_eq!(r.apply(&old).unwrap(), new);
    }
}

fn settings() -> AutosaveSettings {
    AutosaveSettings {
        interval: Duration::from_mins(1),
        idle: Duration::from_secs(5),
        flush: Duration::from_secs(1),
        ring: 3,
    }
}

const MS: Duration = Duration::from_millis(1);

#[test]
fn the_journal_is_flushed_exactly_at_the_flush_time_after_a_change() {
    let mut s = Schedule::default();
    let set = settings();
    assert_eq!(
        s.advance(Duration::from_secs(1000), &set),
        Due::default(),
        "nothing to do"
    );
    s.edited();
    // The clock of the last flush ran while nothing was pending: the first change goes out at
    // the next frame.
    assert_eq!(
        s.advance(MS, &set),
        Due {
            flush: true,
            photo: false
        }
    );
    s.edited();
    assert_eq!(s.advance(Duration::from_millis(999), &set), Due::default());
    assert_eq!(
        s.advance(MS, &set),
        Due {
            flush: true,
            photo: false
        }
    );
    assert_eq!(
        s.advance(Duration::from_millis(999), &set),
        Due::default(),
        "flushed once"
    );
}

#[test]
fn a_photo_is_taken_exactly_at_the_idle_time_or_the_interval() {
    let set = settings();
    let mut s = Schedule::default();
    s.edited();
    s.advance(Duration::from_millis(4_998), &set);
    assert!(!s.advance(MS, &set).photo, "4.999 s idle");
    assert!(s.advance(MS, &set).photo, "5 s idle");
    assert!(
        !s.advance(Duration::from_mins(10), &set).photo,
        "no change, no photo"
    );
    // Editing every second never leaves 5 s idle: the interval takes the photo at 60 s.
    let mut s = Schedule::default();
    let mut photos = Vec::new();
    for second in 1..=120_u32 {
        s.edited();
        if s.advance(Duration::from_secs(1), &set).photo {
            photos.push(second);
        }
    }
    assert_eq!(photos, [60, 120]);
}

#[test]
fn settings_are_declared_once_with_ranges_and_read_from_both_layers() {
    let dir = Folder::project("hist-settings", SCENE);
    assert_eq!(settings::load(dir.path()).0, AutosaveSettings::default());
    std::fs::write(
        dir.path().join(settings::PROJECT_FILE),
        "//! atlas config 1\n{ studio: { autosave: { interval: 120, idle: 10 } } }\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join(".atlas")).unwrap();
    std::fs::write(
        dir.path().join(settings::USER_FILE),
        "//! atlas config 1\n{ studio: { autosave: { idle: 3 } } }\n",
    )
    .unwrap();
    let (s, problem) = settings::load(dir.path());
    assert!(problem.is_none(), "{problem:?}");
    assert_eq!(s.interval, Duration::from_mins(2), "project layer");
    assert_eq!(s.idle, Duration::from_secs(3), "the person's layer wins");
    std::fs::write(
        dir.path().join(settings::USER_FILE),
        "//! atlas config 1\n{ studio: { autosave: { idle: 0 } } }\n",
    )
    .unwrap();
    let (s, problem) = settings::load(dir.path());
    assert!(
        problem.unwrap().code().to_string().starts_with("ATL-CFG-"),
        "below the range"
    );
    assert_eq!(
        s.idle,
        Duration::from_secs(10),
        "the bad layer is left out whole"
    );
}

#[test]
fn recovery_is_offered_only_when_it_differs_from_the_saved_files() {
    let saved = |path: &str| (path == "s.atl").then(|| "saved".to_owned());
    let edit = EditRecord::between("s.atl", 1, entry(), "saved", "edited").encode();
    let found = Recoverable {
        documents: std::collections::BTreeMap::default(),
        edits: vec![edit.clone()],
        lost_bytes: 0,
    };
    let r = rebuild(&found, &saved).unwrap().unwrap();
    assert_eq!(r.documents["s.atl"], "edited");
    assert_eq!(r.records, 1);
    let back = EditRecord::between("s.atl", 2, entry(), "edited", "saved").encode();
    let same = Recoverable {
        edits: vec![edit.clone(), back],
        ..found.clone()
    };
    assert_eq!(rebuild(&same, &saved).unwrap(), None, "equal to the files");
    // A record made on another text stops the replay there and says why.
    let alien = EditRecord::between("s.atl", 2, entry(), "other", "x").encode();
    let stopped = Recoverable {
        edits: vec![edit, alien],
        ..found
    };
    let r = rebuild(&stopped, &saved).unwrap().unwrap();
    assert_eq!(r.documents["s.atl"], "edited");
    assert!(r.stopped.unwrap().contains("ATL-STUDIO-0002"));
}

fn open(dir: &Folder) -> Project {
    Project::open(dir.path(), components()).unwrap()
}

/// One random edit of the Studio person or of an agent.
fn random_edit(p: &mut Project, rng: &mut Rng, n: u64) {
    let ids: Vec<String> = p
        .scene()
        .unwrap()
        .entities()
        .iter()
        .map(|e| e.id.clone())
        .collect();
    let pick = |rng: &mut Rng| ids[usize::try_from(rng.below(ids.len() as u64)).unwrap()].clone();
    if ids.is_empty() {
        let _ = p.run(
            "scene.entity.create",
            obj(&[("name", text(&format!("E{n}")))]),
        );
        return;
    }
    let _ = match rng.below(4) {
        0 => p.run(
            "scene.entity.create",
            obj(&[("name", text(&format!("E{n}")))]),
        ),
        1 if ids.len() > 1 => p.run("scene.entity.delete", obj(&[("id", text(&pick(rng)))])),
        2 => p.run(
            "scene.entity.rename",
            obj(&[("id", text(&pick(rng))), ("name", text(&format!("R{n}")))]),
        ),
        _ => p.undo().map(|_| obj(&[])),
    };
}

#[test]
fn a_crash_at_any_point_recovers_the_last_journalled_state() {
    for seed in 1..=12_u64 {
        let dir = Folder::project(&format!("hist-crash-{seed}"), SCENE);
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let crash_at = rng.below(40);
        let journalled;
        {
            let mut p = open(&dir);
            let (mut h, none) = History::open(dir.path(), settings()).unwrap();
            assert!(none.is_none());
            h.begin(&p).unwrap();
            let mut last = p.scene().unwrap().text().to_owned();
            for step in 0..crash_at {
                random_edit(&mut p, &mut rng, step);
                if h.observe(&p).unwrap() {
                    last = p.scene().unwrap().text().to_owned();
                }
                h.tick(Duration::from_millis(rng.below(3_000)), &p).unwrap();
            }
            journalled = last;
            // The crash: neither the project nor the history ends its session.
            std::mem::forget(h);
        }
        let (_, recovery) = History::open(dir.path(), settings()).unwrap();
        let saved = std::fs::read_to_string(dir.path().join("scenes/main.atl")).unwrap();
        match recovery {
            None => assert_eq!(journalled, saved, "seed {seed}: nothing offered"),
            Some(r) => assert_eq!(
                r.documents["scenes/main.atl"], journalled,
                "seed {seed}: crash after {crash_at} steps"
            ),
        }
    }
}

#[test]
fn a_journal_cut_at_every_byte_recovers_one_of_the_journalled_states() {
    let dir = Folder::project("hist-cut", SCENE);
    let mut states = Vec::new();
    {
        let mut p = open(&dir);
        let (mut h, _) = History::open(dir.path(), settings()).unwrap();
        h.begin(&p).unwrap();
        states.push(p.scene().unwrap().text().to_owned());
        let mut rng = Rng(77);
        for step in 0..6 {
            random_edit(&mut p, &mut rng, step);
            if h.observe(&p).unwrap() {
                states.push(p.scene().unwrap().text().to_owned());
            }
        }
        std::mem::forget(h);
    }
    let journal = dir.path().join(".atlas/autosave/journal.log");
    let full = std::fs::read(&journal).unwrap();
    for cut in 0..=full.len() {
        std::fs::write(&journal, &full[..cut]).unwrap();
        let (_, recovery) = History::open(dir.path(), settings()).unwrap();
        let text = recovery.map_or_else(
            || states[0].clone(),
            |r| r.documents["scenes/main.atl"].clone(),
        );
        assert!(
            states.contains(&text),
            "cut at byte {cut} gave a state never journalled"
        );
    }
}

#[test]
fn a_clean_end_and_a_save_leave_nothing_to_recover() {
    let dir = Folder::project("hist-clean", SCENE);
    let mut p = open(&dir);
    let (mut h, _) = History::open(dir.path(), settings()).unwrap();
    h.begin(&p).unwrap();
    p.run(
        "scene.entity.rename",
        obj(&[("id", text("ent_gamma")), ("name", text("Z"))]),
    )
    .unwrap();
    assert!(h.observe(&p).unwrap());
    assert!(!h.observe(&p).unwrap(), "one record per change");
    p.save().unwrap();
    h.saved(&p).unwrap();
    std::mem::forget(h);
    assert!(
        History::open(dir.path(), settings()).unwrap().1.is_none(),
        "saved: nothing newer"
    );
    let (mut h, _) = History::open(dir.path(), settings()).unwrap();
    h.begin(&p).unwrap();
    p.run(
        "scene.entity.rename",
        obj(&[("id", text("ent_gamma")), ("name", text("Y"))]),
    )
    .unwrap();
    h.observe(&p).unwrap();
    h.end().unwrap();
    assert!(
        History::open(dir.path(), settings()).unwrap().1.is_none(),
        "clean close"
    );
}

#[test]
fn a_record_names_every_actor_and_command_of_the_change() {
    let dir = Folder::project("hist-actors", SCENE);
    let mut p = open(&dir);
    let (mut h, _) = History::open(dir.path(), settings()).unwrap();
    h.begin(&p).unwrap();
    let agent = atlas_command::Actor::agent("helper").unwrap();
    p.grant_edit(&agent);
    p.run(
        "scene.entity.rename",
        obj(&[("id", text("ent_gamma")), ("name", text("Z"))]),
    )
    .unwrap();
    p.run_as(
        &agent,
        "scene.entity.rename",
        obj(&[("id", text("ent_alpha")), ("name", text("Q"))]),
    )
    .unwrap();
    h.observe(&p).unwrap();
    std::mem::forget(h);
    let journal = dir.path().join(".atlas/autosave/journal.log");
    let replay = atlas_history::Journal::read_all(&journal).unwrap();
    let record = EditRecord::decode(&replay.records[1]).unwrap();
    assert_eq!(
        record.entries,
        [
            Entry {
                actor: "person:studio".into(),
                command: "scene.entity.rename".into()
            },
            Entry {
                actor: "agent:helper".into(),
                command: "scene.entity.rename".into()
            },
        ]
    );
}

#[test]
fn versions_are_listed_newest_first_and_a_restore_gives_the_exact_content() {
    let dir = Folder::project("hist-versions", SCENE);
    let first = versions::save(dir.path(), "first", 100).unwrap();
    let scene = dir.path().join("scenes/main.atl");
    std::fs::write(&scene, "//! atlas scene 1\n{ entities: [] }\n").unwrap();
    versions::save(dir.path(), "second", 200).unwrap();
    let rows = versions::list(dir.path()).unwrap();
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["second", "first"]);
    assert_eq!(rows[1].time, 100);
    versions::restore(dir.path(), &first.to_string(), 300).unwrap();
    assert_eq!(std::fs::read_to_string(&scene).unwrap(), SCENE);
    let e = versions::restore(dir.path(), &"0".repeat(64), 400).unwrap_err();
    assert_eq!(e.code().to_string(), "ATL-STUDIO-0004");
    assert_eq!(
        versions::restore(dir.path(), "nope", 400)
            .unwrap_err()
            .code()
            .to_string(),
        "ATL-STUDIO-0004"
    );
}

#[test]
fn restoring_random_versions_gives_their_exact_content_hash() {
    let dir = Folder::project("hist-restore", SCENE);
    let scene = dir.path().join("scenes/main.atl");
    let mut rng = Rng(4242);
    let mut saved = Vec::new();
    for i in 0..6 {
        let body = format!(
            "//! atlas scene 1\n{{ entities: [ {{ id: \"ent_v{i:04}x\", name: \"N{}\" }} ] }}\n",
            rng.below(1000)
        );
        std::fs::write(&scene, &body).unwrap();
        let id = versions::save(dir.path(), &format!("v{i}"), i).unwrap();
        saved.push((id, crate::gate::content_hash(dir.path()).unwrap()));
    }
    for _ in 0..10 {
        let (id, hash) = &saved[usize::try_from(rng.below(6)).unwrap()];
        versions::restore(dir.path(), &id.to_string(), 99).unwrap();
        assert_eq!(&crate::gate::content_hash(dir.path()).unwrap(), hash);
    }
}
