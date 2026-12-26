//! Tests of the cook step over a project (EX-2): what the manifest, the settings and every
//! document type reach, the unused list, the refusal before anything is written, determinism and
//! the products of the build cache. Written before the code.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use atlas_assets::{
    build_manifest_text, cook, reach, BuildProducts, CookRules, Cooked, Named, PackManifest,
    PackReader, Project, ProjectPath, Reached, BUILT_PREFIX,
};
use atlas_format::{parse, Limits};
use atlas_history::Store;
use atlas_reflect::Describe;

use crate::testutil::Scratch;
use crate::{Manifest, ProjectRules, MANIFEST_FILE, SCENE_FILE_FIELDS, SCENE_LIST_FILE_FIELDS};

fn write(dir: &Path, relative: &str, text: &str) {
    let full = dir.join(relative);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, text).unwrap();
}

const SCENE: &str = r#"//! atlas scene 1
{ entities: [
  { id: "ent_hero1",
    Mesh: { path: "models/hero.gltf", texture: "", color: [] },
    Animator: { skeleton: "models/hero.gltf", clip: "Walk", speed: 1.0, time: 0.0, playing: true, looping: true, pose_hash: 0 } },
  { id: "ent_door1", AudioSource: { sound: "sounds/door.wav", volume: 1.0 } },
  { id: "ent_hud01", UiScreen: { document: "ui/hud.atl", visible: true } },
  { id: "ent_box01", Mesh: { path: "models/box.gltf", texture: "textures/box.png", color: [] } },
] }
"#;

const HUD: &str = r#"//! atlas ui 1
{ name: "hud", theme: { font: "fonts/ui.ttf" },
  elements: [ { kind: "panel", key: "top", children: [ { kind: "image", key: "logo", image: "ui/logo.png" } ] } ] }
"#;

/// The sample project: a manifest, settings that list two scripts and name the input map, a
/// scene whose components name models, a sound and a screen, the screen's font and picture, and
/// files nothing reaches.
fn sample(dir: &Path) {
    let manifest = Manifest::new("demo").unwrap();
    write(dir, MANIFEST_FILE, &manifest.to_text().unwrap());
    write(
        dir,
        "settings.atl",
        "//! atlas settings 1\n{ scripts: { files: [\"scripts/mover.as\", \"scripts/spin.lua\"] }, input: { map: \"controls.atl\" } }\n",
    );
    write(dir, "controls.atl", "//! atlas input 1\n{ contexts: [] }\n");
    write(dir, "scenes/main.atl", SCENE);
    write(dir, "ui/hud.atl", HUD);
    for (file, text) in [
        ("models/hero.gltf", "hero model"),
        ("models/box.gltf", "box model"),
        ("textures/box.png", "box picture"),
        ("sounds/door.wav", "door sound"),
        ("fonts/ui.ttf", "font"),
        ("ui/logo.png", "logo"),
        ("scripts/mover.as", "void tick() {}"),
        ("scripts/spin.lua", "-- spin"),
        // Nothing reaches these.
        ("scenes/old.atl", "//! atlas scene 1\n{ entities: [] }\n"),
        ("sounds/unused.wav", "unused sound"),
        ("scripts/extra.as", "void other() {}"),
        ("textures/unused.png", "unused picture"),
        // These are not content.
        (
            "tests/example.scenario.atl",
            "//! atlas scenario 1\n{ steps: [] }\n",
        ),
        ("Cargo.toml", "[package]"),
        ("src/main.rs", "fn main() {}"),
        (".gitignore", "target"),
    ] {
        write(dir, file, text);
    }
}

const REACHED: [&str; 13] = [
    "controls.atl",
    "fonts/ui.ttf",
    "models/box.gltf",
    "models/hero.gltf",
    "project.atl",
    "scenes/main.atl",
    "scripts/mover.as",
    "scripts/spin.lua",
    "settings.atl",
    "sounds/door.wav",
    "textures/box.png",
    "ui/hud.atl",
    "ui/logo.png",
];

fn reach_project(dir: &Path) -> Reached {
    let project = Project::open(dir).unwrap();
    reach(
        &project,
        &[MANIFEST_FILE],
        &[&ProjectRules],
        &Limits::default(),
    )
    .unwrap()
}

/// What `atlas build` leaves for `dir`, in a cache folder outside it: every document built as
/// its text, except `skip`; `change` replaces the built text of one document.
fn build(dir: &Path, cache: &Path, skip: &[&str], change: Option<(&str, &str)>) -> PathBuf {
    let store = Store::open(cache.join("cache")).unwrap();
    let project = Project::open(dir).unwrap();
    let mut outputs = BTreeMap::new();
    for path in project.list_documents().unwrap().documents {
        if skip.contains(&path.as_str()) {
            continue;
        }
        let text = match change {
            Some((name, text)) if name == path.as_str() => text.to_owned(),
            _ => project.read(&path).unwrap(),
        };
        let hash = store
            .put(format!("{BUILT_PREFIX}{text}").as_bytes())
            .unwrap();
        outputs.insert(path.as_str().to_owned(), hash);
    }
    let manifest = cache.join("manifest.txt");
    std::fs::write(&manifest, build_manifest_text(&outputs)).unwrap();
    manifest
}

fn pack_manifest() -> PackManifest {
    PackManifest {
        engine_version: "0.1.0".to_owned(),
        entry_scene: "scenes/main.atl".to_owned(),
        seed: 1,
        tick_rate: 60,
        features: Vec::new(),
    }
}

fn cook_project(dir: &Path, cache: &Path) -> atlas_core::Result<Cooked> {
    let manifest = build(dir, cache, &[], None);
    let project = Project::open(dir).unwrap();
    let reached = reach_project(dir);
    let products = BuildProducts::open(&project, &cache.join("cache"), &manifest)?;
    cook(&reached, &products, pack_manifest())
}

/// Every file under `dir` with its bytes.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                out.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    out
}

fn texts(list: &[ProjectPath]) -> Vec<&str> {
    list.iter().map(ProjectPath::as_str).collect()
}

#[test]
fn cook_includes_only_reached_assets() {
    let dir = Scratch::new();
    let cache = Scratch::new();
    sample(dir.path());
    let reached = reach_project(dir.path());
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    let keys: Vec<&str> = reached.files.keys().map(ProjectPath::as_str).collect();
    assert_eq!(keys, REACHED);
    let cooked = cook_project(dir.path(), cache.path()).unwrap();
    let reader = PackReader::open("demo.atlaspack", &cooked.pack).unwrap();
    let mut entries: Vec<&str> = reader.entries().map(|e| e.path.as_str()).collect();
    entries.retain(|p| *p != "manifest.atl");
    assert_eq!(entries, REACHED);
    assert_eq!(
        reader.entry("sounds/door.wav"),
        Some(b"door sound".as_slice())
    );
    assert_eq!(reader.manifest().entry_scene, "scenes/main.atl");
}

#[test]
fn cook_reports_unused_assets() {
    let dir = Scratch::new();
    let cache = Scratch::new();
    sample(dir.path());
    let expected = [
        "scenes/old.atl",
        "scripts/extra.as",
        "sounds/unused.wav",
        "textures/unused.png",
    ];
    assert_eq!(texts(&reach_project(dir.path()).unused), expected);
    let cooked = cook_project(dir.path(), cache.path()).unwrap();
    assert_eq!(texts(&cooked.unused), expected);
    let reader = PackReader::open("demo.atlaspack", &cooked.pack).unwrap();
    for path in expected {
        assert_eq!(reader.entry(path), None, "{path} was packed");
    }
}

#[test]
fn cook_stops_on_a_missing_reference_before_writing() {
    let dir = Scratch::new();
    let cache = Scratch::new();
    sample(dir.path());
    std::fs::remove_file(dir.path().join("sounds/door.wav")).unwrap();
    std::fs::remove_file(dir.path().join("ui/logo.png")).unwrap();
    let manifest = build(dir.path(), cache.path(), &[], None);
    let before = (snapshot(dir.path()), snapshot(cache.path()));
    let reached = reach_project(dir.path());
    let found: Vec<String> = reached.problems.iter().map(ToString::to_string).collect();
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(reached
        .problems
        .iter()
        .all(|p| p.code().to_string() == "ATL-ASSET-0009"));
    assert!(
        found[0].contains("entities[1].AudioSource.sound") && found[0].contains("sounds/door.wav"),
        "{found:?}"
    );
    assert!(
        found[1].contains("elements[0].children[0].image") && found[1].contains("ui/hud.atl"),
        "{found:?}"
    );
    let project = Project::open(dir.path()).unwrap();
    let products = BuildProducts::open(&project, &cache.path().join("cache"), &manifest).unwrap();
    let error = cook(&reached, &products, pack_manifest()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PACK-0007");
    assert!(error.to_string().contains("2 reference(s)"), "{error}");
    assert_eq!(
        (snapshot(dir.path()), snapshot(cache.path())),
        before,
        "reaching and cooking wrote a file"
    );
}

#[test]
fn cook_is_deterministic() {
    let first = Scratch::new();
    let second = Scratch::new();
    let cache = Scratch::new();
    let other_cache = Scratch::new();
    sample(first.path());
    sample(second.path());
    let a = cook_project(first.path(), cache.path()).unwrap();
    let again = cook_project(first.path(), cache.path()).unwrap();
    let b = cook_project(second.path(), other_cache.path()).unwrap();
    assert_eq!(a.pack, again.pack, "two cooks of one project differ");
    assert_eq!(a.pack, b.pack, "the folder changed the pack");
    assert_eq!(a.entries, b.entries);
}

#[test]
fn cook_takes_products_from_the_build_cache() {
    let dir = Scratch::new();
    let cache = Scratch::new();
    sample(dir.path());
    let built = "//! atlas scene 1\n{ entities: [] }\n";
    let manifest = build(
        dir.path(),
        cache.path(),
        &[],
        Some(("scenes/main.atl", built)),
    );
    let project = Project::open(dir.path()).unwrap();
    let reached = reach_project(dir.path());
    let products = BuildProducts::open(&project, &cache.path().join("cache"), &manifest).unwrap();
    let cooked = cook(&reached, &products, pack_manifest()).unwrap();
    let reader = PackReader::open("demo.atlaspack", &cooked.pack).unwrap();
    assert_eq!(reader.entry("scenes/main.atl"), Some(built.as_bytes()));
    assert!(
        !dir.path().join(".atlas").exists(),
        "the cook wrote state into the project"
    );
    // A reached document the build did not produce stops the cook.
    let manifest = build(dir.path(), cache.path(), &["settings.atl"], None);
    let products = BuildProducts::open(&project, &cache.path().join("cache"), &manifest).unwrap();
    let error = cook(&reached, &products, pack_manifest()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PACK-0008");
    assert!(error.to_string().contains("settings.atl"), "{error}");
}

fn named(project: &Project, file: &str, text: &str) -> Vec<(String, String)> {
    let document = parse(file, text, &Limits::default()).unwrap();
    ProjectRules
        .document_files(project, &ProjectPath::new(file).unwrap(), &document)
        .unwrap()
        .into_iter()
        .map(|Named { place, target }| (place, target))
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

#[test]
fn scene_components_name_their_files_and_an_empty_field_names_none() {
    let dir = Scratch::new();
    let project = Project::open(dir.path()).unwrap();
    assert_eq!(
        named(&project, "scenes/main.atl", SCENE),
        pairs(&[
            ("entities[0].Mesh.path", "models/hero.gltf"),
            ("entities[0].Animator.skeleton", "models/hero.gltf"),
            ("entities[1].AudioSource.sound", "sounds/door.wav"),
            ("entities[2].UiScreen.document", "ui/hud.atl"),
            ("entities[3].Mesh.path", "models/box.gltf"),
            ("entities[3].Mesh.texture", "textures/box.png"),
        ])
    );
}

/// A view texture (SCP-6) is drawn by the run, not read from a file.
#[test]
fn a_view_texture_is_no_file() {
    let dir = Scratch::new();
    let project = Project::open(dir.path()).unwrap();
    let scene = SCENE.replace("textures/box.png", "view:box");
    let names = |text: &str| named(&project, "scenes/main.atl", text);
    let mut files = names(SCENE);
    files.retain(|(place, _)| place != "entities[3].Mesh.texture");
    assert_eq!(names(&scene), files);
    let hud = HUD.replace("ui/logo.png", "view:map");
    assert_eq!(
        named(&project, "ui/hud.atl", &hud),
        pairs(&[("theme.font", "fonts/ui.ttf")])
    );
}

/// An `anim_graph` document (its contents do not matter to the cook).
const GRAPH: &str = "//! atlas anim_graph 1\n{ states: [] }\n";

#[test]
fn a_pack_carries_the_animator_graph_document() {
    let dir = Scratch::new();
    let cache = Scratch::new();
    sample(dir.path());
    let scene = SCENE.replace(
        "clip: \"Walk\",",
        "clip: \"Walk\", graph: \"anims/hero.atl\",",
    );
    write(dir.path(), "scenes/main.atl", &scene);
    write(dir.path(), "anims/hero.atl", GRAPH);
    let project = Project::open(dir.path()).unwrap();
    assert!(named(&project, "scenes/main.atl", &scene).contains(&(
        "entities[0].Animator.graph".to_owned(),
        "anims/hero.atl".to_owned()
    )));
    let reached = reach_project(dir.path());
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    assert!(
        reached.files.keys().any(|p| p.as_str() == "anims/hero.atl"),
        "the graph is reached"
    );
    let cooked = cook_project(dir.path(), cache.path()).unwrap();
    let reader = PackReader::open("demo.atlaspack", &cooked.pack).unwrap();
    assert_eq!(reader.entry("anims/hero.atl"), Some(GRAPH.as_bytes()));

    // A graph the scene names that is missing is a problem naming the field.
    std::fs::remove_file(dir.path().join("anims/hero.atl")).unwrap();
    let reached = reach_project(dir.path());
    let found: Vec<String> = reached.problems.iter().map(ToString::to_string).collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("entities[0].Animator.graph") && found[0].contains("anims/hero.atl"),
        "{found:?}"
    );
}

/// A `physics_material` document (its contents do not matter to the cook).
const ICE: &str = "//! atlas physics_material 1\n{ friction: 0.02 }\n";

#[test]
fn a_pack_carries_a_collider_s_physics_material() {
    let dir = Scratch::new();
    let cache = Scratch::new();
    sample(dir.path());
    let scene = SCENE.replace(
        "{ id: \"ent_door1\",",
        "{ id: \"ent_ramp1\", Collider: { shape: \"box\", material: \"physics/ice.atl\" } },\n  { id: \"ent_door1\",",
    );
    write(dir.path(), "scenes/main.atl", &scene);
    write(dir.path(), "physics/ice.atl", ICE);
    let project = Project::open(dir.path()).unwrap();
    assert!(named(&project, "scenes/main.atl", &scene).contains(&(
        "entities[1].Collider.material".to_owned(),
        "physics/ice.atl".to_owned()
    )));
    let reached = reach_project(dir.path());
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    let cooked = cook_project(dir.path(), cache.path()).unwrap();
    let reader = PackReader::open("demo.atlaspack", &cooked.pack).unwrap();
    assert_eq!(reader.entry("physics/ice.atl"), Some(ICE.as_bytes()));

    // A material the scene names that is missing is a problem naming the field.
    std::fs::remove_file(dir.path().join("physics/ice.atl")).unwrap();
    let reached = reach_project(dir.path());
    let found: Vec<String> = reached.problems.iter().map(ToString::to_string).collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("entities[1].Collider.material") && found[0].contains("physics/ice.atl"),
        "{found:?}"
    );
}

#[test]
fn the_field_table_matches_the_scene_components() {
    let infos = [
        atlas_scene::Animator::type_info(),
        atlas_scene::AudioSource::type_info(),
        atlas_scene::Collider::type_info(),
        atlas_scene::Mesh::type_info(),
        atlas_scene::UiScreen::type_info(),
    ];
    for (component, field) in SCENE_FILE_FIELDS {
        let info = infos
            .iter()
            .find(|info| info.name == component)
            .unwrap_or_else(|| panic!("no component {component}"));
        let found = info.fields.iter().find(|f| f.name == field);
        assert_eq!(
            found.map(|f| f.type_name),
            Some("String"),
            "{component}.{field}"
        );
    }
}

/// A scene whose `Colliders` name a material in a list of parts, and a component of a game's own
/// that names files in a list, in a struct of it and in a nested list.
const PARTS: &str = r#"//! atlas scene 1
{ entities: [
  { id: "ent_floor", name: "sounds/door.wav",
    RigidBody: { kind: "static" },
    Colliders: { parts: [
      { shape: "box", material: "" },
      { shape: "box", material: "physics/ice.atl", layers: "world" },
    ] } },
  { id: "ent_shop1", Shop: { title: "A door. See sounds/door.wav", open: "Walk",
    stock: [ { icon: "ui/logo.png", shown: { on: ["textures/box.png"] } } ] } },
] }
"#;

#[test]
fn a_file_is_found_at_any_depth_of_a_component_lists_included() {
    let dir = Scratch::new();
    let cache = Scratch::new();
    sample(dir.path());
    write(dir.path(), "scenes/main.atl", PARTS);
    write(dir.path(), "physics/ice.atl", ICE);
    let project = Project::open(dir.path()).unwrap();
    assert_eq!(
        named(&project, "scenes/main.atl", PARTS),
        pairs(&[
            ("entities[0].Colliders.parts[1].material", "physics/ice.atl"),
            ("entities[1].Shop.stock[0].icon", "ui/logo.png"),
            ("entities[1].Shop.stock[0].shown.on[0]", "textures/box.png"),
        ])
    );
    let cooked = cook_project(dir.path(), cache.path()).unwrap();
    let reader = PackReader::open("demo.atlaspack", &cooked.pack).unwrap();
    assert_eq!(reader.entry("physics/ice.atl"), Some(ICE.as_bytes()));
}

#[test]
fn a_missing_file_at_any_depth_stops_the_export_naming_the_field() {
    let dir = Scratch::new();
    sample(dir.path());
    std::fs::remove_file(dir.path().join("ui/logo.png")).unwrap();
    // The floor's material has no extension: a declared field is an error whatever it holds.
    let scene = PARTS.replace("physics/ice.atl", "ice");
    write(dir.path(), "scenes/main.atl", &scene);
    let reached = reach_project(dir.path());
    let found: Vec<String> = reached.problems.iter().map(ToString::to_string).collect();
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found[0].contains("entities[0].Colliders.parts[1].material") && found[0].contains("`ice`"),
        "{found:?}"
    );
    assert!(
        found[1].contains("entities[1].Shop.stock[0].icon") && found[1].contains("ui/logo.png"),
        "{found:?}"
    );
}

/// Every text field an engine component holds, at any depth, is either a file field the cook
/// follows or listed here as something else: a new one fails this test until it is one of the two.
#[test]
fn every_text_field_of_an_engine_component_is_a_file_field_or_known_not_to_be_one() {
    const NOT_FILES: [&str; 27] = [
        "Animator.clip",
        "AudioSource.bus",
        "CameraFollow.target",
        "CameraLayer.clear",
        "CameraLayer.layers",
        "CameraLayer.sort",
        "CameraLayer.target",
        "Collider.shape",
        "Colliders.parts[].layers",
        "Colliders.parts[].mask",
        "Colliders.parts[].shape",
        "CollisionLayers.layers",
        "CollisionLayers.mask",
        "Environment.exposure",
        "Environment.tone_curve",
        "Folder.place[]",
        "Group.primary",
        "Joint.kind",
        "Joint.motor",
        "Joint.other",
        "Light.kind",
        "Look.shape",
        "RenderLayers.layers",
        "RigidBody.kind",
        "RigidBody.lock_position",
        "RigidBody.lock_rotation",
        "RootMotion.states",
    ];
    struct Infos(Vec<atlas_reflect::TypeInfo>);
    impl atlas_scene::ComponentSink for Infos {
        fn component<T: Describe + Default + atlas_reflect::Reflect>(&mut self) {
            self.0.push(T::type_info());
        }
    }
    /// The text fields of `info` under `place`, through the types its lists hold.
    fn texts_of(info: &atlas_reflect::TypeInfo, place: &str, out: &mut Vec<String>) {
        for field in &info.fields {
            let here = format!("{place}.{}", field.name);
            let (item, here) = match field
                .type_name
                .strip_prefix("Vec<")
                .and_then(|t| t.strip_suffix('>'))
            {
                Some(item) => (item, format!("{here}[]")),
                None => (field.type_name, here),
            };
            match item {
                "String" => out.push(here),
                "ColliderPart" => texts_of(&atlas_scene::ColliderPart::type_info(), &here, out),
                "bool" | "f32" | "f64" | "Real" | "u32" | "u64" | "i32" | "i64" | "Vec3"
                | "Quat" | "ColliderBox" => {}
                other => panic!("{here}: say here what text a {other} holds"),
            }
        }
    }
    let mut infos = Infos(Vec::new());
    atlas_scene::engine_components(&mut infos);
    let mut found = Vec::new();
    for info in &infos.0 {
        texts_of(info, info.name, &mut found);
    }
    found.sort();
    let mut known: Vec<String> = SCENE_FILE_FIELDS
        .iter()
        .chain(&SCENE_LIST_FILE_FIELDS)
        .map(|(component, field)| format!("{component}.{field}"))
        .chain(NOT_FILES.iter().map(|name| (*name).to_owned()))
        .collect();
    known.sort();
    assert_eq!(found, known);
}

#[test]
fn an_interface_document_names_its_font_and_every_picture() {
    let dir = Scratch::new();
    let project = Project::open(dir.path()).unwrap();
    assert_eq!(
        named(&project, "ui/hud.atl", HUD),
        pairs(&[
            ("theme.font", "fonts/ui.ttf"),
            ("elements[0].children[0].image", "ui/logo.png"),
        ])
    );
    let plain = "//! atlas ui 1\n{ name: \"menu\", elements: [] }\n";
    assert!(named(&project, "ui/menu.atl", plain).is_empty());
}

#[test]
fn the_manifest_names_the_entry_scene_and_the_settings_when_they_exist() {
    let dir = Scratch::new();
    sample(dir.path());
    let project = Project::open(dir.path()).unwrap();
    let text = std::fs::read_to_string(dir.path().join(MANIFEST_FILE)).unwrap();
    assert_eq!(
        named(&project, MANIFEST_FILE, &text),
        pairs(&[
            ("entry_scene", "scenes/main.atl"),
            ("settings", "settings.atl")
        ])
    );
}

#[test]
fn the_settings_name_the_input_map_and_the_listed_scripts() {
    let dir = Scratch::new();
    sample(dir.path());
    let project = Project::open(dir.path()).unwrap();
    let text = std::fs::read_to_string(dir.path().join("settings.atl")).unwrap();
    assert_eq!(
        named(&project, "settings.atl", &text),
        pairs(&[
            ("input.map", "controls.atl"),
            ("scripts.files[0]", "scripts/mover.as"),
            ("scripts.files[1]", "scripts/spin.lua"),
        ])
    );
}

#[test]
fn cook_follows_the_clips_of_a_sound_asset() {
    const STEPS: &str = "//! atlas sound_asset 1\n{ clips: [{ sound: \"sounds/a.wav\" }, { sound: \"sounds/b.wav\", weight: 2.0 }] }\n";
    let dir = Scratch::new();
    let root = dir.path();
    sample(root);
    let project = Project::open(root).unwrap();
    let clips = [
        ("clips[0].sound", "sounds/a.wav"),
        ("clips[1].sound", "sounds/b.wav"),
    ];
    assert_eq!(named(&project, "sounds/steps.atl", STEPS), pairs(&clips));
    for odd in ["{ clips: 3 }", "{ }", "{ clips: [3, { sound: 4 }] }"] {
        let text = format!("//! atlas sound_asset 1\n{odd}\n");
        assert!(named(&project, "a.atl", &text).is_empty(), "{odd}");
    }
    // Through a source of the scene: the asset and its clips, and nothing else.
    let door = SCENE.replace("sounds/door.wav", "sounds/steps.atl");
    write(root, "scenes/main.atl", &door);
    write(root, "sounds/steps.atl", STEPS);
    write(root, "sounds/a.wav", "a");
    let reached = reach_project(root);
    let files = || reached.files.keys().map(ProjectPath::as_str);
    let sounds: Vec<&str> = files().filter(|p| p.starts_with("sounds/")).collect();
    assert_eq!(sounds, ["sounds/a.wav", "sounds/steps.atl"]);
    let problems: Vec<String> = reached.problems.iter().map(ToString::to_string).collect();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("clips[1].sound") && problems[0].contains("sounds/b.wav"));
    // Through the list for scripts.
    write(root, "scenes/main.atl", SCENE);
    write(root, "sounds/b.wav", "b");
    let settings = "//! atlas settings 1\n{ audio: { preload: [\"sounds/steps.atl\"] }, scripts: { files: [] }, input: { map: \"controls.atl\" } }\n";
    write(root, "settings.atl", settings);
    let expected = [
        ("input.map", "controls.atl"),
        ("audio.preload[0]", "sounds/steps.atl"),
    ];
    assert_eq!(named(&project, "settings.atl", settings), pairs(&expected));
    let reached = reach_project(root);
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    for sound in ["sounds/a.wav", "sounds/b.wav", "sounds/steps.atl"] {
        let path = ProjectPath::new(sound).unwrap();
        assert!(reached.files.contains_key(&path), "{sound}");
    }
    // A list the runtime refuses is a problem here too.
    let bad = settings.replace("\"sounds/steps.atl\"", "7");
    write(root, "settings.atl", &bad);
    let reached = reach_project(root);
    let codes: Vec<String> = reached
        .problems
        .iter()
        .map(|p| p.code().to_string())
        .collect();
    assert_eq!(codes, ["ATL-PROJECT-0034"]);
}

#[test]
fn without_lists_the_defaults_are_reached_as_the_runtime_reads_them() {
    let dir = Scratch::new();
    let root = dir.path();
    let manifest = Manifest::new("demo").unwrap();
    write(root, MANIFEST_FILE, &manifest.to_text().unwrap());
    write(
        root,
        "scenes/main.atl",
        "//! atlas scene 1\n{ entities: [] }\n",
    );
    write(root, "input.atl", "//! atlas input 1\n{ contexts: [] }\n");
    write(root, "scripts/a.as", "");
    write(root, "scripts/deep/b.lua", "");
    write(root, "scripts/notes.txt", "");
    // No settings file: the manifest reaches the defaults.
    let reached = reach_project(root);
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    let keys: Vec<&str> = reached.files.keys().map(ProjectPath::as_str).collect();
    assert_eq!(
        keys,
        [
            "input.atl",
            "project.atl",
            "scenes/main.atl",
            "scripts/a.as",
            "scripts/deep/b.lua"
        ]
    );
    // A settings file without the two keys reaches the same.
    write(root, "settings.atl", "//! atlas settings 1\n{ }\n");
    let reached = reach_project(root);
    let keys: Vec<&str> = reached.files.keys().map(ProjectPath::as_str).collect();
    assert_eq!(
        keys,
        [
            "input.atl",
            "project.atl",
            "scenes/main.atl",
            "scripts/a.as",
            "scripts/deep/b.lua",
            "settings.atl"
        ]
    );
    // Without `input.atl` nothing is missing: the runtime uses its defaults.
    std::fs::remove_file(root.join("input.atl")).unwrap();
    let reached = reach_project(root);
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    assert!(!reached.files.keys().any(|p| p.as_str() == "input.atl"));
}

#[test]
fn a_named_input_map_that_is_missing_and_bad_settings_are_problems() {
    let dir = Scratch::new();
    let root = dir.path();
    sample(root);
    std::fs::remove_file(root.join("controls.atl")).unwrap();
    let reached = reach_project(root);
    let found: Vec<String> = reached.problems.iter().map(ToString::to_string).collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("input.map") && found[0].contains("controls.atl"),
        "{found:?}"
    );
    write(
        root,
        "settings.atl",
        "//! atlas settings 1\n{ scripts: { files: \"scripts/mover.as\" } }\n",
    );
    let reached = reach_project(root);
    let codes: Vec<String> = reached
        .problems
        .iter()
        .map(|p| p.code().to_string())
        .collect();
    assert_eq!(codes, ["ATL-PROJECT-0026"]);
}

#[test]
fn tests_native_files_and_hidden_files_are_not_content() {
    for (path, content) in [
        ("tests/example.scenario.atl", false),
        ("Cargo.toml", false),
        ("Cargo.lock", false),
        ("src/main.rs", false),
        ("build.rs", false),
        ("export.atl", false),
        ("scenes/export.atl", true),
        ("studio.layout.atl", false),
        ("ui/studio.layout.atl", true),
        (".gitignore", false),
        ("ui/.notes", false),
        ("scenes/main.atl", true),
        ("textures/src/a.png", true),
        ("tests.atl", true),
    ] {
        assert_eq!(
            ProjectRules.is_content(&ProjectPath::new(path).unwrap()),
            content,
            "{path}"
        );
    }
}

#[test]
fn other_documents_and_sources_name_nothing() {
    let dir = Scratch::new();
    let project = Project::open(dir.path()).unwrap();
    assert!(named(
        &project,
        "data/a.atl",
        "//! atlas config 1\n{ path: \"x.png\" }\n"
    )
    .is_empty());
    write(dir.path(), "a.png", "x");
    let source = ProjectRules
        .source_files(&project, &ProjectPath::new("a.png").unwrap())
        .unwrap();
    assert!(source.is_empty());
}
