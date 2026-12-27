//! Behaviour of the task graph: what runs, why, and that incremental equals clean.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use atlas_core::AtlasError;
use proptest::prelude::*;

use atlas_history::Hash;

use crate::graph::{Builder, Graph, Inputs, Reason};
use crate::task_input;

task_input! { struct Value { value: u32 } }

/// leaf -> mid -> top, plus an independent node `side` that `top` also reads.
fn chain() -> (Graph, [usize; 4]) {
    let mut graph = Graph::new();
    let leaf = graph
        .add("leaf", 1, &Value { value: 2 }, &[], |i: &Inputs<'_>| {
            Ok(i.params.to_vec())
        })
        .unwrap();
    // `mid` keeps only the parity of its input: a large change upstream can vanish here.
    let mid = graph
        .add("mid", 1, &Value { value: 0 }, &[leaf], |i: &Inputs<'_>| {
            Ok(vec![i.deps[0].iter().fold(0_u8, |acc, b| acc ^ b) & 1])
        })
        .unwrap();
    let side = graph
        .add("side", 1, &Value { value: 7 }, &[], |i: &Inputs<'_>| {
            Ok(i.params.to_vec())
        })
        .unwrap();
    let top = graph
        .add(
            "top",
            1,
            &Value { value: 0 },
            &[mid, side],
            |i: &Inputs<'_>| Ok([i.deps[0].as_slice(), i.deps[1].as_slice()].concat()),
        )
        .unwrap();
    (graph, [leaf, mid, side, top])
}

#[test]
fn the_first_build_runs_everything_and_an_unchanged_graph_runs_nothing() {
    let (graph, nodes) = chain();
    let mut builder = Builder::new(2).unwrap();
    let first = builder.build(&graph).unwrap();
    assert_eq!(first.executed(), nodes.to_vec());
    assert!(first.reasons.iter().all(|r| *r == Reason::First));
    let second = builder.build(&graph).unwrap();
    assert!(second.executed().is_empty(), "{:?}", second.reasons);
    assert_eq!(second.outputs, first.outputs);
}

#[test]
fn an_edit_runs_the_node_and_what_depends_on_it_and_says_why() {
    let (mut graph, [leaf, mid, side, top]) = chain();
    let mut builder = Builder::new(2).unwrap();
    builder.build(&graph).unwrap();
    // Value 3 has another parity than 2, so the change travels all the way to `top`.
    graph.set_params(leaf, &Value { value: 3 }).unwrap();
    let report = builder.build(&graph).unwrap();
    assert_eq!(report.executed(), vec![leaf, mid, top]);
    assert_eq!(report.reasons[leaf], Reason::ParamsChanged);
    assert_eq!(report.reasons[mid], Reason::DependencyChanged(0));
    assert_eq!(
        report.reasons[top],
        Reason::DependencyChanged(0),
        "mid is its first dependency"
    );
    assert_eq!(
        report.reasons[side],
        Reason::Cached,
        "an unrelated node never reruns"
    );
}

#[test]
fn a_node_that_rebuilds_to_the_same_bytes_stops_the_change_there() {
    let (mut graph, [leaf, mid, side, top]) = chain();
    let mut builder = Builder::new(2).unwrap();
    let before = builder.build(&graph).unwrap();
    // 2 and 4 are both even: `mid` rebuilds and produces the same output.
    graph.set_params(leaf, &Value { value: 4 }).unwrap();
    let report = builder.build(&graph).unwrap();
    assert_eq!(
        report.executed(),
        vec![leaf, mid],
        "early cutoff: `top` is not touched"
    );
    assert_eq!(report.reasons[top], Reason::Cached);
    assert_eq!(report.reasons[side], Reason::Cached);
    assert_eq!(report.outputs[mid], before.outputs[mid]);
    assert_eq!(report.outputs[top], before.outputs[top]);
}

#[test]
fn a_new_version_of_a_task_reruns_it_and_is_named_as_the_reason() {
    let (mut graph, [leaf, mid, _, _]) = chain();
    let mut builder = Builder::new(1).unwrap();
    builder.build(&graph).unwrap();
    graph.set_version(mid, 2).unwrap();
    let report = builder.build(&graph).unwrap();
    assert_eq!(report.reasons[mid], Reason::VersionChanged);
    assert_eq!(report.reasons[leaf], Reason::Cached);
}

#[test]
fn clearing_the_cache_reruns_everything_and_says_the_cache_was_the_reason() {
    let (graph, nodes) = chain();
    let mut builder = Builder::new(1).unwrap();
    builder.build(&graph).unwrap();
    builder.clear_cache();
    let report = builder.build(&graph).unwrap();
    assert_eq!(report.executed().len(), nodes.len());
    assert!(
        report.reasons.iter().all(|r| *r == Reason::CacheMiss),
        "{:?}",
        report.reasons
    );
}

#[test]
fn a_dependency_that_is_not_an_earlier_node_is_refused() {
    let mut graph = Graph::new();
    let error = graph
        .add("bad", 1, &Value { value: 0 }, &[0], |_: &Inputs<'_>| {
            Ok(Vec::new())
        })
        .unwrap_err();
    assert!(matches!(error, AtlasError::InvalidArgument(_)), "{error}");
    assert!(graph.set_params(5, &Value { value: 1 }).is_err());
    assert!(graph.set_version(5, 1).is_err());
}

#[test]
fn a_failing_task_stops_only_what_depends_on_it() {
    let broken = Arc::new(AtomicBool::new(true));
    let flag = Arc::clone(&broken);
    let mut graph = Graph::new();
    let a = graph
        .add("a", 1, &Value { value: 1 }, &[], move |_: &Inputs<'_>| {
            if flag.load(Ordering::SeqCst) {
                Err(AtlasError::InvalidArgument("a is broken".into()))
            } else {
                Ok(vec![1])
            }
        })
        .unwrap();
    let b = graph
        .add("b", 1, &Value { value: 2 }, &[a], |i: &Inputs<'_>| {
            Ok(i.deps[0].to_vec())
        })
        .unwrap();
    let c = graph
        .add("c", 1, &Value { value: 3 }, &[], |i: &Inputs<'_>| {
            Ok(i.params.to_vec())
        })
        .unwrap();
    let mut builder = Builder::new(2).unwrap();
    let error = builder.build(&graph).unwrap_err().to_string();
    assert!(error.contains("a is broken"), "{error}");
    broken.store(false, Ordering::SeqCst);
    let report = builder.build(&graph).unwrap();
    assert_eq!(
        report.reasons[c],
        Reason::Cached,
        "the independent node was built and cached"
    );
    assert_eq!(report.executed(), vec![a, b]);
}

#[test]
fn a_task_that_does_not_give_the_same_output_twice_is_found() {
    let counter = Arc::new(AtomicU64::new(0));
    let tick = Arc::clone(&counter);
    let mut graph = Graph::new();
    let pure = graph
        .add("pure", 1, &Value { value: 1 }, &[], |i: &Inputs<'_>| {
            Ok(i.params.to_vec())
        })
        .unwrap();
    let impure = graph
        .add(
            "impure",
            1,
            &Value { value: 2 },
            &[pure],
            move |_: &Inputs<'_>| Ok(tick.fetch_add(1, Ordering::SeqCst).to_le_bytes().to_vec()),
        )
        .unwrap();
    let after = graph
        .add(
            "after",
            1,
            &Value { value: 3 },
            &[impure],
            |i: &Inputs<'_>| Ok(i.deps[0].to_vec()),
        )
        .unwrap();
    let mut builder = Builder::new(2).unwrap();
    let found = builder.impure_nodes(&graph).unwrap();
    assert_eq!(
        found,
        vec![impure],
        "only the task that reads the counter ({pure}, {after} are pure)"
    );
}

#[test]
fn the_cache_survives_a_restart_and_a_damaged_object_is_refused() {
    let (graph, _) = chain();
    let folder =
        std::env::temp_dir().join(format!("atlas-build-graph-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut builder = Builder::new(2).unwrap();
    let first = builder.build(&graph).unwrap();
    builder.save(&folder).unwrap();

    let mut restarted = Builder::new(2).unwrap();
    restarted.load(&folder).unwrap();
    let again = restarted.build(&graph).unwrap();
    assert!(
        again.executed().is_empty()
            || again
                .executed()
                .iter()
                .all(|&n| again.reasons[n] == Reason::First)
    );
    assert_eq!(
        again
            .reasons
            .iter()
            .filter(|r| **r == Reason::Cached)
            .count(),
        graph.len(),
        "after loading, nothing has to run: {:?}",
        again.reasons
    );
    assert_eq!(again.outputs, first.outputs);

    // Damage one byte of the pack: reading must notice, not hand back wrong bytes.
    let pack = folder.join("blobs.pack");
    let good = std::fs::read(&pack).unwrap();
    let mut bad = good.clone();
    *bad.last_mut().unwrap() ^= 1;
    std::fs::write(&pack, &bad).unwrap();
    assert!(
        Builder::new(1).unwrap().load(&folder).is_err(),
        "flipped byte"
    );
    // A pack cut short, at several lengths, is refused too (never a panic).
    for cut in [1, 39, 40, 41, good.len() - 1] {
        std::fs::write(&pack, &good[..good.len() - cut]).unwrap();
        assert!(Builder::new(1).unwrap().load(&folder).is_err(), "cut {cut}");
    }
    std::fs::write(&pack, &good).unwrap();
    Builder::new(1).unwrap().load(&folder).unwrap();
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_new_tool_hash_reruns_the_node_and_the_cutoff_still_holds() {
    let (mut graph, [leaf, mid, _side, top]) = chain();
    let mut builder = Builder::new(2).unwrap();
    builder.build(&graph).unwrap();
    graph.set_tool(leaf, b"importer 2").unwrap();
    let report = builder.build(&graph).unwrap();
    assert_eq!(report.reasons[leaf], Reason::ToolChanged);
    assert_eq!(
        report.executed(),
        vec![leaf],
        "the output bytes are the same, so nothing downstream reruns ({:?})",
        report.reasons
    );
    let again = builder.build(&graph).unwrap();
    assert!(again.executed().is_empty());
    graph.set_tool(mid, b"x").unwrap();
    let third = builder.build(&graph).unwrap();
    assert_eq!(third.reasons[mid], Reason::ToolChanged);
    assert_eq!(third.reasons[top], Reason::Cached);
}

#[test]
fn an_unchanged_node_reuses_its_key_without_hashing_and_an_edit_stops_the_reuse_at_the_edit() {
    let (mut graph, [leaf, ..]) = chain();
    let mut builder = Builder::new(2).unwrap();
    let first = builder.build(&graph).unwrap();
    assert_eq!(first.reused_keys, 0, "nothing to reuse the first time");
    let second = builder.build(&graph).unwrap();
    assert_eq!(
        second.reused_keys,
        graph.len(),
        "no change: every key reused"
    );
    graph.set_params(leaf, &Value { value: 3 }).unwrap();
    let third = builder.build(&graph).unwrap();
    assert_eq!(
        third.reused_keys, 1,
        "only `side` is untouched: `leaf` was edited and its dependents saw a new output"
    );
    let fresh = Builder::new(1).unwrap().build(&graph).unwrap();
    assert_eq!(
        third.outputs, fresh.outputs,
        "reuse never changes the result"
    );
}

fn journal_folder(name: &str) -> std::path::PathBuf {
    let folder =
        std::env::temp_dir().join(format!("atlas-build-graph-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

#[test]
fn a_build_that_was_never_saved_is_recovered_from_its_journal() {
    let (graph, _) = chain();
    let folder = journal_folder("journal");
    let mut builder = Builder::new(2).unwrap();
    builder.journal(&folder).unwrap();
    let first = builder.build(&graph).unwrap();
    drop(builder); // a crash: `save` was never called

    let mut restarted = Builder::new(2).unwrap();
    restarted.load(&folder).unwrap();
    let again = restarted.build(&graph).unwrap();
    assert!(
        again.reasons.iter().all(|r| *r == Reason::Cached),
        "{:?}",
        again.reasons
    );
    assert_eq!(again.outputs, first.outputs);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_journal_cut_in_the_middle_of_a_record_keeps_the_complete_ones() {
    let (graph, _) = chain();
    let folder = journal_folder("torn");
    let mut builder = Builder::new(1).unwrap();
    builder.journal(&folder).unwrap();
    builder.build(&graph).unwrap();
    let log = folder.join("journal.log");
    let good = std::fs::read(&log).unwrap();
    assert!(!good.is_empty());
    for cut in [1, 7, 33, good.len() / 2] {
        std::fs::write(&log, &good[..good.len() - cut]).unwrap();
        let mut restarted = Builder::new(1).unwrap();
        restarted.load(&folder).unwrap();
        let again = restarted.build(&graph).unwrap();
        let ran = again.executed().len();
        assert!(ran >= 1 && ran < graph.len() + 1, "cut {cut}: ran {ran}");
        assert_eq!(
            again.outputs,
            Builder::new(1).unwrap().build(&graph).unwrap().outputs,
            "a torn tail never changes the result (cut {cut})"
        );
    }
    // A flipped byte inside a record is caught by its checksum: the record and what follows are dropped.
    let mut bad = good.clone();
    bad[good.len() / 2] ^= 0x40;
    std::fs::write(&log, &bad).unwrap();
    let mut restarted = Builder::new(1).unwrap();
    restarted.load(&folder).unwrap();
    let again = restarted.build(&graph).unwrap();
    assert_eq!(
        again.outputs,
        Builder::new(1).unwrap().build(&graph).unwrap().outputs
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// Rewrites the first record of a journal after `change` altered its payload, with a checksum
/// that is correct for the altered payload (a record that lies convincingly).
fn forge_first_record(log: &[u8], change: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let size = usize::try_from(u64::from_le_bytes(log[..8].try_into().unwrap())).unwrap();
    let mut payload = log[40..40 + size].to_vec();
    change(&mut payload);
    let mut forged = Vec::new();
    forged.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    forged.extend_from_slice(Hash::of(&payload).as_bytes());
    forged.extend_from_slice(&payload);
    forged.extend_from_slice(&log[40 + size..]);
    forged
}

#[test]
fn a_journal_record_that_fails_its_checksum_or_lies_about_its_output_is_dropped() {
    let (graph, _) = chain();
    let folder = journal_folder("lies");
    let mut builder = Builder::new(1).unwrap();
    builder.journal(&folder).unwrap();
    builder.build(&graph).unwrap();
    let log = folder.join("journal.log");
    let good = std::fs::read(&log).unwrap();
    let want = Builder::new(1).unwrap().build(&graph).unwrap().outputs;
    let nodes_run_after_loading = |bytes: &[u8]| {
        std::fs::write(&log, bytes).unwrap();
        let mut restarted = Builder::new(1).unwrap();
        restarted.load(&folder).unwrap();
        let again = restarted.build(&graph).unwrap();
        assert_eq!(
            again.outputs, want,
            "whatever the journal says, the result is right"
        );
        again.executed().len()
    };
    assert_eq!(
        nodes_run_after_loading(&good),
        0,
        "the intact journal gives everything"
    );
    // A flipped byte in the action key: only the checksum can tell.
    let mut flipped = good.clone();
    flipped[40] ^= 1;
    assert_eq!(
        nodes_run_after_loading(&flipped),
        graph.len(),
        "the first record fails its checksum, so the replay stops and nothing is taken"
    );
    // A record with a correct checksum whose output hash is not the hash of its bytes.
    let lying = forge_first_record(&good, |payload| payload[32] ^= 1);
    assert_eq!(
        nodes_run_after_loading(&lying),
        graph.len(),
        "the output does not match its hash: dropped"
    );
    // A record whose length field disagrees with its bytes.
    let short = forge_first_record(&good, |payload| payload[64] ^= 1);
    assert_eq!(nodes_run_after_loading(&short), graph.len());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn saving_is_a_checkpoint_that_empties_the_journal() {
    let (graph, _) = chain();
    let folder = journal_folder("checkpoint");
    let mut builder = Builder::new(2).unwrap();
    builder.journal(&folder).unwrap();
    builder.build(&graph).unwrap();
    assert!(std::fs::metadata(folder.join("journal.log")).unwrap().len() > 0);
    builder.save(&folder).unwrap();
    assert_eq!(
        std::fs::metadata(folder.join("journal.log")).unwrap().len(),
        0
    );
    let mut restarted = Builder::new(2).unwrap();
    restarted.load(&folder).unwrap();
    let again = restarted.build(&graph).unwrap();
    assert!(again.reasons.iter().all(|r| *r == Reason::Cached));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn only_the_dirty_nodes_and_what_their_changes_reach_are_visited() {
    let (mut graph, [leaf, mid, side, top]) = chain();
    let mut builder = Builder::new(2).unwrap();
    let first = builder.build(&graph).unwrap();
    assert_eq!(
        first.visited,
        graph.len(),
        "the first build looks at everything"
    );
    let quiet = builder.build(&graph).unwrap();
    assert_eq!(
        quiet.visited, 0,
        "nothing was edited: no node is even looked at"
    );
    assert_eq!(quiet.outputs, first.outputs);
    assert!(quiet.reasons.iter().all(|r| *r == Reason::Cached));

    // The change travels leaf -> mid -> top; `side` is never visited.
    graph.set_params(leaf, &Value { value: 3 }).unwrap();
    let report = builder.build(&graph).unwrap();
    assert_eq!(report.visited, 3);
    assert_eq!(report.executed(), vec![leaf, mid, top]);
    assert_eq!(report.reasons[side], Reason::Cached);

    // Same parity as before, so `mid` rebuilds to the same byte and `top` is not even visited.
    graph.set_params(leaf, &Value { value: 5 }).unwrap();
    let cut = builder.build(&graph).unwrap();
    assert_eq!(cut.visited, 2, "leaf and mid; the cutoff stops the walk");
    assert_eq!(
        cut.executed(),
        vec![leaf, mid],
        "mid reran and made the same byte"
    );
    assert_eq!(cut.outputs[top], report.outputs[top]);
}

#[test]
fn a_node_added_after_a_build_is_the_only_one_visited() {
    let (mut graph, [_, _, side, _]) = chain();
    let mut builder = Builder::new(2).unwrap();
    builder.build(&graph).unwrap();
    let extra = graph
        .add(
            "extra",
            1,
            &Value { value: 9 },
            &[side],
            |i: &Inputs<'_>| Ok(i.deps[0].to_vec()),
        )
        .unwrap();
    let report = builder.build(&graph).unwrap();
    assert_eq!(report.visited, 1);
    assert_eq!(report.executed(), vec![extra]);
    assert_eq!(report.reasons[extra], Reason::First);
}

#[test]
fn a_builder_used_with_another_graph_does_not_mix_them_up() {
    let build = |name: &str, graph: &mut Graph| {
        graph
            .add(name, 1, &Value { value: 1 }, &[], move |i: &Inputs<'_>| {
                Ok(i.params.to_vec())
            })
            .unwrap()
    };
    let (mut one, mut two) = (Graph::new(), Graph::new());
    build("a", &mut one);
    build("b", &mut two);
    let mut shared = Builder::new(1).unwrap();
    let first = shared.build(&one).unwrap();
    let second = shared.build(&two).unwrap();
    let alone = Builder::new(1).unwrap().build(&two).unwrap();
    assert_eq!(second.outputs, alone.outputs);
    assert_eq!(first.outputs, second.outputs, "same bytes, different names");
    assert_eq!(
        second.reused_keys, 0,
        "another graph: nothing may be reused by position"
    );
    assert_eq!(second.visited, 1);
}

/// Pure task for random graphs: the output depends on the name, the parameter and the
/// dependencies' outputs, so any wrongly reused or wrongly missed result shows.
fn mix(i: &Inputs<'_>) -> Vec<u8> {
    let mut acc: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in i.params.iter().chain(i.deps.iter().flat_map(|d| d.iter())) {
        acc = (acc ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    // Sometimes forget most of the input, so early cutoff happens in random graphs too.
    if acc.is_multiple_of(3) {
        vec![u8::try_from(acc % 2).unwrap_or(0)]
    } else {
        acc.to_le_bytes().to_vec()
    }
}

/// Builds a graph from a random shape; returns it with the dependencies of every node after
/// normalisation (earlier nodes only, sorted, without repeats).
fn random_graph(shape: &[(Vec<usize>, u32)]) -> (Graph, Vec<Vec<usize>>) {
    let mut graph = Graph::new();
    let mut all_deps = Vec::new();
    for (i, (deps, value)) in shape.iter().enumerate() {
        let mut unique: Vec<usize> = if i == 0 {
            Vec::new()
        } else {
            deps.iter().map(|d| d % i).collect()
        };
        unique.sort_unstable();
        unique.dedup();
        graph
            .add(
                "node",
                1,
                &Value { value: *value },
                &unique,
                |i: &Inputs<'_>| Ok(mix(i)),
            )
            .unwrap();
        all_deps.push(unique);
    }
    (graph, all_deps)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// After any sequence of edits, an incremental build gives exactly the outputs of a clean
    /// build (no stale result), and a node only runs if its own parameters or the output of one
    /// of its direct dependencies changed since the previous build (no needless work: early
    /// cutoff). The thread count changes neither.
    #[test]
    fn incremental_equals_clean_and_never_runs_a_node_without_a_reason(
        shape in proptest::collection::vec((proptest::collection::vec(0usize..40, 0..4), 0u32..4), 1..40),
        rounds in proptest::collection::vec(proptest::collection::vec((0usize..40, 0u32..4), 0..5), 1..6),
        threads in 1usize..5,
    ) {
        let (mut graph, deps) = random_graph(&shape);
        let n = graph.len();
        let mut values: Vec<u32> = shape.iter().map(|(_, v)| *v).collect();
        let mut incremental = Builder::new(threads).unwrap();
        let mut previous_outputs = incremental.build(&graph).unwrap().outputs;
        let mut previous_values = values.clone();
        for edits in rounds {
            for (node, value) in edits {
                let node = node % n;
                values[node] = value;
                graph.set_params(node, &Value { value }).unwrap();
            }
            let report = incremental.build(&graph).unwrap();
            let reference = Builder::new(1).unwrap().build(&graph).unwrap();
            prop_assert_eq!(&report.outputs, &reference.outputs, "incremental equals clean");
            for id in report.executed() {
                let params_changed = values[id] != previous_values[id];
                let dependency_changed = deps[id].iter().any(|&d| report.outputs[d] != previous_outputs[d]);
                prop_assert!(
                    params_changed || dependency_changed,
                    "node {} ran but neither its parameters nor a dependency's output changed ({:?})",
                    id,
                    report.reasons[id]
                );
            }
            previous_outputs = report.outputs;
            previous_values = values.clone();
        }
    }
}
