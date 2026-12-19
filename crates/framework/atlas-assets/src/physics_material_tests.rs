//! The reader and writer of the `physics_material` document: what it reads, the defaults, the
//! round trip, what it refuses (every refusal `ATL-PHYS-0015`) and damaged text.

use atlas_core::fuzz::mutations;
use atlas_physics::{CombineRule, Material};

use crate::{physics_material_of, physics_material_text};

fn document(body: &str) -> String {
    format!("//! atlas physics_material 1\n{body}\n")
}

const RULES: [(&str, CombineRule); 4] = [
    ("average", CombineRule::Average),
    ("min", CombineRule::Min),
    ("multiply", CombineRule::Multiply),
    ("max", CombineRule::Max),
];

#[test]
fn a_physics_material_document_round_trips() {
    let ice = Material {
        friction: 0.02,
        restitution: 0.1,
        density: 917.0,
        friction_combine: CombineRule::Min,
        restitution_combine: CombineRule::Multiply,
    };
    let text = physics_material_text(&ice);
    assert!(text.starts_with("//! atlas physics_material 1\n"), "{text}");
    assert_eq!(
        physics_material_of("materials/ice.atl", &text).unwrap(),
        ice
    );
    // Every rule of both kinds, and the limits of every range, come back as written.
    for (_, rule) in RULES {
        for (friction, restitution, density) in [(0.0, 0.0, 0.01), (10.0, 1.0, 100_000.0)] {
            let material = Material {
                friction,
                restitution,
                density,
                friction_combine: rule,
                restitution_combine: rule,
            };
            let text = physics_material_text(&material);
            assert_eq!(
                physics_material_of("m.atl", &text).unwrap(),
                material,
                "{text}"
            );
        }
    }
}

#[test]
fn a_physics_material_reads_its_fields_and_defaults() {
    let whole = document(
        "{ id: \"phm_rubber01\", friction: 1.2, restitution: 0.8, density: 1100, \
         friction_combine: \"max\", restitution_combine: \"max\" }",
    );
    let expected = Material {
        friction: 1.2,
        restitution: 0.8,
        density: 1100.0,
        friction_combine: CombineRule::Max,
        restitution_combine: CombineRule::Max,
    };
    assert_eq!(physics_material_of("m.atl", &whole).unwrap(), expected);
    assert_eq!(
        physics_material_of("m.atl", &document("{}")).unwrap(),
        Material::default()
    );
    for (name, rule) in RULES {
        let text = document(&format!("{{ restitution_combine: \"{name}\" }}"));
        let read = physics_material_of("m.atl", &text).unwrap();
        assert_eq!(read.restitution_combine, rule);
        assert_eq!(read.friction_combine, CombineRule::Average);
    }
}

#[test]
fn a_bad_physics_material_is_a_coded_error_naming_the_field() {
    let cases = [
        ("bounce", "{ bounce: 1.0 }"),
        ("friction", "{ friction: \"high\" }"),
        ("friction", "{ friction: -0.001 }"),
        ("friction", "{ friction: 10.001 }"),
        ("restitution", "{ restitution: -0.001 }"),
        ("restitution", "{ restitution: 1.001 }"),
        ("density", "{ density: 0.0099 }"),
        ("density", "{ density: 100000.1 }"),
        ("density", "{ density: [1.0] }"),
        ("friction_combine", "{ friction_combine: \"sum\" }"),
        ("restitution_combine", "{ restitution_combine: 2 }"),
        ("id", "{ id: 3 }"),
    ];
    for (field, body) in cases {
        let error = physics_material_of("materials/a.atl", &document(body)).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PHYS-0015", "{body}");
        let said = error.to_string();
        assert!(
            said.contains("materials/a.atl") && said.contains(&format!("({field})")),
            "{field}: {said}"
        );
    }
    // Text that does not parse, another document type, a newer version and a body that is not
    // a struct are the same code: the file cannot be used.
    for text in [
        "friction".to_owned(),
        String::new(),
        "//! atlas sound_asset 1\n{ clips: [] }\n".to_owned(),
        "//! atlas physics_material 2\n{}\n".to_owned(),
        document("[1.0]"),
        // Over the 4 KiB a material may take, refused before parsing.
        document(&format!("{{ id: \"{}\" }}", "a".repeat(4 << 10))),
    ] {
        let error = physics_material_of("materials/a.atl", &text).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PHYS-0015", "{text:?}");
        assert!(error.to_string().contains("materials/a.atl"), "{error}");
    }
}

#[test]
fn damaged_physics_materials_never_panic() {
    let text = physics_material_text(&Material {
        friction: 0.3,
        restitution: 0.4,
        density: 2500.0,
        friction_combine: CombineRule::Min,
        restitution_combine: CombineRule::Max,
    });
    let mut read = 0;
    for bytes in mutations(text.as_bytes(), 20_000) {
        let damaged = String::from_utf8_lossy(&bytes);
        if let Ok(material) = physics_material_of("m.atl", &damaged) {
            assert!((0.0..=10.0).contains(&material.friction), "{damaged}");
            assert!((0.0..=1.0).contains(&material.restitution), "{damaged}");
            assert!((0.01..=100_000.0).contains(&material.density), "{damaged}");
            read += 1;
        }
    }
    assert!(read > 100, "{read} damaged documents still read");
}
