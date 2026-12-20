//! The `Mesh` component: a scene document names a model file and optional material overrides,
//! and the registry spawns it and gives the same value back.

use atlas_ecs::World;
use atlas_format::{parse, Limits};
use atlas_reflect::Reflect;

use crate::{flatten, spawn_flat_registered, FlattenLimits, Mesh, Prefab, PrefabLibrary, Registry};

const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_tower\", Mesh: { path: \"models/tower.gltf\", texture: \"tex/stone.png\", color: [0.5, 0.25, 1.0], material: \"stone.atl\" } },
  ],
}
";

#[test]
fn mesh_component_roundtrips_in_scene_format() {
    let document = parse("scenes/main.atl", SCENE, &Limits::default()).unwrap();
    let prefab = Prefab::from_value("scenes/main.atl", &document.value).unwrap();
    let flat = flatten(&prefab, &PrefabLibrary::new(), &FlattenLimits::default()).unwrap();
    let mut registry = Registry::new();
    registry.register::<Mesh>().unwrap();
    let mut world = World::new();
    let spawned = spawn_flat_registered(&mut world, &flat, &registry).unwrap();
    let mesh = world.get::<Mesh>(spawned[0]).unwrap();
    assert_eq!(mesh.path, "models/tower.gltf");
    assert_eq!(mesh.texture, "tex/stone.png");
    assert_eq!(mesh.color, vec![0.5, 0.25, 1.0]);
    assert_eq!(mesh.material, "stone.atl");
    let written = &flat.entities[0]
        .fields
        .iter()
        .find(|(k, _)| k == "Mesh")
        .unwrap()
        .1;
    assert_eq!(&mesh.to_value(), written);
    assert_eq!(Mesh::default().path, "");
}
