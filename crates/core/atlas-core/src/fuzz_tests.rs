use crate::fuzz::{mutate, mutations};

#[test]
fn a_seed_always_gives_the_same_damage() {
    let sample = b"the quick brown fox".to_vec();
    for seed in 0..200 {
        assert_eq!(mutate(&sample, seed), mutate(&sample, seed));
    }
}

#[test]
fn most_copies_differ_from_the_sample() {
    let sample = b"the quick brown fox".to_vec();
    let changed = mutations(&sample, 1000).filter(|m| *m != sample).count();
    assert!(changed > 900, "only {changed} of 1000 copies changed");
}

#[test]
fn every_kind_of_damage_happens() {
    let sample: Vec<u8> = (0..64).collect();
    let all: Vec<Vec<u8>> = mutations(&sample, 4000).collect();
    assert!(
        all.iter().any(|m| m.len() < sample.len()),
        "no shorter copy"
    );
    assert!(all.iter().any(|m| m.len() > sample.len()), "no longer copy");
    assert!(
        all.iter().any(|m| m.len() == sample.len() && *m != sample),
        "no same-length copy"
    );
}

#[test]
fn an_empty_sample_does_not_panic() {
    for seed in 0..500 {
        let _ = mutate(&[], seed);
    }
}
