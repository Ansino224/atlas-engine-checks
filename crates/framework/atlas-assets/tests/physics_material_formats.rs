//! Old `physics_material` fixtures still load (docs/design/foundations/format-upgrades.md).

use atlas_assets::physics_material_of;
use atlas_physics::{CombineRule, Material};

#[test]
fn old_physics_material_fixtures_load() {
    let text = include_str!("fixtures/formats/physics_material/v1/ice.atl");
    let material = physics_material_of("ice.atl", text).unwrap();
    let ice = Material {
        friction: 0.02,
        restitution: 0.1,
        density: 917.0,
        friction_combine: CombineRule::Min,
        restitution_combine: CombineRule::Multiply,
    };
    assert_eq!(material, ice);
}
