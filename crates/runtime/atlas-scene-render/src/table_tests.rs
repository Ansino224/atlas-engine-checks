//! Dense renderer ids: first-use order, one id per shape and texture, the upload lists in id
//! order, and items whose mesh the library does not hold left out.

use atlas_math::Mat4;

use crate::items::{Shape, ViewItem};
use crate::meshes::{MeshLibrary, ModelPart, TextureData};
use crate::table::DrawTable;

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
