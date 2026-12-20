//! One scene-to-draw path: the Studio viewport and the runtime extract give the same draw
//! items (mesh, texture, matrix, colour) for one scene with a glTF model of a node hierarchy,
//! a JPEG texture, a look and a parent whose non-uniform scale shears its rotated child.

use std::collections::BTreeMap;

use atlas_math::Mat4;
use atlas_runtime::{entity_key, SceneId, Simulation as _};
use atlas_scene_render::Shape;

use crate::session::{Session, ThemeChoice};
use crate::strings::Lang;
use crate::studio_support::{components, options, Folder, Rig};

const NODES: &[u8] = include_bytes!("../../tests/data/nodes.gltf");
const JPEG: &[u8] = include_bytes!("../../tests/data/red_8x8.jpg");

const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_stand\", name: \"Base\",
      transform: { position: [1.0, 0.0, -1.0], scale: [2.0, 1.0, 1.0] },
      Look: { r: 0.2, g: 0.4, b: 0.6, sx: 1.0, sy: 0.5, sz: 1.0 } },
    { id: \"ent_model\", name: \"Model\",
      transform: { position: [0.0, 1.0, 0.0], rotation: [0.0, 0.0, 0.3826834323650898, 0.9238795325112867] },
      Mesh: { path: \"assets/nodes.gltf\", texture: \"assets/red.jpg\", color: [] } },
    { id: \"ent_sphere\", name: \"Ball\", transform: { position: [-2.0, 0.5, 0.0] },
      Look: { r: 1.0, g: 0.5, b: 0.0, shape: \"sphere\" } },
  ],
  relations: [ { kind: \"parent\", from: \"ent_model\", to: \"ent_stand\" } ],
}
";

/// What one item draws, by name: entity, shape, texture and colour.
type Name = (String, Shape, Option<String>, [u32; 4]);
/// An item: its name and its matrix.
type Drawn = (Name, Mat4);

fn name(entity: &str, shape: &Shape, texture: Option<&str>, color: [f32; 4]) -> Name {
    (
        entity.to_owned(),
        shape.clone(),
        texture.map(str::to_owned),
        color.map(f32::to_bits),
    )
}

#[test]
fn studio_and_runtime_give_the_same_draw_items() {
    let dir = Folder::project("draw-parity", SCENE);
    for (name, bytes) in [("assets/nodes.gltf", NODES), ("assets/red.jpg", JPEG)] {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((640, 360), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_components(components());
    s.app_mut().open(dir.path()).unwrap();
    let mut rig = Rig { s, dir };
    rig.settle();
    let view = &rig.studio().shared().view;
    let mut studio: Vec<Drawn> = view
        .draw
        .items()
        .map(|i| {
            let n = name(&i.entity, &i.shape, i.texture.as_deref(), i.color);
            (n, i.matrix)
        })
        .collect();

    let mut run = atlas_runtime::run_project(rig.dir.path(), |_| {}).unwrap();
    assert!(run.diagnostic_lines().unwrap().is_empty());
    run.step().unwrap();
    let world = &run.host().sim().world;
    let ids: BTreeMap<u64, String> = world
        .iter_entities()
        .filter_map(|e| Some((entity_key(e), world.get::<SceneId>(e)?.0.clone())))
        .collect();
    let table = run.draw_table();
    let mut runtime: Vec<Drawn> = run
        .host()
        .extract()
        .items()
        .iter()
        .map(|i| {
            let shape = table.shape(i.item.mesh).unwrap();
            let texture = i.item.texture.and_then(|t| table.texture(t));
            (
                name(&ids[&i.key], shape, texture, i.item.color),
                i.item.matrix,
            )
        })
        .collect();

    studio.sort_by(|a, b| a.0.cmp(&b.0));
    runtime.sort_by(|a, b| a.0.cmp(&b.0));
    let names = |v: &[Drawn]| v.iter().map(|d| d.0.clone()).collect::<Vec<_>>();
    assert_eq!(names(&runtime), names(&studio));
    assert_eq!(studio.len(), 4, "the base, two model parts and the ball");
    let parts: Vec<_> = studio
        .iter()
        .filter(|d| matches!(d.0 .1, Shape::Model { .. }))
        .collect();
    assert_eq!(parts.len(), 2, "the node hierarchy: base and arm");
    assert!(
        parts
            .iter()
            .all(|d| d.0 .2.as_deref().is_some_and(|t| t.starts_with("texture/"))),
        "the JPEG texture on every part"
    );
    for (s, r) in studio.iter().zip(&runtime) {
        assert!(
            s.1.abs_diff_eq(r.1, 1e-12),
            "{:?}: studio {:?} runtime {:?}",
            s.0,
            s.1,
            r.1
        );
    }
    // The child's matrix keeps the shear of the parent's non-uniform scale.
    let m = parts[0].1;
    let (scale, rotation, translation) = m.to_scale_rotation_translation();
    let trs = Mat4::from_scale_rotation_translation(scale, rotation, translation);
    assert!(!m.abs_diff_eq(trs, 1e-6), "the shear is kept: {m:?}");
}

const MATERIAL: &[u8] = include_bytes!("../../tests/data/material.gltf");

const LIT_SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_environment\", name: \"Environment\", Environment: { tone_curve: \"agx\" } },
    { id: \"ent_panel\", name: \"Panel\", transform: { position: [0.0, 1.0, 0.0] },
      Mesh: { path: \"assets/material.gltf\", texture: \"\", color: [] } },
  ],
}
";

#[test]
fn studio_and_runtime_apply_the_same_materials_and_shadow() {
    let dir = Folder::project("material-parity", LIT_SCENE);
    let path = dir.path().join("assets/material.gltf");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, MATERIAL).unwrap();
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((640, 360), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_components(components());
    s.app_mut().open(dir.path()).unwrap();
    let mut rig = Rig { s, dir };
    rig.settle();
    let view = &rig.studio().shared().view;
    let studio_shadow = view.shading().shadow;
    let item = view.draw.of("ent_panel").first().expect("the panel draws");
    let name = item.material.clone().expect("the panel has its material");
    let data = view
        .meshes
        .material(&name)
        .expect("the library holds it")
        .clone();
    let studio_normal = data.normal_texture.clone();

    let mut run = atlas_runtime::run_project(rig.dir.path(), |_| {}).unwrap();
    assert!(run.diagnostic_lines().unwrap().is_empty());
    run.step().unwrap();
    assert_eq!(
        run.shading().and_then(|s| s.shadow),
        studio_shadow,
        "one shadow setting"
    );
    assert!(studio_shadow.is_some(), "the scene's sun casts a shadow");
    let table = run.draw_table();
    let snapshot = run.host().extract();
    let id = snapshot
        .items()
        .iter()
        .find_map(|i| i.item.material)
        .expect("the run draws the material");
    assert_eq!(table.material(id), Some(name.as_str()));
    let atlas_scene_render::MaterialUpload::Standard(resolved) = run.materials()[id] else {
        panic!("a material of a model is a standard one");
    };
    let expected = data.resolve(&mut |n: &str| table.texture_id_of(n));
    assert_eq!(resolved, expected, "the same material reaches the renderer");
    assert_eq!(
        resolved.normal_texture.and_then(|t| table.texture(t)),
        studio_normal.as_deref()
    );
    assert!((resolved.metallic - 0.7).abs() < 1e-6 && (resolved.roughness - 0.35).abs() < 1e-6);
}
