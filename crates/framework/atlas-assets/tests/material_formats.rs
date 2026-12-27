//! Old `material_type` and `material` fixtures still load
//! (docs/design/foundations/format-upgrades.md).

#![expect(clippy::float_cmp, reason = "the values are read exactly")]

use atlas_assets::{material_of, material_type_of};
use atlas_shader::{ParamKind, TextureRole};

#[test]
fn old_material_type_fixtures_load() {
    let text = include_str!("fixtures/formats/material_type/v1/rock.material-type.atl");
    let ty = material_type_of("rock.material-type.atl", text).unwrap();
    assert_eq!(ty.template(), "project::rock");
    let kinds: Vec<_> = ty
        .params()
        .iter()
        .map(|p| (p.name.as_str(), p.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("tint", ParamKind::Vec4),
            ("moss", ParamKind::F32),
            ("layers", ParamKind::U32),
            ("wet", ParamKind::Bool),
            ("wind", ParamKind::Vec3),
        ]
    );
    assert_eq!(ty.params()[1].range, Some([0.0, 1.0]));
    assert_eq!(ty.params()[2].default[0], 3.0);
    let roles: Vec<_> = ty.textures().iter().map(|t| t.role).collect();
    assert_eq!(roles, [TextureRole::BaseColor, TextureRole::Normal]);
}

#[test]
fn old_material_fixtures_load() {
    let ty = include_str!("fixtures/formats/material_type/v1/rock.material-type.atl");
    let ty = material_type_of("rock.material-type.atl", ty).unwrap();
    let text = include_str!("fixtures/formats/material/v1/wet.material.atl");
    let material = material_of("wet.material.atl", text).unwrap();
    assert_eq!(material.type_name(), "materials/rock.material-type.atl");
    let values = material.resolve(&ty).unwrap();
    assert_eq!(values.params[1][0], 0.75);
    assert_eq!(values.params[2][0], 3.0);
    assert_eq!(values.params[3][0], 0.0);
    assert_eq!(values.params[4], [1.0, 0.0, -2.5, 0.0]);
    assert_eq!(
        values.textures,
        [Some("textures/rock.png".to_owned()), None]
    );
}
