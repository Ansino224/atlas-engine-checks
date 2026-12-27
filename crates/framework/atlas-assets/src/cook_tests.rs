//! Tests of the cook step's mechanics: following references, the unused list, the build
//! manifest, the build products and the refusals. The reachability of a real project (the rules
//! of each document type) is tested in `atlas-project`.

use std::collections::BTreeMap;

use atlas_core::Result;
use atlas_format::{Document, Limits};
use atlas_history::{Hash, Store};
use atlas_jobs::JobSystem;
use proptest::prelude::*;

use crate::testutil::Scratch;
use crate::{
    build_manifest_text, cook, cook_on, parse_build_manifest, reach, reach_products, BuildProducts,
    CookRules, EntryKind, Named, PackManifest, PackReader, Packed, Product, Products, Project,
    ProjectPath, Reached, BUILT_PREFIX,
};

/// Test rules: a document names the strings of its field `files`; a `.mdl` source names one
/// file per line; nothing under `tests/` is content.
struct Rules;

impl CookRules for Rules {
    fn document_files(
        &self,
        _project: &Project,
        _path: &ProjectPath,
        document: &Document,
    ) -> Result<Vec<Named>> {
        let Some(atlas_reflect::Value::List(items)) = document.value.field("files") else {
            return Ok(Vec::new());
        };
        Ok(items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| match item {
                atlas_reflect::Value::Str(text) => Some(Named {
                    place: format!("files[{i}]"),
                    target: text.clone(),
                }),
                _ => None,
            })
            .collect())
    }

    fn source_files(&self, project: &Project, path: &ProjectPath) -> Result<Vec<Named>> {
        if !path.as_str().to_ascii_lowercase().ends_with(".mdl") {
            return Ok(Vec::new());
        }
        let text = project.read(path)?;
        if text.starts_with("broken") {
            return Err(atlas_core::AtlasError::InvalidArgument(
                "the model is broken".to_owned(),
            ));
        }
        Ok(text
            .lines()
            .map(|line| Named {
                place: "(model)".to_owned(),
                target: line.to_owned(),
            })
            .collect())
    }

    fn is_content(&self, path: &ProjectPath) -> bool {
        !path.as_str().starts_with("tests/")
    }
}

fn path(text: &str) -> ProjectPath {
    ProjectPath::new(text).unwrap()
}

fn paths(reached: &Reached) -> Vec<&str> {
    reached.files.keys().map(ProjectPath::as_str).collect()
}

fn codes(reached: &Reached) -> Vec<String> {
    reached
        .problems
        .iter()
        .map(|p| p.code().to_string())
        .collect()
}

fn manifest(entry: &str) -> PackManifest {
    PackManifest {
        engine_version: "0.1.0".to_owned(),
        entry_scene: entry.to_owned(),
        seed: 7,
        tick_rate: 60,
        features: Vec::new(),
    }
}

/// A project whose root `main.atl` extends `base.atl`, names a texture by id, a map by file
/// reference and a model by its `files` field; the model names its buffer.
fn sample(dir: &Scratch) {
    dir.write(
        "base.atl",
        "//! atlas scene 1\n{ files: [\"models/m.mdl\"] }\n",
    );
    dir.write(
        "main.atl",
        "//! atlas scene 1\nextends \"base.atl\"\n{ tex: { ref: \"tex_aaaaa\" }, map: { ref: \"maps/a.atl\" } }\n",
    );
    dir.write("tex/a.atl", "//! atlas texture 1\n{ id: \"tex_aaaaa\" }\n");
    dir.write("maps/a.atl", "//! atlas map 1\n{ size: 3 }\n");
    dir.write("models/m.mdl", "models/m.bin\n");
    dir.write("models/m.bin", "bytes");
    dir.write("other.atl", "//! atlas scene 1\n{ }\n");
    dir.write("pictures/extra.png", "png");
    dir.write("tests/t.atl", "//! atlas scenario 1\n{ }\n");
}

fn reach_sample(dir: &Scratch) -> Reached {
    let project = Project::open(dir.path()).unwrap();
    reach(&project, &["main.atl"], &[&Rules], &Limits::default()).unwrap()
}

#[test]
fn reach_follows_ids_files_and_type_fields_and_resolves_parents_away() {
    let dir = Scratch::new();
    sample(&dir);
    let reached = reach_sample(&dir);
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    assert_eq!(
        paths(&reached),
        [
            "main.atl",
            "maps/a.atl",
            "models/m.bin",
            "models/m.mdl",
            "tex/a.atl"
        ]
    );
    assert_eq!(reached.files[&path("main.atl")], EntryKind::Scene);
    assert_eq!(reached.files[&path("maps/a.atl")], EntryKind::Document);
    assert_eq!(reached.files[&path("models/m.bin")], EntryKind::Other);
    // The parent is read to resolve `main.atl` and is not listed as unused; a test file is not
    // content.
    let unused: Vec<&str> = reached.unused.iter().map(ProjectPath::as_str).collect();
    assert_eq!(unused, ["other.atl", "pictures/extra.png"]);
}

#[test]
fn reach_reports_every_problem_with_its_code_in_a_stable_order() {
    let dir = Scratch::new();
    dir.write(
        "main.atl",
        "//! atlas scene 1\n{ a: { ref: \"tex_zzzzz\" }, b: { ref: \"no/b.png\" }, files: [\"gone.mdl\", \"m.mdl\", \"bad.mdl\", \"../out\"] }\n",
    );
    dir.write("m.mdl", "missing.bin\n");
    dir.write("bad.mdl", "broken\n");
    let reached = reach_sample(&dir);
    assert_eq!(
        codes(&reached),
        [
            "ATL-ASSET-0008",
            "ATL-ASSET-0009",
            "ATL-ASSET-0009",
            "ATL-ASSET-0003",
            "ATL-CORE-0001",
            "ATL-ASSET-0009"
        ],
        "{:?}",
        reached.problems
    );
    let first = reached.problems[2].to_string();
    assert!(
        first.contains("gone.mdl") && first.contains("files[0]"),
        "{first}"
    );
    let last = reached.problems[5].to_string();
    assert!(
        last.contains("missing.bin") && last.contains("m.mdl"),
        "{last}"
    );
}

#[test]
fn a_root_that_cannot_be_read_or_resolved_is_a_problem() {
    let dir = Scratch::new();
    dir.write("main.atl", "//! atlas scene 1\nextends \"none.atl\"\n{ }\n");
    let project = Project::open(dir.path()).unwrap();
    let reached = reach(
        &project,
        &["main.atl", "absent.atl", "absent.bin"],
        &[&Rules],
        &Limits::default(),
    )
    .unwrap();
    assert_eq!(reached.problems.len(), 3, "{:?}", reached.problems);
    assert!(reached.files.is_empty());
}

#[test]
fn two_documents_with_one_id_are_a_problem() {
    let dir = Scratch::new();
    dir.write("main.atl", "//! atlas scene 1\n{ id: \"tex_aaaaa\" }\n");
    dir.write("copy.atl", "//! atlas scene 1\n{ id: \"tex_aaaaa\" }\n");
    let reached = reach_sample(&dir);
    assert_eq!(codes(&reached), ["ATL-ASSET-0001"]);
}

#[test]
fn a_reference_to_an_element_of_the_same_document_needs_no_asset() {
    let dir = Scratch::new();
    dir.write(
        "main.atl",
        "//! atlas scene 1\n{ entities: [ { id: \"ent_aaaaa\" } ], target: { ref: \"ent_aaaaa\" } }\n",
    );
    let reached = reach_sample(&dir);
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    assert_eq!(paths(&reached), ["main.atl"]);
}

#[test]
fn entry_kinds_follow_the_extension() {
    let dir = Scratch::new();
    let files = [
        ("a.as", EntryKind::Script),
        ("a.lua", EntryKind::Script),
        ("a.png", EntryKind::Texture),
        ("a.jpg", EntryKind::Texture),
        ("a.jpeg", EntryKind::Texture),
        ("a.gltf", EntryKind::Mesh),
        ("a.glb", EntryKind::Mesh),
        ("a.wav", EntryKind::Sound),
        ("a.ogg", EntryKind::Sound),
        ("a.qoa", EntryKind::Sound),
        ("a.ttf", EntryKind::Font),
        ("a.otf", EntryKind::Font),
        ("a.PNG", EntryKind::Texture),
        ("a.bin", EntryKind::Other),
        ("noext", EntryKind::Other),
    ];
    let mut list = String::new();
    for (name, _) in files {
        dir.write(name, "x");
        list += &["\"", name, "\", "].concat();
    }
    dir.write(
        "main.atl",
        &format!("//! atlas ui 1\n{{ files: [{list}] }}\n"),
    );
    let reached = reach_sample(&dir);
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    for (name, kind) in files {
        assert_eq!(reached.files[&path(name)], kind, "{name}");
    }
    assert_eq!(reached.files[&path("main.atl")], EntryKind::Document);
}

#[test]
fn cook_refuses_a_reach_with_problems_naming_the_count_and_the_first() {
    let dir = Scratch::new();
    dir.write(
        "main.atl",
        "//! atlas scene 1\n{ files: [\"one.bin\", \"two.bin\"] }\n",
    );
    let reached = reach_sample(&dir);
    let products: BTreeMap<ProjectPath, Vec<u8>> = BTreeMap::new();
    let error = cook(&reached, &products, manifest("main.atl")).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PACK-0007");
    let text = error.to_string();
    assert!(
        text.contains("2 reference(s)") && text.contains("one.bin"),
        "{text}"
    );
}

#[test]
fn cook_writes_every_product_with_its_kind_and_size_and_the_unused_list() {
    let dir = Scratch::new();
    sample(&dir);
    let reached = reach_sample(&dir);
    let products: BTreeMap<ProjectPath, Vec<u8>> = reached
        .files
        .keys()
        .map(|p| (p.clone(), p.as_str().as_bytes().to_vec()))
        .collect();
    let cooked = cook(&reached, &products, manifest("main.atl")).unwrap();
    let reader = PackReader::open("game.atlaspack", &cooked.pack).unwrap();
    for (p, kind, size) in &cooked.entries {
        assert_eq!(reader.entry(p.as_str()), Some(p.as_str().as_bytes()));
        assert_eq!(*kind, reached.files[p]);
        assert_eq!(*size, p.as_str().len() as u64);
    }
    assert_eq!(cooked.entries.len(), 5);
    assert_eq!(cooked.unused, reached.unused);
    assert_eq!(reader.manifest().seed, 7);
}

#[test]
fn cook_without_a_product_is_atl_pack_0008_naming_the_path() {
    let dir = Scratch::new();
    sample(&dir);
    let reached = reach_sample(&dir);
    let mut products: BTreeMap<ProjectPath, Vec<u8>> = reached
        .files
        .keys()
        .map(|p| (p.clone(), Vec::new()))
        .collect();
    products.remove(&path("maps/a.atl"));
    let error = cook(&reached, &products, manifest("main.atl")).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PACK-0008");
    assert!(error.to_string().contains("maps/a.atl"), "{error}");
}

#[test]
fn the_build_manifest_round_trips_sorted() {
    let mut outputs = BTreeMap::new();
    outputs.insert("b.atl".to_owned(), Hash::of(b"b"));
    outputs.insert("a/x.atl".to_owned(), Hash::of(b"a"));
    let text = build_manifest_text(&outputs);
    assert_eq!(
        text,
        format!(
            "atlas-manifest 1\na/x.atl\t{}\nb.atl\t{}\n",
            Hash::of(b"a"),
            Hash::of(b"b")
        )
    );
    let back = parse_build_manifest(&text).unwrap();
    assert_eq!(back.len(), 2);
    assert_eq!(back[&path("a/x.atl")], Hash::of(b"a"));
    assert_eq!(back[&path("b.atl")], Hash::of(b"b"));
    assert!(parse_build_manifest("atlas-manifest 1\n")
        .unwrap()
        .is_empty());
}

#[test]
fn a_build_manifest_that_is_not_what_the_writer_produces_is_atl_pack_0009() {
    let hash = Hash::of(b"a");
    for text in [
        String::new(),
        "atlas-manifest 2\n".to_owned(),
        format!("atlas-manifest 1\na.atl {hash}\n"),
        format!("atlas-manifest 1\na.atl\t{hash}"),
        "atlas-manifest 1\na.atl\tnot-a-hash\n".to_owned(),
        format!("atlas-manifest 1\n../a.atl\t{hash}\n"),
        format!("atlas-manifest 1\nb.atl\t{hash}\na.atl\t{hash}\n"),
        format!("atlas-manifest 1\na.atl\t{hash}\na.atl\t{hash}\n"),
        format!("atlas-manifest 1\na.atl\t{hash}\textra\n"),
    ] {
        let error = parse_build_manifest(&text).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PACK-0009", "{text:?}");
    }
}

proptest! {
    /// Fuzz-lite: any text is a manifest or a coded refusal, never a panic.
    #[test]
    fn parsing_any_build_manifest_never_panics(text in "(atlas-manifest 1\n)?[a-z/.\t0-9\n]{0,80}") {
        if let Err(error) = parse_build_manifest(&text) {
            prop_assert_eq!(error.code().to_string(), "ATL-PACK-0009");
        }
    }
}

/// A build cache outside the project with `documents` built as `BUILT_PREFIX` and the text.
fn build_cache(cache: &Scratch, documents: &[(&str, &str)]) -> std::path::PathBuf {
    let store = Store::open(cache.path().join("cache")).unwrap();
    let mut outputs = BTreeMap::new();
    for (name, text) in documents {
        let hash = store
            .put(format!("{BUILT_PREFIX}{text}").as_bytes())
            .unwrap();
        outputs.insert((*name).to_owned(), hash);
    }
    let manifest = cache.path().join("manifest.txt");
    std::fs::write(&manifest, build_manifest_text(&outputs)).unwrap();
    manifest
}

#[test]
fn build_products_give_built_documents_and_source_files_as_they_are() {
    let dir = Scratch::new();
    dir.write("main.atl", "//! atlas scene 1\n{ source: true }\n");
    dir.write("other.atl", "//! atlas scene 1\n{ }\n");
    dir.write("a.png", "png bytes");
    let cache = Scratch::new();
    let manifest = build_cache(&cache, &[("main.atl", "built text")]);
    let project = Project::open(dir.path()).unwrap();
    let products = BuildProducts::open(&project, &cache.path().join("cache"), &manifest).unwrap();
    assert_eq!(
        products.product(&path("main.atl")).unwrap(),
        Some(b"built text".to_vec())
    );
    assert_eq!(products.product(&path("other.atl")).unwrap(), None);
    assert_eq!(
        products.product(&path("a.png")).unwrap(),
        Some(b"png bytes".to_vec())
    );
}

#[test]
fn a_missing_build_manifest_means_nothing_is_built_and_nothing_is_created() {
    let dir = Scratch::new();
    dir.write("main.atl", "//! atlas scene 1\n{ }\n");
    let cache = Scratch::new();
    let project = Project::open(dir.path()).unwrap();
    let folder = cache.path().join("cache");
    let products =
        BuildProducts::open(&project, &folder, &cache.path().join("manifest.txt")).unwrap();
    assert_eq!(products.product(&path("main.atl")).unwrap(), None);
    assert!(!folder.exists(), "opening created the cache folder");
}

#[test]
fn a_damaged_or_foreign_product_is_a_coded_error() {
    let dir = Scratch::new();
    dir.write("a.atl", "//! atlas scene 1\n{ }\n");
    dir.write("b.atl", "//! atlas scene 1\n{ }\n");
    let cache = Scratch::new();
    let folder = cache.path().join("cache");
    let store = Store::open(&folder).unwrap();
    let foreign = store.put(b"error\nthe document failed").unwrap();
    let mut outputs = BTreeMap::new();
    outputs.insert("a.atl".to_owned(), foreign);
    outputs.insert("b.atl".to_owned(), Hash::of(b"never stored"));
    let manifest = cache.path().join("manifest.txt");
    std::fs::write(&manifest, build_manifest_text(&outputs)).unwrap();
    let project = Project::open(dir.path()).unwrap();
    let products = BuildProducts::open(&project, &folder, &manifest).unwrap();
    let error = products.product(&path("a.atl")).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PACK-0009");
    assert!(error.to_string().contains("a.atl"), "{error}");
    let error = products.product(&path("b.atl")).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-HIST-0001");
}

#[test]
fn a_bad_build_manifest_file_is_refused_when_opened() {
    let dir = Scratch::new();
    let cache = Scratch::new();
    let manifest = cache.path().join("manifest.txt");
    std::fs::write(&manifest, "not a manifest").unwrap();
    let project = Project::open(dir.path()).unwrap();
    let error = BuildProducts::open(&project, &cache.path().join("cache"), &manifest).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PACK-0009");
}

/// Models are their product, `.pic` files their picture, `.skel` files left out, the rest is
/// packed as it is.
fn reach_with_products(dir: &Scratch) -> Reached {
    let packed = |named: &Named| match named.target.rsplit('.').next() {
        Some("mdl") => Packed::Product(EntryKind::Model),
        Some("pic") => Packed::Product(EntryKind::Picture),
        Some("skel") => Packed::LeftOut,
        _ => Packed::AsIs,
    };
    let project = Project::open(dir.path()).unwrap();
    let roots = ["main.atl"];
    reach_products(&project, &roots, &[&Rules], &Limits::default(), &packed).unwrap()
}

/// Two scenes' worth of products: a model with its buffer, a picture also named as a file, a
/// skeleton that is left out, and a model nothing names.
fn products_sample(dir: &Scratch) {
    dir.write(
        "main.atl",
        "//! atlas scene 1\n{ files: [\"m.mdl\", \"a.pic\", \"s.skel\", \"f.bin\"], more: { ref: \"b.atl\" }, file: { ref: \"a.pic\" } }\n",
    );
    dir.write(
        "b.atl",
        "//! atlas map 1\n{ files: [\"m.mdl\", \"n.mdl\"] }\n",
    );
    dir.write("m.mdl", "m.bin\nshared.bin\n");
    dir.write("n.mdl", "shared.bin\n");
    dir.write("other.mdl", "other.bin\n");
    for file in [
        "a.pic",
        "s.skel",
        "f.bin",
        "m.bin",
        "shared.bin",
        "other.bin",
    ] {
        dir.write(file, "x");
    }
}

#[test]
fn a_reached_product_takes_the_place_of_its_source_and_of_what_it_reads() {
    let dir = Scratch::new();
    products_sample(&dir);
    let reached = reach_with_products(&dir);
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    assert_eq!(paths(&reached), ["a.pic", "b.atl", "f.bin", "main.atl"]);
    let products: Vec<(&str, &str, EntryKind, &str)> = reached
        .products
        .iter()
        .map(|(entry, p)| (entry.as_str(), p.source.as_str(), p.kind, p.reason.as_str()))
        .collect();
    assert_eq!(
        products,
        [
            (
                "a.pic.picture",
                "a.pic",
                EntryKind::Picture,
                "main.atl files[1]"
            ),
            (
                "m.mdl.model",
                "m.mdl",
                EntryKind::Model,
                "main.atl files[0]"
            ),
            ("n.mdl.model", "n.mdl", EntryKind::Model, "b.atl files[1]"),
        ]
    );
    let unused: Vec<&str> = reached.unused.iter().map(ProjectPath::as_str).collect();
    assert_eq!(unused, ["other.bin", "other.mdl"]);
}

#[test]
fn a_product_whose_source_is_missing_or_broken_is_a_problem() {
    let dir = Scratch::new();
    dir.write(
        "main.atl",
        "//! atlas scene 1\n{ files: [\"gone.mdl\", \"bad.mdl\", \"m.mdl\", \"../x.mdl\", \"gone.skel\"] }\n",
    );
    dir.write("bad.mdl", "broken\n");
    dir.write("m.mdl", "missing.bin\n");
    let reached = reach_with_products(&dir);
    assert_eq!(
        codes(&reached),
        [
            "ATL-ASSET-0009",
            "ATL-ASSET-0003",
            "ATL-ASSET-0009",
            "ATL-CORE-0001",
            "ATL-ASSET-0009"
        ],
        "{:?}",
        reached.problems
    );
}

#[test]
fn cook_packs_each_product_at_its_own_path_on_any_number_of_threads() {
    let dir = Scratch::new();
    products_sample(&dir);
    let reached = reach_with_products(&dir);
    let all: BTreeMap<ProjectPath, Vec<u8>> = reached
        .files
        .keys()
        .chain(reached.products.keys())
        .map(|p| (p.clone(), p.as_str().as_bytes().to_vec()))
        .collect();
    let one = cook(&reached, &all, manifest("main.atl")).unwrap();
    for threads in [1, 4] {
        let jobs = JobSystem::new(threads).unwrap();
        let cooked = cook_on(&reached, &all, manifest("main.atl"), &jobs).unwrap();
        assert_eq!(cooked.pack, one.pack, "{threads} threads");
        assert_eq!(cooked.entries, one.entries);
    }
    let reader = PackReader::open("game.atlaspack", &one.pack).unwrap();
    let kinds: Vec<(&str, EntryKind)> = reader
        .entries()
        .filter(|e| e.path != "manifest.atl")
        .map(|e| (e.path.as_str(), e.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("a.pic", EntryKind::Other),
            ("a.pic.picture", EntryKind::Picture),
            ("b.atl", EntryKind::Document),
            ("f.bin", EntryKind::Other),
            ("m.mdl.model", EntryKind::Model),
            ("main.atl", EntryKind::Scene),
            ("n.mdl.model", EntryKind::Model),
        ]
    );
    let listed: Vec<&str> = one.entries.iter().map(|e| e.0.as_str()).collect();
    let packed: Vec<&str> = kinds.iter().map(|k| k.0).collect();
    assert_eq!(listed, packed, "by path");
    assert_eq!(reader.entry("m.mdl.model"), Some(&b"m.mdl.model"[..]));
    // No product: the first in path order is named, whatever the threads.
    let mut few = all;
    few.remove(&path("m.mdl.model"));
    few.remove(&path("n.mdl.model"));
    let jobs = JobSystem::new(4).unwrap();
    let error = cook_on(&reached, &few, manifest("main.atl"), &jobs).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PACK-0008");
    assert!(error.to_string().contains("`m.mdl`"), "{error}");
}

#[test]
fn a_build_cache_has_no_imported_product() {
    let dir = Scratch::new();
    dir.write("m.mdl", "");
    let project = Project::open(dir.path()).unwrap();
    let none = dir.path().join("none");
    let products = BuildProducts::open(&project, &none, &none).unwrap();
    let wanted = Product {
        source: path("m.mdl"),
        kind: EntryKind::Model,
        reason: String::new(),
    };
    let found = products.imported(&path("m.mdl.model"), &wanted).unwrap();
    assert_eq!(found, None);
}

/// A sound is its product whether a field, a reference or a root names it.
#[test]
fn a_sound_is_a_product_however_it_is_named() {
    let dir = Scratch::new();
    dir.write(
        "main.atl",
        "//! atlas scene 1\n{ files: [\"a.wav\"], sound: { ref: \"b.wav\" }, other: { ref: \"b.pic\" } }\n",
    );
    for file in ["a.wav", "b.wav", "c.wav", "d.wav", "b.pic", "c.pic"] {
        dir.write(file, "x");
    }
    let packed = |named: &Named| match named.target.rsplit('.').next() {
        Some("wav") => Packed::Product(EntryKind::CookedSound),
        Some("pic") => Packed::Product(EntryKind::Picture),
        _ => Packed::AsIs,
    };
    let project = Project::open(dir.path()).unwrap();
    let roots = ["main.atl", "c.wav", "c.pic", "gone.wav"];
    let limits = Limits::default();
    let reached = reach_products(&project, &roots, &[&Rules], &limits, &packed).unwrap();
    assert_eq!(paths(&reached), ["b.pic", "c.pic", "main.atl"]);
    let products: Vec<(&str, &str)> = reached
        .products
        .iter()
        .map(|(entry, p)| (entry.as_str(), p.reason.as_str()))
        .collect();
    assert_eq!(
        products,
        [
            ("a.wav.sound", "main.atl files[0]"),
            ("b.wav.sound", "main.atl sound"),
            ("c.wav.sound", "c.wav as a root"),
        ]
    );
    assert_eq!(codes(&reached), ["ATL-ASSET-0009"]);
    let unused: Vec<&str> = reached.unused.iter().map(ProjectPath::as_str).collect();
    assert_eq!(unused, ["d.wav"]);
}

/// What a packed source names (a script's literals, L-assets-16) is packed as `packed` says: a
/// sound only a script plays is its product.
#[test]
fn what_a_packed_source_names_is_packed_as_the_caller_says() {
    let dir = Scratch::new();
    dir.write("s.mdl", "a.wav\nx.pic\nf.bin");
    for file in ["a.wav", "x.pic", "f.bin"] {
        dir.write(file, "x");
    }
    let packed = |named: &Named| match named.target.rsplit('.').next() {
        Some("wav") => Packed::Product(EntryKind::CookedSound),
        Some("pic") => Packed::Product(EntryKind::Picture),
        _ => Packed::AsIs,
    };
    let project = Project::open(dir.path()).unwrap();
    let limits = Limits::default();
    let reached = reach_products(&project, &["s.mdl"], &[&Rules], &limits, &packed).unwrap();
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    assert_eq!(paths(&reached), ["f.bin", "s.mdl"]);
    let products: Vec<(&str, &str)> = reached
        .products
        .iter()
        .map(|(entry, p)| (entry.as_str(), p.reason.as_str()))
        .collect();
    assert_eq!(
        products,
        [
            ("a.wav.sound", "s.mdl (model)"),
            ("x.pic.picture", "s.mdl (model)"),
        ]
    );
    assert!(reached.unused.is_empty(), "{:?}", reached.unused);
}
