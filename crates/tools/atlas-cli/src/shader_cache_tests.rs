//! The composed shaders of a project on disk (SH-6): a second run composes nothing, two projects
//! never share an entry, nothing is written in a project, and a cache that is damaged or gone
//! changes no shader.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use atlas_render::ShaderCache;
use atlas_runtime::{run_source, FolderSource, Writes};

use crate::export::{clean_project, export_project_with};
use crate::export_tests::{files_under, Rig};
use crate::shader_cache::{shader_cache, ActionShaders};
use crate::testutil::Scratch;

const LIST: &str = "shaders/warm-up.txt";
/// One triangle.
const MODEL: &str = r#"{"asset": {"version": "2.0"}, "buffers": [{"byteLength": 66, "uri": "data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAAAAQAAAAAAAAAAAAAAAAAAAAEAAAAAAAAAAAAAAgD8AAIA/AACAPwAAAAAAAAAAAAABAAIA"}], "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 24}, {"buffer": 0, "byteOffset": 60, "byteLength": 6}], "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [2, 2, 0]}, {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2"}, {"bufferView": 2, "componentType": 5123, "count": 3, "type": "SCALAR"}], "meshes": [{"name": "Tri", "primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "indices": 2}]}], "nodes": [{"mesh": 0}], "scenes": [{"nodes": [0]}], "scene": 0}"#;

/// Two projects of the same name and content under one cache base, each with a material.
struct Two {
    scratch: Scratch,
}

impl Two {
    fn new() -> Self {
        let scratch = Scratch::new();
        for game in ["one", "two"] {
            for (path, text) in [
                ("project.atl", "//! atlas project 1\n{ name: \"rocks\", engine_api: \"0.1..0.2\", trust: \"full\", entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n"),
                ("settings.atl", "//! atlas settings 1\n{}\n"),
                ("scenes/main.atl", "//! atlas scene 1\n{ entities: [ { id: \"ent_rock1\", transform: { position: [0.0, 0.0, 0.0] }, Mesh: { path: \"models/rock.gltf\", material: \"materials/rock.atl\" } } ] }\n"),
                ("models/rock.gltf", MODEL),
                ("materials/rock.atl", "//! atlas material 1\n{ type: \"materials/rock.material-type.atl\" }\n"),
                ("materials/rock.material-type.atl", "//! atlas material_type 1\n{ template: \"project::rock\" }\n"),
                ("shaders/rock.wgsl", "fn surface(input: SurfaceInput) -> SurfaceOutput {\n    return surface_defaults(input);\n}\n"),
            ] {
                scratch.write(&format!("{game}/{path}"), text);
            }
        }
        Self { scratch }
    }

    fn game(&self, name: &str) -> PathBuf {
        self.scratch.path().join(name)
    }

    fn base(&self) -> PathBuf {
        self.scratch.path().join("cache")
    }

    fn cache(&self, name: &str) -> ActionShaders {
        shader_cache(&self.game(name), &self.base()).unwrap()
    }

    /// Loads the game over its cache; whether each shader was found in it.
    fn run(&self, name: &str) -> Vec<bool> {
        let counted = Arc::new(Counted {
            cache: self.cache(name),
            found: Mutex::default(),
        });
        let shaders = Arc::clone(&counted) as Arc<dyn ShaderCache>;
        let source = FolderSource::new(&self.game(name)).with_shaders(shaders);
        run_source(Arc::new(source), &Writes::Project, |_| {}).unwrap();
        let found = counted.found.lock().unwrap().clone();
        found
    }
}

/// What a run asks of a cache.
#[derive(Debug)]
struct Counted {
    cache: ActionShaders,
    found: Mutex<Vec<bool>>,
}

impl ShaderCache for Counted {
    fn get(&self, made_of: &str) -> Option<String> {
        let entry = self.cache.get(made_of);
        self.found.lock().unwrap().push(entry.is_some());
        entry
    }

    fn put(&self, made_of: &str, text: &str) {
        self.cache.put(made_of, text);
    }
}

/// The whole files of the kept shaders.
fn objects(cache: &ActionShaders) -> Vec<PathBuf> {
    let root = cache.folder().join("objects");
    let files = files_under(&root).into_iter();
    files.map(|file| root.join(file)).collect()
}

#[test]
fn two_projects_never_share_cache_entries() {
    let two = Two::new();
    assert_eq!(two.run("one"), [false], "cold");
    assert_eq!(two.run("one"), [true], "warm");
    // The other has the same name and the same shader, byte for byte.
    assert_eq!(two.run("two"), [false]);
    let [one, other] = ["one", "two"].map(|name| two.cache(name).folder().to_path_buf());
    assert_ne!(one, other);
    assert!(!one.starts_with(&other) && !other.starts_with(&one));
    // Emptying one leaves the other.
    clean_project(&two.game("one"), &two.base()).unwrap();
    assert!(!one.exists(), "`atlas clean` empties it");
    assert_eq!(two.run("two"), [true]);
    assert_eq!(two.run("one"), [false]);
}

#[test]
fn cache_lives_under_the_cache_root_never_the_project() {
    let two = Two::new();
    let before = files_under(&two.game("one"));
    two.run("one");
    assert_eq!(files_under(&two.game("one")), before);
    assert!(two.cache("one").folder().starts_with(two.base()));
    assert_eq!(objects(&two.cache("one")).len(), 1);
}

#[test]
fn a_changed_shader_is_composed_again() {
    let two = Two::new();
    two.run("one");
    two.scratch.write("one/shaders/rock.wgsl", "fn surface(input: SurfaceInput) -> SurfaceOutput {\n    var out = surface_defaults(input);\n    out.roughness = 1.0;\n    return out;\n}\n");
    assert_eq!(two.run("one"), [false]);
    assert_eq!(two.run("one"), [true]);
}

#[test]
fn a_damaged_cache_is_composed_again_and_repaired() {
    let two = Two::new();
    two.run("one");
    for object in objects(&two.cache("one")) {
        std::fs::write(object, "nonsense").unwrap();
    }
    assert_eq!(two.run("one"), [false], "a damaged entry");
    assert_eq!(two.run("one"), [true]);
    let folder = two.cache("one").folder().to_path_buf();
    for file in std::fs::read_dir(&folder).unwrap() {
        let path = file.unwrap().path();
        if path.is_file() {
            std::fs::write(path, "nonsense").unwrap();
        }
    }
    assert_eq!(two.run("one"), [false], "a damaged table");
    assert_eq!(two.run("one"), [true]);
}

#[test]
fn a_project_without_materials_has_no_folder() {
    let rig = Rig::new();
    let base = rig.engine().cache_base;
    let cache = Arc::new(shader_cache(&rig.project(), &base).unwrap());
    let folder = cache.folder().to_path_buf();
    let source = FolderSource::new(&rig.project()).with_shaders(cache);
    run_source(Arc::new(source), &Writes::Project, |_| {}).unwrap();
    assert!(!folder.exists());
    assert!(shader_cache(Path::new(rig.scratch.path()), &base).is_none());
}

#[test]
fn the_cache_starts_afresh_when_it_is_full() {
    let scratch = Scratch::new();
    let cache = ActionShaders::new(&scratch.path().join("shaders")).at_most(2);
    for n in ["one", "two", "three"] {
        cache.put(n, n);
    }
    let kept = ["one", "two", "three"].map(|n| cache.get(n));
    assert_eq!(kept, [None, None, Some("three".to_owned())]);
}

#[test]
fn an_export_packs_the_list_of_what_to_make_ready() {
    let rig = Rig::new();
    let list = "//! atlas shader_warm_up 1\n- materials/rock.material-type.atl\n";
    let packs = |out: &str| {
        export_project_with(&rig.project(), &rig.preset(out), &rig.engine()).unwrap();
        let bytes = std::fs::read(rig.out(out).join("fall.atlaspack")).unwrap();
        let reader = atlas_assets::PackReader::open("fall.atlaspack", &bytes).unwrap();
        reader.entry(LIST).map(<[u8]>::to_vec)
    };
    assert_eq!(packs("without"), None);
    rig.scratch.write(&format!("game/{LIST}"), list);
    assert_eq!(packs("with"), Some(list.as_bytes().to_vec()));
}
