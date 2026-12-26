//! The tree index (HO-3): its rows equal the rows of the walk it replaced on every Studio test
//! scene and on random trees, its counts and roll-ups are exact, a folded subtree is skipped, a
//! longer query tests only the previous matches, and it is rebuilt on a new revision only, in the
//! buffers of an index before it (HO-9).

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::Severity;
use atlas_history::Hash;
use atlas_project::EntityRow;
use atlas_reflect::Value;

use super::super::row_list::tests::entity_rows;
use super::super::row_list::{icon_of, kind_and_icon, tint_of, Row};
use super::{natural, IndexCache, Node, Shown, TreeIndex};
use crate::panels::hierarchy::view::Sort;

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
                .take_while(|n| n.depth() > node.depth())
                .count();
            assert_eq!(node.descendants(), below, "{scene}: {}", index.id(node));
            assert_eq!(
                node.has_children(),
                below > 0,
                "{scene}: {}",
                index.id(node)
            );
            if let Some(child) = index.first_child(at) {
                assert_eq!(nodes[child].parent(), Some(at));
            }
            if let Some(next) = index.next_sibling(at) {
                assert_eq!(nodes[next].parent(), node.parent());
                assert_eq!(next, at + 1 + node.descendants());
            }
        }
    }
    let index = TreeIndex::build(&awkward(), &BTreeMap::new());
    let world = &index.nodes()[0];
    assert_eq!((index.id(world), world.descendants()), ("ent_world", 3));
    // The cycle and the self-parent are not reached from a root.
    assert_eq!(index.nodes().len(), 6);
}

#[test]
fn folded_subtree_is_skipped() {
    let entities = flat();
    let index = TreeIndex::build(&entities, &BTreeMap::new());
    let first = &index.nodes()[0];
    assert!(first.descendants() > 100, "{}", first.descendants());
    let folded = BTreeSet::from([index.id(first).to_owned()]);
    let visible = index.visible(&folded);
    // The fold jumps from the first root straight to the node after its subtree.
    assert_eq!(visible[0], 0);
    assert_eq!(visible.get(1).copied(), index.next_sibling(0));
    assert_eq!(
        visible.len(),
        index.nodes().len() - first.descendants(),
        "the folded subtree is the only thing left out"
    );
    // A fold of an entity without children changes nothing.
    let leaf = index.nodes().iter().find(|n| !n.has_children()).unwrap();
    let leaf = BTreeSet::from([index.id(leaf).to_owned()]);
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
            .find(|n| index.id(n) == id)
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
    assert!(index.nodes().iter().any(|n| index.name(n) == "Renamed"));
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

/// The ids of `rows` with every stretch of siblings sorted by `by`: a row and the rows under it
/// are the rows up to the next one no deeper.
fn walk(rows: &[Row], by: &dyn Fn(&Row, &Row) -> std::cmp::Ordering, out: &mut Vec<String>) {
    let mut branches: Vec<&[Row]> = Vec::new();
    let mut rest = rows;
    while let Some(first) = rest.first() {
        let under = rest[1..].iter().take_while(|r| r.depth > first.depth);
        let (branch, after) = rest.split_at(1 + under.count());
        branches.push(branch);
        rest = after;
    }
    branches.sort_by(|a, b| by(&a[0], &b[0]));
    for branch in branches {
        out.push(branch[0].id.clone());
        walk(&branch[1..], by, out);
    }
}

/// The ids in the order of a walk that sorts the siblings of every parent.
fn old_order(entities: &[EntityRow], sort: Sort) -> Vec<String> {
    let rows = old_rows(entities, &BTreeSet::new());
    let of = |id: &str| entities.iter().find(|e| e.id == id).expect("an entity");
    let kind = |r: &Row| kind_and_icon(of(&r.id), r.has_children, &atlas_scene::Kinds::new()).0;
    let mut out = Vec::new();
    let by = |a: &Row, b: &Row| match sort {
        Sort::Scene => std::cmp::Ordering::Equal,
        Sort::Name => natural(&a.name.to_lowercase(), &b.name.to_lowercase()),
        Sort::Kind => kind(a).cmp(&kind(b)),
    };
    walk(&rows, &by, &mut out);
    out
}

/// A random edit of a scene, as the panel sees one: a new name, parent, component or entity, or
/// an entity gone.
fn edit(rng: &mut XorShift, entities: &mut Vec<EntityRow>, made: &mut usize) {
    const NAMES: [&str; 8] = [
        "",
        "Crate 2",
        "crate 10",
        "\u{c1}rbol",
        "STRA\u{df}E",
        "\u{39f}\u{394}\u{39f}\u{3a3}",
        "a",
        "Long name of a crate in a zone",
    ]; // lang-ignore
    const PARTS: [&str; 4] = ["Look", "RigidBody", "SpotLight", "Folder"];
    let at = rng.below(entities.len());
    let other = entities
        .get(rng.below(entities.len()))
        .map(|e| e.id.clone());
    match rng.below(5) {
        0 => {
            *made += 1;
            entities.insert(
                at,
                entity(&format!("ent_New{made}"), None, other.as_deref()),
            );
        }
        1 if entities.len() > 3 => drop(entities.remove(at)),
        2 => {
            if let Some(e) = entities.get_mut(at) {
                e.parent = other;
            }
        }
        3 => {
            let channel = |c: &str| (c.to_owned(), Value::Float(rng.below(3) as f64 / 2.0));
            let fields = ["r", "g", "b"].map(channel).to_vec();
            let part = PARTS[rng.below(PARTS.len())];
            if let Some(e) = entities.get_mut(at) {
                e.fields = vec![(part.to_owned(), Value::Struct(fields))];
            }
        }
        _ => {
            let name = NAMES[rng.below(NAMES.len())];
            if let Some(e) = entities.get_mut(at) {
                e.name = (rng.below(4) > 0).then(|| name.to_owned());
            }
        }
    }
}

#[test]
fn a_rebuilt_index_equals_a_new_one() {
    for seed in 1..=6 {
        let mut rng = XorShift(0x51_7CC1_B727_220A ^ seed);
        let (mut entities, mut made) = (random(seed, 40), 0);
        let mut undo: Vec<Vec<EntityRow>> = Vec::new();
        let mut cache = IndexCache::default();
        // The rows on screen hold the index before while the next is built, as the panel's do.
        let (mut screen, mut before) = (Shown::default(), Vec::new());
        for revision in 0..60 {
            if rng.below(5) == 0 && !undo.is_empty() {
                entities = undo.pop().unwrap_or_default();
            } else {
                undo.push(entities.clone());
                edit(&mut rng, &mut entities, &mut made);
            }
            let levels = [Severity::Info, Severity::Warning, Severity::Error];
            let problems: BTreeMap<&str, Severity> = (0..rng.below(4))
                .filter_map(|_| entities.get(rng.below(entities.len())))
                .map(|e| (e.id.as_str(), levels[e.id.len() % 3]))
                .collect();
            let text = Hash::of(b"edits");
            let at = format!("seed {seed}, revision {revision}");
            let index = cache.index(&entities, revision, text, &problems);
            assert_eq!(*index, TreeIndex::build(&entities, &problems), "{at}");
            assert_eq!(screen.to_vec(), before, "{at}: the rows on screen");
            let nodes = index.nodes();
            for (i, node) in nodes.iter().enumerate() {
                let under = &nodes[i..=i + node.descendants()];
                let own = |n: &Node| problems.get(index.id(n)).copied();
                assert_eq!(node.own, own(node), "{at}");
                assert_eq!(node.problem, under.iter().filter_map(own).max(), "{at}");
                assert_eq!(entities[node.entity()].id, index.id(node), "{at}");
                assert_eq!(index.find(index.id(node)), Some(i), "{at}");
            }
            for sort in Sort::ALL {
                cache.sort(sort);
                let shown = cache.rows(&BTreeSet::new(), "");
                assert!(
                    shown.ids().eq(old_order(&entities, sort).iter()),
                    "{at} {sort:?}"
                );
            }
            cache.sort(Sort::Scene);
            let query = QUERIES[rng.below(QUERIES.len())];
            let found = cache.rows(&BTreeSet::new(), query).to_vec();
            assert_eq!(found, old_filtered(&entities, query), "{at}: {query:?}");
            let folds = entities.iter().filter(|_| rng.below(4) == 0);
            let folds: BTreeSet<String> = folds.map(|e| e.id.clone()).collect();
            screen = cache.rows(&folds, "");
            before = old_rows(&entities, &folds);
            assert_eq!(screen.to_vec(), before, "{at}");
        }
    }
}

/// Asserts that `index` is that of a full build in one piece, and that the components of every
/// node are those of its entity.
fn assert_full(
    index: &TreeIndex,
    entities: &[EntityRow],
    problems: &BTreeMap<&str, Severity>,
    at: &str,
) {
    let mut whole = super::build::Build::default();
    whole.piece = usize::MAX;
    let mut full = TreeIndex::default();
    whole.fill(&mut full, entities, problems);
    assert!(*index == full, "{at}: not the index of a full build");
    for node in index.nodes() {
        let e = &entities[node.entity()];
        let held = |(name, value): &(String, Value)| match value {
            Value::Struct(fields) => Some((name.clone(), fields.is_empty())),
            _ => None,
        };
        let want: Vec<(String, bool)> = e.fields.iter().filter_map(held).collect();
        let set = index.sets()[node.set()].components();
        let set: Vec<(String, bool)> = set.map(|(n, empty)| (n.to_owned(), empty)).collect();
        assert_eq!(set, want, "{at}: {}", e.id);
        let look = kind_and_icon(e, node.has_children(), &atlas_scene::Kinds::new());
        assert_eq!((node.kind, node.icon), look, "{at}: {}", e.id);
        assert_eq!(node.tint, tint_of(e, node.icon), "{at}: {}", e.id);
    }
    let counted: usize = index.sets().iter().map(super::ComponentSet::count).sum();
    assert_eq!(counted, entities.len(), "{at}: every entity has one set");
}

#[test]
fn the_index_after_random_edits_equals_a_full_build() {
    // Pieces that end anywhere in a small scene, read by several threads.
    for (seed, piece) in [(1, 1), (2, 3), (3, 7), (4, 16), (5, 40), (6, 41)] {
        let mut rng = XorShift(0x2545_F491_4F6C_DD1D ^ seed);
        let (mut entities, mut made) = (random(seed, 40), 0);
        let mut cache = IndexCache::default();
        cache.build.piece = piece;
        for revision in 0..20 {
            edit(&mut rng, &mut entities, &mut made);
            if rng.below(4) == 0 {
                // A light, whose icon its values decide, and a field that is no component.
                let at = rng.below(entities.len());
                let kind = ["spot", "sun", "point"][rng.below(3)].to_owned();
                let light = Value::Struct(vec![("kind".to_owned(), Value::Str(kind))]);
                entities[at].fields = vec![
                    ("Light".to_owned(), light),
                    ("Folder".to_owned(), Value::Bool(true)),
                ];
                entities[at].fields.truncate(1 + rng.below(2));
            }
            if rng.below(12) == 0 {
                entities.truncate(piece + rng.below(3));
                entities.push(entity("ent_after", None, Some("ent_x0")));
            }
            let problems: BTreeMap<&str, Severity> = (0..rng.below(3))
                .filter_map(|_| entities.get(rng.below(entities.len())))
                .map(|e| (e.id.as_str(), Severity::Warning))
                .collect();
            let index = cache.index(&entities, revision, Hash::of(b"edits"), &problems);
            let at = format!("pieces of {piece}, revision {revision}");
            assert_full(index, &entities, &problems, &at);
        }
        entities.clear();
        let index = cache.index(&entities, 20, Hash::of(b"edits"), &BTreeMap::new());
        assert_full(index, &entities, &BTreeMap::new(), "an empty scene");
        assert!(index.nodes().is_empty());
    }
}

#[test]
fn a_scene_of_many_pieces_equals_a_full_build() {
    let mut entities = random(9, 30_000);
    for (i, e) in entities.iter_mut().enumerate() {
        e.name = (i % 5 != 0).then(|| format!("Crate {i}"));
        let part = ["Look", "RigidBody", "Collider"][i / 4000 % 3];
        e.fields = vec![(part.to_owned(), Value::Struct(Vec::new()))];
    }
    let none = BTreeMap::new();
    assert_full(&TreeIndex::build(&entities, &none), &entities, &none, "new");
}

/// Where every buffer of the cache lies and how much it holds: a buffer asked for again, or grown,
/// changes it.
fn buffers(cache: &IndexCache) -> Vec<(usize, usize)> {
    let index = [&cache.index, &cache.spare].map(|i| {
        [
            (i.nodes.as_ptr() as usize, i.nodes.capacity()),
            (i.steps.as_ptr() as usize, i.steps.capacity()),
            (i.text.as_ptr() as usize, i.text.capacity()),
        ]
    });
    let mut all = index.concat();
    all.extend(cache.build.buffers());
    all.sort_unstable();
    all
}

#[test]
fn build_allocations_do_not_grow_with_the_scene() {
    use crate::profile::scale_flat as f;
    let none = BTreeMap::new();
    let text = Hash::of(b"flat");
    for count in [300, f::SCALES[0]] {
        let mut entities = entity_rows(&f::scene_text(count, f::SEED));
        for (i, e) in entities.iter_mut().enumerate().filter(|(i, _)| i % 3 == 0) {
            e.name = Some(format!("crate {i}"));
        }
        // A new index asks at once for the room of every letter and its lowercase. No name here has a
        // capital: growing for one would end at the same size.
        let letters: usize = entities
            .iter()
            .map(|e| e.id.len() + e.name.as_ref().map_or(0, String::len))
            .sum();
        let index = TreeIndex::build(&entities, &none);
        assert_eq!(index.text.capacity(), 2 * letters, "{count} entities");
        // After the first two, an edit asks for nothing: each buffer stays where it was, while
        // the rows on screen still hold the index before.
        let mut cache = IndexCache::default();
        let mut screen = Shown::default();
        let mut kept = Vec::new();
        for revision in 0..6 {
            entities[7].name = Some(format!("Name {revision}"));
            let _ = cache.index(&entities, revision, text, &none);
            if revision == 1 {
                kept = buffers(&cache);
            } else if revision > 1 {
                assert_eq!(
                    buffers(&cache),
                    kept,
                    "{count} entities, revision {revision}"
                );
            }
            assert!(screen.is_empty() || screen.len() == count);
            screen = cache.rows(&BTreeSet::new(), "");
        }
        assert_eq!(cache.builds, 6);
    }
}

#[test]
fn lowercase_names_share_the_text_when_equal() {
    let names = ["cube 1", "Cube 1", "stra\u{df}e", "\u{c1}rbol", ""]; // lang-ignore
    let mut entities: Vec<EntityRow> = (names.iter().enumerate())
        .map(|(i, n)| entity(&format!("ent_{i}"), Some(n), None))
        .collect();
    entities.push(entity("ent_Big", None, None));
    entities.push(entity("ent_small", None, None));
    let index = TreeIndex::build(&entities, &BTreeMap::new());
    let shared: Vec<(bool, bool)> = (index.nodes().iter())
        .map(|n| (n.name == n.lower_name, n.id == n.lower_id))
        .collect();
    let want = [
        (true, true),
        (false, true),
        (true, true),
        (false, true),
        (true, true),
        (false, false),
        (true, true),
    ];
    assert_eq!(shared, want);
    // A row with no name reads its id for both, and the text holds each once.
    let big = &index.nodes()[5];
    assert_eq!((big.id, big.lower_id), (big.name, big.lower_name));
    assert_eq!(
        index.text,
        "ent_0cube 1ent_1Cube 1cube 1ent_2stra\u{df}eent_3\u{c1}rbol\u{e1}rbolent_4ent_Bigent_bigent_small" // lang-ignore
    );
}

#[test]
fn accented_and_empty_names_keep_their_ranges() {
    // A capital that grows in lowercase, one whose lowercase depends on where the word ends, a
    // mark on its own, wide letters, and no letter at all.
    let names = [
        "",
        "\u{130}stanbul \u{130}",                // lang-ignore
        "\u{39f}\u{394}\u{39f}\u{3a3} \u{3a3}a", // lang-ignore
        "\u{3a3}",                               // lang-ignore
        "",
        "\u{d1}and\u{fa} A\u{301}", // lang-ignore
        "\u{ff21}\u{ff22}c",        // lang-ignore
        "\u{1f4a1} Lamp",           // lang-ignore
        "\u{1e9e}",                 // lang-ignore
        "plain",
    ];
    let mut entities: Vec<EntityRow> = (names.iter().enumerate())
        .map(|(i, n)| entity(&format!("ent_{i}"), Some(n), None))
        .collect();
    entities.push(entity("ent_\u{c9}", None, Some("ent_1"))); // lang-ignore
    let index = TreeIndex::build(&entities, &BTreeMap::new());
    assert_eq!(index.nodes().len(), entities.len());
    for node in index.nodes() {
        let e = &entities[node.entity()];
        let name = e.name.as_deref().unwrap_or(&e.id);
        assert_eq!((index.id(node), index.name(node)), (e.id.as_str(), name));
        assert_eq!(index.lower_name(node), name.to_lowercase(), "{name:?}");
        assert!(index.holds(node, &name.to_lowercase()), "{name:?}");
        assert!(index.holds(node, &e.id.to_lowercase()), "{name:?}");
    }
    let queries = [
        "\u{130}",
        "\u{3c3}",
        "\u{3c2}",
        "\u{f1}",
        "\u{ff41}",
        "ent_\u{e9}",
        "b",
        "L",
    ]; // lang-ignore
    for query in queries {
        let filter = index.filter(query, None);
        assert_eq!(
            index.filter_rows(&filter),
            old_filtered(&entities, query),
            "{query}"
        );
    }
}

#[test]
fn the_first_of_two_entities_with_one_id_holds_the_children() {
    let entities = [
        entity("ent_two", Some("First"), None),
        entity("ent_two", Some("Second"), None),
        entity("ent_under", None, Some("ent_two")),
    ];
    let index = TreeIndex::build(&entities, &BTreeMap::new());
    let rows: Vec<(&str, usize, usize)> = (index.nodes().iter())
        .map(|n| (index.name(n), n.depth(), n.descendants()))
        .collect();
    assert_eq!(
        rows,
        [("First", 0, 1), ("ent_under", 1, 0), ("Second", 0, 0)]
    );
}
