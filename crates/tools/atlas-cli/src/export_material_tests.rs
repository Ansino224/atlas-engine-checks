//! An export packs a material with all it reads (SH-4): the document and its type, the shaders
//! of its surface as they are, and its pictures as products.

use atlas_assets::{EntryKind, PackReader};

use crate::export::export_project_with;
use crate::export_tests::Rig;

const SURFACE: &str = "import project::noise;\nfn surface(input: SurfaceInput) -> SurfaceOutput {\n    var out = surface_defaults(input);\n    out.roughness = grain(input.position);\n    return out;\n}\n";
const NOISE: &str = "fn grain(p: vec3<f32>) -> f32 {\n    return 0.5 + 0.5 * sin(p.x);\n}\n";

/// A scene whose model has the material.
fn rig() -> Rig {
    let rig = Rig::new();
    for (path, text) in [
        (
            "scenes/main.atl",
            "//! atlas scene 1\n{ entities: [ { id: \"ent_stone1\", transform: { position: [1.0, 0.0, 0.0] }, Mesh: { path: \"models/stone.gltf\", material: \"materials/stone.material.atl\" } } ] }\n",
        ),
        ("models/stone.gltf", "{\"asset\":{\"version\":\"2.0\"}}"),
        (
            "materials/stone.material.atl",
            "//! atlas material 1\n{ type: \"materials/stone.material-type.atl\", textures: { t_base: \"pictures/stone.png\" } }\n",
        ),
        (
            "materials/stone.material-type.atl",
            "//! atlas material_type 1\n{ template: \"project::stone\", textures: [ { id: \"t_base\", name: \"face\", role: \"base_color\" } ] }\n",
        ),
        ("shaders/stone.wgsl", SURFACE),
        ("shaders/noise.wgsl", NOISE),
        ("shaders/other.wgsl", "const OTHER: f32 = 1.0;\n"),
    ] {
        rig.scratch.write(&format!("game/{path}"), text);
    }
    let picture = rig.project().join("pictures/stone.png");
    std::fs::create_dir_all(picture.parent().unwrap()).unwrap();
    std::fs::write(&picture, atlas_image::encode_png(2, 2, &[7; 16]).unwrap()).unwrap();
    rig
}

#[test]
fn an_export_packs_a_material_with_its_type_its_shaders_and_its_pictures() {
    let rig = rig();
    let report = export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    let bytes = std::fs::read(rig.out("dist").join("fall.atlaspack")).unwrap();
    let reader = PackReader::open("fall.atlaspack", &bytes).unwrap();
    let found: Vec<(&str, EntryKind)> = reader
        .entries()
        .map(|e| (e.path.as_str(), e.kind))
        .filter(|(path, _)| path.contains('/') && !path.starts_with("scenes/"))
        .collect();
    assert_eq!(
        found,
        [
            ("materials/stone.material-type.atl", EntryKind::Document),
            ("materials/stone.material.atl", EntryKind::Document),
            ("models/stone.gltf.model", EntryKind::Model),
            ("pictures/stone.png.picture", EntryKind::Picture),
            ("shaders/noise.wgsl", EntryKind::Other),
            ("shaders/stone.wgsl", EntryKind::Other),
        ]
    );
    assert_eq!(report.unused, ["shaders/other.wgsl"]);
    let shader = reader.entry("shaders/stone.wgsl").unwrap();
    assert_eq!(shader.to_vec(), SURFACE.as_bytes());
}
