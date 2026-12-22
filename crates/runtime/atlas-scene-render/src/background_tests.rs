//! Files loaded on a worker (BL-1): a file loads off the calling thread and is joined later,
//! a known file starts no thread, a failure is told once, and the uploads a frame stages stay in
//! their budget, a picture larger than the budget still arrives, and a model's parts come only
//! when everything they use is staged.

use std::sync::Arc;

use atlas_math::Mat4;
use atlas_render::{Material, MeshData, Mips, SamplerDesc};

use crate::background::{Kind, Loads, Status};
use crate::items::{Shape, ViewItem};
use crate::loader::ModelLoader;
use crate::loader_tests::{gltf, png, Dir};
use crate::meshes::{MaterialData, MeshLibrary, ModelPart, TextureData};
use crate::staging::{stage, Budget};
use crate::table::{DrawTable, Ids, Uploads};

/// A loader over `dir` whose loads go to the worker.
fn background(dir: &Dir) -> (ModelLoader, MeshLibrary, Loads) {
    let mut loader = ModelLoader::default();
    loader.set_root(dir.path());
    let mut loads = Loads::default();
    loads.set_background(true);
    (loader, MeshLibrary::default(), loads)
}

#[test]
fn a_file_loads_on_the_worker_and_is_joined_later() {
    let dir = Dir::new("bg-worker");
    dir.write("models/thing.gltf", &gltf());
    dir.write("models/paint.png", &png([255, 0, 0, 255]));
    let (mut loader, mut library, mut loads) = background(&dir);
    let settled = loads.request(&mut loader, &mut library, "models/thing.gltf", Kind::Model);
    assert!(!settled, "on the worker, not in place");
    assert_eq!(loads.threads(), 1);
    assert!(library.model_names().next().is_none(), "nothing joined yet");
    loads.finish(&mut loader, &mut library);
    let Status::Ready(name) = loads.status("models/thing.gltf") else {
        panic!("not ready");
    };
    assert!(library.has_model(&name));
    let part = library.model(&name).next().unwrap();
    let texture = part.texture.clone().unwrap();
    assert!(
        library.mips(&texture).is_some(),
        "the mips came from the worker"
    );
    assert_eq!(loads.waiting(), 0);
    assert_eq!(loader.dependents("models/paint.png"), ["models/thing.gltf"]);
}

#[test]
fn a_known_file_starts_no_thread() {
    let dir = Dir::new("bg-known");
    dir.write("models/thing.gltf", &gltf());
    dir.write("models/paint.png", &png([255, 0, 0, 255]));
    let (mut loader, mut library, mut loads) = background(&dir);
    loader.load(&mut library, "models/thing.gltf").unwrap();
    assert!(loads.request(&mut loader, &mut library, "models/thing.gltf", Kind::Model));
    assert!(loads.request(&mut loader, &mut library, "view:mirror", Kind::Picture));
    assert_eq!(loads.threads(), 0, "nothing to read: no thread");
    let in_place = &mut Loads::default();
    assert!(in_place.request(&mut loader, &mut library, "models/paint.png", Kind::Picture));
    assert_eq!(in_place.threads(), 0, "a run that waits loads in place");
}

#[test]
fn a_failed_file_is_told_once() {
    let dir = Dir::new("bg-failed");
    let (mut loader, mut library, mut loads) = background(&dir);
    loads.request(&mut loader, &mut library, "models/none.gltf", Kind::Model);
    loads.finish(&mut loader, &mut library);
    let Status::Failed(Some(error)) = loads.status("models/none.gltf") else {
        panic!("not failed");
    };
    assert!(error.to_string().contains("ATL-"), "{error}");
    assert!(matches!(
        loads.status("models/none.gltf"),
        Status::Failed(None)
    ));
    assert!(
        loads.request(&mut loader, &mut library, "models/none.gltf", Kind::Model),
        "settled, not loaded again"
    );
    assert_eq!(loads.waiting(), 0);
}

/// A picture of `side` by `side` texels with its mips made ahead.
fn picture(library: &mut MeshLibrary, name: &str, side: u32) {
    let data = TextureData {
        width: side,
        height: side,
        rgba: vec![128; (side * side * 4) as usize],
        srgb: true,
        sampler: SamplerDesc::default(),
    };
    let mips = Mips::of(side, side, &data.rgba, true).unwrap();
    library.add_texture_with_mips(name, data, Arc::new(mips));
}

/// Model `m`: one triangle whose material samples `count` pictures of `side` texels.
fn model(count: usize, side: u32) -> (MeshLibrary, Vec<ViewItem>) {
    let mut library = MeshLibrary::default();
    let names: Vec<String> = (0..count).map(|i| format!("m/t{i}")).collect();
    for name in &names {
        picture(&mut library, name, side);
    }
    let slot = |i: usize| names.get(i).cloned();
    let material = MaterialData {
        material: Material::default(),
        metallic_roughness_texture: slot(1),
        normal_texture: slot(2),
        occlusion_texture: None,
        emissive_texture: slot(3),
    };
    library.add_material("m/paint", material);
    let mesh = MeshData {
        positions: vec![[0.0; 3]; 3],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        indices: vec![0, 1, 2],
        ..MeshData::cuboid([0.5; 3])
    };
    let part = ModelPart {
        mesh,
        matrix: Mat4::IDENTITY,
        color: [1.0; 4],
        texture: slot(0),
        material: Some("m/paint".to_owned()),
    };
    library.add_model("m", vec![part]);
    let items = vec![ViewItem {
        entity: "ent_a".to_owned(),
        shape: Shape::Model {
            model: "m".to_owned(),
            part: 0,
        },
        matrix: Mat4::IDENTITY,
        color: [1.0; 4],
        texture: slot(0),
        material: Some("m/paint".to_owned()),
    }];
    (library, items)
}

/// One frame: the parts if they came, and what the table hands a renderer.
fn frame(
    table: &mut DrawTable,
    library: &MeshLibrary,
    items: &[ViewItem],
    bytes: usize,
    staged: &mut Vec<String>,
) -> (Option<usize>, Uploads) {
    let before = table.ids();
    let mut budget = Budget::new(bytes);
    let parts = stage(table, library, items, &mut budget, staged).map(|p| p.len());
    (parts, table.changes(&before, library))
}

#[test]
fn the_upload_of_a_frame_stays_in_its_budget() {
    // Four pictures of 256 by 256: 256 KiB each and a third more of mips.
    let (library, items) = model(4, 256);
    let one = 256 * 256 * 4 * 4 / 3;
    let budget = 2 * one + one / 2;
    let (mut table, mut staged) = (DrawTable::default(), Vec::new());
    let mut frames = Vec::new();
    loop {
        let (parts, uploads) = frame(&mut table, &library, &items, budget, &mut staged);
        assert!(
            uploads.bytes() <= budget,
            "{} over {budget}",
            uploads.bytes()
        );
        assert_eq!(
            uploads.mips.len(),
            uploads.textures.len(),
            "mips made ahead"
        );
        frames.push(uploads.textures.len());
        if let Some(parts) = parts {
            assert_eq!(parts, 1);
            break;
        }
        assert!(frames.len() < 8, "never came: {frames:?}");
    }
    assert_eq!(
        frames,
        [2, 2],
        "two pictures a frame, the parts with the last"
    );
    assert!(staged.is_empty());
    // A model whose pictures are on the table comes at once, with nothing to upload.
    let (parts, uploads) = frame(&mut table, &library, &items, budget, &mut staged);
    assert_eq!(parts, Some(1));
    assert_eq!(uploads.bytes(), 0);
}

#[test]
fn a_large_texture_still_arrives() {
    let (library, items) = model(1, 512);
    let (mut table, mut staged) = (DrawTable::default(), Vec::new());
    let (parts, uploads) = frame(&mut table, &library, &items, 1024, &mut staged);
    assert_eq!(
        uploads.textures.len(),
        1,
        "the first object of a frame always fits"
    );
    assert!(uploads.bytes() > 1024);
    assert_eq!(parts, None, "its mesh waits for the next frame");
    let (parts, uploads) = frame(&mut table, &library, &items, 1024, &mut staged);
    assert_eq!(parts, Some(1));
    assert_eq!((uploads.meshes.len(), uploads.textures.len()), (1, 0));
}

#[test]
fn a_staged_picture_stays_until_its_parts_come() {
    let (library, items) = model(2, 64);
    let (mut table, mut staged) = (DrawTable::default(), Vec::new());
    let (parts, _) = frame(&mut table, &library, &items, 1, &mut staged);
    assert_eq!((parts, staged.len()), (None, 1));
    // Nothing draws it yet: it is kept all the same.
    table.keep_used(&library, &[]);
    assert_eq!(table.ids().textures.len(), 1);
    table.unhold(staged.iter().map(String::as_str));
    table.keep_used(&library, &[]);
    assert_eq!(table.ids(), Ids::default(), "let go, it is freed");
}
