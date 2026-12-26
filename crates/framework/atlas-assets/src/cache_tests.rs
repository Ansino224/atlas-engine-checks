//! Tests of the resolved-layer cache: hits, invalidation and the law that a hit equals a fresh
//! resolution.

use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_format::{resolve, ComposeLimits, Limits, MemorySource};
use atlas_history::Hash;
use proptest::prelude::*;

use crate::{LayerCache, Resolved};

fn files(items: &[(&str, &str)]) -> MemorySource {
    MemorySource(
        items
            .iter()
            .map(|(name, body)| ((*name).to_owned(), format!("//! atlas scene 1\n{body}\n")))
            .collect(),
    )
}

fn get(cache: &mut LayerCache, source: &MemorySource, root: &str) -> atlas_core::Result<Resolved> {
    cache.resolve(source, root, &Limits::default(), &ComposeLimits::default())
}

fn fresh(source: &MemorySource, root: &str) -> atlas_core::Result<atlas_format::Document> {
    resolve(source, root, &Limits::default(), &ComposeLimits::default())
}

fn set(source: &mut MemorySource, name: &str, body: &str) {
    source
        .0
        .insert(name.to_owned(), format!("//! atlas scene 1\n{body}\n"));
}

/// A chain `main` extends `mid` extends `base`, plus a fragment used by `main` and a file nothing
/// refers to.
fn project() -> MemorySource {
    files(&[
        ("base.atl", "{ hp: 1, name: \"base\" }"),
        ("mid.atl", "extends \"base.atl\"\n{ hp: 2 }"),
        ("frag.atl", "{ speed: 5 }"),
        (
            "main.atl",
            "extends \"mid.atl\"\n{ unit: use \"frag.atl\" { speed: 9 } }",
        ),
        ("other.atl", "{ unrelated: true }"),
    ])
}

#[test]
fn the_second_resolution_is_a_hit_with_the_same_document() {
    let source = project();
    let mut cache = LayerCache::new();
    let first = get(&mut cache, &source, "main.atl").unwrap();
    let second = get(&mut cache, &source, "main.atl").unwrap();
    assert!(!first.hit);
    assert!(second.hit);
    assert_eq!(first.fingerprint, second.fingerprint);
    assert!(
        Arc::ptr_eq(&first.document, &second.document),
        "no copy on a hit"
    );
    assert_eq!(*second.document, fresh(&source, "main.atl").unwrap());
    let stats = cache.stats();
    assert_eq!((stats.hits, stats.misses), (1, 1));
}

#[test]
fn the_inputs_are_the_files_that_were_read_with_their_hashes() {
    let source = project();
    let mut cache = LayerCache::new();
    let first = get(&mut cache, &source, "main.atl").unwrap();
    let names: Vec<_> = first.inputs.keys().map(String::as_str).collect();
    assert_eq!(names, ["base.atl", "frag.atl", "main.atl", "mid.atl"]);
    for (name, hash) in first.inputs.iter() {
        assert_eq!(*hash, Hash::of(source.0[name].as_bytes()), "{name}");
    }
    let second = get(&mut cache, &source, "main.atl").unwrap();
    assert!(Arc::ptr_eq(&first.inputs, &second.inputs));
}

#[test]
fn changing_any_file_of_the_chain_is_a_miss_with_the_new_value() {
    for (file, body) in [
        ("base.atl", "{ hp: 10, name: \"base\" }"),
        ("mid.atl", "extends \"base.atl\"\n{ hp: 20 }"),
        (
            "main.atl",
            "extends \"mid.atl\"\n{ unit: use \"frag.atl\" { speed: 1 } }",
        ),
    ] {
        let mut source = project();
        let mut cache = LayerCache::new();
        let before = get(&mut cache, &source, "main.atl").unwrap();
        set(&mut source, file, body);
        let after = get(&mut cache, &source, "main.atl").unwrap();
        assert!(!after.hit, "{file} changed");
        assert_ne!(before.fingerprint, after.fingerprint, "{file}");
        assert_eq!(
            *after.document,
            fresh(&source, "main.atl").unwrap(),
            "{file}"
        );
    }
}

#[test]
fn changing_a_fragment_that_a_use_pulls_in_is_a_miss() {
    let mut source = project();
    let mut cache = LayerCache::new();
    get(&mut cache, &source, "main.atl").unwrap();
    set(&mut source, "frag.atl", "{ speed: 6, extra: 1 }");
    let after = get(&mut cache, &source, "main.atl").unwrap();
    assert!(!after.hit);
    assert_eq!(*after.document, fresh(&source, "main.atl").unwrap());
}

#[test]
fn changing_a_file_the_root_does_not_use_is_still_a_hit() {
    let mut source = project();
    let mut cache = LayerCache::new();
    get(&mut cache, &source, "main.atl").unwrap();
    set(&mut source, "other.atl", "{ unrelated: false }");
    assert!(get(&mut cache, &source, "main.atl").unwrap().hit);
}

#[test]
fn rewriting_a_file_with_the_same_bytes_is_still_a_hit() {
    let mut source = project();
    let mut cache = LayerCache::new();
    get(&mut cache, &source, "main.atl").unwrap();
    let same = source.0["mid.atl"].clone();
    source.0.insert("mid.atl".to_owned(), same);
    assert!(get(&mut cache, &source, "main.atl").unwrap().hit);
}

#[test]
fn a_deleted_dependency_is_an_error_not_a_stale_hit() {
    let mut source = project();
    let mut cache = LayerCache::new();
    get(&mut cache, &source, "main.atl").unwrap();
    source.0.remove("base.atl");
    let error = get(&mut cache, &source, "main.atl").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-FORMAT-0014");
}

#[test]
fn a_failed_resolution_is_not_cached_and_the_next_good_one_is() {
    let mut source = project();
    set(&mut source, "mid.atl", "extends \"missing.atl\"\n{ hp: 2 }");
    let mut cache = LayerCache::new();
    assert!(get(&mut cache, &source, "main.atl").is_err());
    assert!(get(&mut cache, &source, "main.atl").is_err());
    assert_eq!(cache.len(), 0);
    set(&mut source, "mid.atl", "extends \"base.atl\"\n{ hp: 2 }");
    assert!(!get(&mut cache, &source, "main.atl").unwrap().hit);
    assert!(get(&mut cache, &source, "main.atl").unwrap().hit);
}

#[test]
fn other_limits_do_not_reuse_an_entry_made_under_looser_ones() {
    let source = project();
    let mut cache = LayerCache::new();
    get(&mut cache, &source, "main.atl").unwrap();
    let tight = ComposeLimits {
        max_chain: 1,
        ..ComposeLimits::default()
    };
    let error = cache
        .resolve(&source, "main.atl", &Limits::default(), &tight)
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-FORMAT-0002");
    let text_limits = Limits {
        max_depth: 63,
        ..Limits::default()
    };
    assert!(cache
        .resolve(&source, "main.atl", &text_limits, &ComposeLimits::default())
        .is_ok_and(|r| !r.hit));
}

#[test]
fn roots_are_cached_separately_and_clear_forgets_them() {
    let source = project();
    let mut cache = LayerCache::new();
    get(&mut cache, &source, "main.atl").unwrap();
    get(&mut cache, &source, "other.atl").unwrap();
    assert_eq!(cache.len(), 2);
    assert!(get(&mut cache, &source, "other.atl").unwrap().hit);
    cache.clear();
    assert_eq!(cache.len(), 0);
    assert!(!get(&mut cache, &source, "other.atl").unwrap().hit);
}

#[test]
fn the_fingerprint_names_the_inputs_and_nothing_else() {
    let mut a = project();
    let mut b = project();
    let mut cache = LayerCache::new();
    let one = get(&mut cache, &a, "main.atl").unwrap().fingerprint;
    // A file the root does not use differs: same fingerprint.
    set(&mut b, "other.atl", "{ zzz: 1 }");
    let two = LayerCache::new()
        .resolve(
            &b,
            "main.atl",
            &Limits::default(),
            &ComposeLimits::default(),
        )
        .unwrap()
        .fingerprint;
    assert_eq!(one, two);
    // A different root over the same files: other fingerprint.
    set(
        &mut a,
        "main2.atl",
        "extends \"mid.atl\"\n{ unit: use \"frag.atl\" { speed: 9 } }",
    );
    let three = get(&mut cache, &a, "main2.atl").unwrap().fingerprint;
    assert_ne!(one, three);
}

#[test]
fn the_fingerprint_is_stable_across_runs_and_platforms() {
    // A golden value: it depends only on the bytes and names of the files (never on a path
    // separator, the clock or the process), so any machine must print this exact digest.
    let source = files(&[("a.atl", "{ x: 1 }")]);
    let fingerprint = LayerCache::new()
        .resolve(
            &source,
            "a.atl",
            &Limits::default(),
            &ComposeLimits::default(),
        )
        .unwrap()
        .fingerprint;
    assert_eq!(fingerprint.to_string(), GOLDEN_FINGERPRINT);
    assert_eq!(
        Hash::of(b"abc").to_string(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

/// Computed outside Rust (SHA-256 over the tag, the framed root and name, and the file hash).
const GOLDEN_FINGERPRINT: &str = "4ff0f837f3de5852ce343bc6b0bfb1d252ecd55fe8181dc4fa618ff376cdfe0f";

/// An edit to one of the four editable files.
#[derive(Clone, Debug)]
enum Step {
    Edit { file: usize, value: u8 },
    Rewrite { file: usize },
    Ask { root: usize },
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (0_usize..4, 0_u8..4).prop_map(|(file, value)| Step::Edit { file, value }),
        (0_usize..4).prop_map(|file| Step::Rewrite { file }),
        (0_usize..4).prop_map(|root| Step::Ask { root }),
    ]
}

const NAMES: [&str; 4] = ["a.atl", "b.atl", "c.atl", "d.atl"];

/// `a` is a base, `b` extends `a`, `c` extends `b` and uses `a` as a fragment, `d` is alone. The
/// number only changes a value, so every edit keeps the files valid.
fn body(file: usize, value: u8) -> String {
    match file {
        0 => format!("{{ v: {value}, w: 0 }}"),
        1 => format!("extends \"a.atl\"\n{{ v: {value} }}"),
        2 => format!("extends \"b.atl\"\n{{ frag: use \"a.atl\" {{ w: {value} }} }}"),
        _ => format!("{{ alone: {value} }}"),
    }
}

proptest! {
    /// After any sequence of edits, a cache that has seen the history answers exactly what a
    /// fresh resolution gives, and hits only when no input changed.
    #[test]
    fn a_hit_equals_a_fresh_resolution(steps in prop::collection::vec(step(), 1..40)) {
        let mut source = MemorySource(BTreeMap::new());
        for (file, name) in NAMES.iter().enumerate() {
            set(&mut source, name, &body(file, 0));
        }
        let mut cache = LayerCache::new();
        let mut seen: BTreeMap<usize, Hash> = BTreeMap::new();
        for step in steps {
            match step {
                Step::Edit { file, value } => set(&mut source, NAMES[file], &body(file, value)),
                Step::Rewrite { file } => {
                    let same = source.0[NAMES[file]].clone();
                    source.0.insert(NAMES[file].to_owned(), same);
                }
                Step::Ask { root } => {
                    let got = get(&mut cache, &source, NAMES[root]).unwrap();
                    let expected = fresh(&source, NAMES[root]).unwrap();
                    prop_assert_eq!(&*got.document, &expected);
                    let uncached = LayerCache::new()
                        .resolve(&source, NAMES[root], &Limits::default(), &ComposeLimits::default())
                        .unwrap();
                    prop_assert_eq!(got.fingerprint, uncached.fingerprint);
                    // A hit is only possible if the fingerprint did not change since last time.
                    if got.hit {
                        prop_assert_eq!(seen.get(&root), Some(&got.fingerprint));
                    }
                    seen.insert(root, got.fingerprint);
                }
            }
        }
    }
}
