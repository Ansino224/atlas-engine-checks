//! What a model is made of decides its version (L-scene-render-16): its bytes, its settings
//! document (also when there is none), its buffers, its pictures and their settings. Two files
//! with the same bytes and other files beside them are two models whichever loads first, a change
//! of any of those files loads the model again, and one that comes back finds its old version.
//! The same through [`ModelLoader`], through [`Loads`] in place and through its worker.

use std::path::Path;

use atlas_assets::{EntryKind, Project, ProjectPath};
use atlas_import::ImporterSet;

use crate::background::{Kind, Loads};
use crate::items::Shape;
use crate::loader::ModelLoader;
use crate::loader_tests::{gltf, png, Dir};
use crate::meshes::MeshLibrary;
use crate::product::{cook_product, decode_model};

const THING: &str = "models/thing.gltf";
const SETTINGS: &str = "models/thing.gltf.atl";
const PAINT: &str = "models/paint.png";
const COPY: &str = "other/thing.gltf";
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// The way a host loads.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Loader,
    InPlace,
    Worker,
}

const WAYS: [Way; 3] = [Way::Loader, Way::InPlace, Way::Worker];

struct Host {
    way: Way,
    loader: ModelLoader,
    library: MeshLibrary,
    loads: Loads,
}

impl Host {
    fn new(way: Way, root: &Path) -> Self {
        let mut loader = ModelLoader::default();
        loader.set_root(root);
        let mut loads = Loads::default();
        loads.set_background(way == Way::Worker);
        Self {
            way,
            loader,
            library: MeshLibrary::default(),
            loads,
        }
    }

    /// Loads the file at `path` and gives its library name.
    #[track_caller]
    fn load(&mut self, path: &str, kind: Kind) -> String {
        let (loader, library) = (&mut self.loader, &mut self.library);
        if self.way == Way::Loader {
            let name = match kind {
                Kind::Picture => loader.texture(library, path),
                _ => loader.load(library, path),
            };
            return name.unwrap();
        }
        self.loads.request(loader, library, path, kind);
        self.loads.finish(loader, library);
        self.loads.name(path).unwrap().to_owned()
    }

    #[track_caller]
    fn model(&mut self, path: &str) -> String {
        self.load(path, Kind::Model)
    }

    /// Takes in that the file at `path` changed, as a watcher tells it.
    #[track_caller]
    fn changed(&mut self, path: &str) {
        let (loader, library) = (&mut self.loader, &mut self.library);
        if self.way == Way::Loader {
            for file in loader.dependents(path) {
                loader.reload(library, &file).unwrap();
            }
            return;
        }
        self.loads.changed(loader, library, path, &|_| true);
        self.loads.finish(loader, library);
    }

    /// The first pixel of the first part of model `name`.
    #[track_caller]
    fn pixel(&self, name: &str) -> [u8; 4] {
        let part = self.library.model(name).next().unwrap();
        let texture = self.library.texture(part.texture.as_deref().unwrap());
        texture.unwrap().rgba[..4].try_into().unwrap()
    }

    /// How wide the first part of model `name` is, in whole metres.
    #[track_caller]
    fn width(&self, name: &str) -> i64 {
        let shape = Shape::Model {
            model: name.to_owned(),
            part: 0,
        };
        let bounds = self.library.bounds(&shape).unwrap();
        #[expect(clippy::cast_possible_truncation, reason = "a few metres")]
        let width = (bounds.max.x - bounds.min.x).round() as i64;
        width
    }

    /// The first texture coordinate of model `name`.
    #[track_caller]
    fn corner(&self, name: &str) -> f32 {
        self.library.model(name).next().unwrap().mesh.uvs[0][0]
    }
}

/// A settings document that makes a model `unit_scale` times its size.
fn scaled(unit_scale: u32) -> Vec<u8> {
    format!("//! atlas import 1\n{{ unit_scale: {unit_scale}.0 }}\n").into_bytes()
}

/// A project with [`THING`] (two metres wide) and its red picture, and an empty folder `other`.
fn project(test: &str) -> Dir {
    let dir = Dir::new(&format!("versions-{test}"));
    std::fs::create_dir_all(dir.path().join("other")).unwrap();
    dir.write(THING, &gltf());
    dir.write(PAINT, &png(RED));
    dir
}

/// The model of [`gltf`] with its buffer in the file `shape.bin` beside it.
fn with_buffer_file() -> Vec<u8> {
    let text = String::from_utf8(gltf()).unwrap();
    let start = text.find("data:application").unwrap();
    let end = start + text[start..].find('"').unwrap();
    format!("{}shape.bin{}", &text[..start], &text[end..]).into_bytes()
}

/// The buffer of [`gltf`], with `u` as the first texture coordinate.
fn buffer(u: f32) -> Vec<u8> {
    let positions = [0.0_f32, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 0.0];
    let uvs = [u, 1.0, 1.0, 1.0, 0.0, 0.0];
    let floats = positions.iter().chain(&uvs);
    let mut out: Vec<u8> = floats.flat_map(|v| v.to_le_bytes()).collect();
    out.extend([0_u16, 1, 2].iter().flat_map(|i| i.to_le_bytes()));
    out
}

#[test]
fn copies_in_two_folders_have_their_own_pictures_whichever_loads_first() {
    for way in WAYS {
        for order in [[THING, COPY], [COPY, THING]] {
            let dir = project("pictures");
            dir.write(COPY, &gltf());
            dir.write("other/paint.png", &png(BLUE));
            let mut host = Host::new(way, dir.path());
            for path in order {
                let name = host.model(path);
                let wanted = if path == THING { RED } else { BLUE };
                assert_eq!(host.pixel(&name), wanted, "{way:?}: {path} of {order:?}");
            }
            assert_eq!(host.library.model_names().count(), 2, "{way:?}");
        }
    }
}

#[test]
fn copies_with_their_own_settings_have_their_own_size_whichever_loads_first() {
    let copy = "models/copy.gltf";
    for way in WAYS {
        for order in [[THING, copy], [copy, THING]] {
            let dir = project("settings");
            dir.write(copy, &gltf());
            dir.write("models/copy.gltf.atl", &scaled(3));
            let mut host = Host::new(way, dir.path());
            for path in order {
                let name = host.model(path);
                let wanted = if path == THING { 2 } else { 6 };
                assert_eq!(host.width(&name), wanted, "{way:?}: {path} of {order:?}");
            }
        }
    }
}

#[test]
fn a_model_loads_again_when_its_settings_are_made_changed_and_removed() {
    for way in WAYS {
        let dir = project("settings-live");
        let mut host = Host::new(way, dir.path());
        let first = host.model(THING);
        assert_eq!(host.width(&first), 2, "{way:?}");
        for unit in [2_u32, 3] {
            dir.write(SETTINGS, &scaled(unit));
            host.changed(SETTINGS);
            let name = host.model(THING);
            assert_eq!(host.width(&name), i64::from(unit) * 2, "{way:?}");
        }
        std::fs::remove_file(dir.path().join(SETTINGS)).unwrap();
        host.changed(SETTINGS);
        let last = host.model(THING);
        assert_eq!(host.width(&last), 2, "{way:?}");
        assert_eq!(last, first, "{way:?}: as it was, the version it was");
    }
}

#[test]
fn a_model_loads_again_when_its_buffer_changes() {
    for way in WAYS {
        let dir = project("buffer");
        dir.write(THING, &with_buffer_file());
        dir.write("models/shape.bin", &buffer(0.0));
        let mut host = Host::new(way, dir.path());
        let first = host.model(THING);
        let before = host.corner(&first);
        dir.write("models/shape.bin", &buffer(0.25));
        host.changed("models/shape.bin");
        let second = host.model(THING);
        assert_ne!(first, second, "{way:?}");
        assert!(
            (host.corner(&second) - before - 0.25).abs() < 1e-6,
            "{way:?}"
        );
    }
}

#[test]
fn copies_with_other_buffers_have_their_own_shape() {
    for way in WAYS {
        let dir = project("buffers");
        dir.write(THING, &with_buffer_file());
        dir.write("models/shape.bin", &buffer(0.0));
        dir.write(COPY, &with_buffer_file());
        dir.write("other/shape.bin", &buffer(0.25));
        dir.write("other/paint.png", &png(RED));
        let mut host = Host::new(way, dir.path());
        let (one, two) = (host.model(THING), host.model(COPY));
        let apart = host.corner(&two) - host.corner(&one);
        assert!((apart - 0.25).abs() < 1e-6, "{way:?}: {apart}");
    }
}

#[test]
fn a_model_loads_again_when_the_settings_of_its_picture_change() {
    for way in WAYS {
        let dir = project("picture-settings");
        let mut host = Host::new(way, dir.path());
        let side = |host: &Host, name: &str| {
            let part = host.library.model(name).next().unwrap();
            let texture = host.library.texture(part.texture.as_deref().unwrap());
            texture.unwrap().width
        };
        let first = host.model(THING);
        assert_eq!(side(&host, &first), 2, "{way:?}");
        let settings = "models/paint.png.atl";
        dir.write(settings, b"//! atlas import 1\n{ max_size: 1 }\n");
        host.changed(settings);
        let second = host.model(THING);
        assert_eq!(side(&host, &second), 1, "{way:?}");
    }
}

/// The picture of a `Mesh` by itself has settings too.
#[test]
fn a_picture_loads_again_when_its_settings_change() {
    for way in WAYS {
        let dir = project("picture");
        let mut host = Host::new(way, dir.path());
        let first = host.load(PAINT, Kind::Picture);
        assert_eq!(host.library.texture(&first).unwrap().width, 2);
        let settings = "models/paint.png.atl";
        dir.write(settings, b"//! atlas import 1\n{ max_size: 1 }\n");
        host.changed(settings);
        let second = host.load(PAINT, Kind::Picture);
        assert_eq!(host.library.texture(&second).unwrap().width, 1, "{way:?}");
        std::fs::remove_file(dir.path().join(settings)).unwrap();
        host.changed(settings);
        assert_eq!(host.load(PAINT, Kind::Picture), first, "{way:?}");
    }
}

#[test]
fn an_undo_finds_the_version_that_is_still_there() {
    for way in WAYS {
        let dir = project("undo");
        let mut host = Host::new(way, dir.path());
        let first = host.model(THING);
        dir.write(PAINT, &png(BLUE));
        host.changed(PAINT);
        let second = host.model(THING);
        assert_eq!(host.pixel(&second), BLUE, "{way:?}");
        let imports = host.loader.imports();
        dir.write(PAINT, &png(RED));
        host.changed(PAINT);
        assert_eq!(host.model(THING), first, "{way:?}");
        assert_eq!(host.pixel(&first), RED, "{way:?}");
        assert_eq!(host.loader.imports(), imports, "{way:?}: nothing was added");
        assert_eq!(host.library.model_names().count(), 2, "{way:?}");
    }
}

/// One run saw the project change and another opened it after, each its own way and order.
#[test]
fn two_runs_give_the_same_names_to_the_same_project() {
    let dir = project("runs");
    dir.write(COPY, &gltf());
    dir.write("other/paint.png", &png(BLUE));
    dir.write(SETTINGS, &scaled(2));
    let mut seen = Host::new(Way::Worker, dir.path());
    seen.model(COPY);
    seen.model(THING);
    dir.write(SETTINGS, &scaled(3));
    seen.changed(SETTINGS);
    dir.write("other/paint.png", &png([0, 255, 0, 255]));
    seen.changed("other/paint.png");
    let names = [seen.model(THING), seen.model(COPY)];
    for way in WAYS {
        let mut fresh = Host::new(way, dir.path());
        assert_eq!([fresh.model(THING), fresh.model(COPY)], names, "{way:?}");
    }
}

/// Copies with nothing different beside them are one entry: their pixels are held once.
#[test]
fn copies_made_of_the_same_files_share_one_entry() {
    for way in WAYS {
        let dir = project("alike");
        dir.write(COPY, &gltf());
        dir.write("other/paint.png", &png(RED));
        dir.write("models/twin.gltf", &gltf());
        let mut host = Host::new(way, dir.path());
        let name = host.model(THING);
        assert_eq!(host.model(COPY), name, "{way:?}");
        assert_eq!(host.model("models/twin.gltf"), name, "{way:?}");
        assert_eq!(host.library.model_names().count(), 1, "{way:?}");
        // One of them gets settings of its own: the others stay as they are.
        dir.write("other/thing.gltf.atl", &scaled(2));
        host.changed("other/thing.gltf.atl");
        let own = host.model(COPY);
        assert_eq!((host.width(&own), host.width(&name)), (4, 2), "{way:?}");
        assert_eq!(host.model(THING), name, "{way:?}");
    }
}

/// A lost device: each copy gets its own pixels back under its own name.
#[test]
fn restored_copies_keep_their_own_pictures() {
    let dir = project("restore");
    dir.write(COPY, &gltf());
    dir.write("other/paint.png", &png(BLUE));
    let mut host = Host::new(Way::Loader, dir.path());
    let names = [host.model(THING), host.model(COPY)];
    let held: Vec<String> = host.library.texture_names().map(str::to_owned).collect();
    for texture in &held {
        assert!(host.library.release_pixels(texture));
    }
    for (path, name) in [THING, COPY].into_iter().zip(&names) {
        let (loader, library) = (&mut host.loader, &mut host.library);
        assert_eq!(&loader.restore(library, path).unwrap(), name);
    }
    assert_eq!(host.pixel(&names[0]), RED);
    assert_eq!(host.pixel(&names[1]), BLUE);
}

/// The scene view and the game: a folder's copies are what an export makes of each.
#[test]
fn copies_are_drawn_as_an_export_packs_them() {
    let dir = project("export");
    dir.write(COPY, &gltf());
    dir.write("other/thing.gltf.atl", &scaled(2));
    dir.write("other/paint.png", &png(BLUE));
    let files = Project::open(dir.path()).unwrap();
    for way in WAYS {
        let mut host = Host::new(way, dir.path());
        for path in [THING, COPY] {
            let name = host.model(path);
            let source = ProjectPath::new(path).unwrap();
            let set = ImporterSet::standard();
            let bytes = cook_product(&files, &set, &source, EntryKind::Model);
            let packed = decode_model(path, &name, &bytes.unwrap().unwrap()).unwrap();
            let drawn: Vec<_> = host.library.model(&name).cloned().collect();
            assert_eq!(drawn, packed.parts, "{way:?}: {path}");
            for (texture, data) in &packed.textures {
                assert_eq!(host.library.texture(texture), Some(data), "{way:?}: {path}");
            }
        }
    }
}
