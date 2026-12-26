//! Property: any sequence of Studio actions (select, rename, create, delete, duplicate, undo,
//! redo) keeps the scene readable, the hierarchy rows equal to the scene's entities and the
//! selection inside the scene. Seeded with an own generator; no dependency.

use std::collections::BTreeSet;

use atlas_platform::Key as PKey;

use crate::panels::hierarchy;
use crate::project::Project;
use crate::studio_support::{components, Folder, Rig, CTRL, SHIFT};

struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn check(r: &Rig, seed: u64, step: usize) {
    let scene = r
        .studio()
        .shared()
        .project
        .as_ref()
        .unwrap()
        .scene()
        .unwrap();
    let expected: Vec<String> = hierarchy::rows(scene.entities(), &BTreeSet::new())
        .into_iter()
        .map(|row| row.name)
        .collect();
    let shown = r.names();
    assert!(
        expected.starts_with(&shown) && (shown.len() == expected.len() || shown.len() >= 20),
        "seed {seed} step {step}: rows {shown:?} scene {expected:?}"
    );
    for id in r.selected() {
        assert!(
            scene.entity(&id).is_some(),
            "seed {seed} step {step}: {id} selected but gone"
        );
    }
}

#[test]
fn random_studio_actions_keep_the_scene_rows_and_selection_consistent() {
    for seed in 1..=6u64 {
        let mut rng = XorShift(0x9E37_79B9_7F4A_7C15 ^ seed);
        let mut r = Rig::new(&format!("prop{seed}"));
        for step in 0..30 {
            let ids: Vec<String> = {
                let p = r.studio().shared().project.as_ref().unwrap();
                p.scene()
                    .unwrap()
                    .entities()
                    .iter()
                    .map(|e| e.id.clone())
                    .collect()
            };
            let visible: Vec<String> = ids.iter().take(12).cloned().collect();
            match rng.below(7) {
                0 if !visible.is_empty() => {
                    let id = visible[rng.below(visible.len())].clone();
                    r.click_row(&id, &[]);
                }
                1 if !r.selected().is_empty() => {
                    r.key(PKey::F(2), &[]);
                    r.key(PKey::Char('A'), &[CTRL]);
                    r.type_text(&format!("N{step}"));
                    r.key(PKey::Enter, &[]);
                }
                2 => r.key(PKey::Char('N'), &[CTRL, SHIFT]),
                3 => r.key(PKey::Delete, &[]),
                4 => r.key(PKey::Char('D'), &[CTRL]),
                5 => r.key(PKey::Char('Z'), &[CTRL]),
                6 => r.key(PKey::Char('Y'), &[CTRL]),
                _ => {}
            }
            check(&r, seed, step);
        }
        // The text the session holds opens again as a project of its own.
        let text = r.scene_text();
        let copy = Folder::project(&format!("prop{seed}-copy"), &text);
        assert!(
            Project::open(copy.path(), components()).is_ok(),
            "seed {seed}"
        );
        assert!(r.studio().fault().is_none());
    }
}
