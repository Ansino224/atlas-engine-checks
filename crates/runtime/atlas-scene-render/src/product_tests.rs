//! Imported products: the same model and picture come back, damaged bytes are coded errors that
//! allocate nothing they do not hold, and a loader over products draws what one over the folder
//! draws.

use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_assets::errors::PACK_HASH_MISMATCH;
use atlas_assets::{product_path, EntryKind, Project, ProjectPath};
use atlas_core::fuzz::mutations;
use atlas_import::ImporterSet;
use atlas_math::{Mat4, Vec3};
use atlas_render::{
    AddressMode, AlphaMode, FilterMode, Material, MeshData, SamplerDesc, VertexSkin,
};

use crate::loader::ModelLoader;
use crate::loader_tests::{gltf, png, Dir};
use crate::meshes::{MaterialData, MeshLibrary, ModelPart, TextureData};
use crate::model::Converted;
use crate::product::{cook_product, decode_model, decode_picture, encode_model, encode_picture};

fn sampler() -> SamplerDesc {
    SamplerDesc {
        mag_filter: FilterMode::Nearest,
        min_filter: FilterMode::Linear,
        mip_filter: FilterMode::Nearest,
        address_u: AddressMode::Mirror,
        address_v: AddressMode::Clamp,
        anisotropy: 16,
    }
}

pub(crate) fn picture() -> TextureData {
    TextureData {
        width: 2,
        height: 3,
        rgba: (0..24).collect(),
        srgb: true,
        sampler: sampler(),
    }
}

/// A model with every field a product holds: a plain part, a masked skinned part with all its
/// streams and a full material, and a blended part with nothing.
pub(crate) fn model(name: &str) -> Converted {
    let key = |label: &str| format!("{name}/{label}");
    let grid = SamplerDesc::new(FilterMode::Linear, AddressMode::Repeat);
    let triangle = || MeshData {
        positions: vec![[0.0, 0.5, -1.0], [1.0, 0.0, 0.0], [0.0, 2.0, 0.0]],
        normals: vec![[0.0, 1.0, 0.0]; 3],
        indices: vec![0, 1, 2, 2, 1, 0],
        uvs: Vec::new(),
        tangents: Vec::new(),
        double_sided: false,
        alpha: AlphaMode::Opaque,
        skin: None,
    };
    let part = |mesh, texture: Option<&str>, material: Option<&str>| ModelPart {
        mesh,
        matrix: Mat4::from_translation(Vec3::new(1.5, -2.25, 1e6)),
        color: [0.25, 0.5, 0.75, 1.0],
        texture: texture.map(key),
        material: material.map(key),
    };
    let skinned = MeshData {
        uvs: vec![[0.0, 1.0], [0.5, 0.25], [1.0, 0.0]],
        tangents: vec![[1.0, 0.0, 0.0, -1.0]; 3],
        double_sided: true,
        alpha: AlphaMode::Mask { cutoff: 0.375 },
        skin: Some(VertexSkin {
            joints: vec![[0, 1, 2, 65_535]; 3],
            weights: vec![[0.5, 0.25, 0.25, 0.0]; 3],
        }),
        ..triangle()
    };
    let glass = MeshData {
        alpha: AlphaMode::Blend,
        ..triangle()
    };
    let full = MaterialData {
        material: Material {
            metallic: 0.75,
            roughness: 0.125,
            normal_scale: 2.0,
            occlusion_strength: 0.5,
            emissive: [4.0, 0.0, 0.25],
            ..Material::default()
        },
        metallic_roughness_texture: Some(key("grid")),
        normal_texture: Some(key("paint")),
        occlusion_texture: None,
        emissive_texture: Some(key("grid")),
    };
    let plain = MaterialData {
        material: Material::default(),
        metallic_roughness_texture: None,
        normal_texture: None,
        occlusion_texture: Some(key("paint")),
        emissive_texture: None,
    };
    Converted {
        parts: vec![
            part(triangle(), Some("paint"), None),
            part(skinned, None, Some("full")),
            part(glass, None, Some("plain")),
        ],
        textures: vec![
            (key("paint"), picture()),
            (
                key("grid"),
                TextureData {
                    width: 1,
                    height: 1,
                    rgba: vec![9, 8, 7, 6],
                    srgb: false,
                    sampler: grid,
                },
            ),
        ],
        materials: vec![(key("full"), full), (key("plain"), plain)],
    }
}

fn refused<T: std::fmt::Debug>(result: atlas_core::Result<T>) -> String {
    let error = result.unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PACK-0013", "{error}");
    assert!(error.to_string().contains("`the/entry`"), "{error}");
    error.to_string()
}

#[test]
fn a_model_product_gives_the_model_back_under_any_name() {
    let bytes = encode_model(&model(""));
    for name in ["", "model/abc"] {
        assert_eq!(
            decode_model("the/entry", name, &bytes).unwrap(),
            model(name)
        );
    }
    let empty = Converted::default();
    let back = decode_model("the/entry", "m", &encode_model(&empty)).unwrap();
    assert_eq!(back, empty);
}

#[test]
fn a_picture_product_gives_the_picture_back() {
    let bytes = encode_picture(&picture());
    assert_eq!(decode_picture("the/entry", &bytes).unwrap(), picture());
}

#[test]
fn a_truncated_product_is_a_coded_error() {
    let bytes = encode_model(&model(""));
    assert!(bytes.len() > 500, "{}", bytes.len());
    for end in 0..bytes.len() {
        refused(decode_model("the/entry", "m", &bytes[..end]));
    }
    refused(decode_model("the/entry", "m", &[&bytes[..], &[0]].concat()));
    let bytes = encode_picture(&picture());
    for end in 0..bytes.len() {
        refused(decode_picture("the/entry", &bytes[..end]));
    }
    refused(decode_picture("the/entry", &[&bytes[..], &[0]].concat()));
    // One kind is not the other, and a file is neither.
    refused(decode_picture("the/entry", &encode_model(&model(""))));
    refused(decode_model("the/entry", "m", &bytes));
    refused(decode_picture("the/entry", &png([1, 2, 3, 4])));
    refused(decode_model("the/entry", "m", &gltf()));
}

#[test]
fn a_newer_product_is_refused_naming_its_version() {
    for (mut bytes, model) in [
        (encode_model(&model("")), true),
        (encode_picture(&picture()), false),
    ] {
        bytes[8..12].copy_from_slice(&2_u32.to_le_bytes());
        let text = if model {
            refused(decode_model("the/entry", "m", &bytes))
        } else {
            refused(decode_picture("the/entry", &bytes))
        };
        assert!(text.contains("version 2"), "{text}");
        bytes[8..12].copy_from_slice(&0_u32.to_le_bytes());
        let text = if model {
            refused(decode_model("the/entry", "m", &bytes))
        } else {
            refused(decode_picture("the/entry", &bytes))
        };
        assert!(text.contains("version 0"), "{text}");
    }
}

/// Fuzz-lite of both kinds: a damaged product is refused with the code or is a whole product (it
/// is written back to the same bytes), and it never panics.
#[test]
fn damaged_products_are_refused_or_whole() {
    let (whole, mut accepted) = (encode_model(&model("")), 0);
    for bytes in mutations(&whole, 20_000) {
        match decode_model("the/entry", "", &bytes) {
            Ok(back) => {
                accepted += 1;
                assert_eq!(encode_model(&back), bytes);
            }
            Err(error) => assert_eq!(error.code().to_string(), "ATL-PACK-0013"),
        }
    }
    assert!(accepted > 0, "a changed coordinate is a whole product");
    let whole = encode_picture(&picture());
    for bytes in mutations(&whole, 5_000) {
        match decode_picture("the/entry", &bytes) {
            Ok(back) => assert_eq!(encode_picture(&back), bytes),
            Err(error) => assert_eq!(error.code().to_string(), "ATL-PACK-0013"),
        }
    }
}

/// What the layout cannot say by itself: streams of other lengths, corners and names that are
/// not there, numbers that are not finite.
#[test]
fn a_product_that_contradicts_itself_is_refused() {
    let with = |change: &dyn Fn(&mut Converted)| {
        let mut model = model("");
        change(&mut model);
        refused(decode_model("the/entry", "m", &encode_model(&model)))
    };
    let part = |change: &dyn Fn(&mut ModelPart)| with(&|m| change(&mut m.parts[1]));
    let mesh = |change: &dyn Fn(&mut MeshData)| part(&|p| change(&mut p.mesh));
    let texture = |change: &dyn Fn(&mut TextureData)| with(&|m| change(&mut m.textures[0].1));
    let skin = |change: &dyn Fn(&mut VertexSkin)| mesh(&|m| change(m.skin.as_mut().unwrap()));
    mesh(&|m| m.normals.truncate(2));
    mesh(&|m| m.uvs.truncate(2));
    mesh(&|m| m.tangents.truncate(1));
    mesh(&|m| m.indices.truncate(4));
    mesh(&|m| m.indices[5] = 3);
    skin(&|s| s.joints.truncate(2));
    skin(&|s| s.weights.truncate(2));
    mesh(&|m| m.positions[2][1] = f32::NAN);
    mesh(&|m| m.normals[0][0] = f32::INFINITY);
    mesh(&|m| m.alpha = AlphaMode::Mask { cutoff: 1.5 });
    part(&|p| p.color[3] = f32::NAN);
    part(&|p| p.matrix = Mat4::from_translation(Vec3::new(f64::INFINITY, 0.0, 0.0)));
    part(&|p| p.texture = Some("/none".to_owned()));
    part(&|p| p.material = Some("/none".to_owned()));
    with(&|m| m.materials[0].1.normal_texture = Some("/none".to_owned()));
    with(&|m| m.materials[0].1.material.roughness = f32::NAN);
    with(&|m| m.textures[1].0 = "/paint".to_owned());
    with(&|m| m.materials[1].0 = "/full".to_owned());
    texture(&|t| t.width = 0);
    texture(&|t| t.height = 4);
    texture(&|t| t.rgba.truncate(20));
    texture(&|t| t.sampler.anisotropy = 17);
    let picture = |change: &dyn Fn(&mut TextureData)| {
        let mut data = picture();
        change(&mut data);
        refused(decode_picture("the/entry", &encode_picture(&data)))
    };
    picture(&|t| t.height = u32::MAX);
    picture(&|t| t.rgba.clear());
    picture(&|t| {
        t.width = 0;
        t.rgba.clear();
    });
    picture(&|t| t.sampler.anisotropy = 0);
}

/// The project of the loader tests: a textured model and a picture.
fn project(name: &str) -> Dir {
    let dir = Dir::new(name);
    dir.write("models/thing.gltf", &gltf());
    dir.write("models/paint.png", &png([255, 128, 0, 255]));
    dir.write("wood.png", &png([1, 2, 3, 255]));
    dir
}

/// The entry of kind `kind` of `source`, cooked.
fn cooked(dir: &Dir, source: &str, kind: EntryKind) -> (String, Vec<u8>) {
    let files = Project::open(dir.path()).unwrap();
    let set = ImporterSet::standard();
    let path = ProjectPath::new(source).unwrap();
    let bytes = cook_product(&files, &set, &path, kind).unwrap().unwrap();
    (product_path(source, kind).unwrap(), bytes)
}

#[test]
fn a_loader_over_products_loads_what_one_over_the_folder_loads() {
    let dir = project("products");
    let mut folder = ModelLoader::default();
    folder.set_root(dir.path());
    let entries: BTreeMap<String, Vec<u8>> = [
        cooked(&dir, "models/thing.gltf", EntryKind::Model),
        cooked(&dir, "wood.png", EntryKind::Picture),
        ("models/cut.gltf.model".to_owned(), b"ATLM".to_vec()),
    ]
    .into();
    drop(dir);
    let dir = project("products-folder");
    folder.set_root(dir.path());
    let mut packed = ModelLoader::default();
    packed.set_products(Arc::new(move |path: &str| {
        entries
            .get(path)
            .cloned()
            .ok_or_else(|| std::io::ErrorKind::NotFound.into())
    }));
    let mut packed = packed.clone();
    let (mut a, mut b) = (MeshLibrary::default(), MeshLibrary::default());
    let one = folder.load(&mut a, "models/thing.gltf").unwrap();
    let two = packed.load(&mut b, "models/thing.gltf").unwrap();
    assert_eq!(a.model(&one).count(), 1);
    let strip = |name: &str, part: &ModelPart| {
        let label = |key: &Option<String>| key.as_ref().map(|k| k.replacen(name, "", 1));
        ModelPart {
            texture: label(&part.texture),
            material: label(&part.material),
            ..part.clone()
        }
    };
    let parts = |library: &MeshLibrary, name: &str| -> Vec<ModelPart> {
        library.model(name).map(|p| strip(name, p)).collect()
    };
    assert_eq!(parts(&a, &one), parts(&b, &two));
    assert_eq!(a.texture_names().count(), b.texture_names().count());
    for (x, y) in a.texture_names().zip(b.texture_names()) {
        assert_eq!(a.texture(x), b.texture(y));
    }
    let wood = packed.texture(&mut b, "wood.png").unwrap();
    let real = folder.texture(&mut a, "wood.png").unwrap();
    assert!(a.texture(&real).is_some());
    assert_eq!(a.texture(&real), b.texture(&wood));
    // A second load is the first.
    assert_eq!(packed.load(&mut b, "models/thing.gltf").unwrap(), two);
    assert_eq!(packed.imports(), 1);
    // No product, and a cut one.
    let code = |result: atlas_core::Result<String>| result.unwrap_err().code().to_string();
    assert_eq!(code(packed.load(&mut b, "models/no.gltf")), "ATL-PACK-0012");
    assert_eq!(code(packed.texture(&mut b, "no.png")), "ATL-PACK-0012");
    assert_eq!(
        code(packed.load(&mut b, "models/cut.gltf")),
        "ATL-PACK-0013"
    );
    assert_eq!(code(packed.load(&mut b, "../x.gltf")), "ATL-ASSET-0003");
    // One the pack refuses keeps the pack's code.
    let mut damaged = ModelLoader::default();
    damaged.set_products(Arc::new(|path: &str| {
        let refused = atlas_core::err!(PACK_HASH_MISMATCH, path = path, file = "game");
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            refused,
        ))
    }));
    assert_eq!(
        code(damaged.load(&mut b, "models/thing.gltf")),
        "ATL-PACK-0003"
    );
}

#[test]
fn a_product_of_the_wrong_file_is_the_loaders_error() {
    let dir = project("wrong");
    let files = Project::open(dir.path()).unwrap();
    let set = ImporterSet::standard();
    let cook = |source: &str, kind| {
        let path = ProjectPath::new(source).unwrap();
        cook_product(&files, &set, &path, kind)
    };
    let code = |result: atlas_core::Result<Option<Vec<u8>>>| result.unwrap_err().code().to_string();
    assert_eq!(code(cook("wood.png", EntryKind::Model)), "ATL-DRAW-0002");
    assert_eq!(
        code(cook("models/thing.gltf", EntryKind::Picture)),
        "ATL-DRAW-0002"
    );
    assert_eq!(cook("wood.png", EntryKind::Other).unwrap(), None);
    dir.write("wood.png", b"not a picture");
    assert!(code(cook("wood.png", EntryKind::Picture)).starts_with("ATL-IMPORT-"));
}
