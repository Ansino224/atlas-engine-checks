//! Live reload through the loader: a model whose texture file changed is imported again under a
//! new name (its parts, textures and materials are new entries, so every cache keyed by name
//! takes them), a picture that no longer imports leaves the old one in the library.

use std::path::{Path, PathBuf};

use crate::loader::ModelLoader;
use crate::meshes::MeshLibrary;
use crate::model_tests::base64;

/// A temporary project folder, removed when dropped.
pub(crate) struct Dir(PathBuf);

impl Dir {
    pub(crate) fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "atlas-scene-render-loader-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("models")).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn write(&self, relative: &str, bytes: &[u8]) {
        std::fs::write(self.0.join(relative), bytes).unwrap();
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A 2 by 2 picture of one colour.
pub(crate) fn png(rgba: [u8; 4]) -> Vec<u8> {
    atlas_image::encode_png(2, 2, &rgba.repeat(4)).unwrap()
}

/// One textured triangle whose base colour and emissive textures are the file `paint.png` next
/// to the model.
pub(crate) fn gltf() -> Vec<u8> {
    let mut buf = Vec::new();
    for v in [0.0_f32, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 0.0] {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    for v in [0.0_f32, 1.0, 1.0, 1.0, 0.0, 0.0] {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    for i in [0_u16, 1, 2] {
        buf.extend_from_slice(&i.to_le_bytes());
    }
    format!(
        r#"{{
  "asset": {{ "version": "2.0" }},
  "buffers": [{{ "byteLength": {len}, "uri": "data:application/octet-stream;base64,{data}" }}],
  "bufferViews": [
    {{ "buffer": 0, "byteOffset": 0, "byteLength": 36 }},
    {{ "buffer": 0, "byteOffset": 36, "byteLength": 24 }},
    {{ "buffer": 0, "byteOffset": 60, "byteLength": 6 }}
  ],
  "accessors": [
    {{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [2, 2, 0] }},
    {{ "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2" }},
    {{ "bufferView": 2, "componentType": 5123, "count": 3, "type": "SCALAR" }}
  ],
  "images": [{{ "name": "paint", "uri": "paint.png" }}],
  "textures": [{{ "source": 0 }}],
  "materials": [{{ "name": "Paint", "emissiveTexture": {{ "index": 0 }}, "pbrMetallicRoughness": {{ "baseColorTexture": {{ "index": 0 }} }} }}],
  "meshes": [{{ "name": "Tri", "primitives": [
    {{ "attributes": {{ "POSITION": 0, "TEXCOORD_0": 1 }}, "indices": 2, "material": 0 }}
  ] }}],
  "nodes": [{{ "mesh": 0 }}],
  "scenes": [{{ "nodes": [0] }}],
  "scene": 0
}}"#,
        len = buf.len(),
        data = base64(&buf),
    )
    .into_bytes()
}

/// The base colour pixel and the emissive texture name of the first part of model `name`.
fn look(library: &MeshLibrary, name: &str) -> ([u8; 4], String) {
    let part = library.model(name).next().unwrap();
    let texture = library.texture(part.texture.as_deref().unwrap()).unwrap();
    let material = library.material(part.material.as_deref().unwrap()).unwrap();
    let emissive = material.emissive_texture.clone().unwrap();
    (texture.rgba[..4].try_into().unwrap(), emissive)
}

#[test]
fn material_reloads_when_its_texture_changes() {
    let dir = Dir::new("material");
    dir.write("models/thing.gltf", &gltf());
    dir.write("models/paint.png", &png([255, 0, 0, 255]));
    let mut loader = ModelLoader::default();
    loader.set_root(dir.path());
    let mut library = MeshLibrary::default();
    let first = loader.load(&mut library, "models/thing.gltf").unwrap();
    let (pixel, emissive) = look(&library, &first);
    assert_eq!(pixel, [255, 0, 0, 255]);
    assert!(library.texture(&emissive).is_some());
    // The model reads its texture: a change to the picture reaches the model.
    assert_eq!(loader.dependents("models/paint.png"), ["models/thing.gltf"]);
    assert_eq!(
        loader.dependents("models/thing.gltf"),
        ["models/thing.gltf"]
    );
    assert!(loader.dependents("models/other.png").is_empty());
    dir.write("models/paint.png", &png([0, 0, 255, 255]));
    let second = loader.reload(&mut library, "models/thing.gltf").unwrap();
    assert_ne!(
        second, first,
        "a new name, so caches by name take the new version"
    );
    let (pixel, new_emissive) = look(&library, &second);
    assert_eq!(pixel, [0, 0, 255, 255], "the new picture");
    assert_ne!(new_emissive, emissive, "the material names the new texture");
    assert_eq!(
        library.texture(&new_emissive).unwrap().rgba[..4],
        [0, 0, 255, 255]
    );
    // An entity that loads the model now gets the new version, without a new import.
    let imports = loader.imports();
    assert_eq!(
        loader.load(&mut library, "models/thing.gltf").unwrap(),
        second
    );
    assert_eq!(loader.imports(), imports);
    // The old version stays in the library until the host drops it.
    assert!(library.has_model(&first));
}

#[test]
fn bad_png_keeps_the_old_texture_with_a_coded_diagnostic() {
    let dir = Dir::new("bad-png");
    dir.write("models/paint.png", &png([0, 255, 0, 255]));
    let mut loader = ModelLoader::default();
    loader.set_root(dir.path());
    let mut library = MeshLibrary::default();
    let old = loader.texture(&mut library, "models/paint.png").unwrap();
    dir.write("models/paint.png", b"\x89PNG but not really");
    let error = loader.reload(&mut library, "models/paint.png").unwrap_err();
    assert!(
        error.code().to_string().starts_with("ATL-IMPORT-"),
        "{error}"
    );
    let kept = atlas_assets::kept_old("models/paint.png", None, &error).to_diagnostic();
    assert_eq!(kept.code.to_string(), "ATL-ASSET-0010");
    assert!(
        kept.message.contains("`models/paint.png`"),
        "{}",
        kept.message
    );
    assert_eq!(library.texture(&old).unwrap().rgba[..4], [0, 255, 0, 255]);
    assert_eq!(library.texture_names().count(), 1, "nothing was added");
    // A broken model keeps the old model the same way.
    dir.write("models/thing.gltf", &gltf());
    let model = loader.load(&mut library, "models/thing.gltf").unwrap();
    dir.write("models/thing.gltf", b"{ not json");
    assert!(loader.reload(&mut library, "models/thing.gltf").is_err());
    assert_eq!(loader.load(&mut library, "models/thing.gltf").ok(), None);
    assert!(library.has_model(&model), "the old model is still there");
}

/// A view texture (SCP-6) is no file: a black texel keeps its place until the renderer of a run
/// draws the camera into it.
#[test]
fn a_view_texture_is_a_black_texel_under_its_own_name() {
    let dir = Dir::new("view");
    let mut loader = ModelLoader::default();
    loader.set_root(dir.path());
    let mut library = MeshLibrary::default();
    assert_eq!(
        loader.texture(&mut library, "view:map").unwrap(),
        "view:map"
    );
    let texel = library.texture("view:map").unwrap();
    assert_eq!((texel.width, texel.height), (1, 1));
    assert_eq!(texel.rgba, [0, 0, 0, 255]);
    assert_eq!(
        loader.restore(&mut library, "view:map").unwrap(),
        "view:map"
    );
    assert!(loader.load(&mut library, "view:map").is_err(), "no model");
}

/// What the library holds: models, textures and materials.
fn held(library: &MeshLibrary) -> [usize; 3] {
    [
        library.model_names().count(),
        library.texture_names().count(),
        library.material_names().count(),
    ]
}

/// L-scene-render-09: the versions a reload replaced go when nothing draws them.
#[test]
fn a_model_reloaded_100_times_keeps_the_library_counts() {
    let dir = Dir::new("versions");
    dir.write("models/thing.gltf", &gltf());
    dir.write("models/paint.png", &png([0, 0, 0, 255]));
    dir.write("models/sign.png", &png([0, 0, 9, 255]));
    let mut loader = ModelLoader::default();
    loader.set_root(dir.path());
    let mut library = MeshLibrary::default();
    let mut model = loader.load(&mut library, "models/thing.gltf").unwrap();
    let mut sign = loader.texture(&mut library, "models/sign.png").unwrap();
    let start = held(&library);
    for n in 1..=100 {
        dir.write("models/paint.png", &png([n, 0, 0, 255]));
        dir.write("models/sign.png", &png([n, 0, 9, 255]));
        let (old, old_sign) = (model, sign);
        model = loader.reload(&mut library, "models/thing.gltf").unwrap();
        sign = loader.reload(&mut library, "models/sign.png").unwrap();
        loader.forget_replaced(&mut library, &|_| false);
        assert!(!library.has_model(&old) && library.has_model(&model));
        assert!(library.texture(&old_sign).is_none() && library.texture(&sign).is_some());
        assert_eq!(held(&library), start, "reload {n}");
    }
}

/// A version something still draws, or one that another path has, stays until it does not.
#[test]
fn a_replaced_version_in_use_stays() {
    let dir = Dir::new("in-use");
    dir.write("models/thing.gltf", &gltf());
    dir.write("models/copy.gltf", &gltf());
    dir.write("models/paint.png", &png([0, 0, 0, 255]));
    let mut loader = ModelLoader::default();
    loader.set_root(dir.path());
    let mut library = MeshLibrary::default();
    let first = loader.load(&mut library, "models/thing.gltf").unwrap();
    assert_eq!(
        loader.load(&mut library, "models/copy.gltf").unwrap(),
        first,
        "equal bytes, one entry"
    );
    dir.write("models/paint.png", &png([1, 0, 0, 255]));
    let second = loader.reload(&mut library, "models/thing.gltf").unwrap();
    loader.forget_replaced(&mut library, &|_| false);
    assert!(library.has_model(&first), "the other path has it");
    loader.reload(&mut library, "models/copy.gltf").unwrap();
    loader.forget_replaced(&mut library, &|name| name == first);
    assert!(library.has_model(&first), "something draws it");
    loader.forget_replaced(&mut library, &|_| false);
    assert!(!library.has_model(&first), "now nothing does");
    // Back to the first picture: the name that went comes back and is the version in use.
    dir.write("models/paint.png", &png([0, 0, 0, 255]));
    let third = loader.reload(&mut library, "models/thing.gltf").unwrap();
    dir.write("models/paint.png", &png([1, 0, 0, 255]));
    assert_eq!(
        loader.reload(&mut library, "models/thing.gltf").unwrap(),
        second
    );
    loader.forget_replaced(&mut library, &|_| false);
    assert!(!library.has_model(&third) && library.has_model(&second));
}
