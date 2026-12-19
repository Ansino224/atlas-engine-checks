//! The tree index (HO-3): its rows equal the rows of the walk it replaced on every Studio test
//! scene and on random trees, its counts and roll-ups are exact, a folded subtree is skipped, a
//! longer query tests only the previous matches, and it is rebuilt on a new revision only.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::Severity;
use atlas_history::Hash;
use atlas_project::EntityRow;
use atlas_reflect::Value;

use super::super::row_list::tests::entity_rows;
use super::super::row_list::{icon_of, tint_of, Row};
use super::{IndexCache, TreeIndex};

/// The rows before the index (the walk of every entity after each change), kept as the oracle.
fn old_rows(entities: &[EntityRow], collapsed: &BTreeSet<String>) -> Vec<Row> {
    let ids: BTreeSet<&str> = entities.iter().map(|e| e.id.as_str()).collect();
    let mut children: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let mut roots = Vec::new();
    for (i, e) in entities.iter().enumerate() {
        match e.parent.as_deref().filter(|p| ids.contains(p)) {
            Some(p) => children.entry(p).or_default().push(i),
            None => roots.push(i),
        }
    }
    let mut out = Vec::with_capacity(entities.len());
    let mut stack: Vec<(usize, usize)> = roots.into_iter().rev().map(|i| (i, 0)).collect();
    while let Some((i, depth)) = stack.pop() {
        let e = &entities[i];
        let kids = children.get(e.id.as_str());
        let expanded = !collapsed.contains(&e.id);
        let icon = icon_of(e, kids.is_some());
        out.push(Row {
            id: e.id.clone(),
            name: e.name.clone().unwrap_or_else(|| e.id.clone()),
            depth,
            has_children: kids.is_some(),
            expanded,
            icon,
            tint: tint_of(e, icon),
        });
        if let (Some(kids), true) = (kids, expanded) {
            stack.extend(kids.iter().rev().map(|k| (*k, depth + 1)));
        }
    }
    out
}

/// The filter before the index, kept as the oracle.
fn old_filtered(entities: &[EntityRow], query: &str) -> Vec<Row> {
    let all = old_rows(entities, &BTreeSet::new());
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return all;
    }
    let parent: BTreeMap<&str, &str> = entities
        .iter()
        .filter_map(|e| Some((e.id.as_str(), e.parent.as_deref()?)))
        .collect();
    let mut keep: BTreeSet<String> = BTreeSet::new();
    for row in &all {
        if !(row.name.to_lowercase().contains(&query) || row.id.to_lowercase().contains(&query)) {
            continue;
        }
        let mut at = Some(row.id.as_str());
        while let Some(id) = at.filter(|id| keep.insert((*id).to_owned())) {
            at = parent.get(id).copied();
        }
    }
    all.into_iter().filter(|r| keep.contains(&r.id)).collect()
}

fn entity(id: &str, name: Option<&str>, parent: Option<&str>) -> EntityRow {
    EntityRow {
        id: id.to_owned(),
        name: name.map(str::to_owned),
        parent: parent.map(str::to_owned),
        fields: Vec::new(),
    }
}

/// A scene of the awkward cases: a missing parent (a root), a parent cycle and an entity that is
/// its own parent (neither shown), names in mixed case, a group with no field (a folder).
fn awkward() -> Vec<EntityRow> {
    let mut cube = entity("ent_cube", Some("Red Cube"), Some("ent_world"));
    let look = Value::Struct(vec![
        ("r".to_owned(), Value::Float(0.9)),
        ("g".to_owned(), Value::Float(0.1)),
        ("b".to_owned(), Value::Float(0.1)),
    ]);
    cube.fields = vec![("Look".to_owned(), look)];
    vec![
        entity("ent_world", Some("World"), None),
        cube,
        entity("ent_lost", None, Some("ent_gone")),
        entity("ent_loopa", Some("Loop A"), Some("ent_loopb")),
        entity("ent_loopb", Some("Loop B"), Some("ent_loopa")),
        entity("ent_self", None, Some("ent_self")),
        entity("ent_deep", Some("Deep"), Some("ent_cube")),
        entity("ent_deeper", Some("DEEPER"), Some("ent_deep")),
        entity("ent_last", Some("last"), None),
    ]
}

/// The flat generated scene of 1 000 entities the scale steps start from.
fn flat() -> Vec<EntityRow> {
    use crate::profile::scale_flat as f;
    entity_rows(&f::scene_text(f::SCALES[0], f::SEED))
}

/// The feature lab, the scene the hierarchy rows were made against.
fn lab() -> Vec<EntityRow> {
    entity_rows(include_str!(
        "../../../../../samples/feature-lab/scenes/lab.atl"
    ))
}

/// A seeded generator of the own kind (no dependency).
struct XorShift(u64);

impl XorShift {
    fn below(&mut self, n: usize) -> usize {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x % n.max(1) as u64) as usize
    }
}

/// A random tree of `n` entities: parents earlier or later in the file, some missing, some
/// names, now and then a cycle.
fn random(seed: u64, n: usize) -> Vec<EntityRow> {
    let mut rng = XorShift(0x9E37_79B9_7F4A_7C15 ^ seed);
    (0..n)
        .map(|i| {
            let parent = match rng.below(6) {
                0 => None,
                1 => Some(format!("ent_x{}", rng.below(n + 3))),
                _ => Some(format!("ent_x{}", rng.below(i.max(1)))),
            };
            let name = (rng.below(2) == 0).then(|| format!("Name{}", rng.below(40)));
            entity(&format!("ent_x{i}"), name.as_deref(), parent.as_deref())
        })
        .collect()
}

/// The sets of folds to compare under: none, each parent alone, every parent.
fn folds(entities: &[EntityRow]) -> Vec<BTreeSet<String>> {
    let parents: BTreeSet<String> = entities.iter().filter_map(|e| e.parent.clone()).collect();
    let mut out = vec![BTreeSet::new(), parents.clone()];
    out.extend(parents.into_iter().take(40).map(|p| BTreeSet::from([p])));
    out
}

const QUERIES: [&str; 9] = [
    "", "e", "ent_", "deep", "DEEP", " loop ", "1", "12", "nothing",
]; // fixed: test queries

fn assert_same(entities: &[EntityRow], scene: &str) {
    let index = TreeIndex::build(entities, &BTreeMap::new());
    // The panel's list reads the same index through its cache.
    let mut cache = IndexCache::default();
    let _ = cache.index(entities, 0, Hash::of(scene.as_bytes()), &BTreeMap::new());
    for collapsed in folds(entities) {
        let old = old_rows(entities, &collapsed);
        assert_eq!(
            index.rows(&collapsed),
            old,
            "{scene}: rows with {collapsed:?} folded"
        );
        let shown = cache.rows(&collapsed, "");
        assert_eq!(
            shown.to_vec(),
            old,
            "{scene}: shown with {collapsed:?} folded"
        );
        assert!(shown.ids().eq(old.iter().map(|r| r.id.as_str())));
    }
    for query in QUERIES {
        let filter = index.filter(query, None);
        let old = old_filtered(entities, query);
        assert_eq!(index.filter_rows(&filter), old, "{scene}: filter {query:?}");
        let shown = cache.rows(&BTreeSet::new(), query).to_vec();
        assert_eq!(shown, old, "{scene}: shown filter {query:?}");
    }
    // The public functions read the index too.
    assert_eq!(
        super::super::rows(entities, &BTreeSet::new()),
        old_rows(entities, &BTreeSet::new())
    );
    assert_eq!(
        super::super::filtered(entities, "1"),
        old_filtered(entities, "1")
    );
}

#[test]
fn index_rows_equal_the_old_rows() {
    assert_same(&lab(), "feature lab");
    assert_same(&flat(), "flat 1000");
    assert_same(&awkward(), "awkward");
    assert_same(&[], "empty");
    for seed in 1..=24 {
        assert_same(&random(seed, 60), &format!("random seed {seed}"));
    }
}

#[test]
fn descendant_counts_are_exact() {
    for (scene, entities) in [("flat", flat()), ("lab", lab()), ("random", random(7, 200))] {
        let index = TreeIndex::build(&entities, &BTreeMap::new());
        let nodes = index.nodes();
        for (at, node) in nodes.iter().enumerate() {
            // Every node after it at a greater depth, up to the first that is not, is below it.
            let below = nodes[at + 1..]
                .iter()
                .take_while(|n| n.depth > node.depth)
                .count();
            assert_eq!(node.descendants, below, "{scene}: {}", node.row.id);
            assert_eq!(node.row.has_children, below > 0, "{scene}: {}", node.row.id);
            if let Some(child) = index.first_child(at) {
                assert_eq!(nodes[child].parent, Some(at));
            }
            if let Some(next) = index.next_sibling(at) {
                assert_eq!(nodes[next].parent, node.parent);
                assert_eq!(next, at + 1 + node.descendants);
            }
        }
    }
    let index = TreeIndex::build(&awkward(), &BTreeMap::new());
    let world = &index.nodes()[0];
    assert_eq!((world.row.id.as_str(), world.descendants), ("ent_world", 3));
    // The cycle and the self-parent are not reached from a root.
    assert_eq!(index.nodes().len(), 6);
}

#[test]
fn folded_subtree_is_skipped() {
    let entities = flat();
    let index = TreeIndex::build(&entities, &BTreeMap::new());
    let first = &index.nodes()[0];
    assert!(first.descendants > 100, "{}", first.descendants);
    let folded = BTreeSet::from([first.row.id.clone()]);
    let visible = index.visible(&folded);
    // The fold jumps from the first root straight to the node after its subtree.
    assert_eq!(visible[0], 0);
    assert_eq!(visible.get(1).copied(), index.next_sibling(0));
    assert_eq!(
        visible.len(),
        index.nodes().len() - first.descendants,
        "the folded subtree is the only thing left out"
    );
    // A fold of an entity without children changes nothing.
    let leaf = index.nodes().iter().find(|n| !n.row.has_children).unwrap();
    let leaf = BTreeSet::from([leaf.row.id.clone()]);
    assert_eq!(index.visible(&leaf).len(), index.nodes().len());
}

#[test]
fn problem_rolls_up_to_every_ancestor() {
    let entities = awkward();
    let problems = BTreeMap::from([
        ("ent_deeper", Severity::Warning),
        ("ent_cube", Severity::Info),
        ("ent_last", Severity::Error),
        ("ent_world", Severity::Error),
    ]);
    let index = TreeIndex::build(&entities, &problems);
    let of = |id: &str| {
        index
            .nodes()
            .iter()
            .find(|n| n.row.id == id)
            .map(|n| n.problem)
            .unwrap()
    };
    // The warning of the deepest entity reaches every ancestor; the worse level wins.
    assert_eq!(of("ent_deeper"), Some(Severity::Warning));
    assert_eq!(of("ent_deep"), Some(Severity::Warning));
    assert_eq!(of("ent_cube"), Some(Severity::Warning));
    // A parent's own worse problem stays: the warning under it does not replace its error.
    assert_eq!(of("ent_world"), Some(Severity::Error));
    // A sibling root keeps its own; an entity without problems has none.
    assert_eq!(of("ent_last"), Some(Severity::Error));
    assert_eq!(of("ent_lost"), None);
}

#[test]
fn extended_query_tests_only_previous_matches() {
    let entities = flat();
    let index = TreeIndex::build(&entities, &BTreeMap::new());
    let first = index.filter("4", None);
    assert_eq!(
        first.tested,
        index.nodes().len(),
        "a new query tests every node"
    );
    let second = index.filter("42", Some(&first));
    assert_eq!(
        second.tested,
        first.matches.len(),
        "a longer query tests the matches"
    );
    assert!(second.matches.len() < first.matches.len());
    assert_eq!(index.filter_rows(&second), old_filtered(&entities, "42"));
    // A query that does not hold the old one starts again.
    let other = index.filter("7", Some(&second));
    assert_eq!(other.tested, index.nodes().len());
    assert_eq!(index.filter_rows(&other), old_filtered(&entities, "7"));
    // The cache narrows the same way as the person types.
    let mut cache = IndexCache::default();
    let _ = cache.index(&entities, 0, Hash::of(b"flat"), &BTreeMap::new());
    let typed = cache.rows(&BTreeSet::new(), "4").to_vec();
    assert_eq!(typed, old_filtered(&entities, "4"));
    let narrowed = cache.rows(&BTreeSet::new(), "42").to_vec();
    assert_eq!(narrowed, old_filtered(&entities, "42"));
    assert_eq!(cache.last_filter().unwrap().tested, first.matches.len());
}

#[test]
fn index_is_rebuilt_on_a_new_revision_only() {
    let entities = awkward();
    let text = Hash::of(b"awkward");
    let none = BTreeMap::new();
    let mut cache = IndexCache::default();
    let _ = cache.index(&entities, 0, text, &none);
    let _ = cache.index(&entities, 0, text, &none);
    assert_eq!(cache.builds, 1, "the same revision reads the kept index");
    let renamed: Vec<EntityRow> = entities
        .iter()
        .map(|e| {
            let mut e = e.clone();
            if e.id == "ent_last" {
                e.name = Some("Renamed".to_owned());
            }
            e
        })
        .collect();
    let index = cache.index(&renamed, 1, text, &none);
    assert!(index.nodes().iter().any(|n| n.row.name == "Renamed"));
    assert_eq!(cache.builds, 2, "a new revision builds it again");
    // Another scene at the same revision is told apart by its text.
    let _ = cache.index(&entities, 1, Hash::of(b"other"), &none);
    assert_eq!(cache.builds, 3);
    // A new problem builds it again; the same problems do not.
    let warn = BTreeMap::from([("ent_cube", Severity::Warning)]);
    let _ = cache.index(&entities, 1, Hash::of(b"other"), &warn);
    let _ = cache.index(&entities, 1, Hash::of(b"other"), &warn);
    assert_eq!(cache.builds, 4);
    // A filter kept from the old index is dropped with it.
    let _ = cache.rows(&BTreeSet::new(), "ent");
    let _ = cache.index(&entities, 2, Hash::of(b"other"), &warn);
    assert!(cache.last_filter().is_none());
}
