//! Dense renderer ids: first-use order, one id per shape and texture, the upload lists in id
//! order, and items whose mesh the library does not hold left out.

use atlas_math::Mat4;

use atlas_render::{DrawItem, Material, MeshData, Renderer, SamplerDesc};

use crate::items::{Shape, ViewItem};
use crate::meshes::{MaterialData, MeshLibrary, ModelPart, TextureData};
use crate::table::{DrawTable, GpuObjects, Ids, Part, Uploads};
use atlas_render::Mips;

fn item(shape: Shape, texture: Option<&str>) -> ViewItem {
    ViewItem {
        entity: "ent".into(),
        shape,
        matrix: Mat4::IDENTITY,
        color: [1.0; 4],
        texture: texture.map(str::to_owned),
        material: None,
    }
}

#[test]
fn ids_are_dense_in_first_use_order_and_lists_follow_them() {
    let mut library = MeshLibrary::default();
    library.add_model(
        "m",
        vec![ModelPart {
            mesh: atlas_render::MeshData::cuboid([1.0; 3]),
            matrix: Mat4::IDENTITY,
            color: [1.0; 4],
            texture: None,
            material: None,
        }],
    );
    library.add_texture(
        "t",
        TextureData {
            width: 2,
            height: 1,
            rgba: vec![0; 8],
            srgb: true,
            sampler: atlas_render::SamplerDesc::default(),
        },
    );
    let model = Shape::Model {
        model: "m".into(),
        part: 0,
    };
    let mut table = DrawTable::default();
    let parts = table.resolve(
        &library,
        &[
            item(Shape::Sphere, None),
            item(model.clone(), Some("t")),
            item(Shape::Sphere, Some("missing")),
            item(
                Shape::Model {
                    model: "gone".into(),
                    part: 0,
                },
                None,
            ),
        ],
    );
    assert_eq!(parts.len(), 3, "the item with no mesh is left out");
    assert_eq!(
        parts
            .iter()
            .map(|p| (p.mesh, p.texture))
            .collect::<Vec<_>>(),
        [(0, None), (1, Some(0)), (0, None)]
    );
    assert_eq!(table.shape(1), Some(&model));
    assert_eq!(table.texture(0), Some("t"));
    let meshes = table.meshes(&library);
    assert_eq!(meshes.len(), 2);
    assert_eq!(Some(&meshes[1]), library.mesh(&model));
    assert_eq!(table.textures(&library)[0].width, 2);
}

#[test]
fn a_skinned_shape_gets_one_id_per_entity() {
    // AN-5: each entity poses its own copy of a skinned mesh; a plain shape stays shared.
    let mut skinned = atlas_render::MeshData::cuboid([0.5; 3]);
    let count = skinned.positions.len();
    skinned.skin = Some(atlas_render::VertexSkin {
        joints: vec![[0; 4]; count],
        weights: vec![[1.0, 0.0, 0.0, 0.0]; count],
    });
    let mut library = MeshLibrary::default();
    library.add_model(
        "rig",
        vec![ModelPart {
            mesh: skinned,
            matrix: Mat4::IDENTITY,
            color: [1.0; 4],
            texture: None,
            material: None,
        }],
    );
    let rig = Shape::Model {
        model: "rig".into(),
        part: 0,
    };
    let of = |entity: &str, shape: &Shape| ViewItem {
        entity: entity.into(),
        ..item(shape.clone(), None)
    };
    let mut table = DrawTable::default();
    let parts = table.resolve(
        &library,
        &[
            of("ent_a", &rig),
            of("ent_a", &Shape::Cuboid),
            of("ent_b", &rig),
            of("ent_b", &Shape::Cuboid),
            of("ent_a", &rig),
        ],
    );
    let ids: Vec<usize> = parts.iter().map(|p| p.mesh).collect();
    assert_eq!(ids, [0, 1, 2, 1, 0]);
    assert!(table.is_skinned(0) && table.is_skinned(2));
    assert!(!table.is_skinned(1) && !table.is_skinned(3));
    let meshes = table.meshes(&library);
    assert_eq!(meshes.len(), 3);
    assert!(meshes[0].skin.is_some() && meshes[2].skin.is_some());
}

/// One texel of `rgba`.
fn texel(rgba: [u8; 4]) -> TextureData {
    TextureData {
        width: 1,
        height: 1,
        rgba: rgba.to_vec(),
        srgb: true,
        sampler: SamplerDesc::default(),
    }
}

/// A cuboid as the model `name`, with a texture of `rgba` and a material that samples it; what
/// an entity that shows it draws.
fn add_model(library: &mut MeshLibrary, name: &str, rgba: [u8; 4]) -> ViewItem {
    let (texture, material) = (format!("{name}/paint"), format!("{name}/look"));
    library.add_texture(&texture, texel(rgba));
    library.add_material(
        &material,
        MaterialData {
            material: Material::default(),
            metallic_roughness_texture: None,
            normal_texture: None,
            occlusion_texture: None,
            emissive_texture: Some(texture.clone()),
        },
    );
    library.add_model(
        name,
        vec![ModelPart {
            mesh: MeshData::cuboid([0.5; 3]),
            matrix: Mat4::IDENTITY,
            color: [1.0; 4],
            texture: Some(texture.clone()),
            material: Some(material.clone()),
        }],
    );
    let model = Shape::Model {
        model: name.into(),
        part: 0,
    };
    ViewItem {
        material: Some(material),
        ..item(model, Some(&texture))
    }
}

/// The counts of meshes, textures and materials: of the library, the table and the renderer.
fn counts(library: &MeshLibrary, table: &DrawTable, r: &Renderer) -> [[usize; 3]; 3] {
    let ids = table.ids();
    [
        [
            library.model_names().count(),
            library.texture_names().count(),
            library.material_names().count(),
        ],
        [ids.meshes.len(), ids.textures.len(), ids.materials.len()],
        [r.mesh_count(), r.texture_count(), r.material_count()],
    ]
}

fn draw_items(parts: &[Part]) -> Vec<DrawItem> {
    let item = |p: &Part| DrawItem {
        mesh: p.mesh,
        matrix: p.matrix,
        color: p.color,
        texture: p.texture,
        material: p.material,
    };
    parts.iter().map(item).collect()
}

/// The test device (`ATLAS_TEST_GPU=software` for the software one) and a renderer on it.
fn renderer() -> Option<(atlas_rhi::Gpu, Renderer)> {
    let gpu = crate::environment_tests::gpu()?;
    let r = Renderer::new(&gpu, atlas_rhi::TextureFormat::Rgba8Unorm).unwrap();
    Some((gpu, r))
}

#[test]
fn load_and_unload_a_scene_100_times_keeps_the_counts() {
    let Some((gpu, mut r)) = renderer() else {
        return;
    };
    let mut library = MeshLibrary::default();
    let mut table = DrawTable::default();
    let mut objects = GpuObjects::default();
    // What stays: a box every scene draws.
    table.resolve(&library, &[item(Shape::Cuboid, None)]);
    let uploads = table.uploads(&library);
    objects.apply(&gpu, &mut r, &uploads).unwrap();
    let start = counts(&library, &table, &r);
    assert_eq!(start, [[0; 3], [1, 0, 0], [1, 0, 0]]);
    for _ in 0..100 {
        let before = table.ids();
        let scene = [
            item(Shape::Cuboid, None),
            add_model(&mut library, "model/a", [255, 0, 0, 255]),
            add_model(&mut library, "model/b", [0, 255, 0, 255]),
        ];
        let parts = table.resolve(&library, &scene);
        assert_eq!(parts.len(), 3);
        let loaded = table.changes(&before, &library);
        assert_eq!(loaded.meshes.len(), 2, "only what the scene added");
        objects.apply(&gpu, &mut r, &loaded).unwrap();
        assert_eq!(counts(&library, &table, &r), [[2; 3], [3, 2, 2], [3, 2, 2]]);
        let mut items = draw_items(&parts);
        objects.map(&mut items);
        assert_eq!(items.len(), 3, "everything of the scene is drawn");

        let before = table.ids();
        library.remove_model("model/a");
        library.remove_model("model/b");
        table.forget_missing(&library);
        let unloaded = table.changes(&before, &library);
        objects.apply(&gpu, &mut r, &unloaded).unwrap();
        assert_eq!(counts(&library, &table, &r), start);
        let mut items = draw_items(&parts);
        objects.map(&mut items);
        assert_eq!(items.len(), 1, "what was unloaded draws nothing");
    }
    assert!(gpu.take_errors().is_empty());
}

/// An id used after its removal never names the object that took its place, in the table and on
/// the renderer.
#[test]
fn a_removed_id_never_names_what_took_its_place() {
    let Some((gpu, mut r)) = renderer() else {
        return;
    };
    let mut library = MeshLibrary::default();
    let mut table = DrawTable::default();
    let mut objects = GpuObjects::default();
    let old = add_model(&mut library, "model/old", [255, 0, 0, 255]);
    let old = table.resolve(&library, &[old]);
    objects
        .apply(&gpu, &mut r, &table.uploads(&library))
        .unwrap();
    let before = table.ids();
    library.remove_model("model/old");
    table.forget_missing(&library);
    let new = add_model(&mut library, "model/new", [0, 0, 255, 255]);
    let new = table.resolve(&library, &[new]);
    assert_ne!(old[0].mesh, new[0].mesh);
    assert_ne!(old[0].texture, new[0].texture);
    assert_ne!(old[0].material, new[0].material);
    assert!(table.shape(old[0].mesh).is_none());
    assert!(table.texture(old[0].texture.unwrap()).is_none());
    objects
        .apply(&gpu, &mut r, &table.changes(&before, &library))
        .unwrap();
    let mut items = draw_items(&old);
    objects.map(&mut items);
    assert!(items.is_empty(), "the old parts draw nothing: {items:?}");
    // Half stale: the mesh is there and its texture or material is gone.
    let mut half = draw_items(&new);
    half[0].texture = old[0].texture;
    objects.map(&mut half);
    assert!(half.is_empty(), "never a texture of another object");
    let mut items = draw_items(&new);
    objects.map(&mut items);
    assert_eq!(items.len(), 1);
    assert!(items[0].texture.is_some() && items[0].material.is_some());
}

/// A renderer made again gets what is alive now, under the ids the parts already have.
#[test]
fn a_fresh_renderer_gets_only_what_is_alive() {
    let Some((gpu, mut r)) = renderer() else {
        return;
    };
    let mut library = MeshLibrary::default();
    let mut table = DrawTable::default();
    let gone = add_model(&mut library, "model/gone", [1, 2, 3, 255]);
    let kept = add_model(&mut library, "model/kept", [4, 5, 6, 255]);
    let parts = table.resolve(&library, &[gone, kept]);
    library.remove_model("model/gone");
    table.forget_missing(&library);
    let uploads = table.uploads(&library);
    assert_eq!(uploads.meshes.len(), 1);
    let mut objects = GpuObjects::default();
    objects.apply(&gpu, &mut r, &uploads).unwrap();
    assert_eq!(
        [r.mesh_count(), r.texture_count(), r.material_count()],
        [1; 3]
    );
    let mut items = draw_items(&parts);
    objects.map(&mut items);
    assert_eq!(items.len(), 1);
    assert_eq!(r.texture_size(items[0].texture.unwrap()), Some((1, 1, 1)));
    // The same uploads again change nothing (a change sent before the renderer was made again).
    objects.apply(&gpu, &mut r, &uploads).unwrap();
    assert_eq!(r.mesh_count(), 1);
}

/// Changes nobody took yet are put together: what came and went is not uploaded.
#[test]
fn waiting_changes_drop_what_came_and_went() {
    let mut library = MeshLibrary::default();
    let mut table = DrawTable::default();
    let mut waiting = Uploads::default();
    let first = add_model(&mut library, "model/0", [0; 4]);
    table.resolve(&library, &[first]);
    let start = table.ids();
    for version in 1..=5 {
        let before = table.ids();
        let next = add_model(&mut library, &format!("model/{version}"), [0; 4]);
        table.resolve(&library, &[next]);
        library.remove_model(&format!("model/{}", version - 1));
        table.forget_missing(&library);
        waiting.add(table.changes(&before, &library));
    }
    assert_eq!(waiting.meshes.len(), 1);
    assert_eq!((waiting.textures.len(), waiting.materials.len()), (1, 1));
    assert_eq!(waiting.gone, start, "only what a renderer may have");
    let alive: Ids = table.ids();
    assert_eq!(alive.meshes.iter().next(), Some(&waiting.meshes[0].0));
}

/// The next scene gives the ids of the one before again: a picture that has no mips made ahead
/// does not get those of the picture whose id it has.
#[test]
fn a_texture_does_not_take_the_mips_of_the_one_before_it() {
    let mips = std::sync::Arc::new(Mips::of(1, 1, &[9; 4], true).unwrap());
    let mut waiting = Uploads::default();
    waiting.mips.insert(0, mips);
    let mut next = Uploads::default();
    next.gone.textures.insert(0);
    waiting.add(next);
    assert!(waiting.mips.is_empty());
}

/// SPN-2: what no part uses leaves the table, but a material that stays keeps its textures.
#[test]
fn keep_used_frees_what_no_part_uses_and_keeps_a_materials_textures() {
    let mut library = MeshLibrary::default();
    let kept = ViewItem {
        texture: None,
        ..add_model(&mut library, "a", [255, 0, 0, 255])
    };
    let dropped = add_model(&mut library, "b", [0, 0, 255, 255]);
    let mut table = DrawTable::default();
    let parts = table.resolve(&library, &[kept, dropped]);
    let before = table.ids();
    assert_eq!(
        [
            before.meshes.len(),
            before.textures.len(),
            before.materials.len()
        ],
        [2, 2, 2]
    );
    table.keep_used(&library, &parts[..1]);
    let now = table.ids();
    assert_eq!(now.meshes, [parts[0].mesh].into());
    assert_eq!(now.materials, parts[0].material.into_iter().collect());
    assert_eq!(
        table
            .texture_id_of("a/paint")
            .map(|t| now.textures.contains(&t)),
        Some(true)
    );
    assert_eq!(table.texture_id_of("b/paint"), None);
    let changes = table.changes(&before, &library);
    assert!(changes.meshes.is_empty());
    assert_eq!(changes.gone.meshes, [parts[1].mesh].into());
    assert_eq!(changes.gone.textures.len(), 1);
    // Nothing used: the table is empty.
    table.keep_used(&library, &[]);
    assert_eq!(table.ids(), Ids::default());
}
